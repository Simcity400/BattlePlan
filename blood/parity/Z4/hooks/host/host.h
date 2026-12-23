#pragma once
#include <windows.h>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>
#include "../dll/native/probe.h"

using Bytes = uint8_t *;
enum Kind : uint32_t { Inline, CountedInline, PushFrame, Call, CountedCall, IndirectCall, Tap };
enum Outcome : uint32_t { Busy, Done, NoRoom, ForeignBytes, Failed, RolledBack, Trapped };
struct Placed { uint64_t callable, page, bridge; };

/* Everything the DLL offers. */
struct Dll {
    HMODULE module;
    uint64_t (*instruction_len)(const uint8_t *, size_t, char *, size_t);
    uint64_t (*moved)(const uint8_t *, size_t, uint64_t site, uint64_t to, Bytes out, size_t, char *, size_t);
    int32_t (*tap_span)(const uint8_t *, size_t, char *, size_t);
    uint32_t (*tap_page)(uint64_t at, uint64_t observer, uint64_t tag, uint64_t site, const uint8_t *, size_t, Bytes, size_t);
    uint64_t (*tap_patch)(const uint8_t *, size_t, int32_t distance, Bytes, size_t);
    uint64_t (*open)();
    bool (*add)(uint64_t family, uint32_t kind, uint64_t site, const uint8_t *, size_t, const Landing *, Placed *, char *, size_t);
    uint32_t (*swap)(uint64_t family, uint32_t change, uint32_t *windows_error);
    uint64_t (*close)(uint64_t family);
    void (*landing)(int shell, Landing *);
    void (*bind)(int shell, uint64_t original);
    int (*last_trap)();
    explicit Dll(const char *path);
    template <class F> F function(const char *name) const {
        auto f = reinterpret_cast<F>(GetProcAddress(module, name));
        if (!f) { printf("FAIL the DLL has no %s\n", name); ExitProcess(2); }
        return f;
    }
    uint64_t address(const char *name) const { return (uint64_t)function<void *>(name); }
};

/* One hookable place in the "game" and how to reach it. */
struct Site {
    const char *name;
    Kind kind;
    int shell;
    Bytes at;
    void (*enter)(Probe *);
    size_t checked = 16;
    /* A function the patch covers whole. It calls nothing, so nothing can be thrown through it. */
    bool whole = false;
    bool has_body() const { return kind != Tap && !whole; }
};
extern const std::vector<Site> sites;
const Site &named_site(const char *name);
/* Something for the sites that work on an object. */
struct Object { uint32_t words[32]; };

/* A family of hooks, restored when it goes. */
struct Family {
    Dll &dll;
    uint64_t handle;
    uint32_t windows_error = 0;
    std::string why;
    explicit Family(Dll &dll) : dll(dll), handle(dll.open()) {}
    bool add(const Site &site, uint64_t observer, uint64_t tag, Placed *placed = nullptr);
    Outcome swap(bool publish, bool rehearse_trap = false) { return (Outcome)dll.swap(handle, publish + rehearse_trap, &windows_error); }
    /* Tries again while a thread is in the way. */
    Outcome settle(bool publish);
    uint64_t close() { return dll.close(handle); }
};

void check(bool ok, const char *format, ...);
extern int failures;
void prepare(Probe &probe, const Site &site, Object &object);
/* Whether a whole function's one store arrived. */
bool has_stored(const Site &site, const Probe &probe);

void compare_bytes(Dll &dll, const char *oracle, const char *game);
void run_every_kind(Dll &dll);
void throw_through_every_kind(Dll &dll);
void throw_through_the_wide_entry(Dll &dll);
void throw_without_unwind_data(Dll &dll);
void unwind_every_step(Dll &dll);
void keep_every_register(Dll &dll, bool old_cpu);
void publish_under_load(Dll &dll);
void inject_failures(Dll &dll);

/* Replaces one import of the DLL and puts it back. Answers the old function. */
void *replace_import(HMODULE module, const char *name, void *with);
template <class F> struct Import {
    HMODULE module;
    const char *name;
    F original;
    Import(Dll &dll, const char *name, F with) : module(dll.module), name(name), original((F)replace_import(module, name, (void *)with)) {}
    ~Import() { replace_import(module, name, (void *)original); }
};
