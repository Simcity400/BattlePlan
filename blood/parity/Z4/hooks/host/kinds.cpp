#include "host.h"
#include <memory>
#include <tuple>

extern "C" {
void game_enter_push_frame_badly(Probe *);
void game_neighbours(uint64_t *, uint64_t);
extern uint8_t game_push_frame_load[], game_first_neighbour[], game_second_neighbour[];
extern uint32_t game_switch, game_stored;
uint32_t invoke(uint32_t (*driver)(void (*)(void *), void *), void (*entry)(void *), void *argument, uint64_t *witness);
/* tools/tap-foreign-unwind/probe.cpp, unchanged. */
void tap_probe_raise_cpp();
void tap_probe_raise_seh();
uint32_t tap_probe_cpp(uintptr_t entry, void *probe);
uint32_t tap_probe_seh(uintptr_t entry, void *probe);
}
using Driver = uint32_t (*)(void (*)(void *), void *);

struct Snapshot { uint8_t bytes[16]; explicit Snapshot(const Site &site) { memcpy(bytes, site.at, 16); } bool same(const Site &site) const { return !memcmp(bytes, site.at, 16); } };

/* What the game's own side must have done, hooked or not. */
static bool game_is_right(const Site &site, const Probe &probe, const Object &object) {
    bool body = site.has_body();
    bool ok = probe.continued == 1 && probe.body == body && probe.cleaned == body && has_stored(site, probe);
    if (site.shell == SHELL_DISTANCE) ok &= probe.object == (void *)1;
    if (site.shell == SHELL_LEADING_CALL) ok &= probe.object == (void *)41;
    if (site.shell == SHELL_PUSH_FRAME) ok &= probe.object == (void *)21;
    std::string name = site.name;
    if (name == "tap with a jump tail") ok &= object.words[10] == 0x1105;
    if (name == "tap with a short jump tail") ok &= object.words[12] == 0x1105;
    if (name == "tap on a store by distance") ok &= game_stored == 0x7152934b;
    if (name == "tap on a stack reload") ok &= object.words[1] == 1 && probe.result == 0x2b2b;
    return ok;
}

/* Where the hook must believe it was called from. */
static uint64_t expected_caller(const Site &site, const Probe &probe) {
    if (site.kind == Call || site.kind == CountedCall) return (uint64_t)site.at + 5;
    if (site.kind == IndirectCall) return (uint64_t)site.at + 6;
    return probe.caller;
}
static bool hook_saw_it(const Site &site, const Probe &probe) {
    if (site.kind == Tap) return probe.observed == 1 && probe.wrong == 0;
    if (site.kind == PushFrame) return probe.entered == 1 && probe.wrong == 0;
    return probe.entered == 1 && probe.returned == 1 && probe.escaped == 0 && probe.wrong == 0 && (site.whole || probe.result == 42) && probe.caller == expected_caller(site, probe);
}
static bool runs(const Site &site, Probe &probe, Object &object, bool hooked) {
    object = {};
    game_stored = 0;
    prepare(probe, site, object);
    site.enter(&probe);
    bool seen = probe.entered || probe.observed;
    return game_is_right(site, probe, object) && seen == hooked && (!hooked || hook_saw_it(site, probe));
}

static void run_kind(Dll &dll, const Site &site) {
    auto probe = std::make_unique<Probe>();
    Object object;
    Snapshot before(site);
    bool alone = runs(site, *probe, object, false);
    Family family(dll);
    if (!family.add(site, dll.address("hooks_observe"), (uint64_t)probe.get())) { check(false, "%s: refused, %s", site.name, family.why.c_str()); return; }
    bool untouched = before.same(site);
    bool published = family.swap(true) == Done && !before.same(site);
    bool hooked = true;
    for (int i = 0; i < 100; i++) hooked &= runs(site, *probe, object, true);
    bool restored = family.swap(false) == Done && before.same(site) && family.close() == 0;
    bool after = runs(site, *probe, object, false);
    check(alone && untouched && published && hooked && restored && after, "%s: 100 hooked calls seen with the game's own results, then the first bytes back (%d%d%d%d%d%d)", site.name, alone, untouched, published, hooked, restored, after);
}

/* Two taps whose identifying bytes overlap, published and restored in either order. */
static void tap_neighbours(Dll &dll) {
    uint64_t counts[2] = {}, out[3];
    uint8_t before[32];
    memcpy(before, game_first_neighbour, 32);
    Family first(dll), second(dll);
    bool ok = first.add(Site{"first", Tap, -1, game_first_neighbour, nullptr}, dll.address("hooks_observe_lightly"), (uint64_t)&counts[0]);
    ok &= second.add(Site{"second", Tap, -1, game_second_neighbour, nullptr}, dll.address("hooks_observe_lightly"), (uint64_t)&counts[1]);
    auto works = [&](uint64_t a, uint64_t b) {
        counts[0] = counts[1] = out[0] = out[1] = out[2] = 0;
        game_neighbours(out, 73);
        return counts[0] == a && counts[1] == b && out[0] == 0 && out[1] == 73 && out[2] == 73;
    };
    for (auto [one, other, a, b] : {std::tuple{&first, &second, 1, 0}, {&second, &first, 0, 1}}) {
        ok &= one->swap(true) == Done && works(a, b) && other->swap(true) == Done && works(1, 1);
        ok &= one->swap(false) == Done && works(b, a) && other->swap(false) == Done && works(0, 0);
    }
    ok &= !memcmp(before, game_first_neighbour, 32) && first.close() == 0 && second.close() == 0;
    check(ok, "two taps seven bytes apart come and go in either order");
}

static bool refuses(Dll &dll, Site site, const char *why, Bytes changed = nullptr) {
    if (changed) site.at = changed;
    Family family(dll);
    bool refused = !family.add(site, dll.address("hooks_observe"), 0) && family.why == why;
    if (!refused) printf("  %s: \"%s\"\n", site.name, family.why.c_str());
    family.close();
    return refused;
}

static BOOL WINAPI shadow_stack_on(HANDLE, PROCESS_MITIGATION_POLICY, void *flags, SIZE_T) { *(DWORD *)flags = 1; return TRUE; }
static BOOL WINAPI shadow_stack_unknown(HANDLE, PROCESS_MITIGATION_POLICY, void *, SIZE_T) { SetLastError(ERROR_ACCESS_DENIED); return FALSE; }

static void refuse_by_name(Dll &dll) {
    static uint8_t frame[16] = {0x40, 0x53, 0x41, 0x57, 0x48, 0x83, 0xec, 0x57, 0x48, 0x8b, 0x02}, stack[16] = {0x48, 0x8b, 0x44, 0x24, 8};
    Site few = named_site("call");
    few.checked = 4;
    bool ok = refuses(dll, named_site("push-frame"), "not the prologue a push-frame hook knows", frame);
    ok &= refuses(dll, named_site("call"), "a call hook needs a five-byte call", frame);
    ok &= refuses(dll, named_site("counted call"), "a call hook needs a five-byte call", frame);
    ok &= refuses(dll, named_site("indirect call"), "an indirect-call hook needs a six-byte call [rax+n]", frame);
    ok &= refuses(dll, named_site("tap"), "a tapped instruction uses the stack pointer", stack);
    ok &= refuses(dll, few, "a hook needs 5 to 16 checked bytes");
    check(ok, "sites that don't fit their kind are refused by name");
    Import on(dll, "GetProcessMitigationPolicy", shadow_stack_on);
    ok = refuses(dll, named_site("tap with a jump tail"), "a jump tail can't be tapped while shadow stacks are on");
    replace_import(dll.module, "GetProcessMitigationPolicy", (void *)shadow_stack_unknown);
    ok &= refuses(dll, named_site("tap with a jump tail"), "the shadow-stack policy can't be read: Windows error 5");
    check(ok, "a jump tail is refused while shadow stacks are on or their policy is unknown");
}

void run_every_kind(Dll &dll) {
    for (auto &site : sites) run_kind(dll, site);
    tap_neighbours(dll);
    refuse_by_name(dll);
}

struct Case { const char *name; uint32_t expected; Driver driver; void (*raise)(); };
static const Case cases[] = {
    {"normal", 1, (Driver)tap_probe_cpp, nullptr},
    {"C++", 2, (Driver)tap_probe_cpp, tap_probe_raise_cpp},
    {"SEH", 3, (Driver)tap_probe_seh, tap_probe_raise_seh},
};

/* The checks of `Probe::run` in runtime.rs: handler, cleanup, nonvolatile registers, stack pointer, XMM6 to XMM15. */
static bool outcome_is(Driver driver, uint32_t expected, void (*entry)(void *), Probe *probe) {
    uint64_t witness[30] = {};
    bool ok = invoke(driver, entry, probe, witness) == expected;
    for (int i = 0; i < 8; i++) ok &= witness[i] == 0x2201u + i;
    ok &= witness[8] == witness[9];
    for (int i = 0; i < 10; i++) ok &= witness[10 + 2 * i] == 0x3301u + i && witness[11 + 2 * i] == 0;
    return ok;
}

static bool passes(const Site &site, const Case &test, Probe &probe, Object &object) {
    object = {};
    prepare(probe, site, object);
    probe.raise = test.raise;
    bool thrown = test.raise != nullptr;
    bool ok = outcome_is(test.driver, test.expected, (void (*)(void *))site.enter, &probe);
    ok &= probe.continued == !thrown && probe.wrong == 0;
    if (site.kind == Tap) return ok && probe.observed == 1 && probe.escaped == thrown && probe.returned == !thrown;
    ok &= probe.entered == 1 && probe.body == 1 && probe.cleaned == 1;
    return ok && (site.kind == PushFrame || (probe.escaped == thrown && probe.returned == !thrown));
}

static bool is_counted(const Site &site) { return site.kind != Inline && site.kind != Call && site.kind != PushFrame; }

/* Throws a thousand times at one stack depth, then checks who still owns what. */
static void throw_through(Dll &dll, const Site &site, const char *observer) {
    auto probe = std::make_unique<Probe>();
    Object object;
    Snapshot before(site);
    Family family(dll);
    if (!family.add(site, dll.address(observer), (uint64_t)probe.get()) || family.swap(true) != Done) { check(false, "%s: not hooked, %s", site.name, family.why.c_str()); return; }
    for (auto &test : cases) {
        bool ok = true;
        for (int i = 0; i < 1000; i++) ok &= passes(site, test, *probe, object);
        check(ok, "%s, %s: handler, cleanup, registers, stack pointer and XMM6 to XMM15, 1000 times", site.name, test.name);
    }
    if (is_counted(site)) {
        bool kept = family.swap(false) == Busy && !before.same(site) && family.close() == 1;
        check(kept && passes(site, cases[0], *probe, object), "%s: after an escape the hook can't be removed, and goes on working", site.name);
    } else check(family.swap(false) == Done && before.same(site) && family.close() == 0, "%s: removed after the escapes", site.name);
}

/* A fault in the first instruction behind the moved prologue. */
static uint32_t catch_fault(void (*entry)(void *), void *probe) {
    uint64_t at = 0;
    __try { entry(probe); return 1; }
    __except (at = (uint64_t)GetExceptionInformation()->ExceptionRecord->ExceptionAddress, GetExceptionCode() == EXCEPTION_ACCESS_VIOLATION ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {}
    return at == (uint64_t)game_push_frame_load ? 4 : 0;
}
static void fault_behind_prologue(Dll &dll) {
    auto &site = named_site("push-frame");
    Probe probe;
    Object object;
    prepare(probe, site, object);
    Family family(dll);
    family.add(site, 0, 0);
    family.swap(true);
    bool ok = true;
    for (int i = 0; i < 1000; i++) ok &= outcome_is(catch_fault, 4, (void (*)(void *))game_enter_push_frame_badly, &probe);
    check(ok && probe.entered == 1000, "push-frame: a fault right behind the moved prologue unwinds with every register, 1000 times");
    family.swap(false);
    family.close();
}

void throw_through_every_kind(Dll &dll) {
    fault_behind_prologue(dll);
    for (auto &site : sites) if (!site.whole) throw_through(dll, site, "hooks_observe_and_raise");
}
void throw_through_the_wide_entry(Dll &dll) {
    for (auto &site : sites) if (site.kind == Tap) throw_through(dll, site, "hooks_keep_and_raise");
}

/* Control: the same throw through a bridge Windows knows nothing about. The process must not survive it. */
void throw_without_unwind_data(Dll &dll) {
    auto &site = named_site("tap");
    Probe probe;
    Object object;
    Family family(dll);
    Placed placed;
    family.add(site, dll.address("hooks_observe_and_raise"), (uint64_t)&probe, &placed);
    family.swap(true);
    RtlDeleteFunctionTable((RUNTIME_FUNCTION *)(placed.bridge + 560));
    printf("throwing\n");
    check(!passes(site, cases[1], probe, object), "control: a throw through a bridge without unwind data goes wrong");
}
