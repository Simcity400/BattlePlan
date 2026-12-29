#include "linux.h"
#include "../../../pkg/collector/native/crew.h"

static u32 helps(u32 crew, void *function, void *of, const char *what) {
    u32 before = sys_reads_are_caught(crew == CREW_READERS && core_reads_are_on());
    u32 answer = core_answer(function, of, what);
    sys_reads_are_caught(before);
    return answer;
}
static u32 tries(u32 crew, void *function, void *of, const char *what) {
    u32 before = sys_reads_are_caught(crew == CREW_READERS && core_reads_are_on());
    u32 answer = core_try(function, of, what);
    sys_reads_are_caught(before);
    return answer;
}
static u64 handle_of_member(u32 crew, u32 index) { return (u64)system_pthread(crew_member(crew, index)); }
#define crew_member handle_of_member
#define core_answer(function, of, what) helps(crew, (void *)(function), of, what)
#define core_try(function, of, what) tries(crew, (void *)(function), of, what)
#include "../../collector/native/crews.c"

void hooks_ours_begins(void) {}
void hooks_ours_ends(void) {}
