#include "linux.h"
#include "../../collector/native/word.c"

void core_word_anew(void) {
    word = (Word){0};
    written = 0;
    atomic_store(&began, 0);
    atomic_store(&over_at, 0);
    atomic_store(&took, 0);
    atomic_store(&at_work, 0);
    atomic_store(&loads_at, 0);
}
