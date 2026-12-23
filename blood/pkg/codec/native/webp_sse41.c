// libwebp's functions for processors with SSE4.1, which it chooses while it runs, as in the Rust app. Its own build gives
// these files a compiler flag that the others must not have.
#pragma clang attribute push(__attribute__((target("sse4.1"))), apply_to = function)

#include "src/dsp/alpha_processing_sse41.c"
#include "src/dsp/dec_sse41.c"
#include "src/dsp/enc_sse41.c"
#include "src/dsp/lossless_enc_sse41.c"
#include "src/dsp/lossless_sse41.c"
#include "src/dsp/upsampling_sse41.c"
#include "src/dsp/yuv_sse41.c"

#pragma clang attribute pop
