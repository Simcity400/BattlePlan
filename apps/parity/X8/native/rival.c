#define WebPAnimEncoderOptionsInitInternal X8OptionsInit
#define WebPAnimEncoderNewInternal X8New
#define WebPAnimEncoderRefineRect X8RefineRect
#define WebPAnimEncoderDelete X8Delete
#define WebPAnimEncoderAdd X8Add
#define WebPAnimEncoderAssemble X8Assemble
#define WebPAnimEncoderGetError X8GetError
#define WebPAnimEncoderSetChunk X8SetChunk
#define WebPAnimEncoderGetChunk X8GetChunk
#define WebPAnimEncoderDeleteChunk X8DeleteChunk
#include "src/mux/anim_encode.c"
#undef WebPAnimEncoderOptionsInitInternal
#undef WebPAnimEncoderNewInternal
#undef WebPAnimEncoderRefineRect
#undef WebPAnimEncoderDelete
#undef WebPAnimEncoderAdd
#undef WebPAnimEncoderAssemble
#undef WebPAnimEncoderGetError
#undef WebPAnimEncoderSetChunk
#undef WebPAnimEncoderGetChunk
#undef WebPAnimEncoderDeleteChunk
WebPAnimEncoder* WebPAnimEncoderNewInternal(int, int, const WebPAnimEncoderOptions*, int);
int WebPAnimEncoderAdd(WebPAnimEncoder*, struct WebPPicture*, int, const struct WebPConfig*);
int WebPAnimEncoderAssemble(WebPAnimEncoder*, WebPData*);
void WebPAnimEncoderDelete(WebPAnimEncoder*);

#include <stdint.h>
#include <windows.h>
#include "clock.h"

typedef struct Job {
  struct Job* next;
  WebPPicture picture;
  WebPConfig config;
  WebPMemoryWriter out;
  WebPMuxFrameInfo info;
  int done, failed;
} Job;

typedef struct Rival {
  WebPAnimEncoder* canvases;
  WebPPicture now;
  WebPConfig config;
  Job** jobs;
  int count, room;
  Job *first, *last;
  int waiting, running, threads, stop, last_at;
  uint32_t slowed;
  SRWLOCK lock;
  CONDITION_VARIABLE more, less;
  HANDLE worker[64];
} Rival;

static void pack(Job* job, uint32_t slowed) {
  const uint64_t begun = x8_thread_cycles();
  job->failed = !EncodeFrame(&job->config, &job->picture, &job->out);
  WebPPictureFree(&job->picture);
  x8_waste(begun, slowed);
}

static void pack_first_unlocked(Rival* r) {
  Job* job = r->first;
  r->first = job->next;
  r->waiting--;
  r->running++;
  ReleaseSRWLockExclusive(&r->lock);
  pack(job, r->slowed);
  AcquireSRWLockExclusive(&r->lock);
  job->done = 1;
  r->running--;
  WakeAllConditionVariable(&r->less);
}

static DWORD WINAPI work(void* given) {
  Rival* r = given;
  AcquireSRWLockExclusive(&r->lock);
  for (;;) {
    while (!r->first && !r->stop) SleepConditionVariableSRW(&r->more, &r->lock, INFINITE, 0);
    if (!r->first) break;
    pack_first_unlocked(r);
  }
  ReleaseSRWLockExclusive(&r->lock);
  return 0;
}

void x8_rival_free(Rival* r) {
  if (!r) return;
  AcquireSRWLockExclusive(&r->lock);
  r->stop = 1;
  ReleaseSRWLockExclusive(&r->lock);
  WakeAllConditionVariable(&r->more);
  for (int i = 0; i < r->threads - 1; i++) {
    if (!r->worker[i]) continue;
    WaitForSingleObject(r->worker[i], INFINITE);
    CloseHandle(r->worker[i]);
  }
  for (int i = 0; i < r->count; i++) {
    if (r->jobs[i]->out.mem) WebPMemoryWriterClear(&r->jobs[i]->out);
    WebPPictureFree(&r->jobs[i]->picture);
    free(r->jobs[i]);
  }
  free(r->jobs);
  WebPPictureFree(&r->now);
  X8Delete(r->canvases);
  free(r);
}

Rival* x8_rival_new(int width, int height, const WebPConfig* config, int threads, uint32_t slowed) {
  Rival* r = calloc(1, sizeof *r);
  WebPAnimEncoderOptions options;
  if (!r) return NULL;
  X8OptionsInit(&options, WEBP_MUX_ABI_VERSION);
  options.anim_params.loop_count = 0;
  options.minimize_size = 0;
  options.kmin = 0;
  options.kmax = 0;
  options.allow_mixed = 0;
  r->config = *config;
  r->last_at = -1;
  r->slowed = slowed;
  InitializeSRWLock(&r->lock);
  InitializeConditionVariable(&r->more);
  InitializeConditionVariable(&r->less);
  r->canvases = X8New(width, height, &options, WEBP_MUX_ABI_VERSION);
  if (!r->canvases || !WebPPictureInit(&r->now)) {
    x8_rival_free(r);
    return NULL;
  }
  r->threads = threads < 1 ? 1 : threads > 64 ? 64 : threads;
  r->now.width = width;
  r->now.height = height;
  r->now.use_argb = 1;
  for (int i = 0; i < r->threads - 1; i++) r->worker[i] = CreateThread(NULL, 0, work, r, 0, NULL);
  return r;
}

static Job* new_job(Rival* r) {
  if (r->count == r->room) {
    r->room = r->room * 2 + 16;
    r->jobs = realloc(r->jobs, sizeof *r->jobs * r->room);
  }
  return r->jobs[r->count++] = calloc(1, sizeof(Job));
}

static int last_one_stays_until(Rival* r, int at) {
  static const uint8_t clear_pixel[] = {0x52, 0x49, 0x46, 0x46, 0x40, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38,
                                        0x58, 0x0a, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                                        0x41, 0x4c, 0x50, 0x48, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x56, 0x50, 0x38, 0x20, 0x18,
                                        0x00, 0x00, 0x00, 0x30, 0x01, 0x00, 0x9d, 0x01, 0x2a, 0x01, 0x00, 0x01, 0x00, 0x02, 0x00,
                                        0x34, 0x25, 0xa4, 0x00, 0x03, 0x70, 0x00, 0xfe, 0xfb, 0xfd, 0x50, 0x00};
  const uint32_t more = (uint32_t)at - (uint32_t)r->last_at;
  if (more >= MAX_DURATION) return 0;
  WebPMuxFrameInfo* before = &r->jobs[r->count - 1]->info;
  if (before->duration + (int)more < MAX_DURATION) {
    before->duration += (int)more;
    return 1;
  }
  const FrameRectangle corner = {0, 0, 1, 1};
  Job* job = new_job(r);
  job->info.id = WEBP_CHUNK_ANMF;
  job->info.dispose_method = WEBP_MUX_DISPOSE_NONE;
  job->info.blend_method = WEBP_MUX_BLEND;
  job->info.duration = (int)more;
  WebPMemoryWriterInit(&job->out);
  WebPPicture to = {.custom_ptr = &job->out};
  WebPMemoryWrite(clear_pixel, sizeof clear_pixel, &to);
  job->done = 1;
  r->canvases->prev_rect_ = corner;
  return 1;
}

typedef enum { REFUSED, SAME_PICTURE, NEW_JOB } Planned;

static Planned plan(Rival* r, const uint8_t* rgba, int at) {
  WebPAnimEncoder* const canvases = r->canvases;
  const int begins = canvases->is_first_frame_;
  const float quality = r->config.quality;
  SubFrameParams stays, cleared;
  if (!begins && !last_one_stays_until(r, at)) return REFUSED;
  if (!WebPPictureImportRGBA(&r->now, rgba, r->now.width * 4)) return REFUSED;
  r->last_at = at;
  SubFrameParamsInit(&stays, 1, !begins);
  SubFrameParamsInit(&cleared, 0, 0);
  if (!GetSubRects(&canvases->prev_canvas_, &r->now, begins, begins, quality, &stays)) return REFUSED;
  if (IsEmptyRect(&stays.rect_lossy_)) return SAME_PICTURE;
  if (!begins) {
    WebPCopyPixels(&canvases->prev_canvas_, &canvases->prev_canvas_disposed_);
    DisposeFrameRectangle(WEBP_MUX_DISPOSE_BACKGROUND, &canvases->prev_rect_, &canvases->prev_canvas_disposed_);
    if (!GetSubRects(&canvases->prev_canvas_disposed_, &r->now, 0, 0, quality, &cleared)) return REFUSED;
  }
  const int clears = !begins && RectArea(&cleared.rect_lossy_) < RectArea(&stays.rect_lossy_);
  const FrameRectangle rect = clears ? cleared.rect_lossy_ : stays.rect_lossy_;
  const WebPPicture* const under = clears ? &canvases->prev_canvas_disposed_ : &canvases->prev_canvas_;
  const int blends = !begins && IsLossyBlendingPossible(under, &r->now, &rect, quality);
  if (rect.width_ > WEBP_MAX_DIMENSION || rect.height_ > WEBP_MAX_DIMENSION) return REFUSED;
  if (!begins) r->jobs[r->count - 1]->info.dispose_method = clears ? WEBP_MUX_DISPOSE_BACKGROUND : WEBP_MUX_DISPOSE_NONE;

  Job* job = new_job(r);
  job->info.id = WEBP_CHUNK_ANMF;
  job->info.x_offset = rect.x_offset_;
  job->info.y_offset = rect.y_offset_;
  job->info.dispose_method = WEBP_MUX_DISPOSE_NONE;
  job->info.blend_method = blends ? WEBP_MUX_BLEND : WEBP_MUX_NO_BLEND;
  job->config = r->config;
  if (blends) job->config.filter_strength = 0;
  WebPMemoryWriterInit(&job->out);
  WebPPicture view;
  WebPPictureInit(&job->picture);
  if (!WebPPictureView(&r->now, rect.x_offset_, rect.y_offset_, rect.width_, rect.height_, &view)) return REFUSED;
  if (!WebPPictureCopy(&view, &job->picture)) return REFUSED;
  if (blends) {
    WebPPicture canvas_around_job = r->now;
    canvas_around_job.argb = job->picture.argb - ((ptrdiff_t)rect.y_offset_ * job->picture.argb_stride + rect.x_offset_);
    canvas_around_job.argb_stride = job->picture.argb_stride;
    FlattenSimilarBlocks(under, &rect, &canvas_around_job, quality);
  }
  canvases->prev_rect_ = rect;
  canvases->is_first_frame_ = 0;
  const WebPPicture before = canvases->prev_canvas_;
  canvases->prev_canvas_ = r->now;
  r->now = before;
  return NEW_JOB;
}

int x8_rival_add(Rival* r, const uint8_t* rgba, int at) {
  const uint64_t begun = x8_thread_cycles();
  const Planned planned = plan(r, rgba, at);
  x8_waste(begun, r->slowed);
  if (planned != NEW_JOB) return planned == SAME_PICTURE;
  Job* job = r->jobs[r->count - 1];
  AcquireSRWLockExclusive(&r->lock);
  if (r->first)
    r->last->next = job;
  else
    r->first = job;
  r->last = job;
  r->waiting++;
  WakeConditionVariable(&r->more);
  if (r->waiting >= r->threads) pack_first_unlocked(r);
  ReleaseSRWLockExclusive(&r->lock);
  return 1;
}

int x8_rival_finish(Rival* r, int end, WebPData* data) {
  WebPAnimEncoder* const canvases = r->canvases;
  if (!r->count || !last_one_stays_until(r, end)) return 0;
  AcquireSRWLockExclusive(&r->lock);
  while (r->first) pack_first_unlocked(r);
  while (r->running) SleepConditionVariableSRW(&r->less, &r->lock, INFINITE, 0);
  ReleaseSRWLockExclusive(&r->lock);
  for (int i = 0; i < r->count; i++) {
    Job* job = r->jobs[i];
    if (job->failed) return 0;
    GetEncodedData(&job->out, &job->info.bitstream);
    if (WebPMuxPushFrame(canvases->mux_, &job->info, 0) != WEBP_MUX_OK) return 0;
  }
  if (WebPMuxSetCanvasSize(canvases->mux_, canvases->canvas_width_, canvases->canvas_height_) != WEBP_MUX_OK) return 0;
  if (WebPMuxSetAnimationParams(canvases->mux_, &canvases->options_.anim_params) != WEBP_MUX_OK) return 0;
  if (WebPMuxAssemble(canvases->mux_, data) != WEBP_MUX_OK) return 0;
  canvases->last_config_ = r->config;
  canvases->out_frame_count_ = r->count;
  return r->count != 1 || OptimizeSingleFrame(canvases, data) == WEBP_MUX_OK;
}

typedef struct Film {
  Rival* rival;
  WebPAnimEncoder* library;
  WebPPicture picture;
  WebPConfig config;
  uint32_t slowed;
} Film;

static void film_free(Film* film) {
  x8_rival_free(film->rival);
  if (film->library) WebPAnimEncoderDelete(film->library);
  WebPPictureFree(&film->picture);
  free(film);
}

Film* x8_open(uint32_t width, uint32_t height, float quality, uint32_t frame_bytes, uint32_t threads, uint32_t slowed) {
  Film* film = calloc(1, sizeof *film);
  WebPConfig* c;
  if (!film) return NULL;
  c = &film->config;
  if (!WebPConfigInit(c) || !WebPPictureInit(&film->picture)) {
    free(film);
    return NULL;
  }
  c->quality = quality;
  c->target_size = (int)frame_bytes;
  c->pass = frame_bytes ? 6 : 1;
  c->segments = 1;
  c->sns_strength = 50;
  c->filter_strength = 60;
  c->filter_type = 1;
  film->picture.width = (int)width;
  film->picture.height = (int)height;
  film->picture.use_argb = 1;
  film->slowed = slowed;
  if (threads) {
    film->rival = x8_rival_new((int)width, (int)height, c, (int)threads, slowed);
  } else {
    WebPAnimEncoderOptions options;
    X8OptionsInit(&options, WEBP_MUX_ABI_VERSION);
    options.anim_params.loop_count = 0;
    options.minimize_size = 0;
    options.kmin = 0;
    options.kmax = 0;
    options.allow_mixed = 0;
    film->library = WebPAnimEncoderNewInternal((int)width, (int)height, &options, WEBP_MUX_ABI_VERSION);
  }
  if (film->rival || film->library) return film;
  film_free(film);
  return NULL;
}

int32_t x8_add(Film* film, const uint8_t* rgba, int32_t at) {
  if (film->rival) return x8_rival_add(film->rival, rgba, at);
  const uint64_t begun = x8_thread_cycles();
  const int added = WebPPictureImportRGBA(&film->picture, rgba, film->picture.width * 4) &&
                    WebPAnimEncoderAdd(film->library, &film->picture, at, &film->config);
  x8_waste(begun, film->slowed);
  return added;
}

uint64_t x8_finish(Film* film, int32_t end, uint8_t* out, uint64_t room) {
  uint64_t size = 0;
  int made;
  WebPData data;
  WebPDataInit(&data);
  if (film->rival)
    made = x8_rival_finish(film->rival, end, &data);
  else
    made = WebPAnimEncoderAdd(film->library, NULL, end, NULL) && WebPAnimEncoderAssemble(film->library, &data);
  if (made) size = data.size;
  if (made && size <= room) memcpy(out, data.bytes, size);
  WebPDataClear(&data);
  film_free(film);
  return size;
}

void x8_show(uint8_t* frames, uint32_t width, uint32_t height, uint32_t count, float quality) {
  const size_t stride = (size_t)width * 4, one = stride * height;
  const int similar = QualityToMaxDiff(quality) * 255;
  const uint32_t across = (width + 7) / 8, down = (height + 7) / 8;
  uint8_t* changed = malloc((size_t)across * down);
  for (uint32_t n = 1; n < count; n++) {
    const uint8_t* shown = frames + one * (n - 1);
    uint8_t* drawn = frames + one * n;
    uint32_t left = width, right = 0, top = height, bottom = 0;
    memset(changed, 0, (size_t)across * down);
    for (uint32_t y = 0; y < height; y++) {
      for (uint32_t x = 0; x < width; x++) {
        const uint8_t *s = shown + y * stride + x * 4, *d = drawn + y * stride + x * 4;
        int differs = s[3] != d[3];
        for (int i = 0; i < 3; i++) differs |= abs(s[i] - d[i]) * d[3] > similar;
        if (!differs) continue;
        changed[(size_t)(y / 8) * across + x / 8] = 1;
        if (x < left) left = x;
        if (x >= right) right = x + 1;
        if (y < top) top = y;
        bottom = y + 1;
      }
    }
    for (uint32_t y = 0; y < height; y++) {
      for (uint32_t x = 0; x < width; x++) {
        const int stays = y < top || y >= bottom || x < left || x >= right || !changed[(size_t)(y / 8) * across + x / 8];
        if (stays) memcpy(drawn + y * stride + x * 4, shown + y * stride + x * 4, 4);
      }
    }
  }
  free(changed);
}
