/* The recorder's side: it prepares a session, puts the DLL into the game from another process, waits for it,
 * calls it off and reads what it left behind. Names, files and order are those of the real recorder. */
#pragma once
#include "game.h"

struct Event { uint64_t number; uint32_t hook, thread; uint64_t fields[6], world; };
struct Row { uint32_t row; int64_t stock, mirror; };
struct Frame {
    int32_t hour;
    uint64_t lost_before;
    uint32_t placement, carried;
    uint32_t forts_carried, knows_names, loaded;
    uint64_t world;
    std::vector<Row> changed, forts;
    std::vector<Event> events;
    std::vector<std::pair<uint32_t, std::string>> names;
};
/* What one attach added to the recording. */
struct Session {
    uint64_t first_number = 0, id = 0;
    std::vector<Frame> frames;
    bool ended = false;
    uint64_t next_number = 0, hours = 0, lost = 0, events_left = 0, lost_to_load = 0;
    uint32_t stopped = 0;
};
struct Recording { std::vector<Session> sessions; bool whole = true; };
Recording read_recording(const std::wstring &replay);

struct Look { uint64_t inside, gate, waiting, stopped, unread, admitted, callbacks_asked, callbacks_run; int64_t reader_priority; uint64_t reader_sets; uint32_t reader_set[64]; };
enum Place : uint32_t { AT_BEFORE, AT_AFTER, AT_ESCAPED, AT_READ, AT_LOCKED_READ, AT_LOCKED_HOOK, AT_WRITE, AT_THREAD, AT_SLEEP, AT_RUNTIME, AT_FRAME, AT_GATE, AT_WRITTEN, AT_NESTED, AT_NOBODY, AT_HOUR };
enum What : uint32_t { NOTHING, TRAP, WAIT, ALWAYS };
constexpr int64_t FAMILIES = 9;
/* The lines of the test's hooks.def, in the order in which they are joined. */
enum Hook : uint32_t { SET_STOCK, GRANT, LEVY, TRIBUTE, RENAME, STRIKE, FORECAST, DRILL, REPAIR, BUILD, RAZE, FULL_HOUSE, FULL_HOUSE_ODD, PASSAGE, SURVEY, WORLD_RESET, WORLD_DELETE, WORLD_LOAD, BATCH, HOURLY, HOOKS };

struct Recorder {
    std::wstring dll, replay, session, bin;
    HANDLE ready = nullptr, detach = nullptr, done = nullptr, idle = nullptr;
    HMODULE module = nullptr;
    void (*rehearse)(uint32_t place, uint32_t what, int64_t pass) = nullptr;
    uint32_t (*reached)(uint32_t place) = nullptr;
    void (*look_at)(Look *) = nullptr;
    const void *stopped_at = nullptr;

    /* Begins a new recording, or goes on with the one in `folder`. */
    Recorder(std::wstring dll, const std::wstring &folder, bool go_on = false);
    ~Recorder();
    /* Lies the preparation may contain. */
    struct Lies { int64_t start = 0; uint32_t process = 0; bool cancel = false, witness = false, game = false, collector = false, boundary = false, sampler = false; const char *fault = nullptr; uint64_t ordinal = 1; };
    void prepare(Lies lies);
    /* Loads the DLL through a thread that another process starts here. */
    bool inject();
    /* Whether `ready` came. False when the DLL left word that it can't. */
    bool wait_ready(DWORD patience = 20000);
    bool attach(Lies lies) { prepare(lies); return inject() && wait_ready(); }
    bool attach() { return attach(Lies{}); }
    bool wait_done(DWORD patience = 12000) { return WaitForSingleObject(done, patience) == WAIT_OBJECT_0; }
    bool wait_gone(DWORD patience = 10000);
    /* The whole way out, for a DLL that is expected to leave. */
    bool leave() { SetEvent(detach); return wait_done() && wait_gone(); }
    void close();
    std::string file(const wchar_t *name) const;
    std::string status() const;
    /* Until the collector has just told how things stand, so that it won't for another second. */
    void settle_status() const { std::string old = status(); wait_until([&] { std::string now = status(); return !now.empty() && now != old; }, 3000); }
    /* Whether the recording stopped by itself. Safe while the DLL may leave at any moment. */
    bool has_stopped() const;
    Look look() const { Look l{}; if (look_at) look_at(&l); return l; }
    /* Until no hour waits to be read and no capture is under way. */
    void settle() const { wait_until([&] { return !look().unread; }, 30000); }
    /* Whether the replay folder can be taken back. */
    bool is_folder_free() const;
};
int inject_from_outside(DWORD process, const wchar_t *path);

/* Compares a session with the truth: every hour is there or counted as lost, no value is torn or old, no call
 * is missing, and no number comes twice. */
struct Verdict { size_t frames = 0, events = 0, names = 0, torn = 0, stale = 0, holes = 0, carried = 0, held = 0, broken_hours = 0, numbers = 0, loaded = 0; uint64_t lost = 0; };
Verdict judge(const Session &session);
/* `stopped`: why it ended early, or 0 for one that was called off. */
void check_session(const Session &session, const Verdict &v, uint32_t stopped);
