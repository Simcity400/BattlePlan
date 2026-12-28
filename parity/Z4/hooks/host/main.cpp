#include "host.h"
#include <cstdarg>
#include <psapi.h>

int failures;
void check(bool ok, const char *format, ...) {
    va_list rest;
    va_start(rest, format);
    printf(ok ? "PASS " : "FAIL ");
    vprintf(format, rest);
    printf("\n");
    va_end(rest);
    if (!ok) failures++;
}

Dll::Dll(const char *path) : module(LoadLibraryA(path)) {
    if (!module) { printf("FAIL the DLL doesn't load: %lu\n", GetLastError()); ExitProcess(2); }
    instruction_len = function<decltype(instruction_len)>("hooks_instruction_len");
    moved = function<decltype(moved)>("hooks_moved");
    tap_span = function<decltype(tap_span)>("hooks_tap_span");
    tap_page = function<decltype(tap_page)>("hooks_tap_page");
    tap_patch = function<decltype(tap_patch)>("hooks_tap_patch");
    open = function<decltype(open)>("hooks_open");
    add = function<decltype(add)>("hooks_add");
    swap = function<decltype(swap)>("hooks_swap");
    close = function<decltype(close)>("hooks_close");
    landing = function<decltype(landing)>("hooks_landing");
    bind = function<decltype(bind)>("hooks_bind");
    last_trap = function<decltype(last_trap)>("blood_cdylib_last_trap");
}

bool Family::add(const Site &site, uint64_t observer, uint64_t tag, Placed *placed) {
    Landing landing{observer, 0, 0, 0, tag, 0};
    if (site.kind != Tap) dll.landing(site.shell, &landing);
    Placed built{};
    char reason[256] = "";
    bool ok = dll.add(handle, site.kind, (uint64_t)site.at, site.at, site.checked, &landing, &built, reason, sizeof reason);
    why = reason;
    if (ok && site.kind != Tap) dll.bind(site.shell, built.callable);
    if (placed) *placed = built;
    return ok;
}

Outcome Family::settle(bool publish) {
    Outcome outcome;
    while ((outcome = swap(publish)) == Busy) YieldProcessor();
    return outcome;
}

static uintptr_t *find_import(HMODULE module, const char *name) {
    auto base = (Bytes)module;
    auto &directory = ((IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew))->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT];
    for (auto library = (IMAGE_IMPORT_DESCRIPTOR *)(base + directory.VirtualAddress); library->Name; library++) {
        auto names = (IMAGE_THUNK_DATA *)(base + library->OriginalFirstThunk);
        auto slots = (IMAGE_THUNK_DATA *)(base + library->FirstThunk);
        for (; names->u1.AddressOfData; names++, slots++)
            if (!IMAGE_SNAP_BY_ORDINAL(names->u1.Ordinal) && !strcmp(((IMAGE_IMPORT_BY_NAME *)(base + names->u1.AddressOfData))->Name, name)) return (uintptr_t *)&slots->u1.Function;
    }
    return nullptr;
}
void *replace_import(HMODULE module, const char *name, void *with) {
    uintptr_t *slot = find_import(module, name);
    if (!slot) { printf("FAIL the DLL doesn't import %s\n", name); ExitProcess(2); }
    DWORD previous;
    VirtualProtect(slot, sizeof *slot, PAGE_READWRITE, &previous);
    void *old = (void *)InterlockedExchange64((LONG64 *)slot, (LONG64)with);
    VirtualProtect(slot, sizeof *slot, previous, &previous);
    return old;
}

int main(int argc, char **argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    if (argc < 3) return 2;
    std::string what = argv[2];
    Dll dll(argv[1]);
    if (what == "bytes") compare_bytes(dll, argv[3], argc > 4 ? argv[4] : "");
    if (what == "kinds") run_every_kind(dll);
    if (what == "throw") throw_through_every_kind(dll);
    if (what == "wide") throw_through_the_wide_entry(dll);
    if (what == "unwind") unwind_every_step(dll);
    if (what == "registers") keep_every_register(dll, !strcmp(argv[3], "generic"));
    if (what == "publish") publish_under_load(dll);
    if (what == "crash") throw_without_unwind_data(dll);
    if (what == "failures") inject_failures(dll);
    if (what == "many") place_many(dll);
    return failures != 0;
}
