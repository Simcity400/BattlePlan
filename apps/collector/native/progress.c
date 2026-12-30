#include "core.h"
#include <stdio.h>

static u64 session, process_start;
void core_progress_of(u64 id, u64 start) { session = id; process_start = start; }

static LARGE_INTEGER opened;
void core_progress_opened(void) { QueryPerformanceCounter(&opened); }
static u64 milliseconds(void) {
    LARGE_INTEGER now, second;
    QueryPerformanceCounter(&now);
    QueryPerformanceFrequency(&second);
    return (u64)(now.QuadPart - opened.QuadPart) * 1000 / (u64)second.QuadPart;
}
static size_t digits(char *out, u64 value) {
    char back[20];
    size_t n = 0;
    do back[n++] = (char)('0' + value % 10); while (value /= 10);
    for (size_t i = 0; i < n; i++) out[i] = back[n - 1 - i];
    return n;
}
static void line(char *text, size_t room, const char *a, const char *b, const char *c, i64 count) {
    HANDLE file = (HANDLE)core_held(PROGRESS);
    DWORD written;
    if (!file) return;
    size_t n = digits(text, milliseconds());
    text[n++] = ' ';
    const char *parts[] = {a, b, c};
    for (u32 i = 0; i < 3; i++) for (const char *p = parts[i]; p && *p && n < room - 1;) text[n++] = *p++;
    if (count >= 0 && n + 21 < room) {
        text[n++] = ' ';
        n += digits(text + n, (u64)count);
    }
    text[n++] = '\n';
    WriteFile(file, text, (DWORD)n, &written, NULL);
}
void core_step(const char *step, const char *more, i64 count) {
    char text[800];
    line(text, sizeof text, step, more, NULL, count);
}

void core_say(const uint8_t *text, size_t length, i64 count) {
    char words[160];
    size_t n = length < sizeof words ? length : sizeof words - 1;
    for (size_t i = 0; i < n; i++) words[i] = text[i] < ' ' ? ' ' : (char)text[i];
    words[n] = 0;
    core_step(words, NULL, count);
}

static char panicked[512];
static _Atomic(u32) has_panicked;
void core_panicked(const char *what, const char *text) {
    char message[512], whole[600];
    core_join(message, sizeof message, what, " panicked: ", text);
    if (!atomic_exchange(&has_panicked, 1)) core_join(panicked, sizeof panicked, message, NULL, NULL);
    line(whole, sizeof whole, "worker_panic ", message, NULL, -1);
}
const char *core_first_panic(void) { return atomic_load(&has_panicked) ? panicked : ""; }

#if defined(_WIN32) && !defined(__clang__)
_Static_assert(NO_HOUR == -1, "core_attempted_hour initial value");
__asm__(".section .tls$,\"dw\"\n.balign 4\n.globl core_phase\ncore_phase:\n.long 0\n.balign 8\n.globl core_attempted_hour\ncore_attempted_hour:\n.quad -1\n.text\n");
#else
__declspec(thread) u32 core_phase;
__declspec(thread) i64 core_attempted_hour = NO_HOUR;
#endif
enum { WITNESS_BYTES = 256, FLAGS = 10, HAS_HOUR = 8, PHASE = 11, CODE = 12, HOUR_AT = 84, CHECKSUM = 252, RESERVE = 1 };
static uint8_t *prepared;
static size_t prepared_bytes, prepared_room;
static SRWLOCK witness_lock = SRWLOCK_INIT;
static _Atomic(u32) witnessed, telling;
static SRWLOCK held_lock = SRWLOCK_INIT;
u32 core_witness_keep(const uint8_t *records, size_t length) {
    uint8_t *old = NULL, *larger = length > prepared_room ? core_zeroed(length) : NULL;
    if (length > prepared_room && !larger) return 0;
    AcquireSRWLockExclusive(&witness_lock);
    if (larger) { old = prepared; prepared = larger; prepared_room = length; }
    memcpy(prepared, records, length);
    prepared_bytes = length;
    ReleaseSRWLockExclusive(&witness_lock);
    core_free(old);
    return 1;
}
static u32 crc32(const uint8_t *bytes, size_t length) {
    u32 crc = ~0u;
    for (size_t i = 0; i < length; i++) { crc ^= bytes[i]; for (int k = 0; k < 8; k++) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0); }
    return ~crc;
}
void core_witness_begins(void) { atomic_fetch_add(&telling, 1); }
void core_witness_ends(void) { atomic_fetch_sub(&telling, 1); WakeByAddressAll(&telling); }
void core_witness_close(void) {
    for (u32 some; (some = atomic_load(&telling)) != 0;) WaitOnAddress(&telling, &some, sizeof some, INFINITE);
    AcquireSRWLockExclusive(&held_lock);
    HANDLE file = (HANDLE)core_held(WITNESS), detail = (HANDLE)core_held(DETAIL);
    core_hold(WITNESS, 0);
    core_hold(DETAIL, 0);
    ReleaseSRWLockExclusive(&held_lock);
    if (file) CloseHandle(file);
    if (detail) CloseHandle(detail);
}
static void witness(const char *what) {
    HANDLE file = (HANDLE)core_held(WITNESS), detail = (HANDLE)core_held(DETAIL);
    DWORD written = 0;
    if (!file || atomic_exchange(&witnessed, 1)) return;
    if (detail) {
        char text[256];
        int n = snprintf(text, sizeof text, "{\"session\":%llu,\"process_start_time\":%llu,\"family\":\"%s\",\"requested_bytes\":%llu}\n", (unsigned long long)session, (unsigned long long)process_start, what, (unsigned long long)core_refused_bytes);
        if (n > 0 && n < (int)sizeof text) { WriteFile(detail, text, (DWORD)n, &written, NULL); core_reach(AT_WITNESS); FlushFileBuffers(detail); }
    }
    AcquireSRWLockExclusive(&witness_lock);
    for (size_t at = 0; at + WITNESS_BYTES <= prepared_bytes; at += WITNESS_BYTES) {
        OVERLAPPED place = {.Offset = (DWORD)at};
        uint8_t record[WITNESS_BYTES];
        memcpy(record, prepared + at, sizeof record);
        record[PHASE] = (uint8_t)(core_phase ? core_phase : P_CALLBACK);
        record[CODE] = RESERVE;
        if (!at && core_attempted_hour != NO_HOUR) {
            i32 hour = (i32)core_attempted_hour;
            record[FLAGS] |= HAS_HOUR;
            memcpy(record + HOUR_AT, &hour, sizeof hour);
        }
        u32 sum = crc32(record, CHECKSUM);
        memcpy(record + CHECKSUM, &sum, sizeof sum);
        if (!WriteFile(file, record, sizeof record, &written, &place)) break;
    }
    ReleaseSRWLockExclusive(&witness_lock);
    FlushFileBuffers(file);
}
void core_witness_failure(const char *what) {
    AcquireSRWLockShared(&held_lock);
    witness(what);
    ReleaseSRWLockShared(&held_lock);
}
u32 core_has_witnessed(void) { return atomic_load(&witnessed); }
