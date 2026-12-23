/* Reads every line of the joined hooks.def. Whoever includes this has said before what he makes of a kind of line; the
 * kinds he left out say nothing. */
#ifndef FAMILY
#define FAMILY(...)
#endif
#ifndef MARKS
#define MARKS(...)
#endif
#ifndef HOOK
#define HOOK(...)
#endif
#ifndef CALL
#define CALL(...)
#endif
#ifndef INDIRECT
#define INDIRECT(...)
#endif
#ifndef COUNTED
#define COUNTED(...)
#endif
#ifndef COUNTED_CALL
#define COUNTED_CALL(...)
#endif
#ifndef PUSH_FRAME
#define PUSH_FRAME(...)
#endif
#ifndef TAP
#define TAP(...)
#endif
#include "../../../pkg/collector/native/hooks.def"
#undef FAMILY
#undef MARKS
#undef HOOK
#undef CALL
#undef INDIRECT
#undef COUNTED
#undef COUNTED_CALL
#undef PUSH_FRAME
#undef TAP
