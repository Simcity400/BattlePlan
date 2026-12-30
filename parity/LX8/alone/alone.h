#pragma once
#include "../../../apps/collector_linux/native/linux.h"
#include "../../../apps/collector/native/ledger.h"

enum { LINE_WALK, LINE_AT, LINE_END, LINE_OVER, LINE_SEES, LINES };
enum { NOWHERE, IN_BEFORE, IN_AFTER, IN_LINES };
enum { ARMIES = 64 };
typedef struct World { u64 hour, armies[ARMIES], copies[ARMIES]; } World;
extern World world;

typedef struct Inherited { i32 link, library; u64 others; } Inherited;
typedef struct Heard {
    u32 before, after, noted, escaped, arrived, finished, traps_in, dies_in, answers;
    u64 arguments[8], registers[16], result, last[16], stack, caller, vectors[16], taken, last_number, out_of_turn;
} Heard;
extern Heard heard;
extern _Atomic(u32) holds, is_held;

int system_tests(void), shell_tests(void), read_tests(void), file_tests(const char *folder);
int says(int ok, const char *what);
void hooks_begin(void);
int play(const char *seconds);
int play_between(void), play_broken_notes(void);

void core_native_bind(u32 hook, u64 original);
void core_native_shell(u32 hook, u32 order, u32 line);
u32 core_native_lines(u32 count);
void core_native_line(u32 number, u32 hook, u64 caller, u32 is_end);
u32 core_native_takes(u32 hook);
void core_native_take(u32 hook, u32 which, i64 offset);
void core_watch(u64 behind_state);
u64 core_events_take(Event *out, size_t room);
u32 core_note_next(Call *call);
u32 core_native_open(u32 which, const uint8_t *path, size_t length, u32 empties, u32 adds);
u32 core_native_claim(const uint8_t *path, size_t length);
u32 core_native_events_at(const uint8_t *ready, size_t ready_length, const uint8_t *done, size_t done_length);
u32 core_native_session_at(const uint8_t *output, size_t length, u64 id, u64 start);
void core_session_is(u64 id);
u32 core_append(const uint8_t *record, size_t length, u32 is_frame);
u32 core_frame_stage(const uint8_t *bytes, size_t length);
u32 core_spool_start(void);
u32 core_reader_start(void);
u32 core_readers_start(u32 threads, u32 beside);
void core_admit(u32 batches);
u32 core_reading_is_over(void);
void core_notes_open(u32 yes), core_notes_end(void);
u32 core_marks_open(u32 table, u64 rows);
u32 core_marks_take(u32 table, u64 *out, size_t words);
void core_number_from(u64 number, u64 first_world);
void core_explain(u32 cause, const uint8_t *text, size_t length);
u64 core_passed(u32 which);
void core_family_refuse(u32 family);
typedef struct Traffic { u64 entered, inside, escaped; } Traffic;
void core_traffic(u32 family, Traffic *sum);

u64 enter_both(u64, u64, u64), enter_turned(u64, u64, u64), enter_short_answer(u64, u64, u64), enter_noted(u64, u64), enter_passes(u64), enter_another(u64), enter_batch(u64), enter_hourly(u64, u64);
