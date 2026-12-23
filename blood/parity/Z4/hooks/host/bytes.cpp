#include "host.h"
#include <map>
#include <random>

struct Oracle {
    int32_t (*span)(const uint8_t *);
    uint32_t (*page)(uint64_t at, uint64_t observer, uint64_t tag, uint64_t site, const uint8_t *, Bytes);
    uint64_t (*patch)(const uint8_t *, int32_t, Bytes);
    explicit Oracle(const char *path) {
        HMODULE module = LoadLibraryA(path);
        span = (decltype(span))GetProcAddress(module, "oracle_span");
        page = (decltype(page))GetProcAddress(module, "oracle_page");
        patch = (decltype(patch))GetProcAddress(module, "oracle_patch");
        if (!span || !page || !patch) { printf("FAIL no Rust oracle\n"); ExitProcess(2); }
    }
};

/* LLVM's own disassembler, for the length of an instruction. */
struct Disassembler {
    void *context = nullptr;
    size_t (*decode)(void *, const uint8_t *, uint64_t, uint64_t, char *, size_t) = nullptr;
    Disassembler() {
        HMODULE llvm = LoadLibraryA("LLVM-C.dll");
        if (!llvm) return;
        for (auto part : {"LLVMInitializeX86TargetInfo", "LLVMInitializeX86Target", "LLVMInitializeX86TargetMC", "LLVMInitializeX86Disassembler"}) ((void (*)())GetProcAddress(llvm, part))();
        auto create = (void *(*)(const char *, void *, int, void *, void *))GetProcAddress(llvm, "LLVMCreateDisasm");
        decode = (decltype(decode))GetProcAddress(llvm, "LLVMDisasmInstruction");
        context = create("x86_64-pc-windows-msvc", nullptr, 0, nullptr, nullptr);
    }
    /* LLVM counts a lock prefix as an instruction of its own. */
    size_t length(const uint8_t *code, size_t room, char *text, size_t size) const {
        size_t prefix = *code == 0xf0;
        return prefix + decode(context, code + prefix, room - prefix, 0, text, size);
    }
};

/* The parts of the installed game's executable that hold code. Read only. */
struct Game {
    const uint8_t *file = nullptr;
    const IMAGE_SECTION_HEADER *sections = nullptr;
    unsigned count = 0;
    const RUNTIME_FUNCTION *functions = nullptr;
    size_t function_count = 0;
    explicit Game(const char *path) {
        HANDLE handle = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, 0, nullptr);
        if (handle == INVALID_HANDLE_VALUE) return;
        HANDLE mapping = CreateFileMappingA(handle, nullptr, PAGE_READONLY, 0, 0, nullptr);
        file = (const uint8_t *)MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        auto headers = (const IMAGE_NT_HEADERS *)(file + ((const IMAGE_DOS_HEADER *)file)->e_lfanew);
        sections = IMAGE_FIRST_SECTION(headers);
        count = headers->FileHeader.NumberOfSections;
        auto &table = headers->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_EXCEPTION];
        functions = (const RUNTIME_FUNCTION *)at(table.VirtualAddress);
        function_count = table.Size / sizeof *functions;
    }
    const uint8_t *at(uint32_t rva) const {
        for (unsigned i = 0; i < count; i++)
            if (rva >= sections[i].VirtualAddress && rva < sections[i].VirtualAddress + sections[i].SizeOfRawData) return file + sections[i].PointerToRawData + (rva - sections[i].VirtualAddress);
        return nullptr;
    }
};

struct Moved { const char *name; std::vector<uint8_t> original, expected; const char *why; };
static std::vector<uint8_t> filled(std::vector<uint8_t> bytes) { bytes.resize(16, 0x90); return bytes; }

/* Expected bytes laid out like those of `retour`, which the Rust collector uses, but for two things. With an
   immediate behind a distance, retour 0.3.1 writes the new distance over the immediate. And it adds a jump
   nobody reaches behind a jump through a register or memory. */
static void compare_moves(Dll &dll) {
    constexpr uint64_t site = 0x140001000, to = 0x140200020;
    const std::vector<Moved> table = {
        {"plain pushes", {0x40, 0x55, 0x53, 0x56, 0x57}, {0x40, 0x55, 0x53, 0x56, 0x57, 0xff, 0x25, 0, 0, 0, 0, 0x05, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a load by distance", {0x8b, 0x05, 0x10, 0, 0, 0}, {0x8b, 0x05, 0xf0, 0x0f, 0xe0, 0xff, 0xff, 0x25, 0, 0, 0, 0, 0x06, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a distance before an immediate", {0x83, 0x3d, 0x10, 0, 0, 0, 3}, {0x83, 0x3d, 0xf0, 0x0f, 0xe0, 0xff, 3, 0xff, 0x25, 0, 0, 0, 0, 0x07, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a short branch", {0x48, 0x85, 0xc9, 0x74, 0x20}, {0x48, 0x85, 0xc9, 0x75, 0x0e, 0xff, 0x25, 0, 0, 0, 0, 0x25, 0x10, 0, 0x40, 1, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0, 0x05, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a near branch", {0x0f, 0x8f, 0, 1, 0, 0}, {0x7e, 0x0e, 0xff, 0x25, 0, 0, 0, 0, 0x06, 0x11, 0, 0x40, 1, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0, 0x06, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a call", {0xe8, 0, 1, 0, 0}, {0xff, 0x15, 2, 0, 0, 0, 0xeb, 8, 0x05, 0x11, 0, 0x40, 1, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0, 0x05, 0x10, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a jump", {0xe9, 0, 1, 0, 0}, {0xff, 0x25, 0, 0, 0, 0, 0x05, 0x11, 0, 0x40, 1, 0, 0, 0}, nullptr},
        {"a jump through a register", {0x48, 0x8b, 0x01, 0xff, 0x60, 0x10}, {0x48, 0x8b, 0x01, 0xff, 0x60, 0x10}, nullptr},
        {"all of mark source removed", {0xc6, 0x41, 0x24, 0x01, 0xc3, 0xcc, 0xcc}, {0xc6, 0x41, 0x24, 0x01, 0xc3}, nullptr},
        {"all of set_default_garrison_template", {0x48, 0x89, 0x51, 0x78, 0xc3, 0xcc, 0xcc}, {0x48, 0x89, 0x51, 0x78, 0xc3}, nullptr},
        {"a return that drops arguments", {0x48, 0x89, 0x51, 0x78, 0xc2, 8, 0, 0xcc}, {0x48, 0x89, 0x51, 0x78, 0xc2, 8, 0}, nullptr},
        {"a loop", {0xe2, 0x10}, {}, "a loop instruction can't be moved"},
        {"jrcxz", {0xe3, 0x10}, {}, "a loop instruction can't be moved"},
        {"a branch back into the patch", {0x48, 0xff, 0xc9, 0x75, 0xfb}, {}, "an instruction points back into the replaced bytes"},
        {"a return one byte early", {0x48, 0x33, 0xc0, 0xc3, 0xcc}, {}, "the function ends inside the replaced bytes"},
        {"an early jump", {0xeb, 0x10}, {}, "the function ends inside the replaced bytes"},
        {"an early jump through a register", {0x48, 0xff, 0xe0}, {}, "the function ends inside the replaced bytes"},
        {"AVX", {0xc5, 0xf8, 0x77}, {}, "unknown instruction c5"},
        {"ud2", {0x0f, 0x0b}, {}, "unknown instruction 0f 0b"},
        {"a reserved no-op", {0x0f, 0x19, 0x14, 0x02}, {}, "unknown instruction 0f 19"},
        {"a system call", {0x0f, 0x05}, {}, "unknown instruction 0f 05"},
        {"data out of reach", {0x8b, 0x05, 0, 0, 0, 0x80}, {}, "the target is more than 2 GiB away"},
    };
    for (auto &row : table) {
        uint8_t out[64] = {};
        char why[256] = "";
        auto original = filled(row.original);
        size_t len = dll.moved(original.data(), 16, site, to, out, sizeof out, why, sizeof why);
        bool ok = row.why ? len == 0 && !strcmp(why, row.why) : len == row.expected.size() && !memcmp(out, row.expected.data(), len);
        check(ok, "moving %s: %s", row.name, row.why ? why : "every byte as expected");
    }
}

/* The spans and refusals `tap/tests.rs` states by hand. */
static void compare_stated_spans(Dll &dll) {
    struct Row { std::vector<uint8_t> code; int span; };
    const std::vector<Row> rows = {
        {{0x80, 0x79, 3, 7, 0x0f, 0x94, 0xc0}, 7}, {{0x83, 0xfa, 17, 0x0f, 0x95, 0xc1}, 6}, {{0xb9, 23, 0, 0, 0}, 5}, {{0x41, 0xbc, 23, 0, 0, 0}, 6},
        {{0xbc, 23, 0, 0, 0}, -1}, {{0x80, 0x7c, 0x24, 3, 7}, -1}, {{0x83, 0xfc, 17, 0x90, 0x90}, -1}, {{0x40, 0x0f, 0x94, 0xc4, 0x90}, -1}, {{0x0f, 0x94, 0x04, 0x24, 0x90}, -1}, {{0x80, 0x01, 7, 0x90, 0x90}, -1},
        {{0x4a, 0x01, 0x4c, 0x0a, 0xf0}, 5}, {{0x4d, 0x89, 0x4c, 0x00, 0xf0}, 5}, {{0xc7, 0x43, 0x08, 3, 0, 0, 0}, 7}, {{0x88, 0x88, 0x38, 0x0a, 0, 0}, 6}, {{0x88, 0x4c, 0x24, 8, 0x90}, -1},
        {{0xc6, 0x83, 0x38, 0x0a, 0, 0, 1}, 7}, {{0x49, 0x89, 0x44, 0x24, 0x10}, 5}, {{0x48, 0x89, 0x44, 0x24, 0x10}, -1}, {{0xc7, 0x44, 0x24, 8, 3, 0, 0, 0}, -1}, {{0x48, 0x89, 0x24, 0x03, 0x90}, -1},
        {{0x48, 0x89, 0x04, 0x25, 0, 0, 0, 0}, -1}, {{0xc7, 0x0b, 3, 0, 0, 0}, -1}, {{0xe8, 0, 0, 0, 0}, -1}, {{0x4d, 0x0f, 0x48, 0xc7, 0x4c, 0x89, 0x40, 0x48}, 8}, {{0x48, 0xff, 0xc7, 0x49, 0x89, 0x48, 0x48}, 7},
        {{0x48, 0x89, 0x4d, 0x38, 0x49, 0x3b, 0xf7}, 7}, {{0x48, 0x89, 0x4d, 0x40, 0x48, 0x83, 0xc6, 8}, 8}, {{0x89, 0x71, 0x50, 0xff, 0xc7}, 5}, {{0x48, 0x29, 0x88, 0x80, 0, 0, 0}, 7},
        {{0x48, 0x89, 0x4d, 0x40, 0x49, 0xb9, 1, 0, 0, 0, 0, 0, 0, 0}, 14}, {{0x48, 0x0f, 0x48, 0xe0}, -1}, {{0x48, 0xff, 0xc4}, -1}, {{0x48, 0x83, 0xc4, 8}, -1}, {{0x48, 0xbc, 0, 0, 0, 0, 0, 0, 0, 0}, -1},
        {{0xff, 0x47, 4, 0x8b, 0xbc, 0x24, 0x20, 0, 0, 0}, 10}, {{0xff, 0x47, 4, 0x8b, 0xbc, 0x24, 0xff, 0xff, 0xff, 0x7f}, -1},
        {{0x48, 0x8b, 0x44, 0x24, 8}, -1}, {{0x48, 0x8b, 0x05, 0, 0, 0, 0}, -1}, {{0x48, 0x8b, 0xa3, 0, 0, 0, 0}, -1}, {{0xe9, 0, 0, 0, 0}, -1},
    };
    int right = 0;
    for (auto &row : rows) {
        char why[256] = "";
        int span = dll.tap_span(filled(row.code).data(), 16, why, sizeof why);
        if (span == row.span && (span >= 0 || why[0])) right++;
        else printf("  %02x %02x %02x: %d instead of %d\n", row.code[0], row.code[1], row.code[2], span, row.span);
    }
    check(right == (int)rows.size(), "%d of %zu spans and refusals as the Rust tests state them, each refusal with a reason", right, rows.size());
}

struct Tally { uint64_t tried = 0, taken = 0, spans = 0, pages = 0, patches = 0; };

/* Compares one candidate site: its span, its whole page and its patch. */
static void compare_tap(Dll &dll, const Oracle &rust, const uint8_t *code, Tally &tally) {
    static thread_local uint8_t ours[4096], theirs[4096];
    char why[256];
    int expected = rust.span(code), span = dll.tap_span(code, 16, why, sizeof why);
    tally.tried++;
    if (span != expected) { if (tally.spans++ < 5) printf("  %02x %02x %02x %02x %02x %02x %02x %02x: span %d, Rust %d (%s)\n", code[0], code[1], code[2], code[3], code[4], code[5], code[6], code[7], span, expected, why); return; }
    constexpr uint64_t at = 0x150000000, site = 0x140001234, observer = 0x7ff812345678, tag = 0x1122334455667788;
    if (span < 0) return;
    tally.taken++;
    memset(ours, 0, sizeof ours);
    memset(theirs, 0, sizeof theirs);
    uint32_t count = dll.tap_page(at, observer, tag, site, code, 16, ours, sizeof ours);
    if (count != rust.page(at, observer, tag, site, code, theirs) || (count && memcmp(ours, theirs, sizeof ours))) tally.pages++;
    uint8_t patch[16] = {}, rust_patch[16] = {};
    size_t changed = dll.tap_patch(code, 16, -0x1234567, patch, 16);
    if (changed != rust.patch(code, -0x1234567, rust_patch) || memcmp(patch, rust_patch, changed)) tally.patches++;
}
static void report(const Tally &tally, const char *what) {
    check(tally.spans == 0 && tally.pages == 0 && tally.patches == 0 && tally.taken > 0, "%s: %llu candidates, %llu taken; %llu spans, %llu pages and %llu patches differ from the Rust tap",
          what, tally.tried, tally.taken, tally.spans, tally.pages, tally.patches);
}

/* Bytes that start like something a tap might take: known first bytes, then anything. */
static void compare_random_taps(Dll &dll, const Oracle &rust) {
    static const uint8_t starts[] = {0x01, 0x03, 0x0f, 0x29, 0x2b, 0x31, 0x33, 0x3b, 0x41, 0x44, 0x45, 0x48, 0x49, 0x4c, 0x4d, 0x63, 0x66, 0x80, 0x83, 0x85, 0x88, 0x89, 0x8b, 0x8d, 0x90, 0xb8, 0xba, 0xc6, 0xc7, 0xf3, 0xff, 0x11, 0x44, 0x48, 0x4f, 0x94, 0xb6, 0x05, 0x47, 0x43, 0x24, 0xcc};
    std::mt19937_64 random(1);
    Tally tally;
    for (int i = 0; i < 600000; i++) {
        uint8_t code[16];
        for (auto &byte : code) { uint64_t r = random(); byte = r & 0x300 ? starts[(r & 0xff) % sizeof starts] : (uint8_t)r; }
        compare_tap(dll, rust, code, tally);
    }
    report(tally, "random bytes");
}
static void compare_special_taps(Dll &dll, const Oracle &rust) {
    Tally tally;
    for (auto &site : sites) if (site.kind == Tap) compare_tap(dll, rust, site.at, tally);
    for (int32_t distance : {0, 1000, -1000, 0x7fffffff, INT32_MIN, INT32_MIN + 4, INT32_MIN + 5}) {
        uint8_t end[16] = {0x48, 0x83, 0xc4, 0x30, 0x5f, 0xe9, 0, 0, 0, 0, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc}, store[16] = {0xc7, 0x05, 0, 0, 0, 0, 1, 2, 3, 4};
        memcpy(end + 6, &distance, 4);
        memcpy(store + 2, &distance, 4);
        compare_tap(dll, rust, end, tally);
        compare_tap(dll, rust, store, tally);
    }
    report(tally, "jump tails, stores by distance, stack reloads and function ends");
}

static void compare_game_taps(Dll &dll, const Oracle &rust, const Game &game) {
    Tally tally;
    for (unsigned i = 0; i < game.count; i++) {
        auto &section = game.sections[i];
        if (!(section.Characteristics & IMAGE_SCN_CNT_CODE) || section.SizeOfRawData < 16) continue;
        for (uint32_t at = 0; at + 16 < section.SizeOfRawData; at += 61) compare_tap(dll, rust, game.file + section.PointerToRawData + at, tally);
    }
    report(tally, "every 61st byte of the game's code");
}

/* Every function of the game, up to the end of the bytes an inline hook would replace. */
static void compare_game_functions(Dll &dll, const Game &game) {
    Disassembler llvm;
    if (!llvm.context) { check(false, "LLVM's disassembler isn't on the path"); return; }
    uint64_t instructions = 0, wrong = 0, hookable = 0, functions = 0;
    std::map<std::string, uint64_t> reasons;
    for (size_t i = 0; i < game.function_count; i++) {
        const uint8_t *code = game.at(game.functions[i].BeginAddress);
        if (!code) continue;
        functions++;
        size_t at = 0;
        while (at < 5) {
            char why[256] = "", text[256] = "";
            size_t ours = dll.instruction_len(code + at, 16 - at, why, sizeof why), theirs = llvm.length(code + at, 16 - at, text, sizeof text);
            if (!ours) break;
            instructions++;
            if (ours != theirs && wrong++ < 5) printf("  %02x %02x %02x %02x %02x %02x: %zu bytes, LLVM %zu (%s)\n", code[at], code[at + 1], code[at + 2], code[at + 3], code[at + 4], code[at + 5], ours, theirs, text);
            at += ours;
        }
        uint8_t out[128];
        char why[256] = "";
        if (dll.moved(code, 16, 0x140000000ull + game.functions[i].BeginAddress, 0x138000000, out, sizeof out, why, sizeof why)) hookable++; else reasons[why]++;
    }
    check(wrong == 0 && instructions > 0, "%llu first instructions of the game's %llu functions have the length LLVM gives them", instructions, functions);
    printf("     %llu of %llu functions could take an inline hook; refused:\n", hookable, functions);
    for (auto &[why, count] : reasons) printf("     %6llu %s\n", count, why.c_str());
}

void compare_bytes(Dll &dll, const char *oracle, const char *path) {
    compare_moves(dll);
    compare_stated_spans(dll);
    if (!*oracle) { printf("NOT RUN the bytes of a tap beside those of the Rust collector: no rustc made them\n"); return; }
    Oracle rust(oracle);
    compare_special_taps(dll, rust);
    compare_random_taps(dll, rust);
    Game game(path);
    if (!game.file) { printf("NOT RUN comparisons on the game's own code: no game file given\n"); return; }
    compare_game_functions(dll, game);
    compare_game_taps(dll, rust, game);
}
