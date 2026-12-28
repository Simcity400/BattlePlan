#include "reference.h"

#include <stdlib.h>
#include <string.h>

#include "sha256.h"
#include "src/webp/encode.h"
#include "src/webp/mux.h"

#ifdef RIVAL
typedef struct Rival Rival;
Rival* x8_rival_new(int, int, const WebPConfig*, int, uint32_t);
int x8_rival_add(Rival*, const uint8_t*, int);
int x8_rival_finish(Rival*, int, WebPData*);
void x8_rival_free(Rival*);
#define WebPAnimEncoder Rival
#define NEW_ENCODER(width, height, options, config) \
  x8_rival_new(width, height, config, getenv("X8_THREADS") ? atoi(getenv("X8_THREADS")) : 1, 0)
#define ADD_PICTURE(encoder, picture, pixels, at, config) x8_rival_add(encoder, pixels, at)
#define ASSEMBLE(encoder, data, end) x8_rival_finish(encoder, end, data)
#define END_LAST_PICTURE(encoder, end, last) ((end) - (last) < 1 << 24)
#define DELETE_ENCODER(encoder) x8_rival_free(encoder)
#else
#define NEW_ENCODER(width, height, options, config) WebPAnimEncoderNew(width, height, options)
#define ADD_PICTURE(encoder, picture, pixels, at, config) WebPAnimEncoderAdd(encoder, picture, at, config)
#define ASSEMBLE(encoder, data, end) WebPAnimEncoderAssemble(encoder, data)
#define END_LAST_PICTURE(encoder, end, last) WebPAnimEncoderAdd(encoder, NULL, end, NULL)
#define DELETE_ENCODER(encoder) WebPAnimEncoderDelete(encoder)
#endif

FILE* answers;
int pictures_encoded;
static int hash_planes;

void stop(const char* why) {
  fprintf(stderr, "%s\n", why);
  exit(1);
}

uint8_t* whole_file(const char* path, size_t* size) {
  FILE* file = fopen(path, "rb");
  if (!file) {
    fprintf(stderr, "cannot read %s\n", path);
    exit(1);
  }
  fseek(file, 0, SEEK_END);
  *size = ftell(file);
  rewind(file);
  uint8_t* bytes = malloc(*size + 1);
  if (!bytes || fread(bytes, 1, *size, file) != *size) stop("cannot read a file");
  fclose(file);
  bytes[*size] = 0;
  return bytes;
}

char* next_word(char** text, char end) {
  char* word = *text;
  char* at = strchr(word, end);
  *text = at ? at + 1 : word + strlen(word);
  if (at) *at = 0;
  return word;
}

static int show_planes(int percent, const WebPPicture* picture) {
  const int planes_are_made = 20;
  if (percent != planes_are_made) return 1;
  pictures_encoded++;
  if (!hash_planes) return 1;
  fprintf(answers, "%s%dx%d", pictures_encoded > 1 ? "; " : "", picture->width, picture->height);
  const uint8_t* const planes[4] = {picture->y, picture->u, picture->v, picture->a};
  const int strides[4] = {picture->y_stride, picture->uv_stride, picture->uv_stride, picture->a_stride};
  for (int i = 0; i < 4; i++) {
    const int chroma = i == 1 || i == 2;
    const int width = chroma ? (picture->width + 1) / 2 : picture->width;
    const int height = chroma ? (picture->height + 1) / 2 : picture->height;
    Sha s;
    fputc(' ', answers);
    if (!planes[i]) {
      fputs("none", answers);
      continue;
    }
    sha_begin(&s);
    for (int y = 0; y < height; y++) sha_add(&s, planes[i] + (size_t)y * strides[i], width);
    sha_end(&s, answers);
  }
  return 1;
}

static uint32_t next_u32(const uint8_t** at) {
  uint32_t value;
  memcpy(&value, *at, 4);
  *at += 4;
  return value;
}

static const char* option(const char* options, const char* name_and_equals) {
  for (const char* at = options; at; at = strchr(at, ',')) {
    if (*at == ',') at++;
    if (!strncmp(at, name_and_equals, strlen(name_and_equals))) return at + strlen(name_and_equals);
  }
  return NULL;
}

static int app_settings(WebPConfig* c, float quality, const char* frame_bytes) {
  if (!WebPConfigInit(c)) return 0;
  c->lossless = 0;
  c->quality = quality;
  c->target_size = frame_bytes ? (int)strtoull(frame_bytes, NULL, 10) : 0;
  c->target_PSNR = 0;
  c->segments = 1;
  c->sns_strength = 50;
  c->filter_strength = 60;
  c->filter_sharpness = 0;
  c->filter_type = 1;
  c->autofilter = 0;
  c->alpha_compression = 1;
  c->alpha_filtering = 1;
  c->alpha_quality = 100;
  c->pass = frame_bytes ? 6 : 1;
  c->show_compressed = 0;
  c->preprocessing = 0;
  c->partitions = 0;
  c->partition_limit = 0;
  c->use_sharp_yuv = 0;
  return WebPValidateConfig(c);
}

static void next_picture(const uint8_t** film, uint8_t* pixels, uint32_t canvas_width) {
  for (uint32_t patches = next_u32(film); patches; patches--) {
    const uint32_t x = next_u32(film), y = next_u32(film), width = next_u32(film), height = next_u32(film);
    const uint32_t one_colour = next_u32(film);
    for (uint32_t j = 0; j < height; j++) {
      uint8_t* row = pixels + ((size_t)(y + j) * canvas_width + x) * 4;
      if (one_colour) {
        for (uint32_t i = 0; i < width; i++) memcpy(row + i * 4, *film, 4);
      } else {
        memcpy(row, *film, (size_t)width * 4);
        *film += (size_t)width * 4;
      }
    }
    if (one_colour) *film += 4;
  }
}

#define REFUSE(...)                  \
  do {                               \
    snprintf(why, 120, __VA_ARGS__); \
    goto end;                        \
  } while (0)

int make(const char* options, const char* path, WebPData* file, char why[120]) {
  size_t size;
  uint8_t* film = whole_file(path, &size);
  const uint8_t* at = film;
  const uint32_t width = next_u32(&at), height = next_u32(&at), count = next_u32(&at);
  const int32_t end_ms = (int32_t)next_u32(&at);
  const char* cut = option(options, "cut=");
  const size_t wanted = (size_t)width * height * 4, given = wanted - (cut ? strtoull(cut, NULL, 10) : 0);
  uint8_t* pixels = NULL;
  WebPAnimEncoder* encoder = NULL;
  WebPPicture picture;
  WebPConfig config;
  WebPAnimEncoderOptions animation;
  int32_t last_ms = -1;
  int made = 0;
  WebPDataInit(file);
  pictures_encoded = 0;
  if (!WebPPictureInit(&picture)) stop("another libwebp");
  if (!width || !height) REFUSE("DimensionsMustbePositive");
  if (!WebPAnimEncoderOptionsInit(&animation)) REFUSE("OptionsInitFailed");
  animation.anim_params.loop_count = 0;
  animation.minimize_size = 0;
  animation.kmin = 0;
  animation.kmax = 0;
  animation.allow_mixed = 0;
  animation.verbose = 0;
  if (!app_settings(&config, (float)atof(option(options, "quality=")), option(options, "size="))) REFUSE("InvalidEncodingConfig");
  encoder = NEW_ENCODER((int)width, (int)height, &animation, &config);
  if (!encoder) REFUSE("EncoderCreateFailed");
  picture.width = (int)width;
  picture.height = (int)height;
  picture.use_argb = 1;
  picture.progress_hook = show_planes;
  if (count && !(pixels = calloc(wanted, 1))) stop("no memory");
  for (uint32_t i = 0; i < count; i++) {
    const int32_t at_ms = (int32_t)next_u32(&at);
    next_picture(&at, pixels, width);
    if (at_ms <= last_ms) REFUSE("TimestampMustBeHigherThanPrevious(%d, %d)", at_ms, last_ms);
    if (given != wanted) REFUSE("BufferSizeFailed(%llu, %llu)", (unsigned long long)wanted, (unsigned long long)given);
    if (!WebPPictureImportRGBA(&picture, pixels, (int)width * 4)) REFUSE("PictureImportFailed");
    if (!ADD_PICTURE(encoder, &picture, pixels, at_ms, &config)) REFUSE("EncoderAddFailed");
    last_ms = at_ms;
  }
  if (at != film + size) stop("the film is not whole");
  if (last_ms == -1) REFUSE("NoFramesAdded");
  if (end_ms < last_ms) REFUSE("TimestampMustBeEqualOrHigherThanPrevious(%d, %d)", end_ms, last_ms);
  if (!END_LAST_PICTURE(encoder, end_ms, last_ms)) REFUSE("EncoderAddFailed");
  if (!ASSEMBLE(encoder, file, end_ms)) REFUSE("EncoderAssmebleFailed");
  made = 1;
end:
  DELETE_ENCODER(encoder);
  WebPPictureFree(&picture);
  free(pixels);
  free(film);
  return made;
}

static void answer(const char* mode, int made, const WebPData* file, const char* why) {
  if (strcmp(mode, "answers")) return;
  if (!made) {
    fprintf(answers, "refused: %s", why);
    return;
  }
  Sha s;
  sha_begin(&s);
  sha_add(&s, file->bytes, file->size);
  fprintf(answers, "%llu ", (unsigned long long)file->size);
  sha_end(&s, answers);
}

static void keep(const WebPData* data, const char* folder, int index) {
  char path[1024];
  snprintf(path, sizeof path, "%s/%d.webp", folder, index);
  FILE* file = fopen(path, "wb");
  if (!file || fwrite(data->bytes, 1, data->size, file) != data->size || fclose(file)) stop("cannot write a file");
}

static int each(const char* mode, const char* list, const char* target) {
  size_t size;
  char* text = (char*)whole_file(list, &size);
  char* rest = text;
  const int files = !strcmp(mode, "files");
  hash_planes = !strcmp(mode, "planes");
  if (!files && !(answers = fopen(target, "wb"))) stop("cannot write the answers");
  for (int index = 0; *rest; index++) {
    char* line = next_word(&rest, '\n');
    next_word(&line, '\t');
    const char* options = next_word(&line, '\t');
    const char* film = next_word(&line, '\r');
    WebPData file;
    char why[120];
    if (!files) fprintf(answers, "%d\t", index);
    const int made = make(options, film, &file, why);
    if (files) {
      if (made) keep(&file, target, index);
    } else {
      answer(mode, made, &file, why);
      fputc('\n', answers);
      fflush(answers);
    }
    WebPDataClear(&file);
  }
  if (!files && fclose(answers)) stop("cannot write the answers");
  free(text);
  return 0;
}

int main(int argc, char** argv) {
  const char* mode = argc > 3 ? argv[1] : "";
  if (argc == 4 && (!strcmp(mode, "answers") || !strcmp(mode, "planes") || !strcmp(mode, "files"))) return each(mode, argv[2], argv[3]);
  if (argc == 4 && !strcmp(mode, "blocks")) return blocks(argv[2], argv[3]);
#ifdef WATCH
  if (argc >= 5 && !strcmp(mode, "trace")) return trace(argc, argv);
#endif
  fputs("answers|planes CASES OUT, files CASES FOLDER, blocks VP8-DATA OUT, trace CASE OUT ENCODE [X Y]\n", stderr);
  return 2;
}
