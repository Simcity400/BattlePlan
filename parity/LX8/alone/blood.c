#include "alone.h"
#include "../../../pkg/collector/native/crew.h"
#include <unistd.h>

Heard heard;
_Atomic(u32) holds, is_held;
World world;
static _Thread_local int trapped;
static const char *trap_text = "";
int blood_cdylib_last_trap(void) { return trapped; }
const char *blood_last_trap_msg(void) { return trap_text; }
void blood_cdylib_die(int32_t nested);
static int entered(u32 door) {
    trapped = heard.traps_in == door || heard.dies_in == door;
    trap_text = trapped ? "made up" : "";
    if (heard.dies_in == door) blood_cdylib_die(1);
    return !trapped;
}

int32_t sys_read_64(uint64_t from, uint64_t *to);
static void spoils_registers(void) {
    __asm__ volatile("pcmpeqd %%xmm0, %%xmm0\npcmpeqd %%xmm1, %%xmm1\npcmpeqd %%xmm7, %%xmm7\npcmpeqd %%xmm15, %%xmm15\nmovl $-1, %%eax\naddl $1, %%eax" ::: "xmm0", "xmm1", "xmm7", "xmm15", "eax", "cc");
    if (core_wide) __asm__ volatile("vpcmpeqd %%ymm2, %%ymm2, %%ymm2\nvpcmpeqd %%ymm9, %%ymm9, %%ymm9" ::: "xmm2", "xmm9");
}

u32 core_native_arrive(u32 line, u32 hook, const Registers *registers, Given *out) {
    static const uint8_t given_in[] = {RDI, RSI, RDX, RCX, R8, R9};
    (void)hook;
    if (!entered(IN_LINES + line)) return IS_REFUSED;
    heard.arrived++;
    memcpy(heard.last, registers->words, sizeof heard.last);
    memcpy(heard.vectors, registers->vectors, sizeof heard.vectors);
    heard.stack = registers->stack;
    heard.caller = registers->caller;
    spoils_registers();
    if (heard.answers != IS_HERE) return heard.answers;
    memset(out, 0, sizeof *out);
    for (u32 i = 0; i < ARRAYSIZE(given_in); i++) out->arguments[i] = registers->words[given_in[i]];
    if (line == LINE_OVER) out->arguments[0] = registers->words[RAX];
    memcpy(out->registers, registers->words, sizeof out->registers);
    out->stack = registers->stack;
    return IS_HERE;
}
u32 core_native_finish(u32 line, u32 hook, const Registers *registers, u64 *result) {
    (void)hook;
    if (!entered(IN_LINES + line)) return IS_REFUSED;
    heard.finished++;
    *result = registers->words[RAX];
    return IS_HERE;
}

static u32 tells_before(Call *call) {
    if (!entered(IN_BEFORE)) return 0;
    heard.before++;
    for (atomic_store(&is_held, 1); atomic_load(&holds);) Sleep(1);
    memcpy(heard.arguments, call->arguments, sizeof heard.arguments);
    heard.caller = call->caller;
    call->row = (i64)(call->arguments[0] % ARMIES);
    call->has_event = 1;
    call->event = (Event){.hook = call->hook, .fields = {call->arguments[0], 0}};
    return 1;
}
static u32 tells_after(Call *call) {
    if (!entered(IN_AFTER)) return 0;
    heard.after++;
    heard.result = call->result;
    call->event.fields[1] = call->result;
    return 1;
}
u32 core_both_before(Call *call) { return tells_before(call); }
u32 core_both_after(Call *call) { return tells_after(call); }
u32 core_passes_before(Call *call) { return tells_before(call); }
u32 core_turned_before(Call *call) { return tells_before(call); }
u32 core_turned_after(Call *call) { return tells_after(call); }
u32 core_middle_before(Call *call) { return tells_before(call); }
u32 core_middle_after(Call *call) { return tells_after(call); }
u32 core_sees_before(Call *call) {
    for (u32 i = 0; i < ARRAYSIZE(heard.registers); i++) heard.registers[i] = core_passed(i);
    return tells_before(call);
}
u32 core_short_answer_after(Call *call) {
    memcpy(heard.arguments, call->arguments, sizeof heard.arguments);
    if (!tells_after(call)) return 0;
    heard.result = *(const u64 *)call->result;
    return 1;
}
u32 core_escaped(Call *call) { trapped = 0; heard.escaped++; heard.caller = call->caller; return 1; }
u32 core_play(void *unused) {
    Call call;
    (void)unused;
    trapped = 0;
    while (core_note_next(&call)) {
        heard.noted++;
        heard.out_of_turn += call.arguments[0] != heard.last_number + 1;
        heard.last_number = call.arguments[0];
        heard.taken = call.taken[0];
        memcpy(heard.arguments, call.arguments, sizeof heard.arguments);
        call.row = (i64)(call.arguments[0] % ARMIES);
    }
    return 1;
}

typedef struct Row { u64 hour, seen, torn, lost_before, loaded, events; } Row;
static _Atomic(u64) torn;
static uint32_t reads_part(uint64_t from) {
    for (u64 i = from; i < from + ARMIES / 4; i++) {
        u64 a, b;
        if (!sys_read_64((u64)&world.armies[i], &a) || !sys_read_64((u64)&world.copies[i], &b)) return 0;
        atomic_fetch_add(&torn, a != b);
    }
    return 1;
}
u32 core_read(Capture *capture) {
    static const uint64_t parts[] = {0, ARMIES / 4, ARMIES / 2, ARMIES / 4 * 3};
    static Event events[1 << 16];
    Row row = {.hour = (u64)capture->hour, .lost_before = capture->lost_before, .loaded = capture->loaded};
    trapped = 0;
    atomic_store(&torn, 0);
    int whole = (int)crew_run(CREW_READERS, reads_part, parts, ARRAYSIZE(parts)) && sys_read_64((u64)&world.hour, &row.seen);
    row.events = core_events_take(events, ARRAYSIZE(events));
    row.torn = atomic_load(&torn);
    if (!core_reading_is_over() || !whole) return UNREADABLE;
    return core_frame_stage((const uint8_t *)&row, sizeof row) ? STAGED : 0;
}
u32 core_write(const uint8_t *bytes, size_t length) { trapped = 0; return core_append(bytes, length, 1); }
u32 core_between(void) { return 1; }
u32 core_look_for_requests(void) { return 1; }

static char folder[1024], next[1024];
static int is_recording;
static size_t beside(char *out, const char *name) { return (size_t)snprintf(out, 2048, "%s/%s", folder, name); }
typedef struct Cpu { u32 role, index, thread, known; u64 cycles, user, kernel; } Cpu;
u32 core_cpu(u32 place, Cpu *out);
double core_tick_ns(void);
static void tells(const char *state) {
    static const char *const roles[] = {"runtime", "capture", "spool", "reader", "writer"};
    char text[4096];
    Account account;
    Traffic traffic;
    core_account(&account);
    core_traffic(FAMILY_orders, &traffic);
    int n = snprintf(text, sizeof text, "{\"state\":\"%s\",\"hours\":%llu,\"lost\":%llu,\"stopped\":%u,\"escaped\":%llu,\"threads\":[", state, (unsigned long long)account.written, (unsigned long long)account.lost, atomic_load(&core_stopped), (unsigned long long)traffic.escaped);
    Cpu cpu;
    const char *between = "";
    for (u32 place = 0, there; (there = core_cpu(place, &cpu)); place++) {
        if (there != 1) continue;
        n += snprintf(text + n, sizeof text - (size_t)n, "%s{\"role\":\"%s\",\"thread_id\":%u,\"available\":%s,\"cycle_ns\":%.0f,\"user_ns\":%llu,\"kernel_ns\":%llu}", between, roles[cpu.role], cpu.thread,
                      cpu.known ? "true" : "false", (double)cpu.cycles * core_tick_ns(), (unsigned long long)cpu.user * 100, (unsigned long long)cpu.kernel * 100);
        between = ",";
    }
    n += snprintf(text + n, sizeof text - (size_t)n, "]}");
    core_file_write(STATUS_FILE, (const uint8_t *)text, (size_t)n);
}
u32 core_tell(u32 has_ended) { trapped = 0; tells(has_ended ? "detached" : "recording"); return 1; }
u32 core_write_end(void) {
    Account account;
    core_account(&account);
    Row row = {.hour = UINT64_MAX, .lost_before = account.lost};
    trapped = 0;
    return core_append((const uint8_t *)&row, sizeof row, 0);
}
u32 core_native_inherited(const uint8_t *variable, size_t variable_length, const uint8_t *preload, size_t preload_length, Inherited *out) {
    (void)variable_length; (void)preload;
    trapped = 0;
    out->others = preload_length;
    return sscanf((const char *)variable, "%d:%d", &out->link, &out->library) == 2;
}
u32 core_native_load(i32 library) { (void)library; trapped = 0; hooks_begin(); return 1; }
u32 core_native_hear(const uint8_t *packet, size_t length) {
    trapped = 0;
    if (length <= 6 || memcmp(packet, "begin ", 6)) return is_recording ? 2 : 1;
    char *to = is_recording ? next : folder;
    snprintf(to, sizeof folder, "%.*s", (int)(length - 6), (const char *)packet + 6);
    if (is_recording) return 1;
    is_recording = 1;
    core_native_folder_is((const uint8_t *)folder, strlen(folder));
    return 3;
}
u32 core_native_ended(void) {
    trapped = 0;
    is_recording = *next != 0;
    if (!is_recording) return 1;
    strcpy(folder, next);
    *next = 0;
    core_native_folder_is((const uint8_t *)folder, strlen(folder));
    return 3;
}
u32 core_native_is_called_off(void) {
    char path[2048];
    beside(path, "bin/detach");
    trapped = 0;
    return access(path, F_OK) ? 1 : 2;
}
u32 core_native_begin(void) {
    static const char why[] = "made up, so that it is refused";
    char ready[2048], done[2048], path[2048];
    void core_recording_opened(void), core_progress_opened(void);
    trapped = 0;
    size_t ready_length = beside(ready, "bin/collector.ready"), done_length = beside(done, "bin/collector.done");
    core_session_is(7);
    if (!core_native_events_at((const uint8_t *)ready, ready_length, (const uint8_t *)done, done_length) || !core_native_session_at((const uint8_t *)folder, strlen(folder), 7, 1)) return 0;
    if (strstr(folder, "refused")) { core_explain(RUNNING, (const uint8_t *)why, sizeof why - 1); return 0; }
    if (core_native_claim((const uint8_t *)path, beside(path, "finalize.lock"))) return 0;
    if (core_native_open(PROGRESS, (const uint8_t *)path, beside(path, "progress"), 1, 1) || core_native_open(RECORDING, (const uint8_t *)path, beside(path, "recording"), 1, 0)) return 0;
    core_progress_opened();
    core_recording_opened();
    if (!core_spool_start() || !core_marks_open(MARKS_armies, ARMIES)) return 0;
    core_number_from(0, 1);
    if (!core_reader_start()) return 0;
    core_readers_start(2, 1);
    core_admit(1);
    core_watch(offsetof(World, hour));
    return 1;
}
u32 core_native_release(void) { trapped = 0; return 1; }
u32 core_keep_last_fields(void) { trapped = 0; return 1; }
u32 core_native_forget(void) { trapped = 0; return 1; }
