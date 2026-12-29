#pragma once
#include "../../collector/native/core.h"

enum { IS_REFUSED, IS_HERE, IS_FOR_ANOTHER, IS_UNREAD };
enum { RESULT_FIRST = 1, RESULT_IN_RAX = 2, SEES = 3 };
enum { R15, R14, R13, R12, R11, R10, R9, R8, RDI, RSI, RBP, RBX, RDX, RCX, RAX, RFLAGS };
typedef struct Registers { u64 words[16], stack, answer, vectors[16], caller, kept_at; } Registers;
typedef struct Given { u64 arguments[8], registers[16], stack; } Given;
typedef struct Frames { u64 watch, over_call; } Frames;
extern u32 core_native_arrive(u32 line, u32 hook, const Registers *registers, Given *out);
extern u32 core_native_finish(u32 line, u32 hook, const Registers *registers, u64 *result);

static inline _Atomic(u64) *asks_of(Thread *t) { return (_Atomic(u64) *)&t->kept[0]; }
static inline struct Open **opens_of(Thread *t) { return (struct Open **)&t->kept[1]; }
static inline struct Open **spares_of(Thread *t) { return (struct Open **)&t->kept[2]; }
void core_opens_end(Thread *t);

u32 core_reads_are_on(void);
uint32_t sys_catch_begin(void);
void sys_catch_end(void);
void sys_catch_in_child(void);
uint32_t sys_reads_are_caught(uint32_t yes);

void core_answers_end(void);
u32 core_calls_end(DWORD patience);
void core_hours_close(void);
void core_gate_anew(void), core_ledger_anew(void), core_marks_anew(void), core_notes_anew(void), core_notes_release(void), core_notes_release_spare(void), core_times_anew(void), core_shells_anew(void), core_threads_anew(void), core_progress_anew(void), core_moments_anew(void), core_word_anew(void), core_files_anew(void);
void core_ledger_holds(void), core_ledger_lets_go(void), core_notes_hold(void), core_notes_let_go(void);
void core_tell_detached(void), core_say_ready(void), core_say_done(void), core_write_beside(const char *name, const char *text);
u32 core_has_session(void), core_native_folder_is(const uint8_t *text, size_t length);

int core_threads_begin(void);
void core_notes_begin(u32 no_slot);
void core_times_start(void);
extern uint8_t core_wide;
uint8_t core_wide_kind(void);
