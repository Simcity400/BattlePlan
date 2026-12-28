#include "linux.h"
#include "../../collector/native/progress.c"

void core_progress_anew(void) {
    atomic_store(&has_panicked, 0);
    atomic_store(&witnessed, 0);
    atomic_store(&telling, 0);
    prepared_bytes = 0;
    session = process_start = 0;
}
