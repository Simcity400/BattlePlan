#include <stdio.h>
#include <stdlib.h>

#include "reference.h"
#include "sha256.h"
#include "src/enc/vp8i_enc.h"

static int wanted_picture = -2, wanted_x = -1, wanted_y = -1, pass_number, in_block;

static int watching(void) { return pictures_encoded == wanted_picture + 1; }

static int here(const VP8EncIterator* it) { return watching() && it->x_ == wanted_x && it->y_ == wanted_y; }

void X8Pass(const VP8Encoder* enc, float q, int last) {
  if (!watching()) return;
  const VP8SegmentInfo* m = &enc->dqm_[0];
  fprintf(answers,
          "pass %d: q %.9g, quantizer %d, uv %d %d, filter %d, lambda i4 %d i16 %d uv %d mode %d t %d, header bits up to %d, last %d\n",
          pass_number++, q, m->quant_, enc->dq_uv_dc_, enc->dq_uv_ac_, m->fstrength_, m->lambda_i4_, m->lambda_i16_, m->lambda_uv_,
          m->lambda_mode_, m->tlambda_, enc->max_i4_header_bits_, last);
}

void X8PassEnd(double value, uint64_t header, uint64_t distortion) {
  if (watching())
    fprintf(answers, "pass ends: value %.17g, header %llu, distortion %llu\n", value, (unsigned long long)header,
            (unsigned long long)distortion);
}

void X8Refresh(const VP8EncProba* proba) {
  if (!watching()) return;
  Sha s;
  sha_begin(&s);
  sha_add(&s, (const uint8_t*)proba->coeffs_, sizeof proba->coeffs_);
  fputs("probabilities are ", answers);
  sha_end(&s, answers);
  fputc('\n', answers);
}

static void score(const char* what, int n, int mode, const VP8ModeScore* r, int full) {
  fprintf(answers, "  %s", what);
  if (n >= 0) fprintf(answers, " %d", n);
  fprintf(answers, " mode %d: D %lld SD %lld H %lld", mode, (long long)r->D, (long long)r->SD, (long long)r->H);
  if (full) fprintf(answers, " R %lld score %lld nz %x", (long long)r->R, (long long)r->score, r->nz);
  fputc('\n', answers);
}

void X8Try16(const VP8EncIterator* it, const VP8ModeScore* r) {
  if (here(it)) score("i16", -1, r->mode_i16, r, 1);
}

void X8Try4(const VP8EncIterator* it, int mode, const VP8ModeScore* r) {
  if (here(it)) score("i4 block", it->i4_, mode, r, 0);
}

void X8Best4(const VP8EncIterator* it, int mode, const VP8ModeScore* r) {
  if (here(it)) score("i4 takes", it->i4_, mode, r, 1);
}

void X8TryUv(const VP8EncIterator* it, int mode, const VP8ModeScore* r) {
  if (here(it)) score("uv", -1, mode, r, 1);
}

static void levels(const char* what, const int16_t* v, int blocks) {
  for (int n = 0; n < blocks; n++) {
    fprintf(answers, "  levels %s %d:", what, n);
    for (int i = 0; i < 16; i++) fprintf(answers, " %d", v[n * 16 + i]);
    fputc('\n', answers);
  }
}

void X8Block(const VP8EncIterator* it, const VP8ModeScore* rd) {
  in_block = 0;
  if (!watching()) return;
  const int i16 = it->mb_->type_ == 1;
  fprintf(answers, "macroblock %d %d: %s", it->x_, it->y_, i16 ? "i16" : "i4");
  if (i16)
    fprintf(answers, " %d", rd->mode_i16);
  else
    for (int i = 0; i < 16; i++) fprintf(answers, " %d", rd->modes_i4[i]);
  Sha s;
  sha_begin(&s);
  if (i16) sha_add(&s, (const uint8_t*)rd->y_dc_levels, 32);
  sha_add(&s, (const uint8_t*)rd->y_ac_levels, 512);
  sha_add(&s, (const uint8_t*)rd->uv_levels, 256);
  fprintf(answers, " uv %d, nz %x, D %lld SD %lld H %lld R %lld score %lld, levels ", rd->mode_uv, rd->nz, (long long)rd->D,
          (long long)rd->SD, (long long)rd->H, (long long)rd->R, (long long)rd->score);
  sha_end(&s, answers);
  fputc('\n', answers);
  if (!here(it)) return;
  for (int k = 0; k < 3; k++) {
    fprintf(answers, "  source %s:", k == 0 ? "y" : k == 1 ? "u" : "v");
    const uint8_t* p = it->yuv_in_ + (k == 0 ? Y_OFF_ENC : k == 1 ? U_OFF_ENC : V_OFF_ENC);
    const int n = k ? 8 : 16;
    for (int y = 0; y < n; y++)
      for (int x = 0; x < n; x++) fprintf(answers, "%s%02x", x ? "" : " ", p[y * BPS + x]);
    fputc('\n', answers);
  }
  if (i16) levels("y2", rd->y_dc_levels, 1);
  levels("y", rd->y_ac_levels[0], 16);
  levels("uv", rd->uv_levels[0], 8);
  if (it->top_derr_)
    fprintf(answers, "  chroma errors: %d %d %d, %d %d %d\n", rd->derr[0][0], rd->derr[0][1], rd->derr[0][2], rd->derr[1][0],
            rd->derr[1][1], rd->derr[1][2]);
  in_block = 1;
}

void X8Token(uint32_t bit, uint32_t what, int fixed) {
  if (in_block && watching()) fprintf(answers, fixed ? "  token %u with probability %u\n" : "  token %u at place %u\n", bit, what);
}

int trace(int argc, char** argv) {
  char line[4096];
  snprintf(line, sizeof line, "%s", argv[2]);
  char* p = line;
  next_word(&p, '\t');
  const char* options = next_word(&p, '\t');
  if (!(answers = fopen(argv[3], "wb"))) stop("cannot write");
  wanted_picture = atoi(argv[4]);
  if (argc > 6) {
    wanted_x = atoi(argv[5]);
    wanted_y = atoi(argv[6]);
  }
  WebPData data;
  char why[120];
  make(options, p, &data, why);
  WebPDataClear(&data);
  fclose(answers);
  return 0;
}
