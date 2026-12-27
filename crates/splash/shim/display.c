/*
 * The display without a library: a mode, one buffer, and a picture that stays when the program ends. The display
 * enlarges the picture: set-top boxes cannot read one of 2160 lines fast enough.
 */

#include <drm/drm.h>
#include <drm/drm_fourcc.h>
#include <drm/drm_mode.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <unistd.h>

struct display {
	int fd;
	uint32_t fb, width, height, stride;
	uint32_t *pixels;
	uint32_t connector, crtc, plane;
	struct drm_mode_modeinfo mode;
};

#define LINES 1080

static int ask(int fd, unsigned long request, void *arg)
{
	int ret;
	do
		ret = ioctl(fd, request, arg);
	while (ret < 0 && (errno == EINTR || errno == EAGAIN));
	return ret;
}

static double rate_of(const struct drm_mode_modeinfo *mode)
{
	return mode->htotal && mode->vtotal ? mode->clock * 1000.0 / mode->htotal / mode->vtotal : 0;
}

/* the mode asked for, or the one the screen likes best */
static int choose(const struct drm_mode_modeinfo *modes, uint32_t count, uint32_t width, uint32_t height, double rate)
{
	int best = -1, preferred = 0;
	double off = 1.0;
	for (uint32_t i = 0; i < count; i++) {
		if (modes[i].type & DRM_MODE_TYPE_PREFERRED && !(modes[preferred].type & DRM_MODE_TYPE_PREFERRED))
			preferred = i;
		double d = rate_of(&modes[i]) - rate;
		d = d < 0 ? -d : d;
		if (modes[i].hdisplay == width && modes[i].vdisplay == height &&
		    !(modes[i].flags & DRM_MODE_FLAG_INTERLACE) && d < off) {
			off = d;
			best = i;
		}
	}
	return best >= 0 ? best : preferred;
}

static uint32_t crtc_for(int fd, const struct drm_mode_get_connector *con, const uint32_t *encoders,
			 const uint32_t *crtcs, uint32_t count)
{
	for (uint32_t e = 0; e < con->count_encoders; e++) {
		struct drm_mode_get_encoder enc = { .encoder_id = encoders[e] };
		if (ask(fd, DRM_IOCTL_MODE_GETENCODER, &enc))
			continue;
		for (uint32_t c = 0; c < count; c++)
			if (enc.possible_crtcs & 1u << c)
				return crtcs[c];
	}
	return 0;
}

/* the id of a property, and what it is set to */
static uint32_t property(int fd, uint32_t object, uint32_t type, const char *name, uint64_t *value)
{
	uint32_t ids[64], found = 0;
	uint64_t values[64];
	struct drm_mode_obj_get_properties get = {
		.props_ptr = (uintptr_t)ids, .prop_values_ptr = (uintptr_t)values, .count_props = 64,
		.obj_id = object, .obj_type = type,
	};
	if (ask(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &get) || get.count_props > 64)
		return 0;
	for (uint32_t i = 0; !found && i < get.count_props; i++) {
		struct drm_mode_get_property prop = { .prop_id = ids[i] };
		if (!ask(fd, DRM_IOCTL_MODE_GETPROPERTY, &prop) && !strncmp(prop.name, name, DRM_PROP_NAME_LEN)) {
			found = ids[i];
			if (value)
				*value = values[i];
		}
	}
	return found;
}

static uint32_t plane_for(int fd, const uint32_t *crtcs, uint32_t count, uint32_t crtc)
{
	uint32_t planes[32];
	struct drm_mode_get_plane_res res = { .plane_id_ptr = (uintptr_t)planes, .count_planes = 32 };
	if (ask(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &res) || res.count_planes > 32)
		return 0;
	for (uint32_t i = 0; i < res.count_planes; i++) {
		struct drm_mode_get_plane plane = { .plane_id = planes[i] };
		uint64_t type = 0;
		if (ask(fd, DRM_IOCTL_MODE_GETPLANE, &plane) ||
		    !property(fd, planes[i], DRM_MODE_OBJECT_PLANE, "type", &type) || type != 1 /* primary */)
			continue;
		for (uint32_t c = 0; c < count; c++)
			if (crtcs[c] == crtc && plane.possible_crtcs & 1u << c)
				return planes[i];
	}
	return 0;
}

static int prepare(struct display *d)
{
	struct drm_mode_create_dumb dumb = { .width = d->mode.hdisplay, .height = d->mode.vdisplay, .bpp = 32 };
	if (dumb.height > LINES) {
		dumb.width = dumb.width * LINES / dumb.height;
		dumb.height = LINES;
	}
	if (ask(d->fd, DRM_IOCTL_MODE_CREATE_DUMB, &dumb))
		return -1;
	struct drm_mode_map_dumb map = { .handle = dumb.handle };
	struct drm_mode_fb_cmd2 fb = {
		.width = dumb.width, .height = dumb.height, .pixel_format = DRM_FORMAT_XRGB8888,
		.handles = { dumb.handle }, .pitches = { dumb.pitch },
	};
	if (ask(d->fd, DRM_IOCTL_MODE_MAP_DUMB, &map) || ask(d->fd, DRM_IOCTL_MODE_ADDFB2, &fb))
		return -1;
	void *pixels = mmap(NULL, dumb.size, PROT_READ | PROT_WRITE, MAP_SHARED, d->fd, map.offset);
	if (pixels == MAP_FAILED)
		return -1;
	memset(pixels, 0, dumb.size);
	d->fb = fb.fb_id;
	d->width = dumb.width;
	d->height = dumb.height;
	d->stride = dumb.pitch / 4;
	d->pixels = pixels;
	return 0;
}

/* shows what is in the buffer by now */
int nn_splash_show(struct display *d)
{
	struct drm_mode_create_blob blob = { .data = (uintptr_t)&d->mode, .length = sizeof(d->mode) };
	if (ask(d->fd, DRM_IOCTL_MODE_CREATEPROPBLOB, &blob))
		return -1;
	const struct {
		uint32_t object, type;
		const char *name;
		uint64_t value;
	} set[] = {
		{ d->connector, DRM_MODE_OBJECT_CONNECTOR, "CRTC_ID", d->crtc },
		{ d->crtc, DRM_MODE_OBJECT_CRTC, "MODE_ID", blob.blob_id },
		{ d->crtc, DRM_MODE_OBJECT_CRTC, "ACTIVE", 1 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "FB_ID", d->fb },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "CRTC_ID", d->crtc },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "SRC_X", 0 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "SRC_Y", 0 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "SRC_W", (uint64_t)d->width << 16 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "SRC_H", (uint64_t)d->height << 16 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "CRTC_X", 0 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "CRTC_Y", 0 },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "CRTC_W", d->mode.hdisplay },
		{ d->plane, DRM_MODE_OBJECT_PLANE, "CRTC_H", d->mode.vdisplay },
	};
	enum { COUNT = sizeof(set) / sizeof(set[0]) };
	uint32_t objects[COUNT], counts[COUNT], props[COUNT];
	uint64_t values[COUNT];
	for (int i = 0; i < COUNT; i++) {
		objects[i] = set[i].object;
		counts[i] = 1;
		values[i] = set[i].value;
		props[i] = property(d->fd, set[i].object, set[i].type, set[i].name, NULL);
		if (!props[i]) {
			errno = ENOTSUP;
			return -1;
		}
	}
	struct drm_mode_atomic commit = {
		.flags = DRM_MODE_ATOMIC_ALLOW_MODESET, .count_objs = COUNT, .objs_ptr = (uintptr_t)objects,
		.count_props_ptr = (uintptr_t)counts, .props_ptr = (uintptr_t)props,
		.prop_values_ptr = (uintptr_t)values,
	};
	return ask(d->fd, DRM_IOCTL_MODE_ATOMIC, &commit);
}

/*
 * 0: there is a black buffer for a picture now; 1: no screen here yet; -1: an error, see errno
 * Without a width the mode that is on stays.
 */
int nn_splash_open(struct display *d, const char *card, uint32_t width, uint32_t height, double rate)
{
	uint32_t connectors[8], crtcs[8];
	int ret = 1;
	d->fd = open(card, O_RDWR | O_CLOEXEC);
	if (d->fd < 0)
		return 1;
	/* SDL knows the modes with their aspect ratio, and sets one anew that it does not find among them */
	struct drm_set_client_cap aspect = { .capability = DRM_CLIENT_CAP_ASPECT_RATIO, .value = 1 };
	ask(d->fd, DRM_IOCTL_SET_CLIENT_CAP, &aspect);
	struct drm_set_client_cap atomic = { .capability = DRM_CLIENT_CAP_ATOMIC, .value = 1 };
	ask(d->fd, DRM_IOCTL_SET_CLIENT_CAP, &atomic);
	struct drm_mode_card_res res = {
		.connector_id_ptr = (uintptr_t)connectors, .count_connectors = 8,
		.crtc_id_ptr = (uintptr_t)crtcs, .count_crtcs = 8,
	};
	/* a GPU without a display has none of these */
	if (ask(d->fd, DRM_IOCTL_MODE_GETRESOURCES, &res) || res.count_connectors > 8 || res.count_crtcs > 8)
		goto out;
	for (uint32_t i = 0; ret == 1 && i < res.count_connectors; i++) {
		struct drm_mode_modeinfo *modes = NULL;
		uint32_t encoders[8];
		struct drm_mode_get_connector con = { .connector_id = connectors[i] };
		if (ask(d->fd, DRM_IOCTL_MODE_GETCONNECTOR, &con) || con.connection != 1 || !con.count_modes ||
		    con.count_encoders > 8)
			continue;
		uint32_t count = con.count_modes;
		modes = calloc(count, sizeof(*modes));
		con.count_props = 0;
		con.modes_ptr = (uintptr_t)modes;
		con.encoders_ptr = (uintptr_t)encoders;
		if (modes && !ask(d->fd, DRM_IOCTL_MODE_GETCONNECTOR, &con) && con.count_modes == count) {
			uint32_t crtc = crtc_for(d->fd, &con, encoders, crtcs, res.count_crtcs);
			int mode = choose(modes, count, width, height, rate);
			uint32_t plane = crtc ? plane_for(d->fd, crtcs, res.count_crtcs, crtc) : 0;
			if (plane) {
				d->connector = connectors[i];
				d->crtc = crtc;
				d->plane = plane;
				d->mode = modes[mode];
				struct drm_mode_crtc now = { .crtc_id = crtc };
				if (!width && !ask(d->fd, DRM_IOCTL_MODE_GETCRTC, &now) && now.mode_valid)
					d->mode = now.mode;
				ret = prepare(d);
			}
			if (!ret)
				printf("%s: %ux%u at %.2f Hz\n", card, d->mode.hdisplay, d->mode.vdisplay, rate_of(&d->mode));
		}
		free(modes);
	}
out:
	if (ret) {
		int why = errno;
		close(d->fd);
		errno = why;
	}
	return ret;
}

/* the picture stays until somebody else shows one */
int nn_splash_leave(struct display *d)
{
	struct drm_mode_closefb fb = { .fb_id = d->fb };
	return ask(d->fd, DRM_IOCTL_MODE_CLOSEFB, &fb);
}

/* unpacking an update takes all the CPU it gets, and the picture is not to stutter; it goes without, too */
void nn_splash_hurry(void)
{
	setpriority(PRIO_PROCESS, 0, -10);
}
