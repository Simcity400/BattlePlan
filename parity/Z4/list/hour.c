// hour.c, a part of list.c: the pictures of a recorded hour as the pass was lent them, at the same places within their regions of 2 MB; what differed in that hour is made to differ here.
static Picture pics[128];
static u8 *was_seen[128], *how[128];
static u32 pic_count, all_blocks[1 << 12], block_count;
#define EACH_READ(p, i, s) for (u32 p = 0; p < pic_count; p++) for (u32 i = 0; i < pics[p].piece_count; i++) for (u32 s = pics[p].first[i]; s < pics[p].first[i] + pics[p].count[i]; s++)
static int loads(const char *path) {
    static u64 regions[1 << 17];
    u32 region_count = 0, head[4];
    u64 last = 0;
    FILE *f = fopen(path, "rb");
    if (!f || fread(head, 4, 4, f) != 4 || !head[3] || head[1] > 128) return 0;
    pic_count = head[1];
    for (u32 p = 0; p < pic_count; p++) {
        u64 counts[4];
        Picture *one = &pics[p];
        fread(counts, 8, 4, f);
        u32 (*of)[4] = malloc(16 * counts[1] + 1);
        fread(of, 16, counts[1], f);
        was_seen[p] = malloc(counts[1] + 1); fread(was_seen[p], 1, counts[1], f);
        one->spans = malloc(sizeof(ListSpan) * counts[0] + 1); fread(one->spans, sizeof(ListSpan), counts[0], f);
        one->looks = malloc(counts[0] + 1); fread(one->looks, 1, counts[0], f);
        how[p] = malloc(counts[0] + 1); fread(how[p], 1, counts[0], f);
        one->first = malloc(4 * counts[1] + 4); one->count = malloc(4 * counts[1] + 4); one->from = malloc(4 * counts[1] + 4); one->length = malloc(4 * counts[1] + 4);
        for (u32 i = 0; i < counts[1]; i++) { // what wasn't asked for in this hour is left out
            if (!was_seen[p][i]) continue;
            u32 bytes = 0, k = one->piece_count++;
            one->first[k] = of[i][0]; one->count[k] = of[i][1]; one->from[k] = one->byte_count;
            for (u32 s = of[i][0]; s < of[i][0] + of[i][1]; s++) {
                one->spans[s].start = bytes;
                bytes += one->spans[s].length;
                for (u64 r = one->spans[s].address >> 21; one->spans[s].length && r <= (one->spans[s].address + one->spans[s].length - 1) >> 21; r++) {
                    u32 n = 0;
                    if (r == last) continue;
                    last = r;
                    while (n < region_count && regions[n] != r) n++;
                    if (n == region_count) regions[region_count++] = r;
                }
            }
            one->length[k] = bytes;
            one->byte_count += bytes;
        }
        one->bytes = malloc(one->byte_count + 1);
    }
    fclose(f);
    qsort(regions, region_count, 8, by_number);
    u8 *at = VirtualAlloc(NULL, ((u64)region_count + 1) << 21, 0x2000, 4), *there = calloc((u64)region_count + 1, 512);
    at = (u8 *)(((u64)at + (1 << 21) - 1) >> 21 << 21);
    EACH_READ(p, i, s) {
        ListSpan *one = &pics[p].spans[s];
        u32 low = 0, high = region_count;
        while (high - low > 1) { u32 m = (low + high) / 2; if (regions[m] <= one->address >> 21) low = m; else high = m; }
        one->address = (u64)at + ((u64)low << 21) + (one->address & ((1 << 21) - 1));
        for (u64 page = one->address >> 12; one->length && page <= (one->address + one->length - 1) >> 12; page++) {
            u64 n = page - ((u64)at >> 12);
            if (there[n]) continue;
            there[n] = 1;
            VirtualAlloc((void *)(page << 12), 4096, 0x1000, 4);
            for (int w = 0; w < 512; w++) ((u64 *)(page << 12))[w] = roll();
        }
    }
    EACH_READ(p, i, s) if (pics[p].looks[s] == 2) memset((void *)pics[p].spans[s].address, 0, pics[p].spans[s].length);
    EACH_READ(p, i, s) memcpy(pics[p].bytes + pics[p].from[i] + pics[p].spans[s].start, (void *)pics[p].spans[s].address, pics[p].spans[s].length);
    return 1;
}
static int by(const void *a, const void *b) { double x = *(double *)a, y = *(double *)b; return (x > y) - (x < y); }
static void flushes_ours(const List *l);
static int hour_of(char **argv, int argc) {
    enum { ROUNDS = 4000, DIFFERS = 3 };
    static double compared[ROUNDS], kept_up[ROUNDS];
    static u64 flips[1 << 20];
    u32 flip_count = 0, rounds = 0, n = 0, helpers = argc > 5 ? atoi(argv[5]) : 0;
    if (!loads(argv[2])) return puts("no such hour"), 2;
    List *l = list_new();
    double t = now_us();
    for (u32 p = 0; p < pic_count; p++) for (u32 i = 0; i < pics[p].piece_count; i++) {
        if (i % OF_A_BLOCK == 0) all_blocks[block_count++] = list_block(l, 0);
        const Picture *one = &pics[p];
        list_piece(l, all_blocks[block_count - 1] * OF_A_BLOCK + i % OF_A_BLOCK, NULL, 0, NULL, 0, NULL, 0, one->spans + one->first[i], one->count[i], one->looks + one->first[i], one->count[i], one->bytes + one->from[i], one->length[i]);
    }
    list_joins(l);
    double made = now_us() - t;
    extern void list_shows(const List *);
    list_shows(l);
    u32 way = list_way(atoi(argv[3]));
    EACH_READ(p, i, s) if (how[p][s] == DIFFERS && pics[p].looks[s] != 2 && pics[p].spans[s].length && flip_count < 1 << 20) flips[flip_count++] = pics[p].spans[s].address;
    qsort(flips, flip_count, 8, by_number);
    for (u32 i = 0; i < flip_count; i++) if (!n || flips[n - 1] != flips[i]) flips[n++] = flips[i];
    for (u32 i = 0; i < helpers; i++) CreateThread(NULL, 0, helper, NULL, 0, NULL);
    if (helpers) list_calls(call_all);
    list_begins(l); list_compares(l); list_joins(l);
    u64 facts[LIST_FACTS];
    // The upkeep of an hour in which so many pieces are read anew, each with a place that it didn't have.
    enum { ANEW = 380, HOURS = 60 };
    static double told[HOURS], joined[HOURS];
    u64 entries = 0, chunks = 0;
    for (u32 hour = 0; hour < HOURS; hour++) {
        flushes_ours(l);
        double told_in = 0;
        list_begins(l); list_compares(l);
        for (u32 k = 0; k < ANEW; k++) {
            u32 p = (u32)(roll() % pic_count);
            if (!pics[p].piece_count) continue;
            u32 i = (u32)(roll() % pics[p].piece_count), first_block = 0;
            for (u32 q = 0; q < p; q++) first_block += (pics[q].piece_count + OF_A_BLOCK - 1) / OF_A_BLOCK;
            const Picture *one = &pics[p];
            u32 count = one->count[i], number = all_blocks[first_block + i / OF_A_BLOCK] * OF_A_BLOCK + i % OF_A_BLOCK;
            static u32 last_hour[1 << 17]; // each piece once in an hour, and not the few that are as large as a picture
            if (!count || count > 400 || last_hour[number] == hour + 1) continue;
            last_hour[number] = hour + 1;
            ListSpan *spans = one->spans + one->first[i], *was = malloc(count * sizeof *was);
            memcpy(was, spans, count * sizeof *was);
            u8 *was_bytes = malloc(one->length[i] + 1);
            memcpy(was_bytes, one->bytes + one->from[i], one->length[i]);
            u32 which = (u32)(roll() % count);
            if (one->looks[one->first[i] + which] == 2) { free(was); continue; }
            spans[which].address ^= 1 << 7;
            if ((spans[which].address & 4095) + spans[which].length > 4096 || !reads(one->bytes + one->from[i] + spans[which].start, spans[which].address, spans[which].length)) { spans[which] = was[which]; free(was); continue; }
            double a = now_us();
            list_piece(l, number, was, count, one->looks + one->first[i], count, was_bytes, one->length[i], spans, count, one->looks + one->first[i], count, one->bytes + one->from[i], one->length[i]);
            told_in += now_us() - a;
            free(was_bytes);
            free(was);
        }
        double a = now_us();
        list_joins(l);
        joined[hour] = now_us() - a;
        told[hour] = told_in;
        list_facts(l, facts, LIST_FACTS);
        entries += facts[LIST_NEW]; chunks += facts[LIST_CHUNKS_MADE];
    }
    list_shows(l);
    qsort(told, HOURS, 8, by);
    qsort(joined, HOURS, 8, by);
    printf("upkeep of %u pieces read anew: %llu entries, %llu chunks made anew; told in %.0f us, joined in %.0f us (the middle), %.0f and %.0f at nine in ten; doubted %llu, %.1f MB\n", ANEW, entries / HOURS, chunks / HOURS, told[HOURS / 2], joined[HOURS / 2], told[HOURS * 9 / 10], joined[HOURS * 9 / 10], facts[LIST_DOUBTED], facts[LIST_BYTES] / 1e6);
    for (double began = now_us(); rounds < ROUNDS && now_us() - began < atof(argv[4]) * 1e6; rounds++) {
        for (u32 i = 0; i < n; i++) *(u8 *)flips[i] ^= 1;
        flushes_ours(l);
        EACH_READ(p, i, s) for (u64 at = pics[p].spans[s].address & ~63ull; at < pics[p].spans[s].address + pics[p].spans[s].length; at += 64) _mm_clflush((void *)at);
        _mm_mfence();
        double a = now_us();
        list_begins(l); list_compares(l);
        double b = now_us();
        list_facts(l, facts, LIST_FACTS);
        compared[rounds] = b - a;
        list_joins(l);
        kept_up[rounds] = now_us() - b;
        Sleep(1);
    }
    qsort(compared, rounds, 8, by);
    qsort(kept_up, rounds, 8, by);
    printf("%s, %u helpers: %llu lines in %llu chunks, %.1f MB, made in %.1f ms; %llu differ; compared %5.0f us the best, %5.0f the middle, %5.0f nine tenths of %u\n",
        way == LIST_AVX512 ? "avx512" : way ? "avx2" : "words", helpers, facts[LIST_COMPARED], facts[LIST_CHUNKS], facts[LIST_BYTES] / 1e6, made / 1e3, facts[LIST_DIFFERED], compared[0], compared[rounds / 2], compared[rounds * 9 / 10], rounds);
    return 0;
}
static void flushes_ours(const List *l) { extern void list_flushes(const List *); list_flushes(l); }
