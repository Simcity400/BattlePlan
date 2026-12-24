#pragma once
#include <stddef.h>
#include <stdint.h>

enum { CREW_READERS, CREW_WRITERS, CREWS };
typedef uint32_t (*CrewDoor)(uint64_t job);
typedef struct CrewContext { uint64_t words[2]; } CrewContext;
typedef struct CrewRules {
    CrewContext (*context)(void);
    uint32_t (*answer)(uint32_t crew, CrewDoor door, uint64_t job, const CrewContext *context);
    void (*begins)(uint32_t crew), (*ends)(uint32_t crew);
} CrewRules;

void crew_rules(const CrewRules *rules);
uint32_t crew_start(uint32_t crew, uint32_t threads);
uint32_t crew_run(uint32_t crew, CrewDoor door, const uint64_t *jobs, size_t count);
void crew_width(uint32_t crew, uint32_t threads);
void crew_hurry(uint32_t crew, uint32_t on);
uint64_t crew_member(uint32_t crew, uint32_t index);
uint32_t crew_stop(uint32_t crew, uint32_t patience);
