"""Is the Blood encoder faster than the C library? One command, made for a computer that is always busy.

usage: python times.py X8 FRAMES [--films NAME...] [--settings 75 small] [--threads 1 2 4 8] [--minutes 10] [--pairs 6] [--cores 4]
                       [--pictures 8] [--slowed THOUSANDTHS] [--raw FILE]
       python times.py --judge FILE                    says again what --raw kept

FRAMES holds NAME.rgbx, frames of the app: a page, the map standing still and the map moving. If no film is named, each is taken in three sizes:
1920x1080 (page, map, moving), 960x540 (page960 and so on) and 480x270 (page480), where the app's list of sizes for a loop begins. Each must be
drawn by the app at its own size (`battleplan-cli render RECORDING --target map --size 480x270 --hour H --out PNG`): a large frame scaled down
has blurred lines and letters, which no export has. X8 writes the same films with the C library and with Blood by turns, in one process, and
stops if two files are not the same (times.blood). The settings are quality 75, and `small`: 75 with three fifths of the bytes that it takes by
itself, which needs up to six passes. The app also has 60 and 90: `--settings 60 75 90`. Each film gets --pairs rounds at each setting and five
seconds, however long that takes; what is left of --minutes goes to those that had the least time.

A pair is one film written by both sides. On one thread the two take turns picture by picture, and what counts is the processor's cycles of
that thread, which leave out the time it waited for a turn. On several threads whole films follow one another, and what counts is the time on
the clock; the cycles of all threads stand beside it, so that a gain bought with more work is seen. The order changes from pair to pair. Where
Windows counts no cycles, as Wine doesn't, the clock counts on one thread too, and the table says so.

The table shows the median of the pairs' ratios, Blood to C, and an interval that holds the true median with at least 95 percent whatever the
distribution: the sign test turned around, which takes the least and the largest of 6 to 8 ratios, the third and the tenth of 12.

Against `C` means the library as the app uses it; `C side by side` packs the pictures on the same number of threads (native/rival.c), which is
more than the library offers. For the control the same C runs twice, for each film and number of threads. It has an interval too, and not always
around 1: who writes a small film after whom can matter more than chance. So a row says `faster` only if its whole interval lies below 1 and
below that of its control, `slower` only if it lies above both, else `not shown`.

In the end the films at quality 75, or else at the first setting, are written again on --cores whole cores, with as many threads and more; 0
leaves that out. --slowed puts C, slowed on purpose by so many thousandths, in the place of Blood, and tells how many pairs it takes to see
that. On a full computer 3 percent showed in the cycles of one thread after 6 to 30 pairs, for the page of 480x270 after 90. The cycles of all
threads needed 17 to 150, the time on the clock of several threads hundreds: there only large differences show.

It ends with 0 only if every row says `faster`.
"""
import argparse
from collections import Counter
from math import comb
from pathlib import Path
import random
from statistics import median
import subprocess
import sys

from build import started

FEWEST_PAIRS = 6
MOST_WORK_ELSEWHERE = 1.02
AGAINST = {"library": "C", "rival": "C side by side"}
OURS = ("ours", "slow library", "slow rival")
FILMS = [scene + size for size in ("", "960", "480") for scene in ("page", "map", "moving")]


def interval(values, confidence=0.95):
    """The two values that hold the true median between them with this confidence, or None if there are too few."""
    ordered, count, outside, cut = sorted(values), len(values), 0.0, -1
    while cut + 1 < count // 2:
        outside += comb(count, cut + 1) / 2 ** count
        if 2 * outside > 1 - confidence:
            break
        cut += 1
    return None if cut < 0 else (ordered[cut], ordered[count - 1 - cut])


def verdict(ratios, control):
    """What the pairs show, given the ratios of C to itself in the same places."""
    held, chance = interval(ratios), interval(control)
    if held is None or chance is None:
        return "too few pairs"
    return "faster" if held[1] < min(1, chance[0]) else "slower" if held[0] > max(1, chance[1]) else "not shown"


def told(ratios):
    held = interval(ratios)
    return f"{median(ratios):.3f}  {f'{held[0]:.3f} to {held[1]:.3f}' if held else '-':16}" if ratios else f"{'-':23}"


class Runs:
    """What one start of X8 printed (times.blood)."""

    def __init__(self, text):
        self.films, self.sizes, self.runs, self.others, self.processors, self.slowed = [], {}, {}, [], 0, 0
        for line in text.splitlines():
            word, *rest = line.split("\t")
            if word == "start":
                self.processors, self.slowed = map(int, rest)
            elif word == "film":
                self.films.append((rest[0], rest[1], int(rest[2])))
                self.sizes[rest[0]] = rest[5] if len(rest) > 5 else ""
            elif word == "run":
                film, setting, turn, threads, side, clock, own_cycles, all_cycles, others = rest
                self.runs[film, setting, int(threads), side, int(turn)] = {"clock": int(clock), "own cycles": int(own_cycles), "all cycles": int(all_cycles)}
                self.others.append(int(others))
        self.threads = sorted({key[2] for key in self.runs} - {0})
        self.counts_cycles = all(run["own cycles"] and run["all cycles"] for run in self.runs.values())
        self.ours = next((side for side in OURS if any(key[3] == side for key in self.runs)), None)

    def rounds(self, film, setting, threads, side):
        return {key[4]: run for key, run in self.runs.items() if key[:4] == (film, setting, threads, side)}

    def ratios(self, film, setting, threads, side, against, what):
        """One for each round in which both ran. Beside films on several threads the library runs once a round, under 0 threads. `what` is the
        clock where there are no cycles."""
        what = what if self.counts_cycles else "clock"
        ours = self.rounds(film, setting, threads, side)
        theirs = self.rounds(film, setting, 0 if against == "library" and threads > 1 else threads, against)
        return [ours[turn][what] / theirs[turn][what] for turn in sorted(ours.keys() & theirs.keys())]

    def our_name(self, threads):
        return self.ours if self.ours == "ours" else "slow library" if threads == 1 else "slow rival"

    def milliseconds(self, film, setting, threads, side):
        """The middle one, for one picture."""
        pictures = next(count for name, at, count in self.films if (name, at) == (film, setting))
        return median(run["clock"] for run in self.rounds(film, setting, threads, side).values()) / pictures / 1e6

    def judged_by(self, threads):
        return "own cycles" if threads == 1 else "clock"

    def control(self, film, threads, what):
        """The ratios of C to itself. They are taken at one setting only."""
        again, once = ("library again", "library") if threads == 1 else ("rival again", "rival")
        return [ratio for name, setting, _ in self.films if name == film for ratio in self.ratios(film, setting, threads, again, once, what)]


def judge(runs):
    """Prints the table of one start and gives the verdicts."""
    seen, verdicts, medians = sorted(runs.others), Counter(), {}
    pictures = max(count for _, _, count in runs.films)
    print(f"\n{runs.processors} processors, {pictures} pictures a film. Other programs took {median(seen):.0f} percent of the computer ({seen[0]} to {seen[-1]}).")
    if not runs.counts_cycles:
        print("This computer counts no cycles: `cycles` is the time on the clock as well, and one thread is judged by it.")
    print(f"\n{'C against itself':18}{'threads':>7}{'pairs':>7}  time   95 % interval     cycles 95 % interval")
    for film in dict.fromkeys(name for name, _, _ in runs.films):
        for threads in runs.threads:
            clock, work = (runs.control(film, threads, what) for what in ("clock", "own cycles" if threads == 1 else "all cycles"))
            print(f"{film:18}{threads:7}{len(clock):7}  {told(clock)}  {told(work)}")
    print(f"\n{'film':10}{'setting':8}{'threads':>7}  {'against':15}{'ms: C':>8}{'ours':>8}{'pairs':>7}  time   95 % interval     cycles 95 % interval     {runs.ours or 'nobody'} is")
    for film, setting, _ in runs.films:
        for threads in runs.threads:
            ours, what = runs.our_name(threads), runs.judged_by(threads)
            for against, name in AGAINST.items():
                ratios = runs.ratios(film, setting, threads, ours, against, what)
                if not ratios:
                    continue
                clock = runs.ratios(film, setting, threads, ours, against, "clock")
                work = ratios if threads == 1 else runs.ratios(film, setting, threads, ours, against, "all cycles")
                said = verdict(ratios, runs.control(film, threads, what))
                if threads == 1 and runs.counts_cycles and median(run["all cycles"] / run["own cycles"] for run in runs.rounds(film, setting, threads, ours).values()) > MOST_WORK_ELSEWHERE:
                    said = "nothing: other threads worked for it too"
                verdicts[said] += 1
                medians.setdefault((runs.sizes[film], threads, name), []).append(median(ratios))
                theirs = runs.milliseconds(film, setting, 0 if against == "library" and threads > 1 else threads, against)
                print(f"{film:10}{setting:8}{threads:7}  {name:15}{theirs:8.2f}{runs.milliseconds(film, setting, threads, ours):8.2f}{len(ratios):7}  {told(clock)}  {told(work)}  {said}")
    print(f"\nThe least and the largest of the ratios that count, {'cycles' if runs.counts_cycles else 'time'} on one thread and time on several:")
    for (size, threads, name), some in medians.items():
        print(f"  {size:10}{threads:3} threads against {name:15}{min(some):.2f} to {max(some):.2f}")
    return verdicts


def pairs_needed(ratios, control, slowed, chance=0.9, tries=1000):
    """The fewest pairs with which at least so many of the tries say `slower`. They are drawn again and again from these, and as many for the
    control, all moved so that the medians are the difference that was made and none: only the scatter counts, not what this run measured."""
    dice, moved, middle = random.Random(8), (1 + slowed / 1000) / median(ratios), median(control)
    ratios, control = [ratio * moved for ratio in ratios], [ratio / middle for ratio in control]
    for count in (*range(FEWEST_PAIRS, 20), *range(20, 60, 5), *range(60, 600, 30)):
        if sum(verdict(dice.choices(ratios, k=count), dice.choices(control, k=count)) == "slower" for _ in range(tries)) >= chance * tries:
            return str(count)
    return "more than 570"


def tell_pairs_needed(runs):
    if not runs.counts_cycles:
        sys.exit("C is slowed by so many cycles, and this computer counts none")
    print(f"\nPairs until 9 of 10 tries show C slowed by {runs.slowed / 10:g} percent as slower, with the scatter of the pairs above:")
    for film, setting, _ in runs.films:
        for threads in runs.threads:
            side, against = runs.our_name(threads), "library" if threads == 1 else "rival"
            for what in ("own cycles",) if threads == 1 else ("clock", "all cycles"):
                ratios = runs.ratios(film, setting, threads, side, against, what)
                control = runs.control(film, threads, what)
                if ratios and control:
                    print(f"  {film:10}{setting:8}{threads:2} threads, {'cycles' if 'cycles' in what else 'time':7}{pairs_needed(ratios, control, runs.slowed):>14}   (measured {told(ratios).strip()}, {len(ratios)} pairs)")


def measured(given, settings, threads, cores, minutes):
    """Starts X8 and hands on what it prints, so that a long run shows that it goes on."""
    words = {"frames": given.frames.resolve().as_posix(), "films": ",".join(given.films), "settings": ",".join(settings), "threads": ",".join(map(str, threads)),
             "pictures": given.pictures, "minutes": minutes, "rounds": given.pairs, "cores": cores, "slowed": given.slowed}
    text = []
    with subprocess.Popen([*started(given.program.resolve()), "times", *(f"{name}={value}" for name, value in words.items())], stdout=subprocess.PIPE, text=True, encoding="utf-8") as process:
        for line in process.stdout:
            text.append(line)
            if sys.stderr.isatty():
                print(f"\r{len(text)} films written", end="", file=sys.stderr, flush=True)
    if process.returncode:
        sys.exit(f"X8 ended with {process.returncode}, so nothing is judged")
    return "".join(text)


def main(words):
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("program", type=Path, nargs="?")
    parser.add_argument("frames", type=Path, nargs="?")
    parser.add_argument("--films", nargs="+", default=FILMS)
    parser.add_argument("--settings", nargs="+", default=["75", "small"])
    parser.add_argument("--threads", type=int, nargs="+", default=[1, 2, 4, 8])
    parser.add_argument("--pictures", type=int, default=8)
    parser.add_argument("--minutes", type=int, default=10)
    parser.add_argument("--pairs", type=int, default=FEWEST_PAIRS)
    parser.add_argument("--cores", type=int, default=4)
    parser.add_argument("--slowed", type=int, default=0)
    parser.add_argument("--raw", type=Path)
    parser.add_argument("--judge", type=Path)
    given = parser.parse_args(words)
    if given.judge:
        text = given.judge.read_text(encoding="utf-8")
    elif given.program and given.frames:
        few_cores = given.cores and [count for count in given.threads if count >= max(given.cores, 2)]
        text = measured(given, given.settings, given.threads, 0, given.minutes * 4 // 5 if few_cores else given.minutes)
        if few_cores:
            text += measured(given, ["75" if "75" in given.settings else given.settings[0]], few_cores, given.cores, given.minutes // 5)
        if given.raw:
            given.raw.write_text(text, encoding="utf-8", newline="\n")
    else:
        parser.error("name X8 and the folder of the frames")
    verdicts = Counter()
    for part in text.split("start\t")[1:]:
        runs = Runs("start\t" + part)
        verdicts += judge(runs)
        if runs.ours != "ours":
            tell_pairs_needed(runs)
    print(f"\n{verdicts.total()} rows: {', '.join(f'{count} {said}' for said, count in verdicts.most_common())}")
    return set(verdicts) != {"faster"}


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
