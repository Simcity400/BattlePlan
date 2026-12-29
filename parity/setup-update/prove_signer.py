"""Prove BattlePlan's Blood release signer (apps/signer) end-to-end with throwaway keys.

Never reads or asks for any real key or secret. Generates throwaway Ed25519 keys in memory,
seals them in standard minisign secret key boxes (matching minisign 0.7.9, including empty-password
unencrypted `Sc` boxes per src/keypair.rs:94), signs packages with the Blood signer, and verifies
signatures with:
  1. Independent Python cryptography Ed25519 + laid-in tools/release.py verify_signature,
  2. Blood's real update.verify.package (--blood-verifier parity_setup_update.exe), and
  3. Optionally Rust tools/release-signer (--rust-signer) and the Rust updater's verifier
     (--rust-verifier: parity/setup-update/reference, the updater's own check). Only when BOTH sides verify
     each other's signatures is two-way cross-verification claimed.

NOTE ON SIGNATURE BYTES: Blood's signer emits deterministic RFC 8032 signatures, while Rust's
`minisign 0.7.9` mixes randomness into each signature. Therefore a Blood signature and a Rust
signature over the same key and package are NOT byte-equal; equivalence is proved by cross-verifying
each program's signature with the other program's verifier.

usage:
    python parity/setup-update/prove_signer.py --blood-signer PATH [--blood-verifier PATH] [--rust-signer PATH] [--rust-verifier PATH] [--laid-root DIR]
"""
import argparse
import base64
import hashlib
import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, NoEncryption, PrivateFormat, PublicFormat

ROOT = Path(__file__).resolve().parents[2]


def _b64(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def make_minisign_keypair(
    password: str,
    *,
    encrypted: bool = True,
    opslimit: int = 1_048_576,
    memlimit: int = 33_554_432,
    key_id: bytes = b"\x11\x22\x33\x44\x55\x66\x77\x88",
) -> tuple[str, str, Ed25519PrivateKey]:
    """Generate a throwaway minisign secret key box and public key in standard base64-wrapped form."""
    priv = Ed25519PrivateKey.generate()
    seed = priv.private_bytes(Encoding.Raw, PrivateFormat.Raw, NoEncryption())
    pub = priv.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    salt = os.urandom(32) if encrypted else bytes(32)
    sig_alg = b"Ed"
    kdf_alg = b"Sc" if encrypted else b"\x00\x00"
    cksum_alg = b"B2"
    cksum = hashlib.blake2b(sig_alg + key_id + seed + pub, digest_size=32).digest()
    hidden = bytearray(key_id + seed + pub + cksum)
    assert len(hidden) == 104
    if encrypted and password:
        # Match minisign 0.7.9 (src/keypair.rs:94): kdf_alg stays b"Sc" even when password is "",
        # and scrypt encryption runs ONLY when password is non-empty.
        work = max(opslimit, 32_768)
        if work < memlimit // 32:
            most, lanes = work // 32, 1
        else:
            most = memlimit // 1024
            lanes = None
        n = 2
        while n <= most // 2:
            n *= 2
        if lanes is None:
            lanes = min((work // 4 // n) & 0xFFFFFFFF, 0x3FFFFFFF) // 8
        mask = hashlib.scrypt(password.encode("utf-8"), salt=salt, n=n, r=8, p=lanes, maxmem=memlimit + 16 * 1024 * 1024, dklen=104)
        for i in range(104):
            hidden[i] ^= mask[i]
    raw_box = sig_alg + kdf_alg + cksum_alg + salt + struct.pack("<QQ", opslimit if encrypted else 0, memlimit if encrypted else 0) + bytes(hidden)
    assert len(raw_box) == 158
    secret_text = f"untrusted comment: minisign encrypted secret key\n{_b64(raw_box)}\n"
    pub_raw = sig_alg + key_id + pub
    pub_text = f"untrusted comment: minisign public key {key_id[::-1].hex().upper()}\n{_b64(pub_raw)}\n"
    return _b64(secret_text.encode("utf-8")), _b64(pub_text.encode("utf-8")), priv


def run_signer(binary: Path, *, version: str, pkg: Path, out: Path, secret: str | None, password: str | None) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if not k.startswith("TAURI_SIGNING_")}
    if secret is not None:
        env["TAURI_SIGNING_PRIVATE_KEY"] = secret
    if password is not None:
        env["TAURI_SIGNING_PRIVATE_KEY_PASSWORD"] = password
    return subprocess.run(
        [str(binary), "--version", version, "--file", str(pkg), "--output", str(out)],
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=120,
    )


def verify_minisign_python(pkg: Path, sig_path: Path, pub_b64: str, expected_version: str) -> str:
    """Independent Ed25519 + BLAKE2b-512 verification of a base64-wrapped minisign signature."""
    pub_lines = base64.b64decode(pub_b64.strip()).decode("utf-8").splitlines()
    pub_raw = base64.b64decode(pub_lines[1].strip())
    assert len(pub_raw) == 42 and pub_raw[:2] == b"Ed"
    key_id, pub_bytes = pub_raw[2:10], pub_raw[10:42]
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    pubkey = Ed25519PublicKey.from_public_bytes(pub_bytes)

    sig_lines = base64.b64decode(sig_path.read_text(encoding="utf-8").strip()).decode("utf-8").splitlines()
    assert len(sig_lines) == 4, f"expected 4 minisign lines, got {len(sig_lines)}"
    assert sig_lines[2].startswith("trusted comment: "), sig_lines[2]
    trusted = sig_lines[2][len("trusted comment: "):]
    sig_raw = base64.b64decode(sig_lines[1].strip())
    assert len(sig_raw) == 74 and sig_raw[:2] == b"ED", f"unexpected sig header {sig_raw[:2]!r}"
    assert sig_raw[2:10] == key_id, "key id mismatch"
    sig_bytes = sig_raw[10:74]
    global_sig = base64.b64decode(sig_lines[3].strip())
    assert len(global_sig) == 64

    digest = hashlib.blake2b(pkg.read_bytes(), digest_size=64).digest()
    pubkey.verify(sig_bytes, digest)
    pubkey.verify(global_sig, sig_bytes + trusted.encode("utf-8"))
    fields = dict(item.split(":", 1) for item in trusted.split("\t") if ":" in item)
    assert fields.get("version") == expected_version, f"trusted version {fields.get('version')!r} != {expected_version!r}"
    assert fields.get("file") == pkg.name, f"trusted file {fields.get('file')!r} != {pkg.name!r}"
    assert fields.get("timestamp", "").isdigit(), f"bad timestamp in {trusted!r}"
    return trusted


def load_release_verifier(laid_root: Path | None):
    tools_dir = (laid_root / "tools") if laid_root else (ROOT / "switch" / "new" / "tools")
    sys.path.insert(0, str(tools_dir))
    import release
    return release.verify_signature


def verify_with_updater(verifier: Path, pub_b64: str, version: str, pkg: Path, sig_path: Path, work: Path) -> None:
    """An updater's own check (Blood's update.verify.package or Rust's app_update::verify::package) takes the package and
    refuses it once the package, the version or the signed comment is another."""

    def answer(version: str, pkg: Path, signature: str) -> str:
        (work / "asked.pub").write_text(pub_b64, encoding="utf-8")
        (work / "asked.sig").write_text(signature, encoding="utf-8")
        res = subprocess.run(
            [str(verifier), "verify", str(work / "asked.pub"), version, str(pkg), str(work / "asked.sig")],
            capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60,
        )
        said = (res.stdout + res.stderr).strip()
        return said if (res.returncode, said.split(":")[0]) in ((0, "TRUSTED"), (1, "UNTRUSTED")) else f"exit {res.returncode}: {said}"

    signature = sig_path.read_text(encoding="utf-8")
    said = answer(version, pkg, signature)
    assert said == "TRUSTED", f"{verifier.name} rejected {sig_path.name}: {said}"
    other = work / "other" / pkg.name
    other.parent.mkdir(exist_ok=True)
    held = bytearray(pkg.read_bytes())
    held[len(held) // 2] ^= 1
    other.write_bytes(held)
    text = base64.b64decode(signature).decode("utf-8")
    comment = _b64(text.replace("\tversion:", "\tversion:9").encode("utf-8"))
    for what, asked in (("another package", (version, other, signature)), ("another version", ("1.4.4", pkg, signature)),
                        ("another comment", ("9" + version, pkg, comment))):
        said = answer(*asked)
        assert said.startswith("UNTRUSTED"), f"{verifier.name} took {what} with {sig_path.name}: {said}"


def sign_external_python(priv: Ed25519PrivateKey, key_id: bytes, pkg: Path, version: str, out: Path) -> None:
    """Produce a minisign signature outside Blood (independent Python cryptography Ed25519 + BLAKE2b-512)."""
    digest = hashlib.blake2b(pkg.read_bytes(), digest_size=64).digest()
    sig_bytes = priv.sign(digest)
    first = b"ED" + key_id + sig_bytes
    trusted = f"timestamp:1733120000\tfile:{pkg.name}\tversion:{version}"
    global_sig = priv.sign(sig_bytes + trusted.encode("utf-8"))
    body = f"untrusted comment: external python minisign\n{_b64(first)}\ntrusted comment: {trusted}\n{_b64(global_sig)}\n"
    out.write_text(_b64(body.encode("utf-8")), encoding="utf-8")


def prove(
    blood_signer: Path,
    blood_verifier: Path | None,
    rust_signer: Path | None,
    laid_root: Path | None,
    rust_verifier: Path | None = None,
) -> None:
    if not blood_signer.is_file():
        raise SystemExit(f"Blood signer not found: {blood_signer}")
    verify_release = load_release_verifier(laid_root)

    with tempfile.TemporaryDirectory(prefix="bp-prove-signer-") as tmp:
        work = Path(tmp)
        # Multi-chunk file (> 2 MiB) so streaming in 1 MiB pieces is exercised.
        payload = work / "battleplan-1.4.3-x64-setup.exe"
        payload.write_bytes(os.urandom(2 * 1024 * 1024 + 137))

        # 1. Standard minisign 32 MiB scrypt key box (exact default parameters of minisign / rsign).
        secret32, pub32, priv32 = make_minisign_keypair("throwaway-32mib-pass", opslimit=1_048_576, memlimit=33_554_432)
        sig32 = work / "pkg32.sig"
        res = run_signer(blood_signer, version="1.4.3", pkg=payload, out=sig32, secret=secret32, password="throwaway-32mib-pass")
        assert res.returncode == 0, f"32 MiB sign failed (exit {res.returncode}): {res.stderr}"
        trusted = verify_minisign_python(payload, sig32, pub32, "1.4.3")
        key_hex = verify_release(payload, sig32, "1.4.3", pub32)
        if blood_verifier is not None:
            verify_with_updater(blood_verifier, pub32, "1.4.3", payload, sig32, work)
        print(f"PASS 32 MiB scrypt sign & verify (2 MiB+ payload): key={key_hex}, comment={trusted}")

        # 2. Deterministic RFC 8032 check on identical inputs (same version, file, key -> verifiable; note timestamp may tick 1 s).
        sig32_b = work / "pkg32_b.sig"
        res = run_signer(blood_signer, version="1.4.3", pkg=payload, out=sig32_b, secret=secret32, password="throwaway-32mib-pass")
        assert res.returncode == 0
        verify_minisign_python(payload, sig32_b, pub32, "1.4.3")
        sig_a_body = base64.b64decode(sig32.read_text().strip()).decode().splitlines()[1]
        sig_b_body = base64.b64decode(sig32_b.read_text().strip()).decode().splitlines()[1]
        assert sig_a_body == sig_b_body, "RFC 8032 package signature was not deterministic"
        print("PASS deterministic RFC 8032 package signature")

        # 3. minisign 0.7.9 key box with EMPTY password (""): kdf_alg = b"Sc", unencrypted payload (keypair.rs:94).
        secret_empty, pub_empty, _ = make_minisign_keypair("", encrypted=True, opslimit=32_768, memlimit=1_048_576)
        sig_empty = work / "empty_pw.sig"
        res = run_signer(blood_signer, version="1.4.3", pkg=payload, out=sig_empty, secret=secret_empty, password="")
        assert res.returncode == 0, f"minisign 0.7.9 empty-password sign failed (exit {res.returncode}): {res.stderr}"
        verify_minisign_python(payload, sig_empty, pub_empty, "1.4.3")
        verify_release(payload, sig_empty, "1.4.3", pub_empty)
        res_bad = run_signer(blood_signer, version="1.4.3", pkg=payload, out=work / "empty_pw_bad.sig", secret=secret_empty, password="wrong")
        assert res_bad.returncode == 2 and "password" in res_bad.stderr, f"expected wrong-password refusal on empty-pw Sc box: {res_bad.returncode} {res_bad.stderr}"
        print("PASS minisign 0.7.9 empty-password Sc key box (accepted with '', refused with 'wrong')")

        # 4. Unencrypted key box (kdf_alg = \0\0) even when PASSWORD env var is set.
        secret_plain, pub_plain, _ = make_minisign_keypair("", encrypted=False)
        sig_plain = work / "plain.sig"
        res = run_signer(blood_signer, version="1.4.3", pkg=payload, out=sig_plain, secret=secret_plain, password="ignored-password")
        assert res.returncode == 0, f"unencrypted key sign failed (exit {res.returncode}): {res.stderr}"
        verify_minisign_python(payload, sig_plain, pub_plain, "1.4.3")
        verify_release(payload, sig_plain, "1.4.3", pub_plain)
        print("PASS unencrypted key box")

        # 5. Refusals (exit 2 and named error).
        bad_box = bytearray(base64.b64decode(base64.b64decode(secret_plain).decode().splitlines()[1]))
        bad_box[0:2] = b"XX"
        bad_secret = _b64(f"untrusted comment: bad\n{_b64(bytes(bad_box))}\n".encode())
        cases = [
            ("wrong password", dict(version="1.4.3", pkg=payload, secret=secret32, password="wrong"), "password"),
            ("public key in secret slot", dict(version="1.4.3", pkg=payload, secret=pub32, password="x"), "does not hold a minisign secret key"),
            ("corrupt header", dict(version="1.4.3", pkg=payload, secret=bad_secret, password=""), "does not hold a minisign secret key"),
            ("unset key", dict(version="1.4.3", pkg=payload, secret=None, password="x"), "TAURI_SIGNING_PRIVATE_KEY is not set"),
            ("tab in version", dict(version="1.4.3\tversion:9.9.9", pkg=payload, secret=secret_plain, password=""), "is not a release version"),
            ("missing file", dict(version="1.4.3", pkg=work / "nope.exe", secret=secret_plain, password=""), "could not be read"),
        ]
        for label, kwargs, expected_err in cases:
            out_sig = work / f"fail_{label.replace(' ', '_')}.sig"
            res = run_signer(blood_signer, out=out_sig, **kwargs)
            assert res.returncode == 2, f"{label}: expected exit 2, got {res.returncode} ({res.stderr})"
            assert expected_err in res.stderr, f"{label}: expected {expected_err!r} in {res.stderr!r}"
            assert not out_sig.exists(), f"{label}: output file should not exist on failure"
        print(f"PASS {len(cases)} refusal cases (exit 2 with exact reason)")

        # 6. Cross-verification with external signer, optional Rust tools/release-signer, and optional Rust verifier.
        # Note: Rust minisign 0.7.9 adds randomness to signatures whereas Blood emits deterministic RFC 8032;
        # signatures are NOT byte-equal and are compared by cross-verifying each with the other's verifier.
        if blood_verifier is not None:
            sig_ext = work / "external.sig"
            sign_external_python(priv32, b"\x11\x22\x33\x44\x55\x66\x77\x88", payload, "1.4.3", sig_ext)
            verify_with_updater(blood_verifier, pub32, "1.4.3", payload, sig_ext, work)
            verify_release(payload, sig_ext, "1.4.3", pub32)
            print("PASS cross-verification: Blood update.verify.package accepted external signature and Python/release.py accepted Blood signature")

        rust_signed_and_blood_verified = False
        if rust_signer is not None:
            if not rust_signer.is_file():
                raise SystemExit(f"Rust signer not found: {rust_signer}")
            sig_rust = work / "rust32.sig"
            res = run_signer(rust_signer, version="1.4.3", pkg=payload, out=sig_rust, secret=secret32, password="throwaway-32mib-pass")
            assert res.returncode == 0, f"Rust signer failed (exit {res.returncode}): {res.stderr}"
            verify_minisign_python(payload, sig_rust, pub32, "1.4.3")
            verify_release(payload, sig_rust, "1.4.3", pub32)
            if blood_verifier is not None:
                verify_with_updater(blood_verifier, pub32, "1.4.3", payload, sig_rust, work)
                rust_signed_and_blood_verified = True

        rust_verified_blood = False
        if rust_verifier is not None:
            if not rust_verifier.is_file():
                raise SystemExit(f"Rust verifier not found: {rust_verifier}")
            verify_with_updater(rust_verifier, pub32, "1.4.3", payload, sig32, work)
            rust_verified_blood = True

        if rust_signed_and_blood_verified and rust_verified_blood:
            print("PASS two-way cross-verification: Blood update.verify.package verified Rust's signature AND Rust crate verifier verified Blood's signature")
        elif rust_verified_blood:
            print("PASS Rust crate verifier verified Blood's signature (one-way: --rust-signer / --blood-verifier pair not both supplied)")
        elif rust_signed_and_blood_verified:
            print("PASS one-way Rust->Blood verification (Blood verified Rust's signature); Rust crate verifier has NOT verified a Blood signature (--rust-verifier not supplied)")
        else:
            print("NOTE Rust crate verifier has NOT verified a Blood signature (no built --rust-verifier supplied)")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--blood-signer", required=True, type=Path)
    parser.add_argument("--blood-verifier", type=Path, help="Blood parity_setup_update.exe for verifying signatures through update.verify.package")
    parser.add_argument("--rust-signer", type=Path)
    parser.add_argument("--rust-verifier", type=Path, help="rust-verifier of parity/setup-update/reference, to verify Blood's signature")
    parser.add_argument("--laid-root", type=Path)
    args = parser.parse_args(argv)
    prove(
        args.blood_signer.resolve(),
        args.blood_verifier.resolve() if args.blood_verifier else None,
        args.rust_signer.resolve() if args.rust_signer else None,
        args.laid_root.resolve() if args.laid_root else None,
        rust_verifier=args.rust_verifier.resolve() if args.rust_verifier else None,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
