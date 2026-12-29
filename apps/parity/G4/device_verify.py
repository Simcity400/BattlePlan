"""What a device got from our player, held against the Rust app's own blocks. On Windows, about a minute and a half:

    HERE=room python device_verify.py RUST OURS [TAPE]      RUST and OURS as in compare.py; TAPE is one that the app wrote

1. A converter written anew in Python (after crates/viewer-audio/src/sdl.rs) gives every block that Rust's own converter made of
   made-up mixes (`RUST sound pure`): the same hash for each.
2. Every block that ours mixed for a tape of the app's engine has Rust's hash and peak.
3. The Python converter turns those blocks into what four made devices have to get: 44,100 Hz, 48,000 Hz as floats and as whole
   numbers, and a device that is changed half way. All is equal bit for bit, and a number that is none is refused.
4. One such number, and one last digit more, put into what the device got, are both found.
"""
from array import array
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

MIXER_RATE = 44100
ZERO_CROSSINGS = 5
SAMPLES_PER_ZC = 1 << (16 // 2 + 1)  # 512
FILTER_SIZE = SAMPLES_PER_ZC * ZERO_CROSSINGS + 1  # 2561
DIVBY32768 = struct.unpack("<f", struct.pack("<f", 1.0 / 32768.0))[0]
F32_PI = struct.unpack("<f", struct.pack("<f", math.pi))[0]
F32_1E_21 = struct.unpack("<f", struct.pack("<f", 1.0e-21))[0]


def f32(x):
    return struct.unpack("<f", struct.pack("<f", x))[0]


# Rust's sines and powers are those of the C library it runs with, and near silence the last digit of the filter decides: on Windows
# the very same functions are taken, so there every block has to have Rust's hash. Python's own miss it.
IS_EXACT = os.name == "nt"
if IS_EXACT:
    import ctypes

    ucrt = ctypes.CDLL("ucrtbase")
    ucrt.sinf.restype, ucrt.sinf.argtypes = ctypes.c_float, [ctypes.c_float]
    ucrt.pow.restype, ucrt.pow.argtypes = ctypes.c_double, [ctypes.c_double, ctypes.c_double]
    sinf, power = ucrt.sinf, ucrt.pow
else:
    sinf, power = (lambda x: f32(math.sin(x))), (lambda x, y: x**y)


def bessel(x):
    half = x / 2.0
    i0 = 1.0
    f = 1.0
    i = 1
    while True:
        diff = power(half, float(i * 2)) / power(f, 2.0)
        if diff < F32_1E_21:
            break
        i0 += diff
        i += 1
        f *= float(i)
    return i0


def build_filter():
    decibels = 80.0
    beta = 0.1102 * (decibels - 8.7)
    length = FILTER_SIZE
    last = length - 1
    half = last // 2
    denom = bessel(beta)
    table = [0.0] * FILTER_SIZE
    diffs = [0.0] * FILTER_SIZE
    table[0] = 1.0
    for i in range(1, length):
        pos = ((i - last) / 2.0) / float(half)
        kaiser = bessel(beta * math.sqrt(1.0 - power(pos, 2.0))) / denom
        table[length - i] = f32(kaiser)
    for i in range(1, FILTER_SIZE):
        x = f32(f32(f32(float(i)) / f32(float(SAMPLES_PER_ZC))) * F32_PI)
        table[i] = f32(table[i] * f32(sinf(x) / x))
        diffs[i - 1] = f32(table[i] - table[i - 1])
    diffs[FILTER_SIZE - 1] = 0.0
    return table, diffs


FILTER_TABLE, FILTER_DIFFS = build_filter()


def padding_for(in_rate, out_rate):
    if in_rate == out_rate:
        return 0
    if in_rate > out_rate:
        return int(math.ceil(f32(float(SAMPLES_PER_ZC * in_rate)) / f32(float(out_rate))))
    return SAMPLES_PER_ZC


def resample_channels(chans, in_rate, out_rate, left, right, inp):
    rate = float(in_rate)
    step = 1.0 / float(f32(float(out_rate)))
    ratio = float(f32(f32(float(out_rate)) / f32(float(in_rate))))
    pad = padding_for(in_rate, out_rate)
    frames = len(inp) // chans
    out_frames = int(frames * ratio)
    if out_frames <= 0:
        return []
    table = FILTER_TABLE
    diffs = FILTER_DIFFS
    out = [0.0] * (out_frames * chans)
    t = 0.0
    for of in range(out_frames):
        source = int(t * rate)
        at = source / rate
        nxt = (source + 1) / rate
        first = 1.0 - ((nxt - t) / (nxt - at))
        first_idx = int(first * SAMPLES_PER_ZC)
        second = 1.0 - first
        second_idx = int(second * SAMPLES_PER_ZC)
        for c in range(chans):
            s = 0.0
            idx = first_idx
            j = 0
            while idx < FILTER_SIZE:
                fr = source - j
                val = left[(pad + fr) * chans + c] if fr < 0 else inp[fr * chans + c]
                s = f32(s + f32(val * (table[idx] + first * diffs[idx])))
                j += 1
                idx += SAMPLES_PER_ZC
            idx = second_idx
            j = 0
            while idx < FILTER_SIZE:
                fr = source + 1 + j
                val = right[(fr - frames) * chans + c] if fr >= frames else inp[fr * chans + c]
                s = f32(s + f32(val * (table[idx] + second * diffs[idx])))
                j += 1
                idx += SAMPLES_PER_ZC
            out[of * chans + c] = s
        t += step
    return out


def round_ties_even(x):
    return int(round(x))


def s16_scalar(sample):
    if sample >= 1.0:
        return 32767
    if sample <= -1.0:
        return -32768
    return int(f32(sample * 32767.0))


def s16_sse2(samples, offset):
    n = len(samples)
    out = []
    idx = 0
    addr = offset % 16
    while idx < n and (addr % 16) != 0:
        out.append(s16_scalar(samples[idx]))
        idx += 1
        addr += 2
    if ((offset + idx * 4) % 16) == 0:
        while n - idx >= 8:
            for k in range(idx, idx + 8):
                s = samples[k]
                if s < -1.0:
                    s = -1.0
                elif s > 1.0:
                    s = 1.0
                out.append(round_ties_even(f32(s * 32767.0)))
            idx += 8
    while idx < n:
        out.append(s16_scalar(samples[idx]))
        idx += 1
    return out


SURROUND = f32(0.571)


def up_mix(stereo, channels):
    if channels == 2:
        return stereo
    if channels == 4:
        out = []
        for i in range(0, len(stereo), 2):
            out.extend((stereo[i], stereo[i + 1], stereo[i], stereo[i + 1]))
        return out
    if channels in (6, 8):
        out = []
        for i in range(0, len(stereo), 2):
            lf, rf = stereo[i], stereo[i + 1]
            ce = f32(f32(lf + rf) * 0.5)
            s0 = f32(SURROUND * f32(lf + f32(lf - f32(0.5 * ce))))
            s1 = f32(SURROUND * f32(rf + f32(rf - f32(0.5 * ce))))
            if channels == 6:
                out.extend((s0, s1, ce, 0.0, lf, rf))
                continue
            lb, rb = lf, rf
            lf, rf = s0, s1
            ls = f32(f32(lf + lb) * 0.5)
            rs = f32(f32(rf + rb) * 0.5)
            lf = f32(lf + f32(lf - ls))
            rf = f32(rf + f32(rf - rs))
            lb = f32(lb + f32(lb - ls))
            rb = f32(rb + f32(rb - rs))
            out.extend((f32(0.5 * lf), f32(0.5 * rf), ce, 0.0, f32(0.5 * lb), f32(0.5 * rb), ls, rs))
        return out
    return None


class IndependentStream:
    """Independent Python port of SDL 2.0.20's Stream conversion (`crates/viewer-audio/src/sdl.rs`)."""

    def __init__(self, rate, channels, s16):
        self.rate = rate
        self.channels = channels
        self.s16 = s16
        self.resampled = min(channels, 2)
        self.pad = padding_for(MIXER_RATE, rate)
        self.first = True
        self.state = [0.0] * (self.pad * self.resampled)
        self.held = []
        self.staging = []
        self.out = bytearray()

    def put_block(self, mix_words, return_f32_list=False):
        produced = [] if return_f32_list else None
        staging = self.pad * 2
        pos = 0
        n = len(mix_words)
        while pos < n:
            if not self.staging and (n - pos) >= staging:
                self._put_internal(mix_words[pos:], produced)
                return produced
            if len(self.staging) + (n - pos) < staging:
                self.staging.extend(mix_words[pos:])
                return produced
            take = staging - len(self.staging)
            self.staging.extend(mix_words[pos : pos + take])
            staged = self.staging
            self.staging = []
            self._put_internal(staged, produced)
            pos += take
        return produced

    def _put_internal(self, mix_words, produced):
        if self.rate == MIXER_RATE and self.channels == 2 and self.s16:
            flt = [f32(float(w) * DIVBY32768) for w in mix_words]
            if produced is not None:
                produced.extend(flt)
            self.out.extend(array("h", mix_words).tobytes())
            return
        flt = [f32(float(w) * DIVBY32768) for w in mix_words]
        if self.rate == MIXER_RATE:
            if self.channels == 1:
                converted = [f32(f32(flt[i] + flt[i + 1]) * 0.5) for i in range(0, len(flt), 2)]
            else:
                converted = up_mix(flt, self.channels)
            offset = 0
        else:
            chans = self.resampled
            pre = [f32(f32(flt[i] + flt[i + 1]) * 0.5) for i in range(0, len(flt), 2)] if chans == 1 else flt
            work = [] if self.first else self.held
            self.first = False
            work.extend(pre)
            offset = (len(work) * 4) % 16
            needed = self.pad * chans
            split = len(work) - min(needed, len(work))
            tail = work[split:]
            body = work[:split]
            if not body:
                out = []
            else:
                out = resample_channels(chans, MIXER_RATE, self.rate, self.state, tail, body)
                keep = min(needed, len(body))
                self.state[len(self.state) - keep :] = body[len(body) - keep :]
            self.held = tail
            converted = out if self.channels == 1 else up_mix(out, self.channels)
        if self.s16:
            words = s16_sse2(converted, offset)
            if produced is not None:
                produced.extend(f32(float(w) * DIVBY32768) for w in words)
            self.out.extend(array("h", words).tobytes())
        else:
            if produced is not None:
                produced.extend(converted)
            self.out.extend(array("f", converted).tobytes())


def fnv1a_bytes(raw_bytes):
    h = 0xCBF29CE484222325
    mask = 0xFFFFFFFFFFFFFFFF
    for b in raw_bytes:
        h = ((h ^ b) * 0x100000001B3) & mask
    return f"{h:016x}"


def f32_ulp_diff(u_e, u_a, f_e, f_a):
    """Exact IEEE-754 float32 ULP distance. Returns None if either operand is NaN or Inf."""
    if math.isnan(f_e) or math.isnan(f_a) or math.isinf(f_e) or math.isinf(f_a):
        return None
    if u_e == u_a:
        return 0
    if (u_e & 0x7FFFFFFF) == 0 and (u_a & 0x7FFFFFFF) == 0:
        return 0
    ord_e = (0x80000000 - u_e) if (u_e & 0x80000000) else (u_e + 0x80000000)
    ord_a = (0x80000000 - u_a) if (u_a & 0x80000000) else (u_a + 0x80000000)
    return abs(ord_e - ord_a)


def compare_bytes(label, expected, actual, s16, max_ulps=0):
    if len(expected) != len(actual):
        raise AssertionError(f"{label}: byte length mismatch expected={len(expected)} actual={len(actual)}")
    if s16:
        if expected == actual:
            print(f"INDEPENDENT CHECK {label}: {len(actual)} bytes, 0 diffs (bit-exact)", flush=True)
            return
        diffs = 0
        first_at = None
        for i in range(0, len(actual), 2):
            e = struct.unpack_from("<h", expected, i)[0]
            a = struct.unpack_from("<h", actual, i)[0]
            if e != a:
                diffs += 1
                if first_at is None:
                    first_at = (i // 2, e, a)
        raise AssertionError(f"{label}: {diffs} S16 samples differ (first={first_at})")

    # Always scan all F32 samples to reject NaN/Inf even when max_ulps == 0.
    diffs = 0
    over_ulps = 0
    max_seen_ulp = 0
    first_bad = None
    for i in range(0, len(actual), 4):
        u_e = struct.unpack_from("<I", expected, i)[0]
        u_a = struct.unpack_from("<I", actual, i)[0]
        f_e = struct.unpack_from("<f", expected, i)[0]
        f_a = struct.unpack_from("<f", actual, i)[0]
        ulps = f32_ulp_diff(u_e, u_a, f_e, f_a)
        if ulps is None:
            raise AssertionError(f"{label}: non-finite sample at index {i // 4} (expected={f_e}, actual={f_a})")
        if ulps > 0:
            diffs += 1
            if ulps > max_seen_ulp:
                max_seen_ulp = ulps
            if ulps > max_ulps:
                over_ulps += 1
                if first_bad is None:
                    first_bad = (i // 4, f_e, f_a, ulps)
    if over_ulps > 0:
        raise AssertionError(
            f"{label}: {over_ulps} samples exceed max_ulps={max_ulps} (max_seen_ulp={max_seen_ulp}, total_diffs={diffs}, first={first_bad})"
        )
    if diffs == 0:
        print(f"INDEPENDENT CHECK {label}: {len(actual)} bytes, 0 diffs (bit-exact, 0 NaN/Inf)", flush=True)
    else:
        print(
            f"INDEPENDENT CHECK {label}: {len(actual)} bytes, max_ulp={max_seen_ulp} <= {max_ulps} ({diffs} 1-ULP cross-libm diffs, 0 NaN/Inf)",
            flush=True,
        )


def verify_pure_from_rust(pure_txt_path):
    """Feed Rust's own literal `put` i16 blocks from `reference5.exe sound pure` through IndependentStream."""
    lines = Path(pure_txt_path).read_text(encoding="utf-8").splitlines()
    stream = None
    devices = 0
    puts = 0
    exact_matches = 0
    i = 0
    while i < len(lines):
        line = lines[i]
        parts = line.split()
        if not parts:
            i += 1
            continue
        if parts[0] == "device":
            rate, chans, s16 = int(parts[1]), int(parts[2]), int(parts[3]) == 1
            expect = lines[i + 1].strip()
            valid = chans in (1, 2, 4, 6, 8) and rate > 0
            if (expect == "= taken") != valid:
                raise AssertionError(f"pure device mismatch on {line}: {expect}")
            stream = IndependentStream(rate, chans, s16) if valid else None
            devices += 1
            i += 2
            continue
        if parts[0] == "put":
            mix = [int(x) for x in parts[1:]]
            expect_parts = lines[i + 1].split()
            exp_len = int(expect_parts[1])
            exp_hash = expect_parts[2]
            got = stream.put_block(mix, return_f32_list=True)
            if len(got) != exp_len:
                raise AssertionError(f"pure put length mismatch: got={len(got)} expected={exp_len}")
            got_hash = fnv1a_bytes(array("f", got).tobytes())
            if got_hash == exp_hash:
                exact_matches += 1
            elif IS_EXACT or stream.rate == MIXER_RATE:
                raise AssertionError(f"pure {stream.rate} Hz {stream.channels} channels s16={stream.s16}: put {puts} hash mismatch: got={got_hash} expected={exp_hash}")
            puts += 1
            i += 2
            continue
        i += 1
    print(f"INDEPENDENT CHECK rust-pure-blocks: {devices} devices, {puts} Rust put blocks ({exact_matches} with Rust's hash)", flush=True)


def verify_capture(rust_tape_path, raw_dir):
    rust_blocks = []
    for line in Path(rust_tape_path).read_text(encoding="utf-8").splitlines():
        if line.startswith("B "):
            parts = line.split()
            rust_blocks.append((int(parts[1]), parts[2], int(parts[3])))

    mix_raw = Path(raw_dir, "mix_44100_s16.raw").read_bytes()
    total_expected_bytes = sum(frames * 4 for frames, _, _ in rust_blocks)
    if len(mix_raw) != total_expected_bytes:
        raise AssertionError(f"mix_44100_s16.raw length {len(mix_raw)} != Rust tape {total_expected_bytes}")

    # Step 1: Independently verify EVERY block hash & peak in mix_44100_s16.raw against Rust's tape.
    blocks_words = []
    off = 0
    for idx, (frames, rust_hash, rust_peak) in enumerate(rust_blocks):
        chunk = mix_raw[off : off + frames * 4]
        off += frames * 4
        got_hash = fnv1a_bytes(chunk)
        if got_hash != rust_hash:
            raise AssertionError(f"block {idx}: mix hash {got_hash} != Rust tape hash {rust_hash}")
        words = array("h")
        words.frombytes(chunk)
        peak = max((abs(w) for w in words), default=0)
        if peak != rust_peak:
            raise AssertionError(f"block {idx}: peak {peak} != Rust tape peak {rust_peak}")
        blocks_words.append(words)
    print(f"INDEPENDENT CHECK mix-vs-rust-tape: {len(rust_blocks)} blocks, 0 hash/peak diffs", flush=True)

    # Step 2: Independently convert those Rust-verified blocks into 44100 F32, 48000 F32, 48000 S16, and switch A/B.
    half_frames = max(len(rust_blocks) // 2, 1) * 1024
    s44 = IndependentStream(44100, 2, False)
    s48 = IndependentStream(48000, 2, False)
    s48s = IndependentStream(48000, 2, True)
    swa = IndependentStream(44100, 2, False)
    swb = IndependentStream(48000, 2, False)
    switched = False
    swa_frames = 0
    for words in blocks_words:
        s44.put_block(words)
        s48.put_block(words)
        s48s.put_block(words)
        if not switched and swa_frames >= half_frames:
            switched = True
        if switched:
            swb.put_block(words)
        else:
            swa.put_block(words)
            swa_frames += len(words) // 2

    compare_bytes("44100-f32", bytes(s44.out), Path(raw_dir, "out_44100_f32.raw").read_bytes(), False, max_ulps=0)
    compare_bytes("48000-f32", bytes(s48.out), Path(raw_dir, "out_48000_f32.raw").read_bytes(), False, max_ulps=0)
    compare_bytes("48000-s16", bytes(s48s.out), Path(raw_dir, "out_48000_s16.raw").read_bytes(), True, max_ulps=0)
    compare_bytes("switch-a-44100", bytes(swa.out), Path(raw_dir, "switch_a_44100.raw").read_bytes(), False, max_ulps=0)
    compare_bytes("switch-b-48000", bytes(swb.out), Path(raw_dir, "switch_b_48000.raw").read_bytes(), False, max_ulps=0)


def run_timed(label, program, args, folder):
    seen = (lambda p: f"Z:{p}") if os.name != "nt" else str
    home = folder / "home"
    (home / "cache").mkdir(parents=True, exist_ok=True)
    env = dict(
        os.environ,
        LOCALAPPDATA=seen(home),
        APPDATA=seen(home),
        BATTLEPLAN_CACHE=seen(home / "cache"),
        WINEDLLOVERRIDES="winedbg.exe=d",
    )
    cmd = ["/usr/bin/time", "-v", "wine", str(program), *map(str, args)]
    if os.name == "nt":
        cmd = [str(program), *map(str, args)]
    done = subprocess.run(cmd, cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
    combined = done.stdout + "\n" + done.stderr
    rss = None
    elapsed = None
    for line in combined.splitlines():
        m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", line)
        if m:
            rss = int(m.group(1))
        m2 = re.search(r"Elapsed \(wall clock\) time.*:\s*(\S+)", line)
        if m2:
            elapsed = m2.group(1)
    print(f"TIMED {label}: exit={done.returncode} max_rss_kb={rss} ({(rss or 0)/1024:.1f} MB) wall={elapsed}", flush=True)
    if done.returncode != 0:
        for line in combined.splitlines():
            if line.strip() and "fixme:" not in line and "err:" not in line and not line.startswith("\t"):
                print("  ", line, flush=True)
    return done.returncode, rss


def main():
    if len(sys.argv) >= 2 and sys.argv[1] == "--verify-only":
        verify_capture(sys.argv[2], sys.argv[3])
        return
    if not IS_EXACT:
        sys.exit("run it on Windows: only there the converter below has Rust's own sines")
    data = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
    seen = (lambda p: f"Z:{p}") if os.name != "nt" else str
    rust = sys.argv[1]
    ours = str(Path(sys.argv[2]).absolute())
    here = Path.cwd()
    cache_rust = seen(here / "cache-rust")
    cache_ours = seen(here / "cache-ours")
    stack = f"{data}/stacks/uk"
    game = f"{data}/game"
    names = f"{data}/work/C3/names"

    # 0. Feed Rust's own literal `put` blocks from `reference5.exe sound pure` into IndependentStream.
    pure_dir = here / "pure_check"
    pure_dir.mkdir(exist_ok=True)
    rc0, _ = run_timed("rust-pure-20", rust, ["sound", "pure", "--seed", "1", "--count", "20", "--out", "rust_pure"], pure_dir)
    if rc0 != 0:
        sys.exit(rc0)
    verify_pure_from_rust(pure_dir / "rust_pure/pure.txt")

    # 1. A tape of the app itself when one is named, else what the app's engine makes of 300 made-up pictures.
    dev_dir = here / "dev"
    dev_dir.mkdir(exist_ok=True)
    if len(sys.argv) > 3:
        tape_path = Path(sys.argv[3]).absolute()
    else:
        tape_path = dev_dir / "rust_tape/play.tape"
        rc, _ = run_timed("rust-tape", rust, ["sound", "play", "--game", game, "--user", stack, "--cache", cache_rust, "--seed", "33", "--count", "300", "--out", "rust_tape"], dev_dir)
        if rc != 0:
            sys.exit(rc)
    rc, _ = run_timed(
        "blood-device",
        ours,
        ["device", seen(tape_path), "dev_report.txt", game, stack, cache_ours, names, "vanilla", "raw_out"],
        dev_dir,
    )
    if rc != 0:
        sys.exit(rc)
    print(f"=== DEVICE REPORT ({tape_path.name}) ===", flush=True)
    print((dev_dir / "dev_report.txt").read_text().rstrip(), flush=True)
    verify_capture(tape_path, dev_dir / "raw_out")

    # Negative self-check A: injecting NaN into out_48000_f32.raw MUST fail!
    raw_48 = dev_dir / "raw_out/out_48000_f32.raw"
    orig = raw_48.read_bytes()
    mid = (len(orig) // 8) * 4
    nan_bytes = bytearray(orig)
    struct.pack_into("<I", nan_bytes, mid, 0x7FC00000)
    raw_48.write_bytes(bytes(nan_bytes))
    nan_failed = False
    try:
        verify_capture(tape_path, dev_dir / "raw_out")
    except AssertionError as exc:
        nan_failed = "non-finite" in str(exc)
        print(f"NEGATIVE CHECK NaN refused: {exc}", flush=True)
    finally:
        raw_48.write_bytes(orig)
    if not nan_failed:
        raise AssertionError("NaN sample was not refused!")

    # Negative self-check B: one sample moved by one last digit
    digit_bytes = bytearray(orig)
    u_orig = struct.unpack_from("<I", digit_bytes, mid)[0]
    struct.pack_into("<I", digit_bytes, mid, u_orig + 1)
    raw_48.write_bytes(bytes(digit_bytes))
    digit_failed = False
    try:
        verify_capture(tape_path, dev_dir / "raw_out")
    except AssertionError as exc:
        digit_failed = "max_ulps=0" in str(exc)
        print(f"NEGATIVE CHECK one last digit refused: {exc}", flush=True)
    finally:
        raw_48.write_bytes(orig)
    if not digit_failed:
        raise AssertionError("One last digit was not refused!")


if __name__ == "__main__":
    main()
