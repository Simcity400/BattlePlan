#include "linux.h"

typedef struct Passing { Call *call; const Rules *rules; const int *returned; } Passing;
static void passed_by(Passing *p) { if (!*p->returned) escaped(p->call, p->rules); }

static uint8_t orders[HOOKS];
static u32 seeing_lines[HOOKS];
static void arrange(Call *call, u64 *answer, u32 order);
static __forceinline void arrives(Call *call, u64 *answer) { if (orders[call->hook]) arrange(call, answer, orders[call->hook]); }
static __forceinline void comes_back(Call *call, u64 *answer) {
    if (orders[call->hook] != RESULT_IN_RAX) return;
    *answer = call->result;
    call->result = (u64)answer;
}

#define ARRIVES u64 answer = 0; arrives(&call, &answer);
#define THROUGH(...) Passing passing __attribute__((cleanup(passed_by))) = {&call, rules, &returned}; __VA_ARGS__
#define COMES_BACK comes_back(&call, &answer);
