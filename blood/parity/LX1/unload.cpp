/* Whether a library may leave a program whose threads throw exceptions: four threads throw all the time, and one library that has nothing to
   do with them comes and goes. No collector is in it.   unload.exe LIBRARY TIMES PAUSE_US  (the pause between two exceptions of a thread) */
#include <windows.h>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <thread>
#include <vector>

static std::atomic<unsigned long long> thrown;
static std::atomic<int> turns;
static __declspec(noinline) void deep(int n) { if (!n) throw 5; deep(n - 1); thrown += n < 0; }
static LONG WINAPI crashed(EXCEPTION_POINTERS *what) {
    printf("CRASHED with %lx in turn %d, after %llu exceptions\n", what->ExceptionRecord->ExceptionCode, turns.load(), thrown.load());
    fflush(stdout);
    TerminateProcess(GetCurrentProcess(), 125);
    return EXCEPTION_CONTINUE_SEARCH;
}
int main(int argc, char **argv) {
    if (argc < 4) return 2;
    SetUnhandledExceptionFilter(crashed);
    int times = atoi(argv[2]), pause = atoi(argv[3]);
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    std::vector<std::thread> threads;
    for (int t = 0; t < 4; t++) threads.emplace_back([=] {
        for (;;) {
            try { deep(5); } catch (int) { thrown++; }
            LARGE_INTEGER from, now;
            QueryPerformanceCounter(&from);
            do { QueryPerformanceCounter(&now); if (pause > 1000) Sleep(1); } while ((now.QuadPart - from.QuadPart) * 1000000 / second.QuadPart < pause);
        }
    });
    Sleep(100);
    ULONGLONG since = GetTickCount64();
    for (; turns < times; turns++) {
        HMODULE module = LoadLibraryA(argv[1]);
        if (!module || !FreeLibrary(module)) { printf("the library can't be loaded: %lu\n", GetLastError()); return 3; }
    }
    ULONGLONG took = GetTickCount64() - since;
    printf("came and went %d times without harm, beside %llu exceptions, %.0f a second\n", times, thrown.load(), 1000. * (double)thrown.load() / (double)(took + 100));
    fflush(stdout);
    TerminateProcess(GetCurrentProcess(), 0);
}
