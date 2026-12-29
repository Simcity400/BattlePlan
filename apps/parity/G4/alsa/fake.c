/* A libasound.so.2 with a made device: a ring that is played in real time. As in the real library it begins by itself only when the ring is full, tells an empty one as -EPIPE until it is made ready
 * again, and refuses with -EAGAIN what has no room. FAKE_ALSA: hang (opening never ends), busy, s16 (no floats), gone (unplugged after 0.2 s). FAKE_ALSA_OUT gets what was played. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

enum { BUFFER = 4410, PREPARED = 2, RUNNING = 3, XRUN = 4 };
typedef struct snd_pcm { int state, width; unsigned long wrote, played, before; double since; FILE *out; } snd_pcm_t;

static int is(const char *word) { const char *own = getenv("FAKE_ALSA"); return own && !strcmp(own, word); }
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static void go_on(snd_pcm_t *p) {
    if (p->state != RUNNING) return;
    p->played = p->before + (unsigned long)((now() - p->since) * 44100);
    if (p->played >= p->wrote) { p->played = p->wrote; p->state = XRUN; }
}
int snd_pcm_open(snd_pcm_t **to, const char *name, int stream, int mode) {
    if (is("hang")) for (;;) pause();
    if (is("busy") || strcmp(name, "default") || stream != 0 || mode != 1) return -16;
    *to = calloc(1, sizeof(snd_pcm_t));
    (*to)->out = getenv("FAKE_ALSA_OUT") ? fopen(getenv("FAKE_ALSA_OUT"), "wb") : NULL;
    return 0;
}
int snd_pcm_close(snd_pcm_t *p) { if (p->out) fclose(p->out); free(p); return 0; }
int snd_pcm_set_params(snd_pcm_t *p, int format, int access, unsigned channels, unsigned rate, int resample, unsigned latency) {
    if ((format == 14 && is("s16")) || access != 3 || channels != 2 || rate != 44100 || resample != 1 || latency != 100000) return -22;
    p->width = format == 14 ? 8 : 4;
    p->state = PREPARED;
    return 0;
}
int snd_pcm_get_params(snd_pcm_t *p, unsigned long *buffer, unsigned long *period) { (void)p; *buffer = BUFFER; *period = BUFFER / 4; return 0; }
int snd_pcm_state(snd_pcm_t *p) { go_on(p); return p->state; }
int snd_pcm_start(snd_pcm_t *p) { if (p->state != PREPARED) return -77; p->state = RUNNING; p->since = now(); p->before = p->played; return 0; }
long snd_pcm_avail_update(snd_pcm_t *p) { go_on(p); return p->state == XRUN ? -32 : (long)(BUFFER - (p->wrote - p->played)); }
long snd_pcm_writei(snd_pcm_t *p, const void *from, unsigned long frames) {
    go_on(p);
    if (is("gone") && p->wrote > 8820) return -19;
    if (p->state == XRUN) return -32;
    unsigned long room = BUFFER - (p->wrote - p->played);
    if (room == 0) return -11;
    if (frames > room) frames = room;
    if (p->out) fwrite(from, p->width, frames, p->out);
    p->wrote += frames;
    if (p->state == PREPARED && p->wrote - p->played == BUFFER) snd_pcm_start(p);
    return (long)frames;
}
int snd_pcm_recover(snd_pcm_t *p, int why, int silent) { (void)silent; if (why != -32) return why; p->state = PREPARED; return 0; }
const char *snd_strerror(int code) { return code == -16 ? "Device or resource busy" : code == -19 ? "No such device" : "ALSA refuses"; }
