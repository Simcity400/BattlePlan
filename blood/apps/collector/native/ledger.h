#pragma once
#include "core.h"
enum { HELD, BESIDE };
typedef struct Capture { u64 lost_before, events, world; i64 hour; u32 placement, loaded; } Capture;
u32 core_capture(u32 placement, Capture *out);
enum { STAGED = 1, UNREADABLE = 2, NOTHING = 3 };
void core_world_is_read(void);
void core_frame_settle(u32 answer, const Capture *capture);
typedef struct Account { u64 ended, written, lost, events, next_number, worlds, lost_to_load, worlds_unread, frames; } Account;
void core_account(Account *out);
HANDLE core_thread(LPTHREAD_START_ROUTINE run);
DWORD core_patience(void);
