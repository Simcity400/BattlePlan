/* The callbacks of `callbacks.blood` in C, line for line. Only for comparing what a call costs. */
#include "core.h"

extern uint64_t seh_guarded_read4(const void *source);
enum { REHEARSE_BEFORE = AT_BEFORE, REHEARSE_AFTER = AT_AFTER };

static int is_ours(u64 from, u64 length) {
    u64 first = from >> 47, last = (from + length - 1) >> 47;
    return from && length <= UINT64_MAX - from && first == last && (first == 0 || first == 0x1ffff);
}
static void report(Call *call, u64 a, u64 b, u64 c, u64 d, u64 e, u64 f) {
    call->event = (Event){0, call->hook, 0, {a, b, c, d, e, f}};
    call->has_event = 1;
}
u32 core_hourly_after(Call *call) {
    u64 hour = is_ours(call->arguments[0], 4) ? seh_guarded_read4((const void *)call->arguments[0]) : 0;
    call->row = hour >> 32 ? (i32)hour : EVERY_ROW;
    return 1;
}
u32 core_set_stock_before(Call *call) {
    if (core_reach(REHEARSE_BEFORE)) return 0;
    u64 row = is_ours(call->arguments[0], 4) ? seh_guarded_read4((const void *)call->arguments[0]) : 0;
    call->row = row >> 32 ? (i64)(u32)row : EVERY_ROW;
    return 1;
}
u32 core_grant_after(Call *call) {
    u64 row = is_ours(call->result, 4) ? seh_guarded_read4((const void *)call->result) : 0;
    call->row = row >> 32 ? (i64)(u32)row : EVERY_ROW;
    return 1;
}
u32 core_strike_before(Call *call) {
    if (core_reach(REHEARSE_BEFORE)) return 0;
    call->kept[0] = call->arguments[1];
    return 1;
}
u32 core_strike_after(Call *call) {
    const u64 *a = call->arguments;
    if (core_reach(REHEARSE_AFTER)) return 0;
    if (core_reach(AT_SLEEP)) Sleep(1);
    report(call, a[0], call->kept[0], a[2], a[3] << 32 | (u32)a[4], a[6], call->result);
    return 1;
}
u32 core_forecast_after(Call *call) {
    report(call, call->arguments[1], call->result, 0, 0, 0, 0);
    return 1;
}
