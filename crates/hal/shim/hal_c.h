/* the C interface of libstb-hal that the program uses */
#pragma once
#include <stdbool.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

bool nn_hal_init(void);
void nn_hal_exit(void);

/* the ARGB picture of the OSD; it stays where it is until the resolution changes */
uint32_t *nn_osd_buffer(int *width, int *height, int *stride);
/* the part x0, y0, x1, y1 has changed */
void nn_osd_blit(int x0, int y0, int x1, int y1);
void nn_osd_blit_from(const uint32_t *pixels, int x0, int y0, int x1, int y1);
/* how much darker the video is behind the OSD, from the next blit on */
void nn_osd_dim(int percent);
/* how much there is of an OSD that hides all behind it, from the next blit on */
void nn_osd_fade(int percent);

/* codec: 0 MPEG2, 1 H.264, 6 HEVC; audio: AudioCodec in lib.rs; a pid of 0 is not there */
bool nn_live_start(int frontend, uint16_t pcr, uint16_t video, int codec, uint16_t audio, int audio_format);
void nn_live_stop(bool blank);
/* holds the picture while the stream is read on, or lets it run again; false where that is not possible */
bool nn_live_pause(bool on);
/* to the newest picture */
bool nn_live_catch_up(void);
/* what was read and is not shown yet */
int nn_live_buffered_ms(void);
/* 0x0 before the first picture */
void nn_video_size(int *width, int *height);
/* 16:9 or wider */
bool nn_video_is_wide(void);

/* the PTS of the picture that is shown, 0 without one */
int64_t nn_live_pts(void);
/* where the video goes on an OSD of the given size; all of the first four -1 for the whole screen */
void nn_video_window(int x, int y, int w, int h, int osd_w, int osd_h);

/* A second picture without sound, on a plane of its own above the video; false where the display has none. */
bool nn_pip_possible(void);
bool nn_pip_start(int frontend, uint16_t video, int codec);
void nn_pip_stop(void);
void nn_pip_window(int x, int y, int w, int h, int osd_w, int osd_h);
void nn_pip_show(bool on);
/* started, shown and a picture decoded */
bool nn_pip_has_picture(void);

void nn_set_volume(int percent);
/* DISPLAY_AR of the screen and DISPLAY_AR_MODE for 4:3 content */
void nn_set_picture(int format, int mode_43);
/* a VIDEO_STD; nn_video_modes() has a bit for each one there is */
void nn_set_video_mode(int mode);
uint32_t nn_video_modes(void);
void nn_set_mute(bool on);

/* where the text typed in the window goes; -1 for nowhere */
void nn_type_into(int fd);

bool nn_can_shutdown(void);
bool nn_foreign_disks(void);
bool nn_own_flash(void);
/* The TV set goes along if CEC is set so; the lamps of the box change, too. */
void nn_standby(bool on);
/* mode and volume: the values of VIDEO_HDMI_CEC_MODE and VIDEO_HDMI_CEC_VOL */
void nn_cec_set(int mode, int volume);
/* whether the TV set goes to standby with the box, and comes on with it */
void nn_cec_follow(bool standby, bool view);
/* louder, quieter or, with 0, mute */
void nn_cec_volume(int key);
/* told gets a VIDEO_HDMI_CEC_EVENT, on a thread of libstb-hal; NULL ends it */
void nn_cec_listen(void (*told)(int event));
/* whether the TV set still wants that */
bool nn_cec_is_current(int event);

/* Films. One thread at a time uses a player; only nn_player_abort may come from another one. */
struct nn_player;
struct nn_player *nn_player_new(void);
void nn_player_free(struct nn_player *p);
/* an abort counts from here on */
void nn_player_prepare(struct nn_player *p, bool growing);
/* Waits until the address is open, and leaves it paused. headers: "Name: value" lines; second: a file or address
 * with the sound, or empty; start_ms: 0 for the beginning */
bool nn_player_open(struct nn_player *p, const char *address, const char *headers, const char *second, int start_ms);
/* the film opened next is a manifest with Widevine; false where that is not built in */
bool nn_player_set_drm(struct nn_player *p, const char *license, const char *certificate);
void nn_player_abort(struct nn_player *p);
void nn_player_close(struct nn_player *p);
/* 0 pauses, 1 plays, others go forward or back at that speed */
bool nn_player_set_speed(struct nn_player *p, int speed);
bool nn_player_seek(struct nn_player *p, int ms);
/* false at the end */
bool nn_player_position(struct nn_player *p, int *ms, int *duration_ms);
bool nn_player_set_audio(struct nn_player *p, int id);
/* -1 for none */
bool nn_player_set_subtitles(struct nn_player *p, int id, const char *charset);
void nn_player_set_title(struct nn_player *p, int id);
/* Records end with 0x1e and their fields with 0x1f; to be freed with nn_free.
 * 0 audio: id, codec, description, language; 1 subtitles: id, supported, language; 2 chapters: ms, name;
 * 3 titles: id, running, name; 4 what the file says about itself: key, value; 5 why it did not open: text */
char *nn_player_list(struct nn_player *p, int what);

/* up to 1920x1080; the buffer stays where it is, with what is in it */
bool nn_osd_resize(int width, int height);
/* Shows the pictures of another program in place of the OSD until the same with -1. The socket belongs to
 * libstb-hal from then on, unless the answer is false: the display cannot take such pictures. */
bool nn_osd_source(int socket);
/* the display and the input devices are for another program */
void nn_display_suspend(bool on);
/* a window of a desktop, whose keys come through this program */
bool nn_is_windowed(void);
/* what libstb-hal calls itself, with its version; to be freed with nn_free */
char *nn_version(void);
/* the device that draws, empty if unknown */
const char *nn_render_node(void);

/* video and OSD as ARGB, to be freed with nn_free */
uint8_t *nn_screenshot(int *width, int *height, bool video);
void nn_free(void *p);

#ifdef __cplusplus
}
#endif
