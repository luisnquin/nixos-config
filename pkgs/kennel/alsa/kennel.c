#include <alsa/asoundlib.h>
#include <alsa/pcm_external.h>
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

/* The hardware pointer is whatever the fifo holds, so a read never comes back
 * short and poll() wakes per frame instead of spinning. */

typedef struct {
	snd_pcm_ioplug_t io;
	int fd;
	snd_pcm_uframes_t done;
} mic_t;

static snd_pcm_uframes_t queued(mic_t *m)
{
	int n = 0;
	if (ioctl(m->fd, FIONREAD, &n) < 0 || n < 0)
		return 0;
	return (snd_pcm_uframes_t)n / 2;
}

static int mic_start(snd_pcm_ioplug_t *io) { (void)io; return 0; }
static int mic_stop(snd_pcm_ioplug_t *io) { (void)io; return 0; }

static int mic_prepare(snd_pcm_ioplug_t *io)
{
	mic_t *m = io->private_data;
	char sink[4096];
	snd_pcm_uframes_t stale = queued(m);
	while (stale > 0) {
		ssize_t r = read(m->fd, sink, stale * 2 < sizeof sink ? stale * 2 : sizeof sink);
		if (r <= 0)
			break;
		stale -= (snd_pcm_uframes_t)r / 2;
	}
	m->done = 0;
	return 0;
}

static snd_pcm_sframes_t mic_pointer(snd_pcm_ioplug_t *io)
{
	mic_t *m = io->private_data;
	snd_pcm_uframes_t ready = queued(m);
	if (ready >= io->buffer_size)
		ready = io->buffer_size - 1;
	return (snd_pcm_sframes_t)((m->done + ready) % io->buffer_size);
}

static snd_pcm_sframes_t mic_transfer(snd_pcm_ioplug_t *io, const snd_pcm_channel_area_t *areas,
				      snd_pcm_uframes_t offset, snd_pcm_uframes_t size)
{
	mic_t *m = io->private_data;
	char *buf = (char *)areas->addr + (areas->first + areas->step * offset) / 8;
	size_t want = size * 2, got = 0;
	while (got < want) {
		ssize_t r = read(m->fd, buf + got, want - got);
		if (r > 0)
			got += (size_t)r;
		else if (r == 0)
			return -EPIPE;
		else if (errno != EINTR)
			return -errno;
	}
	m->done += size;
	return (snd_pcm_sframes_t)size;
}

static int mic_close(snd_pcm_ioplug_t *io)
{
	mic_t *m = io->private_data;
	close(m->fd);
	free(m);
	return 0;
}

static const snd_pcm_ioplug_callback_t callbacks = {
	.start = mic_start,
	.stop = mic_stop,
	.prepare = mic_prepare,
	.pointer = mic_pointer,
	.transfer = mic_transfer,
	.close = mic_close,
};

SND_PCM_PLUGIN_DEFINE_FUNC(kennel)
{
	const char *path = "/run/kennel/mic";
	snd_config_iterator_t i, next;
	snd_config_for_each(i, next, conf) {
		snd_config_t *n = snd_config_iterator_entry(i);
		const char *id;
		if (snd_config_get_id(n, &id) < 0)
			continue;
		if (!strcmp(id, "comment") || !strcmp(id, "type") || !strcmp(id, "hint"))
			continue;
		if (!strcmp(id, "path") && snd_config_get_string(n, &path) == 0)
			continue;
		SNDERR("kennel: unknown field %s", id);
		return -EINVAL;
	}
	(void)root;
	if (stream != SND_PCM_STREAM_CAPTURE)
		return -EINVAL;

	mic_t *m = calloc(1, sizeof *m);
	if (!m)
		return -ENOMEM;
	m->fd = open(path, O_RDONLY | O_CLOEXEC);
	if (m->fd < 0) {
		int err = -errno;
		free(m);
		return err;
	}
	m->io.version = SND_PCM_IOPLUG_VERSION;
	m->io.name = "kennel mic";
	m->io.callback = &callbacks;
	m->io.private_data = m;
	m->io.poll_fd = m->fd;
	m->io.poll_events = POLLIN;
	m->io.mmap_rw = 0;

	int err = snd_pcm_ioplug_create(&m->io, name, stream, mode);
	if (err < 0) {
		close(m->fd);
		free(m);
		return err;
	}
	static const unsigned int access[] = {SND_PCM_ACCESS_RW_INTERLEAVED};
	static const unsigned int format[] = {SND_PCM_FORMAT_S16_LE};
	if ((err = snd_pcm_ioplug_set_param_list(&m->io, SND_PCM_IOPLUG_HW_ACCESS, 1, access)) < 0 ||
	    (err = snd_pcm_ioplug_set_param_list(&m->io, SND_PCM_IOPLUG_HW_FORMAT, 1, format)) < 0 ||
	    (err = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_CHANNELS, 1, 1)) < 0 ||
	    (err = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_RATE, 16000, 16000)) < 0 ||
	    (err = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_PERIOD_BYTES, 640, 640)) < 0 ||
	    (err = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_PERIODS, 8, 64)) < 0) {
		snd_pcm_ioplug_delete(&m->io);
		return err;
	}
	*pcmp = m->io.pcm;
	return 0;
}

SND_PCM_PLUGIN_SYMBOL(kennel);
