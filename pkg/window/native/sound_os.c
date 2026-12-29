/* The system's default sound output: WASAPI on Windows, ALSA on Linux, which is loaded when it is asked for. A device belongs to the
 * thread that began it, and that thread calls everything here; none of the calls waits for the device to play. The steps are apart
 * (begin, start, name), so that a thread that was left behind while the driver kept one of them goes no further. */
#ifndef _WIN32
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <objbase.h>
#include <mmreg.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <propsys.h>
#else
#include <dlfcn.h>
#endif

/* `why` and `name` have room for 256 bytes and end with a zero. */
enum { TEXT = 256 };

static void say(char *to, const char *text) {
    size_t length = strlen(text);
    if (length > TEXT - 1) length = TEXT - 1;
    memcpy(to, text, length);
    to[length] = '\0';
}

/* As Rust's `as i16` does it: cut towards zero, and held at the ends. */
static void to_s16(const float *from, int16_t *to, uint64_t count) {
    for (uint64_t i = 0; i < count; i++) {
        float scaled = from[i] * 32768.0f;
        to[i] = scaled >= 32767.0f ? 32767 : scaled <= -32768.0f ? -32768 : scaled == scaled ? (int16_t)scaled : 0;
    }
}

#ifdef _WIN32

static const CLSID ENUMERATOR = {0xBCDE0395u, 0xE52Fu, 0x467Cu, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}};
static const IID I_ENUMERATOR = {0xA95664D2u, 0x9614u, 0x4F35u, {0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6}};
static const IID I_CLIENT = {0x1CB9AD4Cu, 0xDBFAu, 0x4C32u, {0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2}};
static const IID I_RENDER = {0xF294ACFCu, 0x3146u, 0x4483u, {0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2}};
/* KSDATAFORMAT_SUBTYPE_IEEE_FLOAT and _PCM. */
static const GUID FLOATS = {0x00000003u, 0x0000u, 0x0010u, {0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71}};
static const GUID WHOLE = {0x00000001u, 0x0000u, 0x0010u, {0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71}};
/* PKEY_Device_FriendlyName. */
static const PROPERTYKEY FRIENDLY = {{0xA45C254Eu, 0xDF1Cu, 0x4EFDu, {0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0}}, 14};

/* So many milliseconds lie between two looks at which device is the default one: the question goes to another process. */
enum { LOOKS = 250 };
/* The room in front of the device, in units of 100 ns. */
#define ROOM 2000000

typedef struct {
    bool has_com;
    IMMDeviceEnumerator *enumerator;
    IMMDevice *device;
    IAudioClient *client;
    IAudioRenderClient *render;
    WAVEFORMATEX *format;
    LPWSTR id;
    UINT32 room;
    bool is_s16;
    uint8_t lost_kind;
    ULONGLONG looked;
} Out;

void window_sound_close(uint64_t at) {
    Out *o = (Out *)(uintptr_t)at;
    if (o->render) {
        IAudioClient_Stop(o->client);
        IAudioRenderClient_Release(o->render);
    }
    if (o->client) IAudioClient_Release(o->client);
    if (o->format) CoTaskMemFree(o->format);
    if (o->id) CoTaskMemFree(o->id);
    if (o->device) IMMDevice_Release(o->device);
    if (o->enumerator) IMMDeviceEnumerator_Release(o->enumerator);
    if (o->has_com) CoUninitialize();
    free(o);
}

static uint64_t refused(Out *o, char *why, const char *text) {
    say(why, text);
    window_sound_close((uint64_t)(uintptr_t)o);
    return 0;
}

uint64_t window_sound_begin(uint32_t *rate, uint32_t *channels, uint32_t *is_s16, char *why) {
    Out *o = (Out *)calloc(1, sizeof(Out));
    if (!o) { say(why, "no memory for the audio device"); return 0; }
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    o->has_com = SUCCEEDED(hr);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) return refused(o, why, "Windows' audio service could not be reached");
    if (FAILED(CoCreateInstance(&ENUMERATOR, NULL, CLSCTX_ALL, &I_ENUMERATOR, (void **)&o->enumerator))) return refused(o, why, "Windows' audio service could not be reached");
    if (FAILED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(o->enumerator, eRender, eConsole, &o->device))) return refused(o, why, "No audio output device");
    if (FAILED(IMMDevice_GetId(o->device, &o->id))) return refused(o, why, "the audio device has no name");
    if (FAILED(IMMDevice_Activate(o->device, &I_CLIENT, CLSCTX_ALL, NULL, (void **)&o->client))) return refused(o, why, "the audio device could not be opened");
    if (FAILED(IAudioClient_GetMixFormat(o->client, &o->format))) return refused(o, why, "the audio device does not tell its format");
    const WAVEFORMATEX *f = o->format;
    const GUID *sub = f->wFormatTag == WAVE_FORMAT_EXTENSIBLE && f->cbSize >= 22 ? &((const WAVEFORMATEXTENSIBLE *)f)->SubFormat : NULL;
    bool is_float = f->wFormatTag == WAVE_FORMAT_IEEE_FLOAT || (sub && !memcmp(sub, &FLOATS, sizeof(GUID)));
    bool is_whole = f->wFormatTag == WAVE_FORMAT_PCM || (sub && !memcmp(sub, &WHOLE, sizeof(GUID)));
    o->is_s16 = is_whole && f->wBitsPerSample == 16;
    if (!o->is_s16 && !(is_float && f->wBitsPerSample == 32)) return refused(o, why, "Unsupported output sample format");
    if (f->nSamplesPerSec == 0 || f->nChannels == 0) return refused(o, why, "the audio device does not tell its format");
    *rate = f->nSamplesPerSec;
    *channels = f->nChannels;
    *is_s16 = o->is_s16;
    return (uint64_t)(uintptr_t)o;
}

bool window_sound_start(uint64_t at, uint32_t *is_s16, char *why) {
    Out *o = (Out *)(uintptr_t)at;
    *is_s16 = o->is_s16;
    if (SUCCEEDED(IAudioClient_Initialize(o->client, AUDCLNT_SHAREMODE_SHARED, 0, ROOM, 0, o->format, NULL))
        && SUCCEEDED(IAudioClient_GetBufferSize(o->client, &o->room))
        && SUCCEEDED(IAudioClient_GetService(o->client, &I_RENDER, (void **)&o->render))
        && SUCCEEDED(IAudioClient_Start(o->client))) return true;
    say(why, "the audio device could not be started");
    return false;
}

void window_sound_name(uint64_t at, char *name) {
    Out *o = (Out *)(uintptr_t)at;
    say(name, "audio output");
    IPropertyStore *told = NULL;
    if (FAILED(IMMDevice_OpenPropertyStore(o->device, STGM_READ, &told))) return;
    PROPVARIANT value;
    PropVariantInit(&value);
    if (SUCCEEDED(IPropertyStore_GetValue(told, &FRIENDLY, &value)) && value.vt == VT_LPWSTR && value.pwszVal && value.pwszVal[0]
        && WideCharToMultiByte(CP_UTF8, 0, value.pwszVal, -1, name, TEXT, NULL, NULL) == 0) say(name, "audio output");
    PropVariantClear(&value);
    IPropertyStore_Release(told);
}

/* How many of the frames there was room for, or -1. */
int64_t window_sound_write(uint64_t at, const float *samples, uint64_t frames, char *why) {
    Out *o = (Out *)(uintptr_t)at;
    UINT32 waiting = 0;
    BYTE *to = NULL;
    HRESULT hr = IAudioClient_GetCurrentPadding(o->client, &waiting);
    UINT32 free_ = waiting < o->room ? o->room - waiting : 0;
    UINT32 count = frames < free_ ? (UINT32)frames : free_;
    if (SUCCEEDED(hr) && count == 0) return 0;
    if (SUCCEEDED(hr)) hr = IAudioRenderClient_GetBuffer(o->render, count, &to);
    if (SUCCEEDED(hr)) {
        uint64_t numbers = (uint64_t)count * o->format->nChannels;
        if (o->is_s16) to_s16(samples, (int16_t *)to, numbers);
        else memcpy(to, samples, numbers * sizeof(float));
        hr = IAudioRenderClient_ReleaseBuffer(o->render, count, 0);
    }
    if (SUCCEEDED(hr)) return count;
    o->lost_kind = 1;
    say(why, "The requested audio device is not available. It may have been disconnected.");
    return -1;
}

uint64_t window_sound_waiting(uint64_t at) {
    Out *o = (Out *)(uintptr_t)at;
    UINT32 waiting = 0;
    if (SUCCEEDED(IAudioClient_GetCurrentPadding(o->client, &waiting))) return waiting;
    o->lost_kind = 1;
    return 0;
}

/* The device went away (1), or another one is the default now (2): Rust's library ends a stream of the default device then, too. */
uint32_t window_sound_lost_kind(uint64_t at) {
    Out *o = (Out *)(uintptr_t)at;
    ULONGLONG now = GetTickCount64();
    if (o->lost_kind || now - o->looked < LOOKS) return o->lost_kind;
    o->looked = now;
    IMMDevice *device = NULL;
    LPWSTR id = NULL;
    if (FAILED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(o->enumerator, eRender, eConsole, &device))) return o->lost_kind = 1;
    if (SUCCEEDED(IMMDevice_GetId(device, &id))) {
        if (wcscmp(id, o->id) != 0) o->lost_kind = 2;
        CoTaskMemFree(id);
    }
    IMMDevice_Release(device);
    return o->lost_kind;
}

bool window_sound_lost(uint64_t at) { return window_sound_lost_kind(at) != 0; }

#else

/* What is used of alsa/asoundlib.h, whose numbers are part of its binary interface. */
typedef struct snd_pcm snd_pcm_t;
enum { PLAYBACK = 0, NONBLOCK = 1, INTERLEAVED = 3, S16_LE = 2, FLOAT_LE = 14, PREPARED = 2, AGAIN = -11 };
/* The room in front of the device, in microseconds. */
enum { ROOM = 100000 };

static struct {
    int (*open)(snd_pcm_t **, const char *, int, int);
    int (*close)(snd_pcm_t *);
    int (*set_params)(snd_pcm_t *, int, int, unsigned, unsigned, int, unsigned);
    int (*get_params)(snd_pcm_t *, unsigned long *, unsigned long *);
    long (*writei)(snd_pcm_t *, const void *, unsigned long);
    int (*recover)(snd_pcm_t *, int, int);
    long (*avail_update)(snd_pcm_t *);
    int (*state)(snd_pcm_t *);
    int (*start)(snd_pcm_t *);
    const char *(*strerror)(int);
} alsa;

typedef struct {
    snd_pcm_t *pcm;
    unsigned long room;
    bool is_s16;
    bool is_lost;
} Out;

enum { RATE = 44100, CHANNELS = 2 };

/* The library stays loaded: a driver of its own threads may still be in it. */
static bool load(void) {
    void *library = dlopen("libasound.so.2", RTLD_NOW);
    if (!library) return false;
    const char *names[] = {"snd_pcm_open", "snd_pcm_close", "snd_pcm_set_params", "snd_pcm_get_params", "snd_pcm_writei",
                           "snd_pcm_recover", "snd_pcm_avail_update", "snd_pcm_state", "snd_pcm_start", "snd_strerror"};
    void *found[sizeof(names) / sizeof(*names)];
    _Static_assert(sizeof(found) == sizeof(alsa), "one name for each function");
    for (size_t i = 0; i < sizeof(names) / sizeof(*names); i++) if (!(found[i] = dlsym(library, names[i]))) return false;
    memcpy(&alsa, found, sizeof(alsa));
    return true;
}

void window_sound_close(uint64_t at) {
    Out *o = (Out *)(uintptr_t)at;
    alsa.close(o->pcm);
    free(o);
}

uint64_t window_sound_begin(uint32_t *rate, uint32_t *channels, uint32_t *is_s16, char *why) {
    if (!load()) { say(why, "No audio output device"); return 0; }
    snd_pcm_t *pcm = NULL;
    int code = alsa.open(&pcm, "default", PLAYBACK, NONBLOCK);
    if (code < 0) { say(why, alsa.strerror(code)); return 0; }
    Out *o = (Out *)calloc(1, sizeof(Out));
    if (!o) { alsa.close(pcm); say(why, "no memory for the audio device"); return 0; }
    o->pcm = pcm;
    *rate = RATE;
    *channels = CHANNELS;
    *is_s16 = 0;
    return (uint64_t)(uintptr_t)o;
}

bool window_sound_start(uint64_t at, uint32_t *is_s16, char *why) {
    Out *o = (Out *)(uintptr_t)at;
    int code = alsa.set_params(o->pcm, FLOAT_LE, INTERLEAVED, CHANNELS, RATE, 1, ROOM);
    if (code < 0) {
        code = alsa.set_params(o->pcm, S16_LE, INTERLEAVED, CHANNELS, RATE, 1, ROOM);
        o->is_s16 = true;
    }
    unsigned long period = 0;
    if (code >= 0) code = alsa.get_params(o->pcm, &o->room, &period);
    *is_s16 = o->is_s16;
    if (code < 0) say(why, alsa.strerror(code));
    return code >= 0;
}

void window_sound_name(uint64_t at, char *name) {
    (void)at;
    say(name, "Default Audio Device");
}

/* How many of the frames there was room for, or -1. */
int64_t window_sound_write(uint64_t at, const float *samples, uint64_t frames, char *why) {
    Out *o = (Out *)(uintptr_t)at;
    int16_t whole[2048];
    const void *from = samples;
    if (o->is_s16) {
        if (frames > sizeof(whole) / sizeof(*whole) / CHANNELS) frames = sizeof(whole) / sizeof(*whole) / CHANNELS;
        to_s16(samples, whole, frames * CHANNELS);
        from = whole;
    }
    long wrote = alsa.writei(o->pcm, from, frames);
    /* It ran empty, or the computer slept: it is made ready and written to once more. */
    if (wrote < 0 && wrote != AGAIN && alsa.recover(o->pcm, (int)wrote, 1) >= 0) wrote = alsa.writei(o->pcm, from, frames);
    if (wrote == AGAIN) return 0;
    /* By itself it begins only when its room is full, and so much is never put in. */
    if (wrote >= 0 && alsa.state(o->pcm) == PREPARED) {
        int code = alsa.start(o->pcm);
        if (code < 0) wrote = code;
    }
    if (wrote >= 0) return wrote;
    o->is_lost = true;
    say(why, alsa.strerror((int)wrote));
    return -1;
}

uint64_t window_sound_waiting(uint64_t at) {
    Out *o = (Out *)(uintptr_t)at;
    long free_ = alsa.avail_update(o->pcm);
    return free_ < 0 || (unsigned long)free_ >= o->room ? 0 : o->room - (unsigned long)free_;
}

uint32_t window_sound_lost_kind(uint64_t at) { return ((Out *)(uintptr_t)at)->is_lost ? 1u : 0u; }

bool window_sound_lost(uint64_t at) { return ((Out *)(uintptr_t)at)->is_lost; }

#endif
