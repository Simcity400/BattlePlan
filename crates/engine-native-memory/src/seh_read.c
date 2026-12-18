#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>
#include <xmmintrin.h>
#include <emmintrin.h>

static void rearm_guard_page(uintptr_t address) {
    MEMORY_BASIC_INFORMATION info;
    if (VirtualQuery((const void *)address, &info, sizeof info) == sizeof info &&
        info.State == MEM_COMMIT && (info.Protect & PAGE_GUARD) == 0) {
        DWORD previous;
        VirtualProtect((void *)address, 1, info.Protect | PAGE_GUARD, &previous);
    }
}

static int copy_fault(EXCEPTION_POINTERS *ep, const unsigned char *src,
                      size_t len, const unsigned char *dst) {
    DWORD code = ep->ExceptionRecord->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION &&
        code != EXCEPTION_IN_PAGE_ERROR) {
        return 0;
    }
    if (ep->ExceptionRecord->NumberParameters < 2) {
        return 0;
    }
    uintptr_t address = (uintptr_t)ep->ExceptionRecord->ExceptionInformation[1];
    if (address != (uintptr_t)-1 && address - (uintptr_t)src >= len &&
        address - (uintptr_t)dst >= len) {
        return 0;
    }
    if (code == STATUS_GUARD_PAGE_VIOLATION) {
        rearm_guard_page(address);
    }
    return 1;
}

static __forceinline void copy_other_bytes(unsigned char *dst,
                                          const unsigned char *src, size_t len) {
    if (len >= 16) {
        if (len == 16) {
            _mm_storeu_si128((__m128i *)dst, _mm_loadu_si128((const __m128i *)src));
            return;
        }
        if (len <= 32) {
            __m128i head = _mm_loadu_si128((const __m128i *)src);
            __m128i tail = _mm_loadu_si128((const __m128i *)(src + len - 16));
            _mm_storeu_si128((__m128i *)dst, head);
            _mm_storeu_si128((__m128i *)(dst + len - 16), tail);
            return;
        }
        if (len <= 64) {
            __m128i a = _mm_loadu_si128((const __m128i *)src);
            __m128i b = _mm_loadu_si128((const __m128i *)(src + 16));
            __m128i c = _mm_loadu_si128((const __m128i *)(src + len - 32));
            __m128i d = _mm_loadu_si128((const __m128i *)(src + len - 16));
            _mm_storeu_si128((__m128i *)dst, a);
            _mm_storeu_si128((__m128i *)(dst + 16), b);
            _mm_storeu_si128((__m128i *)(dst + len - 32), c);
            _mm_storeu_si128((__m128i *)(dst + len - 16), d);
            return;
        }
        if (len <= 1024) {
            size_t offset = 0;
            while (offset + 64 < len) {
                __m128i a = _mm_loadu_si128((const __m128i *)(src + offset));
                __m128i b = _mm_loadu_si128((const __m128i *)(src + offset + 16));
                __m128i c = _mm_loadu_si128((const __m128i *)(src + offset + 32));
                __m128i d = _mm_loadu_si128((const __m128i *)(src + offset + 48));
                _mm_storeu_si128((__m128i *)(dst + offset), a);
                _mm_storeu_si128((__m128i *)(dst + offset + 16), b);
                _mm_storeu_si128((__m128i *)(dst + offset + 32), c);
                _mm_storeu_si128((__m128i *)(dst + offset + 48), d);
                offset += 64;
            }
            __m128i a = _mm_loadu_si128((const __m128i *)(src + len - 64));
            __m128i b = _mm_loadu_si128((const __m128i *)(src + len - 48));
            __m128i c = _mm_loadu_si128((const __m128i *)(src + len - 32));
            __m128i d = _mm_loadu_si128((const __m128i *)(src + len - 16));
            _mm_storeu_si128((__m128i *)(dst + len - 64), a);
            _mm_storeu_si128((__m128i *)(dst + len - 48), b);
            _mm_storeu_si128((__m128i *)(dst + len - 32), c);
            _mm_storeu_si128((__m128i *)(dst + len - 16), d);
            return;
        }
        memcpy(dst, src, len);
        return;
    }
    if (len >= 8) {
        uint64_t head, tail;
        memcpy(&head, src, 8);
        memcpy(&tail, src + len - 8, 8);
        memcpy(dst, &head, 8);
        memcpy(dst + len - 8, &tail, 8);
    } else if (len >= 4) {
        uint32_t head, tail;
        memcpy(&head, src, 4);
        memcpy(&tail, src + len - 4, 4);
        memcpy(dst, &head, 4);
        memcpy(dst + len - 4, &tail, 4);
    } else if (len >= 2) {
        uint16_t head, tail;
        memcpy(&head, src, 2);
        memcpy(&tail, src + len - 2, 2);
        memcpy(dst, &head, 2);
        memcpy(dst + len - 2, &tail, 2);
    } else if (len == 1) {
        *dst = *src;
    }
}

int seh_guarded_copy4(unsigned char *dst, const unsigned char *src) {
    __try {
        memcpy(dst, src, 4);
        return 1;
    } __except (copy_fault(GetExceptionInformation(), src, 4, dst)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

uint32_t seh_guarded_read1(const unsigned char *src) {
    __try {
        return 0x100u | (uint32_t)(*src);
    } __except (copy_fault(GetExceptionInformation(), src, 1, src)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

uint32_t seh_guarded_read2(const unsigned char *src) {
    __try {
        uint16_t value;
        memcpy(&value, src, 2);
        return 0x10000u | (uint32_t)value;
    } __except (copy_fault(GetExceptionInformation(), src, 2, src)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

uint64_t seh_guarded_read4(const unsigned char *src) {
    __try {
        uint32_t value;
        memcpy(&value, src, 4);
        return ((uint64_t)1 << 32) | (uint64_t)value;
    } __except (copy_fault(GetExceptionInformation(), src, 4, src)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

static __forceinline void copy_bytes(unsigned char *dst,
                                    const unsigned char *src, size_t len) {
    if (len == 8) {
        memcpy(dst, src, 8);
    } else if (len == 4) {
        memcpy(dst, src, 4);
    } else if (len == 16) {
        _mm_storeu_si128((__m128i *)dst, _mm_loadu_si128((const __m128i *)src));
    } else if (len == 1) {
        *dst = *src;
    } else if (len == 2) {
        memcpy(dst, src, 2);
    } else {
        copy_other_bytes(dst, src, len);
    }
}

int seh_guarded_copy8(unsigned char *dst, const unsigned char *src) {
    __try {
        memcpy(dst, src, 8);
        return 1;
    } __except (copy_fault(GetExceptionInformation(), src, 8, dst)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

int seh_guarded_copy16(unsigned char *dst, const unsigned char *src) {
    __try {
        _mm_storeu_si128((__m128i *)dst, _mm_loadu_si128((const __m128i *)src));
        return 1;
    } __except (copy_fault(GetExceptionInformation(), src, 16, dst)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

int seh_guarded_copy(unsigned char *dst, const unsigned char *src, size_t len) {
    __try {
        copy_other_bytes(dst, src, len);
        return 1;
    } __except (copy_fault(GetExceptionInformation(), src, len, dst)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}

typedef struct {
    uintptr_t address;
    uint32_t destination_offset;
    uint32_t len;
} PlannedRead;

typedef struct {
    uint32_t after_reads;
    uint32_t offset;
    uint32_t len;
    uint32_t expected_offset;
} PlannedControl;

typedef struct {
    uintptr_t address;
    uint32_t after_reads;
    uint32_t len;
} PlannedHint;

static __forceinline int same_control(const unsigned char *a,
                                      const unsigned char *b, size_t len) {
    if (len == 8) return memcmp(a, b, 8) == 0;
    if (len == 4) return memcmp(a, b, 4) == 0;
    if (len == 26) {
        __m128i equal = _mm_cmpeq_epi8(_mm_loadu_si128((const __m128i *)a),
                                       _mm_loadu_si128((const __m128i *)b));
        return _mm_movemask_epi8(equal) == 0xffff &&
               memcmp(a + 16, b + 16, 8) == 0 && memcmp(a + 24, b + 24, 2) == 0;
    }
    if (len == 16 || len == 32 || len == 64) {
        __m128i different = _mm_xor_si128(_mm_loadu_si128((const __m128i *)a),
                                         _mm_loadu_si128((const __m128i *)b));
        if (len >= 32) {
            different = _mm_or_si128(different,
                _mm_xor_si128(_mm_loadu_si128((const __m128i *)(a + 16)),
                              _mm_loadu_si128((const __m128i *)(b + 16))));
        }
        if (len == 64) {
            different = _mm_or_si128(different,
                _mm_xor_si128(_mm_loadu_si128((const __m128i *)(a + 32)),
                              _mm_loadu_si128((const __m128i *)(b + 32))));
            different = _mm_or_si128(different,
                _mm_xor_si128(_mm_loadu_si128((const __m128i *)(a + 48)),
                              _mm_loadu_si128((const __m128i *)(b + 48))));
        }
        return _mm_movemask_epi8(_mm_cmpeq_epi8(different, _mm_setzero_si128())) == 0xffff;
    }
    if (len == 1) return *a == *b;
    return memcmp(a, b, len) == 0;
}

static int plan_copy_fault(EXCEPTION_POINTERS *ep, const PlannedRead *reads,
                           size_t read_count, unsigned char *destination,
                           size_t completed, int active_read) {
    if (!active_read || completed >= read_count) {
        return 0;
    }
    const PlannedRead *read = &reads[completed];
    return copy_fault(ep, (const unsigned char *)read->address, read->len,
                      destination + read->destination_offset);
}

int seh_execute_read_plan(const PlannedRead *reads, size_t read_count,
                         const PlannedControl *controls, size_t control_count,
                         const PlannedHint *hints, size_t hint_count,
                         const unsigned char *expected, unsigned char *destination,
                         size_t *completed_out) {
    volatile size_t completed = 0;
    volatile int active_read = 0;
    size_t control_index = 0;
    size_t hint_index = 0;
    int result = 0;
    __try {
        if (control_count == 0 && hint_count == 0) {
            active_read = 1;
            for (size_t index = 0; index < read_count; ++index) {
                const PlannedRead *read = &reads[index];
                if (read->len != 0) {
                    copy_bytes(destination + read->destination_offset,
                               (const unsigned char *)read->address, read->len);
                }
                completed = index + 1;
            }
            active_read = 0;
        } else {
            for (size_t index = 0;;) {
                while (control_index < control_count &&
                       controls[control_index].after_reads == index) {
                    const PlannedControl *control = &controls[control_index];
                    if (control->len != 0 &&
                        !same_control(destination + control->offset,
                                      expected + control->expected_offset, control->len)) {
                        result = 1;
                        goto plan_finished;
                    }
                    ++control_index;
                }
                while (hint_index < hint_count && hints[hint_index].after_reads == index) {
                    const PlannedHint *hint = &hints[hint_index++];
                    if (hint->len != 0) {
                        _mm_prefetch((const char *)hint->address, _MM_HINT_T0);
                        uintptr_t last = hint->address + hint->len - 1;
                        if ((last >> 6) != (hint->address >> 6)) {
                            _mm_prefetch((const char *)last, _MM_HINT_T0);
                        }
                    }
                }
                if (index == read_count) {
                    break;
                }
                size_t stop = read_count;
                if (control_index < control_count && controls[control_index].after_reads < stop) {
                    stop = controls[control_index].after_reads;
                }
                if (hint_index < hint_count && hints[hint_index].after_reads < stop) {
                    stop = hints[hint_index].after_reads;
                }
                if (stop <= index) {
                    stop = index + 1;
                }
                active_read = 1;
                while (index < stop) {
                    const PlannedRead *read = &reads[index];
                    if (read->len != 0) {
                        copy_bytes(destination + read->destination_offset,
                                   (const unsigned char *)read->address, read->len);
                    }
                    completed = ++index;
                }
                active_read = 0;
            }
        }
    } __except (plan_copy_fault(GetExceptionInformation(), reads, read_count,
                               destination, completed, active_read)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        result = 2;
    }
plan_finished:
    *completed_out = completed;
    return result;
}

typedef struct {
    unsigned char *dst;
    const unsigned char *src;
    size_t len;
} CopySpan;

static int scattered_any_fault(EXCEPTION_POINTERS *ep, const CopySpan *spans,
                               size_t count) {
    DWORD code = ep->ExceptionRecord->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION &&
        code != EXCEPTION_IN_PAGE_ERROR) {
        return 0;
    }
    if (ep->ExceptionRecord->NumberParameters < 2) {
        return 0;
    }
    uintptr_t address = (uintptr_t)ep->ExceptionRecord->ExceptionInformation[1];
    if (address == (uintptr_t)-1) {
        return 1;
    }
    for (size_t index = 0; index < count; ++index) {
        const CopySpan *span = &spans[index];
        if (span->len != 0 &&
            (address - (uintptr_t)span->src < span->len ||
             address - (uintptr_t)span->dst < span->len)) {
            if (code == STATUS_GUARD_PAGE_VIOLATION) {
                rearm_guard_page(address);
            }
            return 1;
        }
    }
    return 0;
}

static __declspec(noinline) size_t
seh_guarded_copy_scattered_slow(const CopySpan *spans, size_t count) {
    volatile size_t completed = 0;
    __try {
        for (size_t index = 0; index < count; ++index) {
            const CopySpan *span = &spans[index];
            if (span->len != 0) {
                copy_bytes(span->dst, span->src, span->len);
            }
            completed = index + 1;
        }
    } __except (completed < count &&
                        copy_fault(GetExceptionInformation(), spans[completed].src,
                                   spans[completed].len, spans[completed].dst)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
    }
    return completed;
}

size_t seh_guarded_copy_scattered(const CopySpan *spans, size_t count) {
    __try {
        for (size_t index = 0; index < count; ++index) {
            const CopySpan *span = &spans[index];
            if (span->len != 0) {
                copy_bytes(span->dst, span->src, span->len);
            }
        }
        return count;
    } __except (scattered_any_fault(GetExceptionInformation(), spans, count)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return seh_guarded_copy_scattered_slow(spans, count);
    }
}

static __forceinline void hint_copy_span(const CopySpan *span) {
    if (span->len != 0) {
        uintptr_t first = (uintptr_t)span->src;
        uintptr_t last = first + span->len - 1;
        _mm_prefetch((const char *)first, _MM_HINT_T0);
        if ((first >> 6) != (last >> 6)) {
            _mm_prefetch((const char *)last, _MM_HINT_T0);
        }
    }
}

size_t seh_guarded_copy_scattered_prefetched(const CopySpan *spans, size_t count) {
    __try {
        size_t hinted = 0;
        while (hinted < 4 && hinted < count) {
            hint_copy_span(&spans[hinted++]);
        }
        for (size_t index = 0; index < count; ++index) {
            if (hinted < count) {
                hint_copy_span(&spans[hinted++]);
            }
            const CopySpan *span = &spans[index];
            if (span->len != 0) {
                copy_bytes(span->dst, span->src, span->len);
            }
        }
        return count;
    } __except (scattered_any_fault(GetExceptionInformation(), spans, count)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return seh_guarded_copy_scattered_slow(spans, count);
    }
}

typedef struct {
    size_t source_offset;
    size_t destination_offset;
    size_t len;
} RecordField;

static __forceinline uintptr_t record_pointer(const uintptr_t *pointers,
                                               uintptr_t base, size_t stride,
                                               size_t row) {
    return pointers != NULL ? pointers[row] : base + row * stride;
}

static __forceinline void hint_record_fields(const uintptr_t *pointers,
                                             uintptr_t base, size_t stride,
                                             size_t row,
                                             const RecordField *fields,
                                             size_t count) {
    if (count == 0) {
        return;
    }
    uintptr_t pointer = record_pointer(pointers, base, stride, row);
    uintptr_t last_line = 0;
    for (size_t index = 0; index < count; ++index) {
        const RecordField *field = &fields[index];
        if (field->len != 0) {
            uintptr_t first = pointer + field->source_offset;
            uintptr_t first_line = first >> 6;
            if (first_line != last_line) {
                _mm_prefetch((const char *)first, _MM_HINT_T0);
                last_line = first_line;
            }
            uintptr_t last = first + field->len - 1;
            uintptr_t end_line = last >> 6;
            if (end_line != last_line) {
                _mm_prefetch((const char *)last, _MM_HINT_T0);
                last_line = end_line;
            }
        }
    }
}

static __forceinline void hint_packed_field(uintptr_t address, size_t len) {
    uintptr_t last = address + len - 1;
    _mm_prefetch((const char *)address, _MM_HINT_T0);
    if (len > 128) {
        _mm_prefetch((const char *)(address + 64), _MM_HINT_T0);
    }
    if ((address >> 6) != (last >> 6)) {
        _mm_prefetch((const char *)last, _MM_HINT_T0);
    }
}

static __forceinline void hint_packed_five_record(uintptr_t pointer,
                                                size_t source0, size_t source1,
                                                size_t source2, size_t source3,
                                                size_t source4) {
    uintptr_t p0 = pointer + source0;
    uintptr_t last_line = p0 >> 6;
    _mm_prefetch((const char *)p0, _MM_HINT_T0);
    uintptr_t e0 = (p0 + 11) >> 6;
    if (e0 != last_line) {
        _mm_prefetch((const char *)(p0 + 11), _MM_HINT_T0);
        last_line = e0;
    }
    uintptr_t p1 = pointer + source1;
    uintptr_t l1 = p1 >> 6;
    if (l1 != last_line) {
        _mm_prefetch((const char *)p1, _MM_HINT_T0);
        last_line = l1;
    }
    uintptr_t e1 = (p1 + 15) >> 6;
    if (e1 != last_line) {
        _mm_prefetch((const char *)(p1 + 15), _MM_HINT_T0);
        last_line = e1;
    }
    uintptr_t p2 = pointer + source2;
    uintptr_t l2 = p2 >> 6;
    if (l2 != last_line) {
        _mm_prefetch((const char *)p2, _MM_HINT_T0);
        last_line = l2;
    }
    uintptr_t e2 = (p2 + 7) >> 6;
    if (e2 != last_line) {
        _mm_prefetch((const char *)(p2 + 7), _MM_HINT_T0);
        last_line = e2;
    }
    uintptr_t p3 = pointer + source3;
    uintptr_t l3 = p3 >> 6;
    if (l3 != last_line) {
        _mm_prefetch((const char *)p3, _MM_HINT_T0);
        last_line = l3;
    }
    uintptr_t e3 = (p3 + 7) >> 6;
    if (e3 != last_line) {
        _mm_prefetch((const char *)(p3 + 7), _MM_HINT_T0);
        last_line = e3;
    }
    uintptr_t p4 = pointer + source4;
    uintptr_t l4 = p4 >> 6;
    if (l4 != last_line) {
        _mm_prefetch((const char *)p4, _MM_HINT_T0);
        last_line = l4;
    }
    uintptr_t e4 = (p4 + 7) >> 6;
    if (e4 != last_line) {
        _mm_prefetch((const char *)(p4 + 7), _MM_HINT_T0);
    }
}

static __forceinline int is_packed_five_layout(const RecordField *fields) {
    return fields[0].len == 12 && fields[0].destination_offset == 0 &&
           fields[1].len == 16 && fields[1].destination_offset == 12 &&
           fields[2].len == 8 && fields[2].destination_offset == 28 &&
           fields[3].len == 8 && fields[3].destination_offset == 36 &&
           fields[4].len == 8 && fields[4].destination_offset == 44;
}

static __forceinline void hint_packed_two_record(uintptr_t pointer,
                                               size_t source0, size_t source1) {
    uintptr_t p0 = pointer + source0;
    uintptr_t last_line = p0 >> 6;
    _mm_prefetch((const char *)p0, _MM_HINT_T0);
    uintptr_t e0 = (p0 + 1) >> 6;
    if (e0 != last_line) {
        _mm_prefetch((const char *)(p0 + 1), _MM_HINT_T0);
        last_line = e0;
    }
    uintptr_t p1 = pointer + source1;
    uintptr_t l1 = p1 >> 6;
    if (l1 != last_line) {
        _mm_prefetch((const char *)p1, _MM_HINT_T0);
        last_line = l1;
    }
    uintptr_t e1 = (p1 + 7) >> 6;
    if (e1 != last_line) {
        _mm_prefetch((const char *)(p1 + 7), _MM_HINT_T0);
    }
}

static __forceinline int is_packed_two_layout(const RecordField *fields) {
    return fields[0].len == 2 && fields[0].destination_offset == 0 &&
           fields[1].len == 8 && fields[1].destination_offset == 8;
}

static int record_copy_fault(EXCEPTION_POINTERS *ep, const uintptr_t *pointers,
                             uintptr_t source_base, size_t source_stride,
                             size_t validated_field_count, const RecordField *fields,
                             size_t field_count, size_t row_stride,
                             unsigned char *destination, size_t completed) {
    if (field_count == 0 || completed >= validated_field_count) {
        return 0;
    }
    size_t row = completed / field_count;
    const RecordField *field = &fields[completed % field_count];
    if (field->len == 0) {
        return 0;
    }
    uintptr_t pointer = record_pointer(pointers, source_base, source_stride, row);
    if (pointer == 0 ||
        field->source_offset > UINTPTR_MAX - pointer) {
        return 0;
    }
    uintptr_t address = pointer + field->source_offset;
    if (field->len > UINTPTR_MAX - address) {
        return 0;
    }
    return copy_fault(ep, (const unsigned char *)address, field->len,
                      destination + row * row_stride + field->destination_offset);
}

static int record_any_fault(EXCEPTION_POINTERS *ep, const uintptr_t *pointers,
                            uintptr_t source_base, size_t source_stride,
                            size_t validated_field_count, const RecordField *fields,
                            size_t field_count, size_t row_stride,
                            unsigned char *destination) {
    DWORD code = ep->ExceptionRecord->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION &&
        code != EXCEPTION_IN_PAGE_ERROR) {
        return 0;
    }
    if (ep->ExceptionRecord->NumberParameters < 2 || field_count == 0) {
        return 0;
    }
    uintptr_t address = (uintptr_t)ep->ExceptionRecord->ExceptionInformation[1];
    if (address == (uintptr_t)-1) {
        return 1;
    }
    size_t index = 0;
    for (size_t row = 0; index < validated_field_count; ++row) {
        size_t remaining = validated_field_count - index;
        size_t row_fields = remaining < field_count ? remaining : field_count;
        uintptr_t pointer = record_pointer(pointers, source_base, source_stride, row);
        uintptr_t row_dst = (uintptr_t)(destination + row * row_stride);
        for (size_t fi = 0; fi < row_fields; ++fi) {
            const RecordField *field = &fields[fi];
            if (field->len != 0) {
                if (pointer != 0 && field->source_offset <= UINTPTR_MAX - pointer) {
                    uintptr_t src = pointer + field->source_offset;
                    if (field->len <= UINTPTR_MAX - src &&
                        address - src < field->len) {
                        if (code == STATUS_GUARD_PAGE_VIOLATION) {
                            rearm_guard_page(address);
                        }
                        return 1;
                    }
                }
                uintptr_t dst = row_dst + field->destination_offset;
                if (address - dst < field->len) {
                    if (code == STATUS_GUARD_PAGE_VIOLATION) {
                        rearm_guard_page(address);
                    }
                    return 1;
                }
            }
            ++index;
        }
    }
    return 0;
}

static __declspec(noinline) size_t
seh_guarded_copy_records_slow(const uintptr_t *pointers,
                              uintptr_t source_base, size_t source_stride,
                              size_t validated_field_count,
                              const RecordField *fields, size_t field_count,
                              size_t row_stride, unsigned char *destination) {
    volatile size_t completed = 0;
    __try {
        size_t index = 0;
        unsigned char *target = destination;
        for (size_t row = 0; index < validated_field_count; ++row) {
            size_t remaining = validated_field_count - index;
            size_t row_fields = remaining < field_count ? remaining : field_count;
            uintptr_t pointer = record_pointer(pointers, source_base, source_stride, row);
            for (size_t field_index = 0; field_index < row_fields; ++field_index) {
                const RecordField *field = &fields[field_index];
                if (field->len != 0) {
                    uintptr_t address = pointer + field->source_offset;
                    copy_bytes(target + field->destination_offset,
                               (const unsigned char *)address, field->len);
                }
                completed = ++index;
            }
            target += row_stride;
        }
    } __except (record_copy_fault(GetExceptionInformation(), pointers, source_base, source_stride, validated_field_count,
                                  fields, field_count, row_stride, destination,
                                  completed)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
    }
    return completed;
}

static __forceinline size_t build_prefetch_offsets(const RecordField *fields,
                                                   size_t field_count,
                                                   size_t *out, size_t cap) {
    size_t count = 0;
    size_t highest = 0;
    for (size_t fi = 0; fi < field_count && count < cap; ++fi) {
        size_t len = fields[fi].len;
        if (len == 0) {
            continue;
        }
        size_t start_line = fields[fi].source_offset & ~(size_t)63;
        size_t end_line = (fields[fi].source_offset + len - 1) & ~(size_t)63;
        for (size_t line = start_line; line <= end_line && count < cap; line += 64) {
            // Most layouts are in source order. Only a backwards step can
            // require searching earlier lines, even after a previous reversal.
            if (count == 0 || line > highest) {
                highest = line;
                out[count++] = line;
            } else if (line < highest) {
                size_t j = 0;
                while (j < count && out[j] != line) {
                    ++j;
                }
                if (j == count) {
                    out[count++] = line;
                }
            }
            if (line > SIZE_MAX - 64) {
                break;
            }
        }
    }
    return count;
}

static __forceinline void hint_precomputed(uintptr_t pointer,
                                           const size_t *offsets,
                                           size_t count) {
    for (size_t i = 0; i < count; ++i) {
        _mm_prefetch((const char *)(pointer + offsets[i]), _MM_HINT_T0);
    }
}

static __forceinline int is_packed_clock_layout(const RecordField *fields) {
    return fields[0].len == 8 && fields[0].destination_offset == 0 &&
           fields[1].len == 4 && fields[1].destination_offset == 8;
}

#define COPY_SINGLE_STRIDED_LOOP(COPY_EXPR)                                     \
    do {                                                                        \
        const unsigned char *src =                                              \
            (const unsigned char *)(source_base + source_offset);               \
        unsigned char *dst = destination;                                       \
        if (source_stride > 256) {                                              \
            size_t hinted = 0;                                                  \
            while (hinted < 16 && hinted < validated_field_count) {             \
                hint_packed_field(                                              \
                    source_base + hinted * source_stride + source_offset, len); \
                ++hinted;                                                       \
            }                                                                   \
            for (size_t index = 0; index < validated_field_count; ++index) {    \
                if (hinted < validated_field_count) {                           \
                    hint_packed_field(                                          \
                        source_base + hinted * source_stride + source_offset,   \
                        len);                                                   \
                    ++hinted;                                                   \
                }                                                               \
                COPY_EXPR;                                                      \
                src += source_stride;                                           \
                dst += row_stride;                                              \
            }                                                                   \
        } else {                                                                \
            for (size_t index = 0; index < validated_field_count; ++index) {    \
                COPY_EXPR;                                                      \
                src += source_stride;                                           \
                dst += row_stride;                                              \
            }                                                                   \
        }                                                                       \
    } while (0)

#define COPY_SINGLE_POINTERS_LOOP(COPY_EXPR)                                    \
    do {                                                                        \
        unsigned char *dst = destination;                                       \
        size_t hinted = 0;                                                      \
        while (hinted < 16 && hinted < validated_field_count) {                 \
            hint_packed_field(pointers[hinted] + source_offset, len);           \
            ++hinted;                                                           \
        }                                                                       \
        for (size_t index = 0; index < validated_field_count; ++index) {        \
            if (hinted < validated_field_count) {                               \
                hint_packed_field(pointers[hinted] + source_offset, len);       \
                ++hinted;                                                       \
            }                                                                   \
            const unsigned char *src =                                          \
                (const unsigned char *)(pointers[index] + source_offset);       \
            COPY_EXPR;                                                          \
            dst += row_stride;                                                  \
        }                                                                       \
    } while (0)

size_t seh_guarded_copy_records(const uintptr_t *__restrict pointers,
                               uintptr_t source_base, size_t source_stride,
                               size_t validated_field_count,
                               const RecordField *__restrict fields, size_t field_count,
                               size_t row_stride, unsigned char *__restrict destination) {
    if (validated_field_count == 0) {
        return 0;
    }
    __try {
        if (field_count == 1 &&
            fields[0].len != 0 && fields[0].destination_offset == 0) {
            const size_t source_offset = fields[0].source_offset;
            const size_t len = fields[0].len;
            if (pointers == NULL) {
                switch (len) {
                case 1:
                    COPY_SINGLE_STRIDED_LOOP(*dst = *src);
                    break;
                case 2:
                    COPY_SINGLE_STRIDED_LOOP(memcpy(dst, src, 2));
                    break;
                case 4:
                    COPY_SINGLE_STRIDED_LOOP(memcpy(dst, src, 4));
                    break;
                case 8:
                    COPY_SINGLE_STRIDED_LOOP(memcpy(dst, src, 8));
                    break;
                case 16:
                    COPY_SINGLE_STRIDED_LOOP(
                        _mm_storeu_si128((__m128i *)dst,
                                         _mm_loadu_si128((const __m128i *)src)));
                    break;
                case 24:
                    COPY_SINGLE_STRIDED_LOOP({
                        __m128i head = _mm_loadu_si128((const __m128i *)src);
                        uint64_t tail;
                        memcpy(&tail, src + 16, 8);
                        _mm_storeu_si128((__m128i *)dst, head);
                        memcpy(dst + 16, &tail, 8);
                    });
                    break;
                case 32:
                    COPY_SINGLE_STRIDED_LOOP({
                        __m128i a = _mm_loadu_si128((const __m128i *)src);
                        __m128i b = _mm_loadu_si128((const __m128i *)(src + 16));
                        _mm_storeu_si128((__m128i *)dst, a);
                        _mm_storeu_si128((__m128i *)(dst + 16), b);
                    });
                    break;
                default:
                    COPY_SINGLE_STRIDED_LOOP(copy_other_bytes(dst, src, len));
                    break;
                }
            } else {
                switch (len) {
                case 1:
                    COPY_SINGLE_POINTERS_LOOP(*dst = *src);
                    break;
                case 2:
                    COPY_SINGLE_POINTERS_LOOP(memcpy(dst, src, 2));
                    break;
                case 4:
                    COPY_SINGLE_POINTERS_LOOP(memcpy(dst, src, 4));
                    break;
                case 8:
                    COPY_SINGLE_POINTERS_LOOP(memcpy(dst, src, 8));
                    break;
                case 16:
                    COPY_SINGLE_POINTERS_LOOP(
                        _mm_storeu_si128((__m128i *)dst,
                                         _mm_loadu_si128((const __m128i *)src)));
                    break;
                case 24:
                    COPY_SINGLE_POINTERS_LOOP({
                        __m128i head = _mm_loadu_si128((const __m128i *)src);
                        uint64_t tail;
                        memcpy(&tail, src + 16, 8);
                        _mm_storeu_si128((__m128i *)dst, head);
                        memcpy(dst + 16, &tail, 8);
                    });
                    break;
                case 32:
                    COPY_SINGLE_POINTERS_LOOP({
                        __m128i a = _mm_loadu_si128((const __m128i *)src);
                        __m128i b = _mm_loadu_si128((const __m128i *)(src + 16));
                        _mm_storeu_si128((__m128i *)dst, a);
                        _mm_storeu_si128((__m128i *)(dst + 16), b);
                    });
                    break;
                default:
                    COPY_SINGLE_POINTERS_LOOP(copy_other_bytes(dst, src, len));
                    break;
                }
            }
        } else if (field_count == 5 &&
                   row_stride == 52 && validated_field_count % 5 == 0 &&
                   is_packed_five_layout(fields)) {
            const size_t source0 = fields[0].source_offset;
            const size_t source1 = fields[1].source_offset;
            const size_t source2 = fields[2].source_offset;
            const size_t source3 = fields[3].source_offset;
            const size_t source4 = fields[4].source_offset;
            const size_t rows = validated_field_count / 5;
            unsigned char *target = destination;
            if (pointers != NULL) {
                size_t hinted = 0;
                while (hinted < 16 && hinted < rows) {
                    hint_packed_five_record(pointers[hinted], source0, source1,
                                            source2, source3, source4);
                    ++hinted;
                }
                for (size_t row = 0; row < rows; ++row) {
                    if (hinted < rows) {
                        hint_packed_five_record(pointers[hinted], source0, source1,
                                                source2, source3, source4);
                        ++hinted;
                    }
                    uintptr_t pointer = pointers[row];
                    memcpy(target, (const unsigned char *)(pointer + source0), 12);
                    memcpy(target + 12, (const unsigned char *)(pointer + source1), 16);
                    memcpy(target + 28, (const unsigned char *)(pointer + source2), 8);
                    memcpy(target + 36, (const unsigned char *)(pointer + source3), 8);
                    memcpy(target + 44, (const unsigned char *)(pointer + source4), 8);
                    target += 52;
                }
            } else {
                const int do_prefetch = source_stride > 256;
                size_t hinted = 0;
                if (do_prefetch) {
                    while (hinted < 16 && hinted < rows) {
                        hint_packed_five_record(source_base + hinted * source_stride,
                                                source0, source1, source2, source3, source4);
                        ++hinted;
                    }
                }
                uintptr_t pointer = source_base;
                for (size_t row = 0; row < rows; ++row) {
                    if (do_prefetch && hinted < rows) {
                        hint_packed_five_record(source_base + hinted * source_stride,
                                                source0, source1, source2, source3, source4);
                        ++hinted;
                    }
                    memcpy(target, (const unsigned char *)(pointer + source0), 12);
                    memcpy(target + 12, (const unsigned char *)(pointer + source1), 16);
                    memcpy(target + 28, (const unsigned char *)(pointer + source2), 8);
                    memcpy(target + 36, (const unsigned char *)(pointer + source3), 8);
                    memcpy(target + 44, (const unsigned char *)(pointer + source4), 8);
                    pointer += source_stride;
                    target += 52;
                }
            }
        } else if (field_count == 2 &&
                   row_stride == 16 && validated_field_count % 2 == 0 &&
                   is_packed_two_layout(fields)) {
            const size_t source0 = fields[0].source_offset;
            const size_t source1 = fields[1].source_offset;
            const size_t rows = validated_field_count / 2;
            unsigned char *target = destination;
            if (pointers != NULL) {
                size_t hinted = 0;
                while (hinted < 16 && hinted < rows) {
                    hint_packed_two_record(pointers[hinted], source0, source1);
                    ++hinted;
                }
                for (size_t row = 0; row < rows; ++row) {
                    if (hinted < rows) {
                        hint_packed_two_record(pointers[hinted], source0, source1);
                        ++hinted;
                    }
                    uintptr_t pointer = pointers[row];
                    memcpy(target, (const unsigned char *)(pointer + source0), 2);
                    memcpy(target + 8, (const unsigned char *)(pointer + source1), 8);
                    target += 16;
                }
            } else {
                const int do_prefetch = source_stride > 256;
                size_t hinted = 0;
                if (do_prefetch) {
                    while (hinted < 16 && hinted < rows) {
                        hint_packed_two_record(source_base + hinted * source_stride,
                                               source0, source1);
                        ++hinted;
                    }
                }
                uintptr_t pointer = source_base;
                for (size_t row = 0; row < rows; ++row) {
                    if (do_prefetch && hinted < rows) {
                        hint_packed_two_record(source_base + hinted * source_stride,
                                               source0, source1);
                        ++hinted;
                    }
                    memcpy(target, (const unsigned char *)(pointer + source0), 2);
                    memcpy(target + 8, (const unsigned char *)(pointer + source1), 8);
                    pointer += source_stride;
                    target += 16;
                }
            }
        } else if (field_count == 2 &&
                   row_stride == 12 && validated_field_count % 2 == 0 &&
                   is_packed_clock_layout(fields) && pointers == NULL) {
            const size_t source0 = fields[0].source_offset;
            const size_t source1 = fields[1].source_offset;
            const size_t rows = validated_field_count / 2;
            const int do_prefetch = source_stride > 256;
            const int same_line = (source0 >> 6) == ((source1 + 3) >> 6);
            size_t hinted = 0;
            if (do_prefetch) {
                while (hinted < 16 && hinted < rows) {
                    uintptr_t p = source_base + hinted * source_stride;
                    _mm_prefetch((const char *)(p + source0), _MM_HINT_T0);
                    if (!same_line) {
                        _mm_prefetch((const char *)(p + source1), _MM_HINT_T0);
                    }
                    ++hinted;
                }
            }
            uintptr_t pointer = source_base;
            unsigned char *target = destination;
            for (size_t row = 0; row < rows; ++row) {
                if (do_prefetch && hinted < rows) {
                    uintptr_t p = source_base + hinted * source_stride;
                    _mm_prefetch((const char *)(p + source0), _MM_HINT_T0);
                    if (!same_line) {
                        _mm_prefetch((const char *)(p + source1), _MM_HINT_T0);
                    }
                    ++hinted;
                }
                memcpy(target, (const unsigned char *)(pointer + source0), 8);
                memcpy(target + 8, (const unsigned char *)(pointer + source1), 4);
                pointer += source_stride;
                target += 12;
            }
        } else {
            const int do_prefetch = pointers != NULL || source_stride > 256;
            size_t pf_offsets[32];
            size_t pf_count = do_prefetch
                ? build_prefetch_offsets(fields, field_count, pf_offsets, 32)
                : 0;
            size_t total_rows = (validated_field_count + field_count - 1) / field_count;
            size_t hinted_rows = 0;
            if (pf_count != 0) {
                while (hinted_rows < 16 && hinted_rows < total_rows) {
                    hint_precomputed(
                        record_pointer(pointers, source_base, source_stride, hinted_rows),
                        pf_offsets, pf_count);
                    ++hinted_rows;
                }
            }
            size_t index = 0;
            unsigned char *target = destination;
            for (size_t row = 0; index < validated_field_count; ++row) {
                if (pf_count != 0 && hinted_rows < total_rows) {
                    hint_precomputed(
                        record_pointer(pointers, source_base, source_stride, hinted_rows),
                        pf_offsets, pf_count);
                    ++hinted_rows;
                }
                size_t remaining = validated_field_count - index;
                size_t row_fields = remaining < field_count ? remaining : field_count;
                uintptr_t pointer = record_pointer(pointers, source_base, source_stride, row);
                for (size_t field_index = 0; field_index < row_fields; ++field_index) {
                    const RecordField *field = &fields[field_index];
                    if (field->len != 0) {
                        copy_bytes(target + field->destination_offset,
                                   (const unsigned char *)(pointer + field->source_offset),
                                   field->len);
                    }
                }
                index += row_fields;
                target += row_stride;
            }
        }
        return validated_field_count;
    } __except (record_any_fault(GetExceptionInformation(), pointers, source_base, source_stride,
                                 validated_field_count, fields, field_count, row_stride,
                                 destination)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return seh_guarded_copy_records_slow(pointers, source_base, source_stride,
                                             validated_field_count, fields, field_count,
                                             row_stride, destination);
    }
}
