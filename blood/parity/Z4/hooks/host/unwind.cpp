#include "host.h"
#include <memory>

static bool lookup(uint64_t at) { DWORD64 base; return RtlLookupFunctionEntry(at, &base, nullptr) != nullptr; }
static bool step(CONTEXT &context) {
    DWORD64 base, frame;
    void *data;
    auto entry = RtlLookupFunctionEntry(context.Rip, &base, nullptr);
    if (!entry) return false;
    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, context.Rip, entry, &context, &data, &frame, nullptr);
    return true;
}

/* R15 to R12, RDI, RSI, RBX and RBP, in the order the bridge pops them. */
struct Kept { DWORD64 values[8]; bool operator==(const Kept &) const = default; };
static Kept kept(const CONTEXT &c) { return {{c.R15, c.R14, c.R13, c.R12, c.Rdi, c.Rsi, c.Rbx, c.Rbp}}; }
static void keep(CONTEXT &c, const Kept &k) { c.R15 = k.values[0]; c.R14 = k.values[1]; c.R13 = k.values[2]; c.R12 = k.values[3]; c.Rdi = k.values[4]; c.Rsi = k.values[5]; c.Rbx = k.values[6]; c.Rbp = k.values[7]; }

/* `virtual_unwind_covers_partial_prologue_dynamic_frame_and_every_epilogue_boundary` of tap/tests.rs, on a
   stack that looks the way the bridge would leave it at each instruction. */
struct Bridge {
    uint64_t at;
    const Kept saved{{115, 114, 113, 112, 107, 106, 103, 105}};
    alignas(16) uint64_t stack[256] = {};
    uint64_t rsp = (uint64_t)(stack + 240), fixed = rsp - 208, back = 0x12345678;
    int steps = 0;
    bool ok = true;

    explicit Bridge(uint64_t at) : at(at) {
        *(uint64_t *)(rsp - 8) = back;
        for (int i = 0; i < 8; i++) *(uint64_t *)(rsp - 72 + i * 8) = saved.values[i];
    }
    void expect(CONTEXT context) {
        steps++;
        bool right = step(context) && context.Rip == back && context.Rsp == rsp && kept(context) == saved;
        if (!right) printf("  wrong at step %d\n", steps);
        ok &= right;
    }
    void walk(uint64_t epilogue, uint64_t continuation) {
        CONTEXT c{};
        keep(c, saved);
        c.Rip = at;
        c.Rsp = rsp - 8;
        expect(c);
        for (int offset : {1, 2, 3, 4, 6, 8, 10, 12}) { c.Rip = at + offset; c.Rsp -= 8; expect(c); }
        uint64_t aligned = (fixed & ~15ull) - 128;
        struct Place { uint64_t offset, rsp; bool framed; };
        for (auto &p : {Place{13, rsp - 80, false}, {21, fixed, false}, {112, fixed, true}, {123, aligned, true}, {epilogue - 9, aligned, true}, {epilogue - 1, aligned - 8, true}, {epilogue, aligned, true}}) {
            c.Rip = at + p.offset;
            c.Rsp = p.rsp;
            c.R12 = p.framed ? fixed : saved.values[3];
            expect(c);
        }
        c.Rsp = rsp - 72;
        c.Rip = at + epilogue + 8;
        Kept values = kept(c);
        for (int i = 0; i < 8; i++) {
            expect(c);
            values.values[i] = saved.values[i];
            keep(c, values);
            c.Rsp += 8;
            c.Rip += i < 4 ? 2 : 1;
        }
        expect(c);
        c.Rip = at + continuation;
        expect(c);
    }
};

static uint64_t find(uint64_t at, std::vector<uint8_t> bytes) {
    for (uint64_t i = 0; i < 512; i++) if (!memcmp((void *)(at + i), bytes.data(), bytes.size())) return i;
    return 0;
}

static void walk_bridge(Dll &dll, const Site &site) {
    Family family(dll);
    Placed placed;
    if (!family.add(site, dll.address("hooks_observe"), 0, &placed)) { check(false, "%s: refused", site.name); return; }
    uint64_t epilogue = find(placed.bridge, {0x49, 0x8d, 0xa4, 0x24, 0x88, 0, 0, 0});
    auto functions = (RUNTIME_FUNCTION *)(placed.bridge + 560);
    uint64_t continuation = functions[0].EndAddress;
    auto bridge = std::make_unique<Bridge>(placed.bridge);
    bridge->walk(epilogue, continuation);
    /* Behind the replaced instructions: the flags pushed or not, the return address above them. */
    int last = continuation == functions[1].BeginAddress && functions[1].UnwindData == 552 ? 1 : 2;
    uint64_t completion = functions[last].BeginAddress, returning = functions[last].EndAddress, tail[4] = {0, 0xbacc, 0, 0};
    bool ok = bridge->ok;
    for (auto [offset, rsp] : {std::pair{completion, tail + 1}, {completion + 1, tail}, {returning - 1, tail}, {returning, tail + 1}}) {
        CONTEXT c{};
        c.Rip = placed.bridge + offset;
        c.Rsp = (uint64_t)rsp;
        bridge->steps++;
        ok &= step(c) && c.Rip == 0xbacc && c.Rsp == (uint64_t)(tail + 2);
    }
    bool forgotten = family.close() == 0 && !lookup(placed.bridge);
    check(ok && forgotten, "%s: Windows unwinds from %d places in the bridge to the game, and forgets it afterwards", site.name, bridge->steps);
}

/* `push_frame_trampoline_unwinds_every_instruction_boundary_and_restores_its_span` of hook/tests.rs. */
static void walk_frame(Dll &dll, const Site &site) {
    Family family(dll);
    Placed placed;
    family.add(site, 0, 0, &placed);
    alignas(16) uint64_t stack[32] = {};
    uint64_t rsp = (uint64_t)(stack + 24);
    stack[24] = 0x1234;
    stack[23] = 0x3333;
    stack[22] = 0xffff;
    bool ok = true;
    for (auto [offset, used] : {std::pair{0, 0}, {2, 8}, {4, 16}, {8, 104}, {18, 104}}) {
        CONTEXT c{};
        c.Rip = placed.callable + offset;
        c.Rsp = rsp - used;
        c.Rbx = offset >= 2 ? 0xdead : 0x3333;
        c.R15 = offset >= 4 ? 0xbeef : 0xffff;
        ok &= step(c) && c.Rip == 0x1234 && c.Rsp == rsp + 8 && c.Rbx == 0x3333 && c.R15 == 0xffff;
    }
    bool forgotten = family.close() == 0 && !lookup(placed.callable);
    check(ok && forgotten, "push-frame: Windows unwinds from every step of the moved prologue, and forgets it afterwards");
}

void unwind_every_step(Dll &dll) {
    for (auto &site : sites) {
        if (site.kind == Tap) walk_bridge(dll, site);
        if (site.kind == PushFrame) walk_frame(dll, site);
    }
}
