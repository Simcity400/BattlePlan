"""Makes 60 pictures, lets `parity_g3` write a film of them with each encoder that this computer has, plays each film back picture by picture and holds it against what was drawn.

usage: python films.py PARITY_G3 WORK [--ffmpeg FFMPEG] [--size W H] [--wrong NAME]

A picture shows its own number three times: as sixteen black and white fields, as a bar that moves, and in the colour of its ground, so a picture that is left out, doubled, late or upside
down is found, and so are red and blue that changed places, and another matrix or range of the colours. Films of H.264 may differ from what was drawn by what the encoder leaves out:
at least 34 dB in brightness and in each colour for every picture, and the mean of each of its fields within 4 of 255. A WebP needs 30 dB, a GIF, which has 256 colours, 26.
Every picture has to be most like the one with its own number.

It ends with 0 only when both of Windows' own encoders, the capped one, the GIF and the WebP were written and are right. FFmpeg counts only with --ffmpeg.
--wrong lays a mistake into the pictures that the program gets, but not into those that are compared: `order` swaps two, `colours` red and blue, `late` begins with the second, `range` writes
the colours in full range, `flipped` turns one upside down. Then it has to end with 1.
Needs numpy, OpenCV (its own copy of FFmpeg reads the films) and Pillow.
"""
import argparse
from pathlib import Path
import subprocess
import sys

import cv2
import numpy as np
from PIL import Image

# It says for every picture that it gives the brightness alone, which is what is asked of it.
cv2.utils.logging.setLogLevel(cv2.utils.logging.LOG_LEVEL_ERROR)
COUNT, FPS = 60, 30
WRONG = ("order", "colours", "late", "range", "flipped")


def drawn(size, n):
    """Picture `n`: RGB, plain colours in fields of 16 pixels and more, so that half the colours' places lose nothing."""
    width, height = size
    y, x = np.mgrid[0:height, 0:width]
    out = np.empty((height, width, 3), np.uint8)
    out[..., 0] = 40 + 160 * x // width
    out[..., 1] = 60 + 120 * y // height
    out[..., 2] = 30 + 3 * n
    field = width // 20
    for bit in range(16):
        left = field * (2 + bit)
        out[field:3 * field, left:left + field] = 235 if (n * 1021 + 7 >> bit) & 1 else 20
    left = (n * (width - 4 * field) // COUNT) // 2 * 2
    out[height - 4 * field:height - 2 * field, left:left + 4 * field] = (210, 60, 40)
    out[height - 6 * field:height - 5 * field, width - 6 * field:] = (40, 70, 200)
    return out


def planes(rgb, is_full=False):
    """NV12 in the colours of BT.709 and the range of television, by the sums of the standard and not by ours."""
    r, g, b = (rgb[..., k].astype(np.float64) for k in range(3))
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    u, v = (b - y) / 1.8556, (r - y) / 1.5748
    if is_full:
        y, u, v = y, u + 128, v + 128
    else:
        y, u, v = 16 + y * 219 / 255, 128 + u * 224 / 255, 128 + v * 224 / 255
    mean = lambda c: (c[0::2, 0::2] + c[1::2, 0::2] + c[0::2, 1::2] + c[1::2, 1::2]) / 4
    pairs = np.stack([mean(u), mean(v)], -1).reshape(rgb.shape[0] // 2, rgb.shape[1])
    return np.clip(np.rint(np.vstack([y, pairs])), 0, 255).astype(np.uint8)


def rgb_of(nv12, height):
    """Back again, for what a player gives us as it lies in the file."""
    y = nv12[:height].astype(np.float64)
    pairs = nv12[height:].reshape(height // 2, -1, 2).astype(np.float64)
    u, v = (np.repeat(np.repeat(pairs[..., k], 2, 0), 2, 1) for k in range(2))
    y, u, v = (y - 16) * 255 / 219, (u - 128) * 255 / 224, (v - 128) * 255 / 224
    r, b = y + 1.5748 * v, y + 1.8556 * u
    return np.clip(np.stack([r, (y - 0.2126 * r - 0.0722 * b) / 0.7152, b], -1), 0, 255)


def played(path, size):
    """The film's pictures, a loop's as RGB and a video's as NV12, and when each is shown, in seconds."""
    if path.suffix != ".mp4":
        film = Image.open(path)
        out, times, at = [], [], 0
        for n in range(getattr(film, "n_frames", 1)):
            film.seek(n)
            out.append(np.asarray(film.convert("RGB")).astype(np.float64))
            times.append(at / 1000)
            at += film.info["duration"]
        return out, times, at / 1000
    bright, coloured = (cv2.VideoCapture(str(path), cv2.CAP_FFMPEG) for _ in range(2))
    bright.set(cv2.CAP_PROP_CONVERT_RGB, 0)
    out, times = [], []
    while True:
        (is_there, plane), (is_too, picture) = bright.read(), coloured.read()
        if not is_there or not is_too:
            break
        times.append(bright.get(cv2.CAP_PROP_POS_MSEC) / 1000)
        out.append(as_nv12(plane, picture, size))
    return out, times, len(out) / (bright.get(cv2.CAP_PROP_FPS) or 1)


def as_nv12(plane, picture, size):
    """The planes as they lie in the file. OpenCV 5 gives the brightness alone as it is; the colours are worked out of its second reading, for which it takes the matrix of BT.601 whatever the file
    says, so the same matrix leads back."""
    width, height = size
    if plane.size < width * height or picture.shape != (height, width, 3):
        sys.exit(f"the player gave {plane.shape} and {picture.shape}, not {width} x {height}")
    b, g, r = (picture[..., k].astype(np.float64) for k in range(3))
    y = 0.299 * r + 0.587 * g + 0.114 * b
    mean = lambda c: (c[0::2, 0::2] + c[1::2, 0::2] + c[0::2, 1::2] + c[1::2, 1::2]) / 4
    pairs = [128 + mean(own - y) / most * 224 / 255 for own, most in ((b, 1.772), (r, 1.402))]
    pairs = np.clip(np.rint(np.stack(pairs, -1).reshape(height // 2, width)), 0, 255).astype(np.uint8)
    return np.vstack([plane.reshape(-1)[:width * height].reshape(height, width), pairs])


def decibels(a, b):
    error = np.mean((a.astype(np.float64) - b) ** 2)
    return 99.0 if error == 0 else 10 * np.log10(255 ** 2 / error)


def judge(path, size, right, times_right):
    is_video = path.suffix == ".mp4"
    pictures, times, length = played(path, size)
    faults = []
    if len(pictures) != COUNT:
        return [f"{len(pictures)} pictures, not {COUNT}"], ""
    least, farthest = 99.0, 0.0
    need = 34 if is_video else 26 if path.suffix == ".gif" else 30
    small = [cv2.resize(p, (96, 54), interpolation=cv2.INTER_AREA).astype(np.float64) for p in right]
    for n, own in enumerate(pictures):
        if is_video:
            nv12 = own
            wanted = planes(right[n])
            height = size[1]
            each = [decibels(nv12[:height], wanted[:height])] + [decibels(nv12[height:, k::2], wanted[height:, k::2]) for k in range(2)]
            own = rgb_of(nv12, height)
        else:
            each = [decibels(own[..., k], right[n][..., k]) for k in range(3)]
        least = min(least, *each)
        if min(each) < need:
            faults.append(f"picture {n}: {min(each):.1f} dB")
        shrunk = cv2.resize(own, (96, 54), interpolation=cv2.INTER_AREA)
        likeness = [np.mean((shrunk - other) ** 2) for other in small]
        if int(np.argmin(likeness)) != n:
            faults.append(f"picture {n} is most like {int(np.argmin(likeness))}")
        blocks = lambda c: c[:size[1] // 16 * 16, :size[0] // 16 * 16].reshape(size[1] // 16, 16, size[0] // 16, 16, 3).mean((1, 3))
        apart = np.abs(blocks(own) - blocks(right[n].astype(np.float64))).max()
        farthest = max(farthest, apart)
        if is_video and apart > 4:
            faults.append(f"picture {n}: a field is {apart:.1f} of 255 off")
        if abs(times[n] - n / FPS) > (0.0101 if path.suffix == ".gif" else 0.0021):
            faults.append(f"picture {n} is shown at {times[n]:.4f} s, not {n / FPS:.4f}")
    if abs(length - COUNT / FPS) > 0.011:
        faults.append(f"it lasts {length:.3f} s, not {COUNT / FPS:.3f}")
    return faults, f"at least {least:.1f} dB, a field at most {farthest:.1f} of 255 off"


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("program", type=Path)
    ask.add_argument("work", type=Path)
    ask.add_argument("--ffmpeg")
    ask.add_argument("--size", type=int, nargs=2, default=[960, 540])
    ask.add_argument("--wrong", choices=WRONG)
    given = ask.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    size, work = given.size, given.work
    work.mkdir(parents=True, exist_ok=True)
    right = [drawn(size, n) for n in range(COUNT)]
    sent = list(right)
    if given.wrong == "order":
        sent[20], sent[21] = sent[21], sent[20]
    if given.wrong == "colours":
        sent = [p[..., ::-1] for p in sent]
    if given.wrong == "late":
        sent = sent[1:] + sent[-1:]
    if given.wrong == "flipped":
        sent[30] = sent[30][::-1]
    with open(work / "pictures.rgba", "wb") as pictures, open(work / "planes.nv12", "wb") as others:
        for p in sent:
            pictures.write(np.dstack([p, np.full(p.shape[:2], 255, np.uint8)]).tobytes())
            others.write(planes(p, given.wrong == "range").tobytes())
    words = [str(given.program.resolve()), str(work / "pictures.rgba"), str(work / "planes.nv12"), str(size[0]), str(size[1]), str(FPS), work.resolve().as_posix()]
    told = subprocess.run(words + ([given.ffmpeg] if given.ffmpeg else []), capture_output=True, timeout=600)
    if told.returncode != 0:
        sys.exit(f"the program ended with {told.returncode}: {told.stderr.decode('utf-8', 'replace')}")
    wrong, lines = 0, told.stdout.decode("utf-8").splitlines()
    needed = {"media-card", "media-software", "media-capped", "gif", "webp"} | ({"ffmpeg", "ffmpeg-capped"} if given.ffmpeg else set())
    for line in lines:
        name, file, label, ms = line.split("\t")
        if file == "refused":
            print(f"{name}: refused, {label}")
            wrong += name in needed
            continue
        needed.discard(name)
        faults, said = judge(work / file, size, right, None)
        wrong += len(faults)
        print(f"{name}: {label}, {(work / file).stat().st_size} bytes, {ms} ms, {said}" + ("" if faults else ", every picture right"))
        for fault in faults[:4]:
            print(f"    {fault}")
        if len(faults) > 4:
            print(f"    and {len(faults) - 4} more")
    print(f"{len(lines)} asked, {wrong} faults" + (f", not answered: {sorted(needed)}" if needed else ""))
    return 1 if wrong or (needed - {line.split(chr(9))[0] for line in lines}) else 0


if __name__ == "__main__":
    sys.exit(main())
