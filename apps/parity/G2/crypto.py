"""The updater's own judgement of signatures and Blood's hashes against libsodium's, on made-up and damaged input.

    python crypto.py lay WORK [--from DIR] [--rfc FILE] [--rounds N]    draws WORK/crypto.txt and asks libsodium: WORK/crypto.sodium
    parity_g2 crypto WORK/crypto.txt WORK/crypto.blood                  asks update.verify.is_signed and std.crypto
    python crypto.py compare WORK                                       says where the two differ

libsodium 1.0.20 is laid into WORK/sodium, from its archive in DIR or from its own address, and only if it has the pinned
SHA-256. Its few files for this are built with the Clang or C compiler that is there. --rfc reads the vectors of RFC 8032, 7.1.
Each of the N rounds (4 without --rounds, 16 give 107,000 signatures) draws 1,500 keys and four spoiled signatures for each.

The two are meant to differ in one place, which needs the secret key and so helps no forger: a key with a part of small order
(drawn as `mixed-key`) is taken by libsodium and the Rust app now and then, by Blood never. Whatever ours takes and libsodium
refuses is a difference, whoever could make it.
"""
import argparse
from collections import Counter
import hashlib
import multiprocessing
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request

from signing import BASE, L, P, Key, add, number, packed, times, x_of

VERSION, SHA256 = "libsodium-1.0.20", "ebb65ef6ca439333c2bb41a0c1990587288da07f6c7fd07cb3a18cc18d30ce19"
SOURCES = """crypto_core/ed25519/ref10/ed25519_ref10.c crypto_generichash/blake2b/ref/blake2b-compress-ref.c crypto_generichash/blake2b/ref/blake2b-ref.c
crypto_generichash/blake2b/ref/generichash_blake2b.c crypto_hash/sha256/cp/hash_sha256_cp.c crypto_hash/sha512/cp/hash_sha512_cp.c
crypto_sign/ed25519/ref10/open.c crypto_sign/ed25519/ref10/sign.c crypto_verify/verify.c""".split()
draw = random.Random(20261226)


def small_points():
    """The eight points of small order."""
    y = 2
    while True:
        square = (y * y - 1) * pow((37095705934669439343138083508754565189542113879843219016388785533085940283555 * y * y + 1) % P, P - 2, P) % P
        if pow(square, (P - 1) // 2, P) == 1:
            x = x_of(y, 0)
            point = times(L, (x, y, 1, x * y % P))
            if packed(times(4, point)) != packed((0, 1, 1, 0)):
                return [times(k, point) for k in range(8)]
        y += 1


def encodings(point):
    """How a point can be written: the right way, and wrongly with P added or the sign of a zero turned."""
    y = int.from_bytes(packed(point), "little")
    sign, y = y >> 255, y & (1 << 255) - 1
    found = {(y | sign << 255).to_bytes(32, "little"), (y | (1 - sign) << 255).to_bytes(32, "little")}
    if y + P < 1 << 255:
        found |= {(y + P | s << 255).to_bytes(32, "little") for s in (0, 1)}
    return sorted(found)


def with_domain(key, message, flag, context, hashed):
    """A signature of RFC 8032's other two kinds, with a context or for a hash (Ed25519ctx, Ed25519ph)."""
    domain = b"SigEd25519 no Ed25519 collisions" + bytes([flag, len(context)]) + context
    message = hashlib.sha512(message).digest() if hashed else message
    r = number(domain, key.half[32:], message) % L
    point = packed(times(r, BASE))
    return domain, point + ((r + number(domain, point, key.public, message) % L * key.a) % L).to_bytes(32, "little")


def rounds(seed):
    """Right signatures of keys and random numbers at every edge, and each of them spoiled in ways that keep its form."""
    draw, out = random.Random(seed), []
    for i in range(1500):
        a, r = draw.randrange(1, L), draw.randrange(1, L)
        if i % 5 == 0:
            a = draw.choice([1, 2, 3, 7, 8, L - 1, L - 2, L - 8, 1 << 200, (1 << 252) - 1, draw.getrandbits(draw.randrange(1, 252)) or 1]) % L
        if i % 7 == 0:
            r = draw.choice([1, 2, 3, 8, L - 1, L - 2, a, L - a, 2 * a % L, draw.getrandbits(draw.randrange(1, 252)) or 1]) % L or 1
        public, message = packed(times(a, BASE)), draw.randbytes(draw.randrange(0, 200))
        point = packed(times(r, BASE))
        s = (r + number(point, public, message) % L * a) % L
        tail, head, text = s.to_bytes(32, "little"), bytearray(point), message.hex()
        out.append(f"round-right {public.hex()} {(point + tail).hex()} {text}")
        other = (s + draw.choice([1, L - 1, 8, L // 2, L // 4, L // 8, draw.randrange(L)])) % L
        out.append(f"round-number {public.hex()} {(point + other.to_bytes(32, 'little')).hex()} {text}")
        out.append(f"round-high {public.hex()} {(point + (s + L * draw.choice([1, 2, 4, 8, 14])).to_bytes(32, 'little')).hex()} {text}")
        head[31] ^= 128
        out.append(f"round-minus-point {public.hex()} {(bytes(head) + tail).hex()} {text}")
        minus = bytearray(public)
        minus[31] ^= 128
        out.append(f"round-minus-key {bytes(minus).hex()} {(point + tail).hex()} {text}")
    return out


def cases(rfc, many):
    out = []

    def case(kind, key, signature, message):
        out.append(f"{kind} {key.hex()} {signature.hex()} {message.hex()}")

    if rfc:
        text = re.sub(r"\n\n+[^\n]*\[Page \d+\]\n\f?\n?RFC 8032[^\n]*\n+", "\n", rfc.read_text(encoding="ascii", errors="replace"))
        text = text[text.index("7.1.  Test Vectors for Ed25519", 5000):text.index("7.2.  Test Vectors for Ed25519ctx", 5000)]
        found = re.findall(r"PUBLIC KEY:\s*([0-9a-f\s]+?)\s*MESSAGE[^:]*:\s*([0-9a-f\s]*?)\s*SIGNATURE:\s*([0-9a-f\s]+?)\s*(?=-----)", text)
        assert len(found) == 5, len(found)
        for key, message, signature in found:
            key, message, signature = (bytes.fromhex("".join(part.split())) for part in (key, message, signature))
            case("rfc", key, signature, message)
            case("rfc-changed", key, signature, message + b"\0")
    keys = [Key(bytes([i])) for i in range(6)]
    sizes = [*range(0, 300), 383, 384, 385, 511, 512, 513, 1000, 1023, 1024, 1025, 4096, 65535, 100000, 1 << 20]
    for size in sizes:
        key, message = keys[size % 6], draw.randbytes(size)
        case("right", key.public, key.sign(message), message)
    message = draw.randbytes(77)
    good = keys[0].sign(message)
    for bit in range(512):
        spoiled = bytearray(good)
        spoiled[bit // 8] ^= 1 << bit % 8
        case("changed-signature", keys[0].public, bytes(spoiled), message)
    for bit in range(256):
        spoiled = bytearray(keys[0].public)
        spoiled[bit // 8] ^= 1 << bit % 8
        case("changed-key", bytes(spoiled), good, message)
    for bit in range(len(message) * 8):
        spoiled = bytearray(message)
        spoiled[bit // 8] ^= 1 << bit % 8
        case("changed-message", keys[0].public, good, bytes(spoiled))
    for cut in range(len(message)):
        case("cut-message", keys[0].public, good, message[:cut])
    for key in keys[1:]:
        case("another-key", key.public, good, message)
    s = int.from_bytes(good[32:], "little")
    for number_of in [s + k * L for k in range(1, 16) if s + k * L < 1 << 256] + [0, 1, L - 1, L, L + 1, (1 << 252) - 1, 1 << 252, 1 << 253, 1 << 255, (1 << 256) - 1, L - s, s | 1 << 255, s | 1 << 254, s | 1 << 253]:
        case("another-number", keys[0].public, good[:32] + number_of.to_bytes(32, "little"), message)
    for _ in range(600):
        case("noise", draw.randbytes(32), draw.randbytes(64), draw.randbytes(draw.randrange(200)))
        key = draw.choice(keys)
        case("noise-signature", key.public, draw.randbytes(63) + bytes([draw.randrange(16)]), draw.randbytes(draw.randrange(200)))
    for y in [*range(0, 40), *range(P - 20, 1 << 255), (P - 1) // 2, (P + 1) // 2]:
        for sign in (0, 1):
            written = (y | sign << 255).to_bytes(32, "little")
            case("edge-key", written, good, message)
            case("edge-point", keys[0].public, written + good[32:], message)
            r, a = number(b"r", written), keys[0]
            case("edge-key-zero", written, packed(times(5, BASE)) + (5).to_bytes(32, "little"), message)
            case("edge-point-signed", a.public, written + (number(written, a.public, message) % L * a.a % L).to_bytes(32, "little"), message)
    small = small_points()
    assert len({packed(point) for point in small}) == 8
    for point in small:
        for written in encodings(point):
            for r in range(12):
                for tail in small:
                    first = packed(add(times(r, BASE), tail))
                    case("small-key", written, first + r.to_bytes(32, "little"), draw.randbytes(8))
            for _ in range(24):
                message, key = draw.randbytes(12), draw.choice(keys)
                case("small-point", key.public, written + (number(written, key.public, message) % L * key.a % L).to_bytes(32, "little"), message)
    for point in small[1:]:
        for _ in range(60):
            key, message, r = draw.choice(keys), draw.randbytes(12), draw.randrange(1, L)
            first = packed(add(times(r, BASE), point))
            case("mixed-point", key.public, first + ((r + number(first, key.public, message) % L * key.a) % L).to_bytes(32, "little"), message)
            public = packed(add(times(key.a, BASE), point))
            first = packed(times(r, BASE))
            case("mixed-key", public, first + ((r + number(first, public, message) % L * key.a) % L).to_bytes(32, "little"), message)
    for key in keys[:4]:
        for message in (b"", b"abc", draw.randbytes(64), draw.randbytes(300)):
            for flag, context, hashed in ((1, b"", True), (1, b"x", True), (0, b"", False), (0, b"foo", False)):
                domain, signature = with_domain(key, message, flag, context, hashed)
                digest = hashlib.sha512(message).digest()
                for given in (message, digest, domain + digest):
                    case("other-kind", key.public, signature, given)
            case("over-hash", key.public, key.sign(hashlib.sha512(message).digest()), message)
        for written in encodings((0, 1, 1, 0)):
            for message in (b"", b"abc", draw.randbytes(64)):
                case("neutral-point", key.public, written + (number(written, key.public, message) % L * key.a % L).to_bytes(32, "little"), message)
                case("neutral-point", key.public, written + bytes(32), message)
    for point in small:
        for written in encodings(point):
            for _ in range(40):
                r, message = draw.randrange(1, L), draw.randbytes(9)
                case("small-key", written, packed(times(r, BASE)) + r.to_bytes(32, "little"), message)
                case("small-key", written, (1).to_bytes(32, "little") + bytes(32), message)
                case("small-key", written, packed(add(times(r, BASE), point)) + r.to_bytes(32, "little"), message)
    for size in (0, 1, 1 << 22, (1 << 24) + 1):
        message = draw.randbytes(size)
        signature = keys[0].sign(message)
        case("long", keys[0].public, signature, message)
        if size:
            case("long-changed", keys[0].public, signature, message[:-1] + bytes([message[-1] ^ 1]))
    with multiprocessing.Pool() as pool:
        for part in pool.map(rounds, range(many)):
            out += part
    return out


def lay(work, folders, rfc, many):
    work.mkdir(parents=True, exist_ok=True)
    (work / "crypto.txt").write_text("\n".join(cases(rfc, many)) + "\n", encoding="ascii", newline="\n")
    source = work / "sodium"
    if not source.is_dir():
        name = f"{VERSION}.tar.gz"
        held = next((folder / name for folder in folders if (folder / name).is_file()), None)
        data = held.read_bytes() if held else urllib.request.urlopen(f"https://download.libsodium.org/libsodium/releases/{name}", timeout=60).read()
        if hashlib.sha256(data).hexdigest() != SHA256:
            sys.exit(f"{name} is not the pinned one")
        (work / name).write_bytes(data)
        with tarfile.open(work / name) as files:
            for member in files:
                inner = member.name.removeprefix(f"{VERSION}/src/libsodium/")
                if member.isfile() and inner != member.name and ".." not in Path(inner).parts:
                    (source / inner).parent.mkdir(parents=True, exist_ok=True)
                    (source / inner).write_bytes(files.extractfile(member).read())
    compiler = next(filter(None, map(shutil.which, ("clang", "clang-22", "cc", "gcc"))), None)
    if not compiler:
        sys.exit("no C compiler is there to build libsodium with")
    program = work / "sodium-check.exe"
    own = Path(__file__).resolve().parent
    helper = next(path for path in (own / "oracle" / "sodium.c", own / "sodium.c") if path.is_file())
    subprocess.run([compiler, "-O2", "-std=gnu17", "-w", "-DSODIUM_STATIC", "-DCONFIGURED=1", "-DNATIVE_LITTLE_ENDIAN=1", "-D_CRT_SECURE_NO_WARNINGS", *(f"-I{source / 'include' / inner}" for inner in ("sodium", "sodium/private", "")), "-o", str(program),
                    str(helper), *(str(source / name) for name in SOURCES)], check=True)
    subprocess.run([str(program.resolve()), str(work / "crypto.txt"), str(work / "crypto.sodium")], check=True)


def compare(work):
    asked, sodium, blood = ((work / name).read_text(encoding="ascii").split("\n")[:-1] for name in ("crypto.txt", "crypto.sodium", "crypto.blood"))
    wrong, valid, all_kinds, refused = [], Counter(), Counter(), 0
    for at in range(max(len(asked), len(sodium), len(blood))):
        ask, theirs, ours = (lines[at] if at < len(lines) else "(none)" for lines in (asked, sodium, blood))
        kind = ask.split(" ")[0]
        all_kinds[kind] += 1
        valid[kind] += theirs.startswith("valid ")
        if kind == "mixed-key" and theirs.startswith("valid ") and ours == "in" + theirs:
            refused += 1
        elif theirs != ours:
            wrong.append((at, ask, theirs, ours))
    print(f"crypto: {len(asked)} signatures with both hashes of their messages, {len(wrong)} differ from libsodium; {refused} of {all_kinds['mixed-key']} keys with a part of small order are taken by libsodium and refused by Blood, as meant")
    print("   " + ", ".join(f"{kind} {valid[kind]} valid of {count}" for kind, count in all_kinds.items()))
    for at, ask, theirs, ours in wrong[:8]:
        print(f"   line {at + 1}: {ask[:320]}\n     libsodium {theirs}\n     blood     {ours}")
    return bool(wrong) or not asked or not refused or min(valid["right"], valid["mixed-key"], valid["long"]) == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("what", choices=("lay", "compare"))
    parser.add_argument("work", type=Path)
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[])
    parser.add_argument("--rfc", type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    given = parser.parse_args()
    sys.exit(lay(given.work, given.folders, given.rfc, given.rounds) if given.what == "lay" else compare(given.work))
