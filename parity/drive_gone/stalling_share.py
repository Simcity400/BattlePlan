"""A drive of our own that can stop answering: serves one folder, read only, through /dev/fuse at MOUNT, without any library.

    python3 stalling_share.py FOLDER MOUNT CONTROL

While the file CONTROL/stall is there it takes no question any more; those asked meanwhile wait, as on a share whose server hangs, and are answered
when it is gone. CONTROL/fail: every question gets an input/output error. CONTROL/pause with `N SECONDS` in it: it stops once for so long before the
question that comes after N others, and takes the file away as it does. It says `serving` when it is mounted, and ends when it is unmounted."""
import errno
import os
import select
import socket
import stat
import struct
import subprocess
import sys
import time

source, mount, control = sys.argv[1:4]
ours, theirs = socket.socketpair()
subprocess.run(["fusermount3", "-o", "ro,fsname=stalling,subtype=stalling", "--", mount], env={**os.environ, "_FUSE_COMMFD": str(theirs.fileno())}, pass_fds=[theirs.fileno()], check=True)
_, given, _, _ = socket.recv_fds(ours, 1, 1)
fuse = given[0]
paths = {1: source}
print("serving", flush=True)


def about(node):
    own = os.stat(paths[node])
    return struct.pack("<QQQQQQIIIIIIIIII", node, own.st_size, own.st_blocks, int(own.st_atime), int(own.st_mtime), int(own.st_ctime), 0, own.st_mtime_ns % 10**9, own.st_ctime_ns % 10**9,
                       own.st_mode & ~0o222, own.st_nlink, own.st_uid, own.st_gid, 0, 4096, 0)


def node_of(path):
    node = os.stat(path).st_ino
    paths[node] = path
    return node


def answer(kind, node, body):
    if kind == 26:  # INIT
        return struct.pack("<IIIIHHIIHHI28x", 7, 31, 131072, 0, 12, 10, 131072, 1, 32, 0, 0)
    if kind == 1:  # LOOKUP
        found = node_of(os.path.join(paths[node], os.fsdecode(body.rstrip(b"\0"))))
        return struct.pack("<QQQQII", found, 0, 0, 0, 0, 0) + about(found)
    if kind == 3:  # GETATTR
        return struct.pack("<QII", 0, 0, 0) + about(node)
    if kind in (14, 27):  # OPEN, OPENDIR: nothing is kept by the system, so each read comes here (1), and closing asks nothing (32): the system would
        # wait for that answer when it closes the files of a program that has ended. NFS and SMB have no such question for a file that was only read.
        return struct.pack("<QII", 0, 33 if kind == 14 else 0, 0)
    if kind == 15:  # READ
        at, count = struct.unpack_from("<QI", body, 8)
        with open(paths[node], "rb") as file:
            file.seek(at)
            return file.read(count)
    if kind == 28:  # READDIR
        at, count = struct.unpack_from("<QI", body, 8)
        out = b""
        for place, name in list(enumerate(sorted(os.listdir(paths[node])), 1))[at:]:
            path, text = os.path.join(paths[node], name), os.fsencode(name)
            row = struct.pack("<QQII", os.stat(path).st_ino, place, len(text), stat.S_IFMT(os.stat(path).st_mode) >> 12) + text
            row += bytes(-len(row) % 8)
            if len(out) + len(row) > count:
                break
            out += row
        return out
    if kind == 17:  # STATFS
        return struct.pack("<QQQQQIIII24x", 1, 0, 0, 1, 0, 4096, 255, 4096, 0)
    if kind in (18, 29, 34):  # what closes
        return b""
    raise OSError(errno.ENOSYS, "")


pause, taken = None, 0
while True:
    # A question that was taken holds even a program that is being ended, which no real share does; so it is left where it is while the drive stalls.
    came = select.select([fuse], [], [], 0.01)[0]
    if not came or os.path.exists(f"{control}/stall"):
        if came:
            time.sleep(0.01)
        continue
    if pause is None and os.path.exists(f"{control}/pause"):
        with open(f"{control}/pause") as told:
            pause, taken = [float(word) for word in told.read().split()], 0
    if pause and taken >= pause[0]:
        os.remove(f"{control}/pause")
        time.sleep(pause[1])
        pause = None
    taken += 1
    try:
        asked = os.read(fuse, 200000)
    except OSError as gone:
        if gone.errno in (errno.ENOENT, errno.EINTR):
            continue
        break
    _, kind, number, node = struct.unpack_from("<IIQQ", asked)
    if kind in (2, 42, 36):  # FORGET, BATCH_FORGET, INTERRUPT want no answer
        continue
    try:
        if kind != 26 and os.path.exists(f"{control}/fail"):
            raise OSError(errno.EIO, "")
        body, code = answer(kind, node, asked[40:]), 0
    except OSError as why:
        body, code = b"", -(why.errno or errno.EIO)
    try:
        os.write(fuse, struct.pack("<IiQ", 16 + len(body), code, number) + body)
    except OSError:
        pass
