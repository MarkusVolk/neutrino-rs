#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include <audio_hal.h>
#include <dmx_hal.h>
#include <glfb.h>
#include <hardware_caps.h>
#include <init.h>
#include <playback_hal.h>
#include <version_hal.h>
#include <video_hal.h>

#include "hal_c.h"

extern GLFramebuffer *glfb;
extern cVideo *videoDecoder;
extern cAudio *audioDecoder;

static cDemux *video_dmx, *audio_dmx, *pcr_dmx;

/* the unit of the picture in picture, live TV has 0 */
static const int PIP_UNIT = 1;
static cDemux *pip_dmx;
static cVideo *pip_video;

bool nn_hal_init(void)
{
	hal_api_init();
	if (!glfb)
		return false;
	video_dmx = new cDemux();
	video_dmx->Open(DMX_VIDEO_CHANNEL);
	pcr_dmx = new cDemux();
	pcr_dmx->Open(DMX_PCR_ONLY_CHANNEL, video_dmx->getBuffer());
	audio_dmx = new cDemux();
	audio_dmx->Open(DMX_AUDIO_CHANNEL);
	videoDecoder = new cVideo(0, video_dmx->getChannel(), video_dmx->getBuffer());
	videoDecoder->Standby(false);
	audioDecoder = new cAudio(audio_dmx->getBuffer(), nullptr, nullptr);
	return true;
}

void nn_hal_exit(void)
{
	nn_live_stop(true);
	nn_pip_stop();
	delete pip_video;
	pip_video = nullptr;
	delete audioDecoder;
	audioDecoder = nullptr;
	delete videoDecoder;
	videoDecoder = nullptr;
	delete audio_dmx;
	delete pcr_dmx;
	delete video_dmx;
	audio_dmx = pcr_dmx = video_dmx = nullptr;
	hal_api_exit();
}

uint32_t *nn_osd_buffer(int *width, int *height, int *stride)
{
	fb_var_screeninfo si = glfb->getScreenInfo();
	*width = si.xres;
	*height = si.yres;
	*stride = si.xres;
	return reinterpret_cast<uint32_t *>(glfb->getOSDBuffer()->data());
}

void nn_osd_blit(int x0, int y0, int x1, int y1)
{
	const int rect[4] = { x0, y0, x1, y1 };
	glfb->blit(rect);
}

void nn_osd_blit_from(const uint32_t *pixels, int x0, int y0, int x1, int y1)
{
	const int rect[4] = { x0, y0, x1, y1 };
	glfb->blitFrom(pixels, rect);
}

void nn_osd_dim(int percent)
{
	glfb->setDim(percent);
}

void nn_osd_fade(int percent)
{
	glfb->setFade(percent);
}

bool nn_osd_resize(int width, int height)
{
	return glfb->setOSDResolution(width, height);
}

bool nn_osd_source(int socket)
{
	return glfb->setSource(socket);
}

void nn_type_into(int fd)
{
	hal_set_terminal_fd(fd);
}

void nn_display_suspend(bool on)
{
	if (on)
		hal_display_suspend();
	else
		hal_display_resume();
}

bool nn_is_windowed(void)
{
	return get_hwcaps()->windowed;
}

char *nn_version(void)
{
	hal_libversion_t version;
	hal_get_lib_version(&version);
	return strdup((version.vName + " " + version.vGitDescribe).c_str());
}

const char *nn_render_node(void)
{
	return get_hwcaps()->render_node;
}

bool nn_live_start(int frontend, uint16_t pcr, uint16_t video, int codec, uint16_t audio, int audio_format)
{
	cDemux::SetSource(0, frontend);
	/* every filter before the first decoder: the player opens the stream with the PIDs it finds,
	 * and would open it once more for one that comes later */
	if (pcr)
	{
		pcr_dmx->pesFilter(pcr);
		pcr_dmx->Start();
	}
	if (audio)
	{
		audio_dmx->pesFilter(audio);
		audio_dmx->Start();
	}
	if (video)
	{
		video_dmx->pesFilter(video);
		video_dmx->Start();
	}
	videoDecoder->SetStreamType(static_cast<VIDEO_FORMAT>(codec));
	audioDecoder->SetStreamType(audio_format);
	if (audio)
		audioDecoder->Start();
	if (video)
		videoDecoder->Start(nullptr, pcr, video);
	return video || audio;
}

void nn_live_stop(bool blank)
{
	video_dmx->Stop();
	audio_dmx->Stop();
	pcr_dmx->Stop();
	audioDecoder->Stop();
	videoDecoder->Stop(blank);
}

bool nn_live_pause(bool on)
{
	return get_hwcaps()->can_live_pause && videoDecoder->LivePause(on);
}

bool nn_live_catch_up(void)
{
	return videoDecoder->LiveCatchUp();
}

int nn_live_buffered_ms(void)
{
	return videoDecoder->LiveBufferedMs();
}

void nn_video_size(int *width, int *height)
{
	int rate;
	*width = *height = 0;
	videoDecoder->getPictureInfo(*width, *height, rate);
}

bool nn_video_is_wide(void)
{
	return videoDecoder->getAspectRatio() > 2;
}

int64_t nn_live_pts(void)
{
	int64_t pts;
	video_dmx->getSTC(&pts);
	return pts;
}

void nn_video_window(int x, int y, int w, int h, int osd_w, int osd_h)
{
	videoDecoder->Pig(x, y, w, h, osd_w, osd_h);
}

bool nn_pip_possible(void)
{
	return get_hwcaps()->can_pip;
}

bool nn_pip_start(int frontend, uint16_t video, int codec)
{
	nn_pip_stop();
	if (!pip_video)
		pip_video = new cVideo(0, nullptr, nullptr, PIP_UNIT);
	cDemux::SetSource(PIP_UNIT, frontend);
	pip_dmx = new cDemux(PIP_UNIT);
	pip_dmx->Open(DMX_VIDEO_CHANNEL);
	pip_dmx->pesFilter(video);
	pip_dmx->Start();
	pip_video->SetStreamType(static_cast<VIDEO_FORMAT>(codec));
	if (pip_video->Start(nullptr, 0, video) == 0)
		return true;
	nn_pip_stop();
	return false;
}

void nn_pip_stop(void)
{
	if (!pip_dmx)
		return;
	pip_video->Stop();
	pip_dmx->Stop();
	delete pip_dmx;
	pip_dmx = nullptr;
}

void nn_pip_window(int x, int y, int w, int h, int osd_w, int osd_h)
{
	if (pip_video)
		pip_video->Pig(x, y, w, h, osd_w, osd_h);
}

void nn_pip_show(bool on)
{
	if (pip_video)
		pip_video->ShowPig(on);
}

bool nn_pip_has_picture(void)
{
	return pip_video && !pip_video->getBlank();
}

void nn_set_volume(int percent)
{
	audioDecoder->setVolume(percent, percent);
}

void nn_set_picture(int format, int mode_43)
{
	videoDecoder->setAspectRatio(format, mode_43);
}

void nn_set_video_mode(int mode)
{
	videoDecoder->SetVideoSystem(mode);
}

uint32_t nn_video_modes(void)
{
	return get_hwcaps()->video_std_mask;
}

void nn_set_mute(bool on)
{
	on ? audioDecoder->mute() : audioDecoder->unmute();
}

bool nn_can_shutdown(void)
{
	return get_hwcaps()->can_shutdown;
}

bool nn_foreign_disks(void)
{
	return get_hwcaps()->foreign_disks;
}

bool nn_own_flash(void)
{
	return get_hwcaps()->has_internal_mmc;
}

void nn_standby(bool on)
{
	videoDecoder->Standby(on);
}

void nn_cec_set(int mode, int volume)
{
	videoDecoder->SetAudioDestination(volume);
	videoDecoder->SetCECMode(static_cast<VIDEO_HDMI_CEC_MODE>(mode));
}

void nn_cec_volume(int key)
{
	hdmi_cec *cec = hdmi_cec::getInstance();
	if (key > 0)
		cec->vol_up();
	else if (key < 0)
		cec->vol_down();
	else
		cec->toggle_mute();
}

void nn_cec_follow(bool standby, bool view)
{
	videoDecoder->SetCECAutoStandby(standby);
	videoDecoder->SetCECAutoView(view);
}

void nn_cec_listen(void (*told)(int event))
{
	videoDecoder->SetCECEventCallback(told);
}

bool nn_cec_is_current(int event)
{
	return videoDecoder->IsCECEventCurrent(event);
}

struct nn_player
{
	cPlayback playback;
};

nn_player *nn_player_new(void)
{
	return new nn_player;
}

void nn_player_free(nn_player *p)
{
	delete p;
}

void nn_player_prepare(nn_player *p, bool growing)
{
	p->playback.Open(growing ? PLAYMODE_TS : PLAYMODE_FILE);
}

bool nn_player_open(nn_player *p, const char *address, const char *headers, const char *second, int start_ms)
{
	if (start_ms > 0)
		p->playback.SetPosition(start_ms, true);
	return p->playback.Start(std::string(address), headers, second);
}

bool nn_player_set_drm(nn_player *p, const char *license, const char *certificate)
{
	return p->playback.SetDrm(license, "", certificate);
}

void nn_player_abort(nn_player *p)
{
	p->playback.RequestAbort();
}

void nn_player_close(nn_player *p)
{
	p->playback.Close();
}

bool nn_player_set_speed(nn_player *p, int speed)
{
	return p->playback.SetSpeed(speed);
}

bool nn_player_seek(nn_player *p, int ms)
{
	return p->playback.SetPosition(ms, true);
}

bool nn_player_position(nn_player *p, int *ms, int *duration_ms)
{
	*ms = *duration_ms = 0;
	return p->playback.GetPosition(*ms, *duration_ms);
}

bool nn_player_set_audio(nn_player *p, int id)
{
	return p->playback.SetAPid(id);
}

bool nn_player_set_subtitles(nn_player *p, int id, const char *charset)
{
	return p->playback.SelectSubtitles(id, charset);
}

void nn_player_set_title(nn_player *p, int id)
{
	p->playback.SetTitle(id);
}

static void add(std::string &list, const std::vector<std::string> &fields)
{
	for (const std::string &field : fields)
		list += field + '\x1f';
	list += '\x1e';
}

char *nn_player_list(nn_player *p, int what)
{
	/* the most libstb-hal fills in */
	enum { MOST = 40 };
	int ids[MOST];
	unsigned int flags[MOST], count = 0;
	std::string names[MOST], list;
	std::vector<int> numbers;
	std::vector<std::string> keys, values;
	int current = -1;
	cPlayback &playback = p->playback;
	switch (what)
	{
		case 0:
			playback.FindAllPids(ids, flags, &count, names);
			for (unsigned int i = 0; i < count; i++)
				add(list, { std::to_string(ids[i]), std::to_string(flags[i]),
					    std::to_string(playback.GetAudioFlags(ids[i]) & PLAYBACK_AUDIO_DESCRIPTION ? 1 : 0), names[i] });
			break;
		case 1:
			playback.FindAllSubs(ids, flags, &count, names);
			for (unsigned int i = 0; i < count; i++)
				add(list, { std::to_string(ids[i]), std::to_string(flags[i] ? 1 : 0), names[i] });
			break;
		case 2:
			playback.GetChapters(numbers, values);
			for (size_t i = 0; i < numbers.size(); i++)
				add(list, { std::to_string(numbers[i]), values[i] });
			break;
		case 3:
			playback.GetTitles(numbers, values, current);
			for (size_t i = 0; i < numbers.size(); i++)
				add(list, { std::to_string(numbers[i]), numbers[i] == current ? "1" : "0", values[i] });
			break;
		case 4:
			playback.GetMetadata(keys, values);
			for (size_t i = 0; i < keys.size(); i++)
				add(list, { keys[i], values[i] });
			break;
		case 5:
			if (playback.GetLastOpenError(current, list))
				list += "\x1f\x1e";
			break;
	}
	return strdup(list.c_str());
}

uint8_t *nn_screenshot(int *width, int *height, bool video)
{
	unsigned char *data = nullptr;
	if (!videoDecoder->GetScreenImage(data, *width, *height, video, true))
		return nullptr;
	return data;
}

void nn_free(void *p)
{
	free(p);
}
