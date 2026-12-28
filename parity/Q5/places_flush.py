"""Proves sys_place_rename_new and sys_place_sync_name flush their folders after rename and report flush refusals.

Runs directly against pkg/sys/native/{windows,linux}/places.c with wrapped rename and flush calls so that removing
any folder flush fails the test immediately.
"""
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]

LINUX_TEST = r"""
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

extern uint64_t sys_place_rename_new(const uint8_t *from, size_t from_length, const uint8_t *to, size_t to_length);
extern uint64_t sys_place_sync_name(const uint8_t *path, size_t length);

extern int __real_fsync(int fd);
extern int __real_renameat2(int olddirfd, const char *oldpath, int newdirfd, const char *newpath, unsigned int flags);

static ino_t ino_from = 0, ino_to = 0, refuse_ino = 0;
static int renamed = 0, flushed_to_after = 0, flushed_from_after = 0;

int __wrap_renameat2(int olddirfd, const char *oldpath, int newdirfd, const char *newpath, unsigned int flags) {
    int rc = __real_renameat2(olddirfd, oldpath, newdirfd, newpath, flags);
    if (rc == 0) {
        renamed = 1;
        flushed_to_after = 0;
        flushed_from_after = 0;
    }
    return rc;
}

int __wrap_fsync(int fd) {
    struct stat st;
    if (fstat(fd, &st) == 0 && S_ISDIR(st.st_mode)) {
        if (refuse_ino && st.st_ino == refuse_ino) {
            errno = EIO;
            return -1;
        }
        if (st.st_ino == ino_to) flushed_to_after = 1;
        if (renamed && st.st_ino == ino_from) flushed_from_after = 1;
    }
    return __real_fsync(fd);
}

static void write_file(const char *path) {
    int fd = open(path, O_CREAT | O_WRONLY | O_TRUNC, 0644);
    if (fd < 0) { perror(path); exit(2); }
    if (write(fd, "ok", 2) != 2) { perror("write"); exit(2); }
    close(fd);
}

int main(void) {
    char root[] = "/tmp/places-flush-XXXXXX";
    if (!mkdtemp(root)) { perror("mkdtemp"); return 2; }
    char dir_a[256], dir_b[256], a1[300], b1[300], a2[300], b2[300], a3[300], b3[300];
    snprintf(dir_a, sizeof dir_a, "%s/a", root);
    snprintf(dir_b, sizeof dir_b, "%s/b", root);
    if (mkdir(dir_a, 0755) != 0 || mkdir(dir_b, 0755) != 0) { perror("mkdir"); return 2; }
    struct stat sa, sb;
    if (stat(dir_a, &sa) != 0 || stat(dir_b, &sb) != 0) { perror("stat"); return 2; }
    ino_from = sa.st_ino;
    ino_to = sb.st_ino;

    snprintf(a1, sizeof a1, "%s/f1", dir_a);
    snprintf(b1, sizeof b1, "%s/f1", dir_b);
    write_file(a1);
    renamed = 0; flushed_to_after = 0; flushed_from_after = 0; refuse_ino = 0;
    uint64_t r1 = sys_place_rename_new((const uint8_t *)a1, strlen(a1), (const uint8_t *)b1, strlen(b1));
    if (r1 != 0 || !renamed || !flushed_to_after || !flushed_from_after) {
        fprintf(stderr, "FAIL rename_new flush: r1=0x%llx renamed=%d to=%d from=%d\n", (unsigned long long)r1, renamed, flushed_to_after, flushed_from_after);
        return 1;
    }

    uint64_t want = (1ULL << 32) | (uint64_t)EIO;
    snprintf(a2, sizeof a2, "%s/f2", dir_a);
    snprintf(b2, sizeof b2, "%s/f2", dir_b);
    write_file(a2);
    renamed = 0; refuse_ino = ino_to;
    uint64_t r2 = sys_place_rename_new((const uint8_t *)a2, strlen(a2), (const uint8_t *)b2, strlen(b2));
    if (r2 != want) {
        fprintf(stderr, "FAIL refuse to_folder: got 0x%llx want 0x%llx\n", (unsigned long long)r2, (unsigned long long)want);
        return 1;
    }

    snprintf(a3, sizeof a3, "%s/f3", dir_a);
    snprintf(b3, sizeof b3, "%s/f3", dir_b);
    write_file(a3);
    renamed = 0; refuse_ino = ino_from;
    uint64_t r3 = sys_place_rename_new((const uint8_t *)a3, strlen(a3), (const uint8_t *)b3, strlen(b3));
    if (r3 != want) {
        fprintf(stderr, "FAIL refuse from_folder: got 0x%llx want 0x%llx\n", (unsigned long long)r3, (unsigned long long)want);
        return 1;
    }

    renamed = 0; flushed_to_after = 0; refuse_ino = 0;
    uint64_t r4 = sys_place_sync_name((const uint8_t *)b1, strlen(b1));
    if (r4 != 0 || !flushed_to_after) {
        fprintf(stderr, "FAIL sync_name flush: r4=%llu flushed=%d\n", (unsigned long long)r4, flushed_to_after);
        return 1;
    }
    refuse_ino = ino_to;
    uint64_t r5 = sys_place_sync_name((const uint8_t *)b1, strlen(b1));
    if (r5 != (uint64_t)EIO) {
        fprintf(stderr, "FAIL sync_name refused: got %llu want %d\n", (unsigned long long)r5, EIO);
        return 1;
    }

    unlink(b1); unlink(b2); unlink(b3);
    rmdir(dir_a); rmdir(dir_b); rmdir(root);
    printf("PASS linux places_flush\n");
    return 0;
}
"""

WINDOWS_TEST = r"""
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <windows.h>

static wchar_t watch_from[MAX_PATH], watch_to[MAX_PATH], refuse_dir[MAX_PATH];
static int renamed = 0, flushed_to_after = 0, flushed_from_after = 0;

static BOOL path_is(HANDLE h, const wchar_t *want) {
    if (!want[0]) return FALSE;
    wchar_t buf[MAX_PATH * 2];
    DWORD n = GetFinalPathNameByHandleW(h, buf, MAX_PATH * 2, FILE_NAME_NORMALIZED);
    return n > 0 && n < MAX_PATH * 2 && _wcsicmp(buf, want) == 0;
}

static BOOL test_MoveFileExW(LPCWSTR from, LPCWSTR to, DWORD flags) {
    BOOL ok = MoveFileExW(from, to, flags);
    if (ok && (flags & MOVEFILE_WRITE_THROUGH)) {
        renamed = 1;
        flushed_to_after = 0;
        flushed_from_after = 0;
    }
    return ok;
}

static BOOL test_FlushFileBuffers(HANDLE h) {
    if (path_is(h, refuse_dir)) {
        SetLastError(ERROR_IO_DEVICE);
        return FALSE;
    }
    BOOL ok = FlushFileBuffers(h);
    if (ok) {
        if (path_is(h, watch_to)) flushed_to_after = 1;
        if (renamed && path_is(h, watch_from)) flushed_from_after = 1;
    }
    return ok;
}

#define MoveFileExW test_MoveFileExW
#define FlushFileBuffers test_FlushFileBuffers
#include PLACES_WINDOWS_C
#undef MoveFileExW
#undef FlushFileBuffers

static void write_file(const char *path) {
    FILE *f = fopen(path, "wb");
    if (!f) { perror(path); exit(2); }
    fwrite("ok", 1, 2, f);
    fclose(f);
}

static void canonical_dir(const char *path, wchar_t *out) {
    wchar_t w[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, path, -1, w, MAX_PATH);
    HANDLE h = CreateFileW(w, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    if (h == INVALID_HANDLE_VALUE) { fprintf(stderr, "open dir failed: %lu\n", GetLastError()); exit(2); }
    DWORD n = GetFinalPathNameByHandleW(h, out, MAX_PATH, FILE_NAME_NORMALIZED);
    CloseHandle(h);
    if (!n) { fprintf(stderr, "GetFinalPathNameByHandleW failed\n"); exit(2); }
}

int main(void) {
    char tmp[MAX_PATH], root[MAX_PATH], dir_a[MAX_PATH], dir_b[MAX_PATH];
    GetTempPathA(MAX_PATH, tmp);
    snprintf(root, sizeof root, "%splaces-flush-%lu", tmp, (unsigned long)GetCurrentProcessId());
    CreateDirectoryA(root, NULL);
    snprintf(dir_a, sizeof dir_a, "%s\\a", root);
    snprintf(dir_b, sizeof dir_b, "%s\\b", root);
    CreateDirectoryA(dir_a, NULL);
    CreateDirectoryA(dir_b, NULL);
    canonical_dir(dir_a, watch_from);
    canonical_dir(dir_b, watch_to);

    char a1[MAX_PATH], b1[MAX_PATH], a2[MAX_PATH], b2[MAX_PATH], a3[MAX_PATH], b3[MAX_PATH];
    snprintf(a1, sizeof a1, "%s\\f1", dir_a);
    snprintf(b1, sizeof b1, "%s\\f1", dir_b);
    write_file(a1);
    renamed = 0; flushed_to_after = 0; flushed_from_after = 0; refuse_dir[0] = 0;
    uint64_t r1 = sys_place_rename_new((const uint8_t *)a1, strlen(a1), (const uint8_t *)b1, strlen(b1));
    if (r1 != 0 || !renamed || !flushed_to_after || !flushed_from_after) {
        fprintf(stderr, "FAIL rename_new flush: r1=0x%llx renamed=%d to=%d from=%d\n", (unsigned long long)r1, renamed, flushed_to_after, flushed_from_after);
        return 1;
    }

    uint64_t want = (1ULL << 32) | (uint64_t)ERROR_IO_DEVICE;
    snprintf(a2, sizeof a2, "%s\\f2", dir_a);
    snprintf(b2, sizeof b2, "%s\\f2", dir_b);
    write_file(a2);
    renamed = 0; wcscpy(refuse_dir, watch_to);
    uint64_t r2 = sys_place_rename_new((const uint8_t *)a2, strlen(a2), (const uint8_t *)b2, strlen(b2));
    if (r2 != want) {
        fprintf(stderr, "FAIL refuse target: got 0x%llx want 0x%llx\n", (unsigned long long)r2, (unsigned long long)want);
        return 1;
    }

    snprintf(a3, sizeof a3, "%s\\f3", dir_a);
    snprintf(b3, sizeof b3, "%s\\f3", dir_b);
    write_file(a3);
    renamed = 0; wcscpy(refuse_dir, watch_from);
    uint64_t r3 = sys_place_rename_new((const uint8_t *)a3, strlen(a3), (const uint8_t *)b3, strlen(b3));
    if (r3 != want) {
        fprintf(stderr, "FAIL refuse source: got 0x%llx want 0x%llx\n", (unsigned long long)r3, (unsigned long long)want);
        return 1;
    }

    renamed = 0; flushed_to_after = 0; refuse_dir[0] = 0;
    uint64_t r4 = sys_place_sync_name((const uint8_t *)b1, strlen(b1));
    if (r4 != 0 || !flushed_to_after) {
        fprintf(stderr, "FAIL sync_name flush: r4=%llu flushed=%d\n", (unsigned long long)r4, flushed_to_after);
        return 1;
    }
    wcscpy(refuse_dir, watch_to);
    uint64_t r5 = sys_place_sync_name((const uint8_t *)b1, strlen(b1));
    if (r5 != (uint64_t)ERROR_IO_DEVICE) {
        fprintf(stderr, "FAIL sync_name refused: got %llu want %lu\n", (unsigned long long)r5, (unsigned long)ERROR_IO_DEVICE);
        return 1;
    }

    DeleteFileA(b1); DeleteFileA(b2); DeleteFileA(b3);
    RemoveDirectoryA(dir_a); RemoveDirectoryA(dir_b); RemoveDirectoryA(root);
    printf("PASS windows places_flush\n");
    return 0;
}
"""


def main():
    with tempfile.TemporaryDirectory(prefix="places-flush-") as tmp:
        work = pathlib.Path(tmp)
        if os.name == "nt":
            src = work / "test.c"
            exe = work / "test.exe"
            places = (ROOT / "pkg/sys/native/windows/places.c").as_posix()
            src.write_text(WINDOWS_TEST, encoding="utf-8")
            cmd = ["clang", "-std=c17", f'-DPLACES_WINDOWS_C="{places}"', str(src), "-o", str(exe)]
        else:
            src = work / "test.c"
            exe = work / "test"
            places = ROOT / "pkg/sys/native/linux/places.c"
            src.write_text(LINUX_TEST, encoding="utf-8")
            cmd = ["clang", "-std=c17", "-Wall", "-Wextra", "-Werror", str(places), str(src), "-Wl,--wrap=fsync", "-Wl,--wrap=renameat2", "-o", str(exe)]
        built = subprocess.run(cmd, capture_output=True, text=True)
        if built.returncode != 0:
            print(built.stdout + built.stderr, file=sys.stderr)
            return built.returncode
        return subprocess.run([str(exe)]).returncode


if __name__ == "__main__":
    sys.exit(main())
