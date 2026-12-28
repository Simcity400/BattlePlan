#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>

typedef uint32_t (*Entry)(uint64_t);
typedef struct Start { Entry entry, trapped; uint64_t argument; } Start;

static void *run(void *given) {
    Start start = *(Start *)given;
    free(given);
    if (!start.entry(start.argument) && start.trapped) start.trapped(start.argument);
    return NULL;
}

uint64_t sys_thread_start(Entry entry, uint64_t argument, Entry trapped) {
    Start *start = malloc(sizeof *start);
    if (!start) return 0;
    *start = (Start){entry, trapped, argument};
    pthread_attr_t with;
    pthread_t thread = 0;
    int refused = pthread_attr_init(&with);
    if (!refused) {
        refused = pthread_attr_setstacksize(&with, 8 << 20) || pthread_create(&thread, &with, run, start);
        pthread_attr_destroy(&with);
    }
    if (refused) { free(start); return 0; }
    return (uint64_t)thread;
}

void sys_thread_join(uint64_t thread) { pthread_join((pthread_t)thread, NULL); }

uint32_t sys_thread_alone(Entry entry, uint64_t argument) {
    uint64_t thread = sys_thread_start(entry, argument, NULL);
    if (!thread) return 0;
    pthread_detach((pthread_t)thread);
    return 1;
}
