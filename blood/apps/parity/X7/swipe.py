"""A pointer that scrolls as a touchpad or a wheel does, for a compositor that lets programs play one (wlr-virtual-pointer).

It speaks the wire protocol of Wayland itself. xdotool cannot do this: X11 only knows the buttons of a wheel.
"""
import socket
import struct
import time

DOWN, RIGHT = 0, 1
WHEEL, FINGER = 0, 1


def fixed(number):
    return struct.pack("=i", round(number * 256))


def text(words):
    data = words.encode() + b"\0"
    return struct.pack("=I", len(data)) + data.ljust((len(data) + 3) // 4 * 4, b"\0")


class Pointer:
    def __init__(self, path):
        self.wire = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.wire.connect(str(path))
        self.wire.settimeout(5)
        self.ask(1, 1, struct.pack("=I", 2))
        self.ask(1, 0, struct.pack("=I", 3))
        name, kind, held = None, "zwlr_virtual_pointer_manager_v1", b""
        while True:
            held += self.wire.recv(65536)
            done = False
            while len(held) >= 8 and len(held) >= struct.unpack_from("=I", held, 4)[0] >> 16:
                target, word = struct.unpack_from("=II", held)
                body, held = held[8:word >> 16], held[word >> 16:]
                if target == 2 and word & 0xFFFF == 0:
                    length = struct.unpack_from("=I", body, 4)[0]
                    if body[8:8 + length - 1].decode() == kind:
                        name = struct.unpack_from("=I", body)[0]
                done = done or target == 3
            if done:
                break
        if name is None:
            raise SystemExit("the compositor lets no program play a pointer")
        self.ask(2, 0, struct.pack("=I", name) + text(kind) + struct.pack("=II", 1, 4))
        self.ask(4, 0, struct.pack("=II", 0, 5))

    def ask(self, target, request, body=b""):
        self.wire.sendall(struct.pack("=II", target, (8 + len(body)) << 16 | request) + body)

    def now(self):
        return struct.pack("=I", int(time.monotonic() * 1000) & 0xFFFFFFFF)

    def go(self, x, y, width, height):
        self.ask(5, 1, self.now() + struct.pack("=IIII", x, y, width, height))
        self.frame()

    def frame(self):
        self.ask(5, 4)
        time.sleep(0.05)

    def comes_from(self, source):
        """Of the axis named last."""
        self.ask(5, 5, struct.pack("=I", source))

    def stroke(self, down=None, right=None):
        for axis, way in ((DOWN, down), (RIGHT, right)):
            if way is not None:
                self.ask(5, 3, self.now() + struct.pack("=I", axis) + fixed(way))
                self.comes_from(FINGER)
        self.frame()

    def lift(self):
        self.ask(5, 6, self.now() + struct.pack("=I", DOWN))
        self.comes_from(FINGER)
        self.frame()

    def turn(self, axis, notches):
        self.ask(5, 7, self.now() + struct.pack("=I", axis) + fixed(notches * 15) + struct.pack("=i", notches))
        self.comes_from(WHEEL)
        self.frame()
