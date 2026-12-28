#include <windows.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

static DWORD WINAPI end_it(void *unused) {
    (void)unused;
    Sleep(5000);
    printf("FAIL it hangs\n");
    fflush(stdout);
    TerminateProcess(GetCurrentProcess(), 124);
    return 0;
}
int main(int count, char **words) {
    HMODULE library = count > 1 ? LoadLibraryA(words[1]) : NULL;
    if (!library) return 9;
    if (count == 2) {
        void (*cost)(double *) = (void *)GetProcAddress(library, "cost");
        double ns[3];
        SetProcessAffinityMask(GetCurrentProcess(), 0x5);
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        cost(ns);
        printf("COST a block taken and given back %.1f ns, a call that works under a free lock %.1f ns, one of two threads that want it at once %.1f ns\n", ns[0], ns[1], ns[2]);
        fflush(stdout);
        TerminateProcess(GetCurrentProcess(), 0);
    }
    CreateThread(NULL, 0, end_it, NULL, 0, NULL);
    int (*fall)(uint32_t, uint32_t) = (void *)GetProcAddress(library, "fall");
    int ok = fall((uint32_t)atoi(words[2]), (uint32_t)atoi(words[3]));
    TerminateProcess(GetCurrentProcess(), ok ? 0 : 1);
}
