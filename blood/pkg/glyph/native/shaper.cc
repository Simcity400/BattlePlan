// HarfBuzz as one source file, without the parts that no text of ours reaches: reading and writing buffers as text,
// names and formulas of a font, and what the environment could change behind our back.
#define HB_NO_ATEXIT
#define HB_NO_BUFFER_MESSAGE
#define HB_NO_BUFFER_SERIALIZE
#define HB_NO_BUFFER_VERIFY
#define HB_NO_ERRNO
#define HB_NO_GETENV
#define HB_NO_MATH
#define HB_NO_META
#define HB_NO_MMAP
#define HB_NO_NAME
#define HB_NO_OPEN
#define HB_NO_OT_FETCH
#define HB_NO_SETLOCALE
#define HB_NO_STYLE

#include "harfbuzz.cc"
