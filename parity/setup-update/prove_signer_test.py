"""Tests for prove_signer.py: never claims two-way unless a Rust crate verifier verified a Blood signature."""
import base64
import hashlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import prove_signer as ps


def _make_python_tool_bat(directory: Path, name: str, script_body: str) -> Path:
    py_path = directory / f"{name}.py"
    py_path.write_text(script_body, encoding="utf-8")
    if os.name == "nt":
        bat = directory / f"{name}.bat"
        bat.write_text(f'@echo off\r\n"{sys.executable}" "{py_path}" %*\r\n', encoding="utf-8")
        return bat
    sh = directory / f"{name}.sh"
    sh.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{py_path}" "$@"\n', encoding="utf-8")
    sh.chmod(0o755)
    return sh


SIGNER_STUB = r'''
import base64, hashlib, os, struct, sys
from pathlib import Path
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

args = sys.argv[1:]
version = args[args.index("--version") + 1]
pkg = Path(args[args.index("--file") + 1])
out = Path(args[args.index("--output") + 1])
secret = os.environ.get("TAURI_SIGNING_PRIVATE_KEY")
password = os.environ.get("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "")
if not secret:
    sys.stderr.write("TAURI_SIGNING_PRIVATE_KEY is not set\n")
    sys.exit(2)
if "\t" in version or "\n" in version:
    sys.stderr.write(f"{version!r} is not a release version\n")
    sys.exit(2)
if not pkg.is_file():
    sys.stderr.write(f"{pkg} could not be read\n")
    sys.exit(2)
try:
    lines = base64.b64decode(secret.strip()).decode("utf-8").splitlines()
    raw = base64.b64decode(lines[1].strip())
except Exception:
    sys.stderr.write("does not hold a minisign secret key\n")
    sys.exit(2)
if len(raw) != 158 or raw[:2] != b"Ed" or raw[4:6] != b"B2":
    sys.stderr.write("does not hold a minisign secret key\n")
    sys.exit(2)
kdf = raw[2:4]
salt = raw[6:38]
opslimit, memlimit = struct.unpack("<QQ", raw[38:54])
hidden = bytearray(raw[54:158])
if kdf == b"Sc" and password:
    work = max(opslimit, 32768)
    if work < memlimit // 32:
        most, lanes = work // 32, 1
    else:
        most, lanes = memlimit // 1024, None
    n = 2
    while n <= most // 2:
        n *= 2
    if lanes is None:
        lanes = min((work // 4 // n) & 0xFFFFFFFF, 0x3FFFFFFF) // 8
    mask = hashlib.scrypt(password.encode("utf-8"), salt=salt, n=n, r=8, p=lanes, maxmem=memlimit + 16 * 1024 * 1024, dklen=104)
    for i in range(104):
        hidden[i] ^= mask[i]
elif kdf not in (b"Sc", b"\x00\x00"):
    sys.stderr.write("does not hold a minisign secret key\n")
    sys.exit(2)
key_id, seed, pub, cksum = bytes(hidden[:8]), bytes(hidden[8:40]), bytes(hidden[40:72]), bytes(hidden[72:104])
if hashlib.blake2b(b"Ed" + key_id + seed + pub, digest_size=32).digest() != cksum:
    sys.stderr.write("wrong password\n")
    sys.exit(2)
priv = Ed25519PrivateKey.from_private_bytes(seed)
digest = hashlib.blake2b(pkg.read_bytes(), digest_size=64).digest()
sig = priv.sign(digest)
trusted = f"timestamp:1733120000\tfile:{pkg.name}\tversion:{version}"
gsig = priv.sign(sig + trusted.encode("utf-8"))
body = f"untrusted comment: stub\n{base64.b64encode(b'ED' + key_id + sig).decode()}\ntrusted comment: {trusted}\n{base64.b64encode(gsig).decode()}\n"
out.write_text(base64.b64encode(body.encode("utf-8")).decode(), encoding="utf-8")
'''

VERIFIER_STUB = r'''
import base64, hashlib, sys
from pathlib import Path
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
_, pub_p, version, pkg_p, sig_p = sys.argv[1:6]
pub_raw = base64.b64decode(base64.b64decode(Path(pub_p).read_text().strip()).decode().splitlines()[1].strip())
pk = Ed25519PublicKey.from_public_bytes(pub_raw[10:42])
sig_lines = base64.b64decode(Path(sig_p).read_text().strip()).decode().splitlines()
sig_raw = base64.b64decode(sig_lines[1].strip())
sig = sig_raw[10:74]
trusted = sig_lines[2][len("trusted comment: "):]
gsig = base64.b64decode(sig_lines[3].strip())
try:
    pk.verify(sig, hashlib.blake2b(Path(pkg_p).read_bytes(), digest_size=64).digest())
    pk.verify(gsig, sig + trusted.encode("utf-8"))
    assert trusted.endswith("\tversion:" + version)
except Exception as exc:
    print(f"UNTRUSTED: {exc!r}")
    sys.exit(1)
print("TRUSTED")
'''

# Says TRUSTED to everything, also to a package, a version or a comment that was changed.
ALWAYS_OK_VERIFIER_STUB = 'print("TRUSTED")\n'


class ProveSignerTest(unittest.TestCase):
    def test_without_rust_verifier_never_claims_two_way(self):
        with tempfile.TemporaryDirectory(prefix="bp-ps-test-") as tmp:
            work = Path(tmp)
            signer = _make_python_tool_bat(work, "blood_signer", SIGNER_STUB)
            verifier = _make_python_tool_bat(work, "blood_verifier", VERIFIER_STUB)
            rust_signer = _make_python_tool_bat(work, "rust_signer", SIGNER_STUB)

            buf = io.StringIO()
            with redirect_stdout(buf):
                ps.prove(signer, verifier, rust_signer, None, rust_verifier=None)
            out = buf.getvalue()
            self.assertNotIn("PASS two-way", out)
            self.assertIn("has NOT verified", out)

    def test_with_rust_verifier_proves_genuine_two_way_and_rejects_broken_verifier(self):
        with tempfile.TemporaryDirectory(prefix="bp-ps-test2-") as tmp:
            work = Path(tmp)
            signer = _make_python_tool_bat(work, "blood_signer", SIGNER_STUB)
            verifier = _make_python_tool_bat(work, "blood_verifier", VERIFIER_STUB)
            rust_signer = _make_python_tool_bat(work, "rust_signer", SIGNER_STUB)
            rust_verifier = _make_python_tool_bat(work, "rust_verifier", VERIFIER_STUB)
            broken_verifier = _make_python_tool_bat(work, "broken_verifier", ALWAYS_OK_VERIFIER_STUB)

            buf = io.StringIO()
            with redirect_stdout(buf):
                ps.prove(signer, verifier, rust_signer, None, rust_verifier=rust_verifier)
            out = buf.getvalue()
            self.assertIn("PASS two-way", out)

            with self.assertRaises(AssertionError):
                ps.prove(signer, verifier, rust_signer, None, rust_verifier=broken_verifier)


if __name__ == "__main__":
    unittest.main()
