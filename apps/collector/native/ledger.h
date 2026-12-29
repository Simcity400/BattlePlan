#pragma once
#include "core.h"
enum { HELD, BESIDE };
typedef struct Capture { u64 lost_before, events, world, played; i64 hour; u32 placement, loaded, late; } Capture;
u32 core_capture(u32 placement, Capture *out);
enum { STAGED = 1, UNREADABLE = 2, NOTHING = 3 };
u32 core_world_is_read(void);
enum { IS_ASKED, IS_SHUT, WRITERS_ARE_OUT, NOTES_ARE_PLAYED, EVENTS_STAND, READER_LOOKS, IS_READ, PARTS = IS_READ };
void core_moment_asked(void);
void core_moment_shut(void);
void core_moment(u32 moment);
void core_moment_of(i64 number, int is_first_of_world);
void core_moment_read(void);
enum { LENGTHS = 64 };
void core_moment_waits(u64 since);
void core_moment_waited(u64 since, u64 end);
void core_moment_told(void);
enum { OF_THE_READER, OF_THE_CREW, STACKS };
void core_stack_seen(u32 whose);
u64 core_stack_left(void);
void core_frame_settle(u32 answer, const Capture *capture);
u32 core_frame_is_staged(void);
int core_outlives_reading(const char *what);
void core_hour_is_broken(void);
typedef struct Account { u64 ended, written, lost, events, next_number, worlds, lost_to_load, worlds_unread, frames; } Account;
void core_account(Account *out);
void core_tell_plainly(u64 session, int pinned);
HANDLE core_thread(LPTHREAD_START_ROUTINE run);
DWORD core_patience(void);
