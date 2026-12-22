#include <cstdlib>

#include <audio_hal.h>
#include <dmx_hal.h>
#include <glfb.h>
#include <init.h>
#include <video_hal.h>

#include "hal_c.h"

extern GLFramebuffer *glfb;
extern cVideo *videoDecoder;
extern cAudio *audioDecoder;

static cDemux *video_dmx, *audio_dmx, *pcr_dmx;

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

void nn_video_size(int *width, int *height)
{
	int rate;
	*width = *height = 0;
	videoDecoder->getPictureInfo(*width, *height, rate);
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

void nn_set_volume(int percent)
{
	audioDecoder->setVolume(percent, percent);
}

void nn_set_mute(bool on)
{
	on ? audioDecoder->mute() : audioDecoder->unmute();
}

uint8_t *nn_screenshot(int *width, int *height)
{
	unsigned char *data = nullptr;
	if (!videoDecoder->GetScreenImage(data, *width, *height, true, true))
		return nullptr;
	return data;
}

void nn_free(void *p)
{
	free(p);
}
