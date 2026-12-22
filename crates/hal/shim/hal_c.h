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

/* codec: 0 MPEG2, 1 H.264, 6 HEVC; audio: AudioCodec in lib.rs; a pid of 0 is not there */
bool nn_live_start(int frontend, uint16_t pcr, uint16_t video, int codec, uint16_t audio, int audio_format);
void nn_live_stop(bool blank);
/* 0x0 before the first picture */
void nn_video_size(int *width, int *height);

/* the PTS of the picture that is shown, 0 without one */
int64_t nn_live_pts(void);
/* where the video goes on an OSD of the given size; all of the first four -1 for the whole screen */
void nn_video_window(int x, int y, int w, int h, int osd_w, int osd_h);

void nn_set_volume(int percent);
void nn_set_mute(bool on);

/* video and OSD as ARGB, to be freed with nn_free */
uint8_t *nn_screenshot(int *width, int *height);
void nn_free(void *p);

#ifdef __cplusplus
}
#endif
