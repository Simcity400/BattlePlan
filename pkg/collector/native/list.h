#pragma once
#include <stddef.h>
#include <stdint.h>

typedef struct List List;
typedef struct ListSpan { uint64_t address; uint32_t start, length; } ListSpan;
enum { LIST_WORDS, LIST_AVX2, LIST_AVX512 };
enum { LIST_LINES, LIST_COMPARED, LIST_DIFFERED, LIST_GONE, LIST_NEW, LIST_CHUNKS_MADE, LIST_DOUBTED, LIST_BYTES, LIST_CHUNKS, LIST_FACTS };

List *list_new(void);
uint32_t list_block(List *list, uint32_t in_turns);
void list_leaves(List *list, uint32_t block);
uint32_t list_begins(List *list);
void list_asks(List *list, const uint32_t *pieces, size_t count);
uint32_t list_opens(List *list);
void list_does(List *list);
uint32_t list_shuts(List *list);
uint32_t list_compares(List *list);
void list_says(const List *list, const uint32_t *blocks, size_t block_count, uint8_t *out, size_t count);
uint32_t list_piece(List *list, uint32_t piece, const ListSpan *was, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length,
    const ListSpan *is, size_t is_count, const uint8_t *is_looks, size_t is_look_count, const uint8_t *is_bytes, size_t is_length);
void list_comes(const ListSpan *was, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length);
enum { LIST_READ_OTHERWISE, LIST_PUT_BACK, LIST_TWO_READINGS, LIST_NO_PLACE };
typedef struct ListDoubt { uint64_t address, found, read; uint32_t piece, why; } ListDoubt;
uint64_t list_places(List *list, ListDoubt *out, size_t count);
void list_joins(List *list);
void list_facts(const List *list, uint64_t *out, size_t count);
uint64_t list_doubts(List *list, const uint32_t *blocks, size_t count);
uint32_t list_inside(const List *list);
void list_closes(List *list);

uint32_t list_help(void);
uint64_t list_helped(void);
uint64_t list_done(void);
void list_calls(void (*helpers)(void));
void list_ends(void);
uint32_t list_way(uint32_t most);
