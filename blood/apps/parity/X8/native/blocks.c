#include <stdio.h>
#include <stdlib.h>

#include "reference.h"
#include "src/dec/vp8i_dec.h"
#include "src/dec/webpi_dec.h"

static int nothing(VP8Io* io) {
  (void)io;
  return 1;
}

static void no_end(const VP8Io* io) { (void)io; }

int blocks(const char* path, const char* target) {
  static const char* const names[] = {"inner ac", "y2", "chroma", "i4"};
  size_t size;
  uint8_t* data = whole_file(path, &size);
  FILE* out = fopen(target, "wb");
  if (!out) stop("cannot write");
  VP8Decoder* dec = VP8New();
  VP8Io io;
  if (!dec || !VP8InitIo(&io)) stop("no decoder");
  io.data = data;
  io.data_size = size;
  io.put = (VP8IoPutHook)nothing;
  io.setup = nothing;
  io.teardown = no_end;
  if (!VP8GetHeaders(dec, &io)) {
    fprintf(out, "unreadable: %s\n", dec->error_msg_);
    fclose(out);
    return 0;
  }
  fprintf(out, "frame header: profile %d, %dx%d, partition 0 has %u bytes\n", dec->frm_hdr_.profile_, io.width, io.height,
          dec->frm_hdr_.partition_length_);
  fprintf(out, "segments %d, partitions %u\n", dec->segment_hdr_.use_segment_, dec->num_parts_minus_one_ + 1);
  fprintf(out, "filter: simple %d, level %d, sharpness %d, deltas %d\n", dec->filter_hdr_.simple_, dec->filter_hdr_.level_,
          dec->filter_hdr_.sharpness_, dec->filter_hdr_.use_lf_delta_);
  const VP8QuantMatrix* q = &dec->dqm_[0];
  fprintf(out, "quantizers: y %d %d, y2 %d %d, uv %d %d\n", q->y1_mat_[0], q->y1_mat_[1], q->y2_mat_[0], q->y2_mat_[1], q->uv_mat_[0],
          q->uv_mat_[1]);
  fprintf(out, "skip probability: %d %d\n", dec->use_skip_proba_, dec->use_skip_proba_ ? dec->skip_p_ : 0);
  for (int t = 0; t < 4; t++)
    for (int b = 0; b < 8; b++)
      for (int c = 0; c < 3; c++) {
        fprintf(out, "probabilities of %s, band %d, context %d:", names[t], b, c);
        for (int n = 0; n < 11; n++) fprintf(out, " %d", dec->proba_.bands_[t][b].probas_[c][n]);
        fputc('\n', out);
      }
  if (VP8EnterCritical(dec, &io) != VP8_STATUS_OK || !VP8InitFrame(dec, &io)) stop("no decoder");
  for (dec->mb_y_ = 0; dec->mb_y_ < dec->mb_h_; dec->mb_y_++) {
    if (!VP8ParseIntraModeRow(&dec->br_, dec)) {
      fprintf(out, "partition 0 ends in row %d\n", dec->mb_y_);
      break;
    }
    for (; dec->mb_x_ < dec->mb_w_; dec->mb_x_++) {
      const VP8MBData* b = dec->mb_data_ + dec->mb_x_;
      const int whole_mb = VP8DecodeMB(dec, &dec->parts_[dec->mb_y_ & dec->num_parts_minus_one_]);
      fprintf(out, "macroblock %d %d: %s", dec->mb_x_, dec->mb_y_, b->is_i4x4_ ? "i4" : "i16");
      for (int i = 0; i < (b->is_i4x4_ ? 16 : 1); i++) fprintf(out, " %d", b->imodes_[i]);
      fprintf(out, " uv %d |", b->uvmode_);
      for (int n = 0; n < 24; n++) {
        int last = -1;
        for (int i = 0; i < 16; i++)
          if (b->coeffs_[n * 16 + i]) last = i;
        if (last < 0) continue;
        const int* m = n < 16 ? q->y1_mat_ : q->uv_mat_;
        fprintf(out, " %s%d:", n < 16 ? "y" : n < 20 ? "u" : "v", n < 16 ? n : (n - 16) % 4);
        for (int i = 0; i <= last; i++) {
          const int raw = !i && n < 16 && !b->is_i4x4_;
          fprintf(out, "%s%s%d", i ? "," : "", raw && !i ? "dc" : "", b->coeffs_[n * 16 + i] / (raw ? 1 : m[i > 0]));
        }
      }
      if (!whole_mb) fputs(" (the data ends here)", out);
      fputc('\n', out);
    }
    VP8InitScanline(dec);
  }
  fclose(out);
  VP8Delete(dec);
  free(data);
  return 0;
}
