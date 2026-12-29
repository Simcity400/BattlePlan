#pragma once
#include <stddef.h>
#include <stdint.h>

/// One list for the lines of all pictures: each line of 64 bytes stands in it once, in the order of the addresses, with our copy of the words that somebody looked at and with the pieces that rest on them.
///
/// It lies in chunks of some 200 lines. A chunk is never changed while anybody may look at it: what an hour brings that is new makes the chunks anew that it falls into, and a new table that names all of them. The old ones stay until
/// nobody is left in a pass that could see them. Only the kept words are brought up to date where they lie: whoever still compares them then leaves his answer in a pass that nobody asks any more.
///
///     list_begins(list); list_asks(..); list_compares(list)          // the gate is shut and every writer is out; whoever stands at the gate calls list_help()
///     list_says(list, blocks, ..)                                    // for each piece SAME, COPIED or LOOKED
///     list_piece(list, piece, .. as it was, .. as it is) for each piece that was read anew; list_joins(list)       // the gate is open
///
/// An hour that was begun and never joined is lost: the list then holds nothing, and every piece is LOOKED until it is told again. The same goes for a list whose blocks have all left: nothing of it is compared.
///
/// A helper compares and does nothing else: he leaves a bit for each line that differs, in the pass that he came into. A job that he hasn't ended when the reader is through is done again by the reader, who waits for nobody.
typedef struct List List;
typedef struct ListSpan { uint64_t address; uint32_t start, length; } ListSpan;
enum { LIST_WORDS, LIST_AVX2, LIST_AVX512 };
enum { LIST_LINES, LIST_COMPARED, LIST_DIFFERED, LIST_GONE, LIST_NEW, LIST_CHUNKS_MADE, LIST_DOUBTED, LIST_BYTES, LIST_CHUNKS, LIST_FACTS };

List *list_new(void);
/// 64 pieces that follow each other, or UINT32_MAX without memory. `in_turns`: each of them is compared only in the hours that ask for it.
uint32_t list_block(List *list, uint32_t in_turns);
void list_leaves(List *list, uint32_t block);
uint32_t list_begins(List *list);
void list_asks(List *list, const uint32_t *pieces, size_t count);
/// The comparison in three steps, for whoever has a thread to help him: opened, it may be done by one list_does and any number of list_help at once, on whatever threads, and list_shuts comes when all of them are back. Answers how many jobs there are.
uint32_t list_opens(List *list);
void list_does(List *list);
/// 0: there was no memory, and nothing is known of any piece.
uint32_t list_shuts(List *list);
/// All three on this thread.
uint32_t list_compares(List *list);
void list_says(const List *list, const uint32_t *blocks, size_t block_count, uint8_t *out, size_t count);
/// Answers whether the piece has the same places, each looked at as before. `is_bytes` stay where they are until list_joins; the others are nobody's behind the call.
uint32_t list_piece(List *list, uint32_t piece, const ListSpan *was, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length,
    const ListSpan *is, size_t is_count, const uint8_t *is_looks, size_t is_look_count, const uint8_t *is_bytes, size_t is_length);
/// Fetches what a list_piece to come is given as `was`.
void list_comes(const ListSpan *was, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length);
/// Where somebody wrote while the gate was shut: the eight bytes with the first that differs, as the hour before had them (LIST_PUT_BACK: as the pass found them; LIST_TWO_READINGS: as another piece was read with them), and as the piece was read with.
enum { LIST_READ_OTHERWISE, LIST_PUT_BACK, LIST_TWO_READINGS, LIST_NO_PLACE };
typedef struct ListDoubt { uint64_t address, found, read; uint32_t piece, why; } ListDoubt;
/// Those since it was asked last. Answers how many there are, and lets them go once `out` has room for all.
uint64_t list_places(List *list, ListDoubt *out, size_t count);
void list_joins(List *list);
void list_facts(const List *list, uint64_t *out, size_t count);
/// How many pieces of these blocks were read with other bytes than the pass had found, since it was asked last. `list_facts` has all of them since the beginning.
uint64_t list_doubts(List *list, const uint32_t *blocks, size_t count);
/// In how many passes somebody still is who lost his processor there.
uint32_t list_inside(const List *list);
void list_closes(List *list);

uint32_t list_help(void);
uint64_t list_helped(void);
/// Counts the jobs that are done, by whomever: as long as it goes up, the pass gets on.
uint64_t list_done(void);
void list_calls(void (*helpers)(void));
void list_ends(void);
/// The dearest comparison that may be used, whatever the processor has. Answers what it will be.
uint32_t list_way(uint32_t most);
