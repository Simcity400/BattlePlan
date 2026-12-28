#include "clock.h"
#include <stdlib.h>
#include <windows.h>

uint64_t x8_thread_cycles(void) {
  ULONG64 cycles = 0;
  QueryThreadCycleTime(GetCurrentThread(), &cycles);
  return cycles;
}

uint64_t x8_process_cycles(void) {
  ULONG64 cycles = 0;
  QueryProcessCycleTime(GetCurrentProcess(), &cycles);
  return cycles;
}

uint64_t x8_nanoseconds(void) {
  const uint64_t second = 1000000000;
  LARGE_INTEGER now, frequency;
  QueryPerformanceCounter(&now);
  QueryPerformanceFrequency(&frequency);
  return (uint64_t)(now.QuadPart / frequency.QuadPart) * second +
         (uint64_t)(now.QuadPart % frequency.QuadPart) * second / frequency.QuadPart;
}

void x8_waste(uint64_t begun, uint32_t thousandths) {
  if (!thousandths) return;
  const uint64_t end = x8_thread_cycles() + (x8_thread_cycles() - begun) * thousandths / 1000;
  while (x8_thread_cycles() < end) {
  }
}

uint32_t x8_keep_to_cores(uint32_t cores) {
  DWORD_PTR allowed = 0, there = 0, chosen = 0;
  DWORD size = 0;
  uint32_t threads = 0;
  GetProcessAffinityMask(GetCurrentProcess(), &allowed, &there);
  if (cores) {
    GetLogicalProcessorInformation(NULL, &size);
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION* all = malloc(size);
    if (!all || !GetLogicalProcessorInformation(all, &size)) return 0;
    for (DWORD i = 0; i < size / sizeof *all && cores; i++) {
      if (all[i].Relationship != RelationProcessorCore || (all[i].ProcessorMask & allowed) != all[i].ProcessorMask) continue;
      chosen |= all[i].ProcessorMask;
      cores--;
    }
    free(all);
    if (cores || !SetProcessAffinityMask(GetCurrentProcess(), chosen)) return 0;
    allowed = chosen;
  }
  for (; allowed; allowed &= allowed - 1) threads++;
  return threads;
}

static uint64_t whole(FILETIME time) { return (uint64_t)time.dwHighDateTime << 32 | time.dwLowDateTime; }

void x8_processor_time(uint64_t idle_all_own[3]) {
  FILETIME idle, kernel, user, begun, ended;
  GetSystemTimes(&idle, &kernel, &user);
  idle_all_own[0] = whole(idle);
  idle_all_own[1] = whole(kernel) + whole(user);
  GetProcessTimes(GetCurrentProcess(), &begun, &ended, &kernel, &user);
  idle_all_own[2] = whole(kernel) + whole(user);
}
