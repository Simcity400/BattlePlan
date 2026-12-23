/* As in `native.blood`: what a capture is told about the hour it reads, and what became of all hours. */
#pragma once
#include "core.h"
enum { HELD, BESIDE };
/* `loaded`: no hour ended; this is a world that was loaded, or the one we came into, before its first update. */
typedef struct Capture { u64 lost_before, events, world; i64 hour; u32 placement, loaded; } Capture;
u32 core_capture(u32 placement, u32 loaded, Capture *out);
/* What `core_read` answers. NOTHING: this capture needs no frame. */
enum { STAGED = 1, UNREADABLE = 2, NOTHING = 3 };
void core_frame_settle(u32 answer, const Capture *capture);
typedef struct Account { u64 ended, lost, events, next_number, worlds, lost_to_load; } Account;
void core_account(Account *out);
HANDLE core_thread(LPTHREAD_START_ROUTINE run);
/* gate.c: how long to wait for one of our own threads. */
DWORD core_patience(void);
