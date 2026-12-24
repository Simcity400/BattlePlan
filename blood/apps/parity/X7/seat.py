"""Stands between a program and its Wayland compositor and changes what the seat has.

A touch screen: no compositor of ours lets a program play one, so the seat says that it has one, and the fingers come from here.
And things that come and go: `has` tells the program anew what there is, as a compositor does when a device is plugged in. All else
passes as it is, open files too. The compositor never hears of the touch screen. It takes no message that leaves out a number for a new
thing, though, so in place of the touch screen it is asked for an answer (`wl_display.sync`), and the program never hears of that one.
"""
import array
import os
import select
import socket
import struct
import threading
import time

from swipe import fixed

POINTER, KEYBOARD, TOUCH = 1, 2, 4
DISPLAY = 1


def message(target, number, *words):
    body = b"".join(word if isinstance(word, bytes) else struct.pack("=I", word) for word in words)
    return struct.pack("=II", target, (8 + len(body)) << 16 | number) + body


class Side:
    """One of the two connections: what came of a message that is not whole yet, and files that wait for the next bytes."""

    def __init__(self, wire):
        self.wire, self.held, self.files, self.lock = wire, b"", [], threading.Lock()

    def messages(self):
        data, more, _, _ = self.wire.recvmsg(1 << 16, socket.CMSG_SPACE(64 * 4))
        for _, _, files in more:
            self.files += array.array("i", files[: len(files) // 4 * 4])
        self.held += data
        out = []
        while len(self.held) >= 8 and len(self.held) >= (size := struct.unpack_from("=I", self.held, 4)[0] >> 16):
            out.append(self.held[:size])
            self.held = self.held[size:]
        return out if data else None

    def send(self, data, files=()):
        with self.lock:
            if files:
                sent = self.wire.sendmsg([data], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", files))])
                data = data[sent:]
            self.wire.sendall(data)


class Seat(threading.Thread):
    def __init__(self, compositor):
        super().__init__(daemon=True)
        self.path = compositor.with_name("x7-between")
        self.path.unlink(missing_ok=True)
        self.door = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.door.bind(str(self.path))
        self.door.listen(1)
        self.compositor = str(compositor)
        self.kinds, self.seats, self.fingers, self.quiet = {DISPLAY: "wl_display"}, [], [], set()
        self.surface, self.there, self.start_at = None, POINTER | TOUCH, time.monotonic()

    def run(self):
        ours, _ = self.door.accept()
        theirs = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        theirs.connect(self.compositor)
        self.program, self.server = Side(ours), Side(theirs)
        ways = {ours: (self.program, self.server, self.asked), theirs: (self.server, self.program, self.said)}
        while True:
            for ready in select.select(list(ways), [], [])[0]:
                came, goes, change = ways[ready]
                try:
                    messages = came.messages()
                    if messages is None:
                        return self.end()
                    data = b"".join(change(one, *struct.unpack_from("=II", one)) for one in messages)
                    if data:
                        files, came.files = came.files, []
                        goes.send(data, files)
                        for file in files:
                            os.close(file)
                except OSError:
                    return self.end()

    def end(self):
        self.program.wire.close()
        self.server.wire.close()

    def asked(self, whole, target, word):
        """From the program. What becomes of it on the way."""
        kind, number, words = self.kinds.get(target), word & 0xFFFF, whole[8:]
        first = struct.unpack_from("=I", words)[0] if len(words) >= 4 else 0
        if kind == "wl_display" and number == 1:
            self.kinds[first] = "wl_registry"
        elif kind == "wl_registry" and number == 0:
            length = struct.unpack_from("=I", words, 4)[0]
            name, new = words[8 : 7 + length].decode(), struct.unpack_from("=I", words, len(words) - 4)[0]
            self.kinds[new] = name
            if name == "wl_seat":
                self.seats.append(new)
        elif kind == "xdg_wm_base" and number == 2:
            self.surface = struct.unpack_from("=I", words, 4)[0]
        elif kind == "wl_seat" and number == 2:
            self.kinds[first] = "wl_touch"
            self.fingers.append(first)
            self.quiet.add(first)
            return message(DISPLAY, 0, first)
        elif kind == "wl_touch":
            self.fingers.remove(target)
            self.program.send(message(DISPLAY, 1, target))
            return b""
        return whole

    def said(self, whole, target, word):
        """From the compositor."""
        number = word & 0xFFFF
        if target in self.quiet and number == 0:
            return b""
        if target == DISPLAY and number == 1:
            gone = struct.unpack_from("=I", whole, 8)[0]
            if gone in self.quiet:
                self.quiet.remove(gone)
                return b""
            self.kinds.pop(gone, None)
        if target in self.seats and number == 0:
            return message(target, 0, struct.unpack_from("=I", whole, 8)[0] & KEYBOARD | self.there)
        return whole

    def has(self, there):
        """What of pointer and touch screen the seat has from here on."""
        self.there = there
        for seat in self.seats:
            self.program.send(message(seat, 0, there))
        time.sleep(0.3)

    def finger(self, number, what, x=0.0, y=0.0):
        now, at = int((time.monotonic() - self.start_at) * 1000), (fixed(x), fixed(y))
        for one in self.fingers:
            told = {
                "down": lambda: message(one, 0, 7, now, self.surface, number, *at), "up": lambda: message(one, 1, 7, now, number),
                "moved": lambda: message(one, 2, now, number, *at), "lost": lambda: message(one, 4),
            }[what]()
            self.program.send(told + (message(one, 3) if what != "lost" else b""))
        time.sleep(0.05)
