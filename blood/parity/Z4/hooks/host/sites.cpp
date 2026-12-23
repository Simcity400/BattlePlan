#include "host.h"

extern "C" {
void game_hourly(Probe *); void game_hourly_counted(Probe *); void game_distance(Probe *); void game_branch(Probe *); void game_leading_call(Probe *);
void game_mark_removed(Probe *); void game_enter_mark_removed(Probe *); void game_set_garrison(Probe *); void game_enter_set_garrison(Probe *);
void game_push_frame(Probe *); void game_enter_push_frame(Probe *);
void game_caller(Probe *); void game_counted_caller(Probe *); void game_dispatcher(Probe *);
void game_middle(Probe *); void game_jumper(Probe *); void game_short_jumper(Probe *); void game_storer(Probe *); void game_reloader(Probe *); void game_ender(Probe *);
extern uint8_t game_caller_site[], game_counted_caller_site[], game_dispatcher_site[];
extern uint8_t game_middle_site[], game_jumper_site[], game_short_jumper_site[], game_storer_site[], game_reloader_site[], game_ender_site[];
extern uint64_t game_table[];
}

/* The part of the "game" that may throw. */
struct Cleanup { uint64_t &count; ~Cleanup() { count++; } };
extern "C" __attribute__((noinline)) uint64_t game_body(Probe *probe) {
    Cleanup cleanup{probe->cleaned};
    probe->body++;
    if (probe->raise) probe->raise();
    return probe->amount * 2;
}

const std::vector<Site> sites = {
    {"inline", Inline, SHELL_INLINE, (Bytes)game_hourly, game_hourly},
    {"inline, moving a distance", Inline, SHELL_DISTANCE, (Bytes)game_distance, game_distance},
    {"inline, moving a branch", Inline, SHELL_BRANCH, (Bytes)game_branch, game_branch},
    {"inline, moving a call", Inline, SHELL_LEADING_CALL, (Bytes)game_leading_call, game_leading_call},
    {"counted inline", CountedInline, SHELL_COUNTED_INLINE, (Bytes)game_hourly_counted, game_hourly_counted},
    {"push-frame", PushFrame, SHELL_PUSH_FRAME, (Bytes)game_push_frame, game_enter_push_frame},
    {"call", Call, SHELL_CALL, game_caller_site, game_caller, 13},
    {"counted call", CountedCall, SHELL_COUNTED_CALL, game_counted_caller_site, game_counted_caller},
    {"indirect call", IndirectCall, SHELL_INDIRECT, game_dispatcher_site, game_dispatcher},
    {"tap", Tap, -1, game_middle_site, game_middle},
    {"tap with a jump tail", Tap, -1, game_jumper_site, game_jumper},
    {"tap with a short jump tail", Tap, -1, game_short_jumper_site, game_short_jumper},
    {"tap on a store by distance", Tap, -1, game_storer_site, game_storer},
    {"tap on a stack reload", Tap, -1, game_reloader_site, game_reloader},
    {"tap on a function's end", Tap, -1, game_ender_site, game_ender},
    {"inline, all of mark source removed", Inline, SHELL_FLAG, (Bytes)game_mark_removed, game_enter_mark_removed, 16, true},
    {"inline, all of set_default_garrison_template", Inline, SHELL_ASSIGN, (Bytes)game_set_garrison, game_enter_set_garrison, 16, true},
};

const Site &named_site(const char *name) { for (auto &site : sites) if (!strcmp(site.name, name)) return site; abort(); }

void prepare(Probe &probe, const Site &site, Object &object) {
    probe = {};
    probe.amount = 21;
    probe.object = site.kind == IndirectCall ? (void *)game_table : (void *)&object;
}

bool has_stored(const Site &site, const Probe &probe) {
    if (site.shell == SHELL_FLAG) return probe.flag == 1ull << 32;
    if (site.shell == SHELL_ASSIGN) return probe.kept[3] == 0x7878;
    return true;
}
