#pragma once
#include "game.h"

struct Event { uint64_t number; uint32_t hook, thread; uint64_t fields[6], world; };
struct Row { uint32_t row; int64_t stock, mirror; };
struct Frame {
    int32_t hour;
    uint64_t lost_before;
    uint32_t placement, carried;
    uint32_t forts_carried, knows_names, loaded, other_picture, late, halfway;
    uint64_t world;
    std::vector<Row> changed, forts;
    std::vector<Event> events;
    std::vector<std::pair<uint32_t, std::string>> names;
};
struct Session {
    uint64_t first_number = 0, id = 0;
    std::vector<Frame> frames;
    bool ended = false;
    uint64_t next_number = 0, hours = 0, lost = 0, events_left = 0, lost_to_load = 0, worlds_unread = 0;
    uint32_t stopped = 0;
};
struct Recording { std::vector<Session> sessions; bool whole = true; };
Recording read_recording(const std::wstring &replay);

struct Look { uint64_t inside, gate, waiting, stopped, unread, admitted, callbacks_asked, callbacks_run; int64_t reader_priority; uint64_t reader_ran_on, telling, helped; int64_t spool_priority; uint64_t gave_way, raised_by_gate, raised_by_next_hour, raised_by_lock, raised_by_time, raised_by_end, hours_behind, hours_starved; };
enum Place : uint32_t { AT_BEFORE, AT_AFTER, AT_ESCAPED, AT_READ, AT_LOCKED_READ, AT_LOCKED_HOOK, AT_WRITE, AT_THREAD, AT_SLEEP, AT_RUNTIME, AT_FRAME, AT_GATE, AT_WRITTEN, AT_NESTED, AT_NOBODY, AT_HOUR, AT_LOWERED, AT_HELD, AT_TELL, AT_WAITS, AT_NO_SLOT, AT_LONG_WAY, AT_PASS, AT_HELP, AT_TOLD, AT_WITNESS, AT_QUEUE, AT_SAID, AT_WRITER, AT_ASKED, AT_STACK, AT_PART, AT_JOB, AT_LOCKED_TELL, AT_OVER, AT_KEPT, AT_ERRAND, AT_DAILY, AT_INNER, AT_COARSE_CLOCK, PLACES };
enum What : uint32_t { NOTHING, TRAP, WAIT, ALWAYS, BAD_POINTER, TOO_DEEP, DEEP_IN_THE_HEAP, SLOW, COMPUTES, CUT };
constexpr int64_t FAMILIES = 11, TURNS = 3;
enum Hook : uint32_t { SET_STOCK, GRANT, LEVY, TRIBUTE, RENAME, STRIKE, ENROLL, QUOTE, FORECAST, DRILL, REPAIR, BUILD, RAZE, WIDEN, FULL_HOUSE, FULL_HOUSE_ODD, PASSAGE, SURVEY, ENLIST, DECREE, PROCLAIM, MUSTER, MUSTER_DAILY, SETTLE, WORLD_RESET, WORLD_DELETE, WORLD_LOAD, BATCH, HOURLY, HOOKS };

extern bool has_every_unit;
struct Recorder {
    std::wstring dll, replay, session, bin, prefix;
    HANDLE ready = nullptr, detach = nullptr, done = nullptr, idle = nullptr;
    HMODULE module = nullptr;
    void (*rehearse)(uint32_t place, uint32_t what, int64_t pass) = nullptr;
    uint32_t (*reached)(uint32_t place) = nullptr;
    void (*look_at)(Look *) = nullptr;
    const void *stopped_at = nullptr;

    Recorder(std::wstring dll, const std::wstring &folder, bool go_on = false);
    ~Recorder();
    struct Lies { int64_t start = 0; uint32_t process = 0; uint8_t mode = 0; bool cancel = false, witness = false, game = false, collector = false, boundary = false, sampler = false, points = false, verbatim = false; const char *fault = nullptr; uint64_t ordinal = 1; const char *content = nullptr; };
    void prepare(Lies lies);
    bool inject();
    bool wait_ready(DWORD patience = 60000);
    bool attach(Lies lies) { prepare(lies); return inject() && wait_ready(); }
    bool attach() { return attach(Lies{}); }
    bool reads() { return wait_until([&] { return look().admitted != 0; }, 30000); }
    bool wait_saved(DWORD patience = 60000) { return WaitForSingleObject(done, patience) == WAIT_OBJECT_0; }
    bool has_left() const {
        std::string steps = file(L"progress");
        size_t end = steps.rfind(" detach_requested\n");
        return end != std::string::npos && (steps.find(" released\n", end) != std::string::npos || steps.find(" retained\n", end) != std::string::npos);
    }
    bool wait_done(DWORD patience = 60000) {
        if (!wait_saved(patience)) return false;
        wait_until([&] { return has_left(); }, 20000);
        return true;
    }
    bool wait_gone(DWORD patience = 60000);
    bool leave() { SetEvent(detach); return wait_done() && wait_gone(); }
    void close();
    bool come_back();
    std::string file(const wchar_t *name) const;
    std::string status() const;
    void settle_status() const { std::string old = status(); wait_until([&] { std::string now = status(); return !now.empty() && now != old; }, 3000); }
    bool has_stopped() const;
    Look look() const { Look l{}; if (look_at) look_at(&l); return l; }
    void settle() const { wait_until([&] { return !look().unread; }, 30000); }
    bool is_folder_free() const;
};
int serve_injections(DWORD process);
void write_file(const std::wstring &path, const void *bytes, size_t length);

struct Verdict { size_t frames = 0, events = 0, names = 0, torn = 0, stale = 0, holes = 0, carried = 0, held = 0, broken_hours = 0, numbers = 0, loaded = 0, pictures = 0, newer = 0, late = 0, skipped = 0; uint64_t lost = 0; };
Verdict judge(const Session &session, bool events_go = false);
void check_session(const Session &session, const Verdict &v, uint32_t stopped);
