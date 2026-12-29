#include <stdint.h>
#include <string.h>
#include <windows.h>

static void guard_again(uint64_t at) {
    MEMORY_BASIC_INFORMATION page;
    if (VirtualQuery((const void *)(uintptr_t)at, &page, sizeof page) && page.State == MEM_COMMIT && !(page.Protect & PAGE_GUARD)) {
        DWORD before;
        VirtualProtect((void *)(uintptr_t)at, 1, page.Protect | PAGE_GUARD, &before);
    }
}

static int refused(const EXCEPTION_RECORD *fault, uint64_t from, const void *to, uint64_t length) {
    DWORD code = fault->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION && code != EXCEPTION_IN_PAGE_ERROR) return EXCEPTION_CONTINUE_SEARCH;
    if (fault->NumberParameters < 2) return EXCEPTION_CONTINUE_SEARCH;
    uint64_t at = fault->ExceptionInformation[1];
    if (at != UINT64_MAX && at - from >= length && at - (uint64_t)(uintptr_t)to >= length) return EXCEPTION_CONTINUE_SEARCH;
    if (code == STATUS_GUARD_PAGE_VIOLATION) guard_again(at);
    return EXCEPTION_EXECUTE_HANDLER;
}

#define UNWINDING (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND)
#define GUARDED(name, handler, begin) \
    __asm__(".text\n.globl " #name "\n.def " #name "; .scl 2; .type 32; .endef\n.p2align 4\n.seh_proc " #name "\n" #name ":\n" \
            " subq $40, %rsp\n.seh_stackalloc 40\n.seh_endprologue\n.seh_handler " #handler ", @except\n" \
            " movq %rcx, 48(%rsp)\n movq %rdx, 56(%rsp)\n movq %r8, 64(%rsp)\n" begin "\n movl $1, %eax\n addq $40, %rsp\n retq\n" \
            #name "_over:\n xorl %eax, %eax\n addq $40, %rsp\n retq\n.seh_handlerdata\n.rva " #name "_over\n.text\n.seh_endproc\n");
static EXCEPTION_DISPOSITION over(EXCEPTION_RECORD *fault, void *frame, DISPATCHER_CONTEXT *here) {
    RtlUnwindEx(frame, (void *)(uintptr_t)(here->ImageBase + *(const DWORD *)here->HandlerData), fault, NULL, here->ContextRecord, here->HistoryTable);
    return ExceptionContinueSearch;
}

EXCEPTION_DISPOSITION sys_bytes_stopped(EXCEPTION_RECORD *fault, uint64_t *frame, CONTEXT *at, DISPATCHER_CONTEXT *here) {
    (void)at;
    if (fault->ExceptionFlags & UNWINDING || refused(fault, frame[6], (const void *)(uintptr_t)frame[7], frame[8]) != EXCEPTION_EXECUTE_HANDLER) return ExceptionContinueSearch;
    return over(fault, frame, here);
}
int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length);
GUARDED(sys_read_bytes, sys_bytes_stopped, " movq %rcx, %rax\n movq %rdx, %rcx\n movq %rax, %rdx\n callq memcpy")

int32_t sys_guarded(void (*what)(void *of), void *of, int (*refused)(const EXCEPTION_RECORD *fault, const void *of));
EXCEPTION_DISPOSITION sys_guard_stopped(EXCEPTION_RECORD *fault, uint64_t *frame, CONTEXT *at, DISPATCHER_CONTEXT *here) {
    int (*its)(const EXCEPTION_RECORD *, const void *) = (int (*)(const EXCEPTION_RECORD *, const void *))(uintptr_t)frame[8];
    (void)at;
    if (fault->ExceptionFlags & UNWINDING || its(fault, (const void *)(uintptr_t)frame[7]) != EXCEPTION_EXECUTE_HANDLER) return ExceptionContinueSearch;
    return over(fault, frame, here);
}
GUARDED(sys_guarded, sys_guard_stopped, " movq %rcx, %rax\n movq %rdx, %rcx\n callq *%rax")

EXCEPTION_DISPOSITION sys_word_stopped(EXCEPTION_RECORD *fault, void *frame, CONTEXT *at, DISPATCHER_CONTEXT *here) {
    const DWORD *told = here->HandlerData;
    (void)frame;
    if (fault->ExceptionFlags & UNWINDING || refused(fault, at->Rcx, (const void *)(uintptr_t)at->Rdx, told[1]) != EXCEPTION_EXECUTE_HANDLER) return ExceptionContinueSearch;
    at->Rip = here->ImageBase + told[0];
    return ExceptionContinueExecution;
}
#define WORD(bits, load) \
    int32_t sys_read_##bits(uint64_t from, uint64_t *to); \
    __asm__(".text\n.globl sys_read_" #bits "\n.def sys_read_" #bits "; .scl 2; .type 32; .endef\n.p2align 4\n.seh_proc sys_read_" #bits "\nsys_read_" #bits ":\n.seh_endprologue\n.seh_handler sys_word_stopped, @except\n" \
            load "\n movq %rax, (%rdx)\n movl $1, %eax\n retq\nsys_no_" #bits ":\n xorl %eax, %eax\n retq\n.seh_handlerdata\n.rva sys_no_" #bits "\n.long " #bits " / 8\n.text\n.seh_endproc\n");
WORD(8, " movzbl (%rcx), %eax")
WORD(16, " movzwl (%rcx), %eax")
WORD(32, " movl (%rcx), %eax")
WORD(64, " movq (%rcx), %rax")

uint64_t sys_test_page(uint32_t kind) {
    uint8_t *page = VirtualAlloc(NULL, 8192, MEM_RESERVE, PAGE_NOACCESS);
    if (!page || kind == 0) return (uint64_t)(uintptr_t)page;
    if (!VirtualAlloc(page, 4096, MEM_COMMIT, PAGE_READWRITE)) return 0;
    memset(page, 1, 4096);
    DWORD before;
    if (kind == 2 && !VirtualProtect(page, 4096, PAGE_READWRITE | PAGE_GUARD, &before)) return 0;
    return (uint64_t)(uintptr_t)page;
}
