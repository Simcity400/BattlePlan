#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#include "src/webp/mux_types.h"

extern FILE* answers;
extern int pictures_encoded;

void stop(const char* why);
uint8_t* whole_file(const char* path, size_t* size);
char* next_word(char** text, char end);
int make(const char* options, const char* path, WebPData* file, char why[120]);

int blocks(const char* path, const char* target);
int trace(int argc, char** argv);
