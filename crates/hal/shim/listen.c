// SPDX-License-Identifier: GPL-2.0-only
// Reads what the sound output plays, to draw it.

#include <pipewire/pipewire.h>
#include <pthread.h>
#include <spa/param/audio/format-utils.h>
#include <stdint.h>
#include <stdlib.h>

#define KEPT 4096

struct listener {
	struct pw_thread_loop *loop;
	struct pw_stream *stream;
	pthread_mutex_t lock;
	float ring[KEPT];
	uint64_t count;
};

static void on_process(void *data)
{
	struct listener *l = data;
	struct pw_buffer *b = pw_stream_dequeue_buffer(l->stream);
	if (!b)
		return;
	const struct spa_data *d = &b->buffer->datas[0];
	if (d->data && d->chunk) {
		const uint32_t offset = SPA_MIN(d->chunk->offset, d->maxsize);
		const uint32_t n = SPA_MIN(d->chunk->size, d->maxsize - offset) / sizeof(float);
		const float *from = SPA_PTROFF(d->data, offset, const float);
		pthread_mutex_lock(&l->lock);
		for (uint32_t i = 0; i < n; i++)
			l->ring[l->count++ % KEPT] = from[i];
		pthread_mutex_unlock(&l->lock);
	}
	pw_stream_queue_buffer(l->stream, b);
}

static const struct pw_stream_events events = {
	PW_VERSION_STREAM_EVENTS,
	.process = on_process,
};

void nn_listen_stop(struct listener *l)
{
	if (!l)
		return;
	if (l->loop)
		pw_thread_loop_stop(l->loop);
	if (l->stream)
		pw_stream_destroy(l->stream);
	if (l->loop)
		pw_thread_loop_destroy(l->loop);
	pthread_mutex_destroy(&l->lock);
	free(l);
}

struct listener *nn_listen_start(uint32_t rate)
{
	pw_init(NULL, NULL);
	struct listener *l = calloc(1, sizeof(*l));
	if (!l)
		return NULL;
	pthread_mutex_init(&l->lock, NULL);
	l->loop = pw_thread_loop_new("listen", NULL);
	if (!l->loop)
		goto failed;
	struct pw_properties *props = pw_properties_new(
		PW_KEY_MEDIA_TYPE, "Audio", PW_KEY_MEDIA_CATEGORY, "Capture", PW_KEY_MEDIA_ROLE, "Music",
		PW_KEY_STREAM_CAPTURE_SINK, "true", PW_KEY_NODE_PASSIVE, "true", PW_KEY_NODE_LATENCY, "1024/48000", NULL);
	l->stream = pw_stream_new_simple(pw_thread_loop_get_loop(l->loop), "neutrino-listen", props, &events, l);
	if (!l->stream)
		goto failed;
	uint8_t space[1024];
	struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(space, sizeof(space));
	const struct spa_pod *format = spa_format_audio_raw_build(&builder, SPA_PARAM_EnumFormat,
		&SPA_AUDIO_INFO_RAW_INIT(.format = SPA_AUDIO_FORMAT_F32, .rate = rate, .channels = 1,
			.position = { SPA_AUDIO_CHANNEL_MONO }));
	if (pw_stream_connect(l->stream, PW_DIRECTION_INPUT, PW_ID_ANY,
			PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS, &format, 1) < 0)
		goto failed;
	if (pw_thread_loop_start(l->loop) < 0)
		goto failed;
	return l;
failed:
	nn_listen_stop(l);
	return NULL;
}

/* The last n samples; returns how many have come in all. */
uint64_t nn_listen_latest(struct listener *l, float *to, uint32_t n)
{
	pthread_mutex_lock(&l->lock);
	const uint64_t count = l->count;
	if (n <= KEPT && count >= n)
		for (uint32_t i = 0; i < n; i++)
			to[i] = l->ring[(count - n + i) % KEPT];
	pthread_mutex_unlock(&l->lock);
	return count;
}
