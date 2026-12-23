"""minisign keys and signatures for the tests, after RFC 8032 and the description of minisign. Not for real keys: it is slow and
leaks its secrets through time."""
import base64
import hashlib

P = 2 ** 255 - 19
L = 2 ** 252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, P - 2, P) % P
ROOT = pow(2, (P - 1) // 4, P)


def add(a, b):
    m, n = (a[1] - a[0]) * (b[1] - b[0]) % P, (a[1] + a[0]) * (b[1] + b[0]) % P
    c, d = 2 * a[3] * b[3] * D % P, 2 * a[2] * b[2] % P
    e, f, g, h = n - m, d - c, d + c, n + m
    return e * f % P, g * h % P, f * g % P, e * h % P


def times(k, point):
    out = (0, 1, 1, 0)
    while k:
        if k & 1:
            out = add(out, point)
        point, k = add(point, point), k >> 1
    return out


def x_of(y, sign):
    square = (y * y - 1) * pow(D * y * y + 1, P - 2, P) % P
    x = pow(square, (P + 3) // 8, P)
    if (x * x - square) % P:
        x = x * ROOT % P
    return P - x if x & 1 != sign else x


BASE_Y = 4 * pow(5, P - 2, P) % P
BASE = (x_of(BASE_Y, 0), BASE_Y, 1, x_of(BASE_Y, 0) * BASE_Y % P)


def packed(point):
    inverse = pow(point[2], P - 2, P)
    x, y = point[0] * inverse % P, point[1] * inverse % P
    return (y | (x & 1) << 255).to_bytes(32, "little")


def number(*parts):
    return int.from_bytes(hashlib.sha512(b"".join(parts)).digest(), "little")


class Key:
    def __init__(self, seed, id=None):
        self.half = hashlib.sha512(seed).digest()
        self.a = (int.from_bytes(self.half[:32], "little") & ((1 << 254) - 8)) | 1 << 254
        self.public, self.id = packed(times(self.a, BASE)), id or hashlib.sha256(seed).digest()[:8]

    def sign(self, message):
        r = number(self.half[32:], message) % L
        point = packed(times(r, BASE))
        return point + ((r + number(point, self.public, message) % L * self.a) % L).to_bytes(32, "little")

    def text(self, comment="untrusted comment: minisign public key", kind=b"Ed", end="\n"):
        return f"{comment}{end}{b64(kind + self.id + self.public)}{end}"

    def signed(self, package, trusted="timestamp:1\tfile:x\tversion:1.2.3", kind=b"ED", end="\n", id=None, head="trusted comment: "):
        over = self.sign(hashlib.blake2b(package).digest() if kind == b"ED" else package)
        return f"untrusted comment: signature{end}{b64(kind + (id or self.id) + over)}{end}{head}{trusted}{end}{b64(self.sign(over + trusted.encode()))}{end}"


def b64(data):
    return base64.b64encode(data).decode()


def wrapped(text):
    """As the updater's key and the feed's signatures are kept."""
    return b64(text.encode())
