"""Is the Blood encoder faster than the C library? One command, made for a computer that is always busy.

usage: python times.py X8 FRAMES [--films NAME...] [--settings 60 75 90 small] [--threads 1 2 4 8] [--minutes 10] [--pairs 6] [--cores 4]
                       [--pictures 8] [--slowed THOUSANDTHS] [--raw FILE]
       python times.py --judge FILE                    says again what --raw kept

FRAMES holds NAME.rgbx, rendered frames of the app; `page`, `map` and `moving` are taken if no film is named. X8 writes the same films with
the C library and with Blood by turns, in one process, and stops if two files are not the same (times.blood). The setting `small` is quality
75 with three fifths of the bytes that it takes by itself. Each film gets --pairs rounds at each setting, however long that takes; what is
left of --minutes goes to those that had the least time. `--settings 75` alone needs about a third of the time.

A pair is one film written by both sides. On one thread the two take turns picture by picture, and what counts is the processor's cycles of
that thread, which leave out the time it waited for a turn. On several threads whole films follow one another, and what counts is the time on
the clock; the cycles of all threads stand beside it, so that a gain bought with more work is seen. The order changes from pair to pair.

The table shows the median of the pairs' ratios, Blood to C, and an interval that holds the true median with at least 95 percent whatever the
distribution: the sign test turned around, which takes the least and the largest of 6 to 8 ratios, the third and the tenth of 12. A row says
`faster` or `slower` only if its whole interval lies on that side of 1. So of 40 rows without any difference one may still claim one: repeat a
row that matters. On a full computer 6 to 9 pairs, once 30, showed a difference of 3 percent in the cycles of one thread. The cycles of all
threads needed 6 to 90, the time on the clock of several threads hundreds: there only large differences show.

Against `C` means the library as the app uses it; `C side by side` packs the pictures on the same number of threads (native/rival.c), which is
more than the library offers. For the control the same C runs twice. Where that does not come out as 1, the rows of that film count for
nothing.

In the end the films at quality 75, or else at the first setting, are written again on --cores whole cores; 0 leaves that out. --slowed puts
C, slowed on purpose by so many thousandths, in the place of Blood, and tells how many pairs it takes to see that.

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


def interval(values, confidence=0.95):
    """The two values that hold the true median between them with this confidence, or None if there are too few."""
    ordered, count, outside, cut = sorted(values), len(values), 0.0, -1
    while cut + 1 < count // 2:
        outside += comb(count, cut + 1) / 2 ** count
        if 2 * outside > 1 - confidence:
            break
        cut += 1
    return None if cut < 0 else (ordered[cut], ordered[count - 1 - cut])


def verdict(ratios):
    held = interval(ratios)
    return "too few pairs" if held is None else "faster" if held[1] < 1 else "slower" if held[0] > 1 else "not shown"


def told(ratios):
    held = interval(ratios)
    return f"{median(ratios):.3f}  {f'{held[0]:.3f} to {held[1]:.3f}' if held else '-':16}" if ratios else f"{'-':23}"


class Runs:
    """What one start of X8 printed (times.blood)."""

    def __init__(self, text):
        self.films, self.runs, self.others, self.processors, self.slowed = [], {}, [], 0, 0
        for line in text.splitlines():
            word, *rest = line.split("\t")
            if word == "start":
                self.processors, self.slowed = map(int, rest)
            elif word == "film":
                self.films.append((rest[0], rest[1], int(rest[2])))
            elif word == "run":
                film, setting, turn, threads, side, clock, own_cycles, all_cycles, others = rest
                self.runs[film, setting, int(threads), side, int(turn)] = {"clock": int(clock), "own cycles": int(own_cycles), "all cycles": int(all_cycles)}
                self.others.append(int(others))
        self.threads = sorted({key[2] for key in self.runs} - {0})
        self.ours = next((side for side in OURS if any(key[3] == side for key in self.runs)), None)

    def rounds(self, film, setting, threads, side):
        return {key[4]: run for key, run in self.runs.items() if key[:4] == (film, setting, threads, side)}

    def ratios(self, film, setting, threads, side, against, what):
        """One for each round in which both ran. Beside films on several threads the library runs once a round, under 0 threads."""
        ours = self.rounds(film, setting, threads, side)
        theirs = self.rounds(film, setting, 0 if against == "library" and threads > 1 else threads, against)
        return [ours[turn][what] / theirs[turn][what] for turn in sorted(ours.keys() & theirs.keys())]

    def our_name(self, threads):
        return self.ours if self.ours == "ours" else "slow library" if threads == 1 else "slow rival"

    def milliseconds(self, film, setting, threads, side):
        """The middle one, for one picture."""
        pictures = next(count for name, at, count in self.films if (name, at) == (film, setting))
        return median(run["clock"] for run in self.rounds(film, setting, threads, side).values()) / pictures / 1e6

    def controls(self, film):
        """The ratios of C to itself, for each way in which a row is judged: {what: ratios}."""
        found = {"own cycles": [], "clock": [], "all cycles": []}
        for name, setting, _ in self.films:
            if name != film:
                continue
            found["own cycles"] += self.ratios(film, setting, 1, "library again", "library", "own cycles")
            for threads in self.threads:
                if threads > 1:
                    for what in ("clock", "all cycles"):
                        found[what] += self.ratios(film, setting, threads, "rival again", "rival", what)
        return {what: ratios for what, ratios in found.items() if ratios}


def judge(runs):
    """Prints the table of one start and gives the verdicts."""
    seen, verdicts, controls = sorted(runs.others), Counter(), {}
    pictures = max(count for _, _, count in runs.films)
    print(f"\n{runs.processors} processors, {pictures} pictures a film. Other programs took {median(seen):.0f} percent of the computer ({seen[0]} to {seen[-1]}).")
    names = {"own cycles": "cycles of one thread", "clock": "time on several threads", "all cycles": "cycles of all threads"}
    print(f"\n{'C against itself':34}{'pairs':>6}  ratio  95 % interval")
    for film in dict.fromkeys(name for name, _, _ in runs.films):
        for what, ratios in runs.controls(film).items():
            controls[film, what] = verdict(ratios) == "not shown"
            print(f"{film:8}{names[what]:26}{len(ratios):6}  {told(ratios)}  {'holds' if controls[film, what] else 'OFF: its rows count for nothing'}")
    print(f"\n{'film':8}{'setting':8}{'threads':>7}  {'against':15}{'ms: C':>8}{'ours':>8}{'pairs':>7}  time   95 % interval     cycles 95 % interval     {runs.ours or 'nobody'} is")
    for film, setting, _ in runs.films:
        for threads in runs.threads:
            ours = runs.our_name(threads)
            for against, name in AGAINST.items():
                what = "own cycles" if threads == 1 else "clock"
                ratios = runs.ratios(film, setting, threads, ours, against, what)
                if not ratios:
                    continue
                clock = runs.ratios(film, setting, threads, ours, against, "clock")
                work = ratios if threads == 1 else runs.ratios(film, setting, threads, ours, against, "all cycles")
                said = verdict(ratios)
                elsewhere = median(run["all cycles"] / run["own cycles"] for run in runs.rounds(film, setting, threads, ours).values())
                if not controls.get((film, what)):
                    said = "nothing: the control is off"
                elif threads == 1 and elsewhere > MOST_WORK_ELSEWHERE:
                    said = "nothing: other threads worked for it too"
                verdicts[said] += 1
                theirs = runs.milliseconds(film, setting, 0 if against == "library" and threads > 1 else threads, against)
                print(f"{film:8}{setting:8}{threads:7}  {name:15}{theirs:8.2f}{runs.milliseconds(film, setting, threads, ours):8.2f}{len(ratios):7}  {told(clock)}  {told(work)}  {said}")
    return verdicts


def pairs_needed(ratios, slowed, chance=0.9, tries=1000):
    """The fewest pairs with which at least so many of the tries say `slower`. They are drawn again and again from these, which are moved so that
    their median is the difference that was made: only their scatter counts, not what this run happened to measure."""
    dice, moved = random.Random(8), (1 + slowed / 1000) / median(ratios)
    ratios = [ratio * moved for ratio in ratios]
    for count in (*range(FEWEST_PAIRS, 20), *range(20, 60, 5), *range(60, 600, 30)):
        if sum(verdict(dice.choices(ratios, k=count)) == "slower" for _ in range(tries)) >= chance * tries:
            return str(count)
    return "more than 570"


def tell_pairs_needed(runs):
    print(f"\nPairs until 9 of 10 tries show C slowed by {runs.slowed / 10:g} percent as slower, with the scatter of the pairs above:")
    for film, setting, _ in runs.films:
        for threads in runs.threads:
            side, against = runs.our_name(threads), "library" if threads == 1 else "rival"
            for what in ("own cycles",) if threads == 1 else ("clock", "all cycles"):
                ratios = runs.ratios(film, setting, threads, side, against, what)
                if ratios:
                    print(f"  {film:8}{setting:8}{threads:2} threads, {'cycles' if 'cycles' in what else 'time':7}{pairs_needed(ratios, runs.slowed):>14}   (measured {told(ratios).strip()}, {len(ratios)} pairs)")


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
    parser.add_argument("--films", nargs="+", default=["page", "map", "moving"])
    parser.add_argument("--settings", nargs="+", default=["60", "75", "90", "small"])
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
        several = [count for count in given.threads if count > 1]
        few_cores = given.cores and several
        text = measured(given, given.settings, given.threads, 0, given.minutes * 4 // 5 if few_cores else given.minutes)
        if few_cores:
            text += measured(given, ["75" if "75" in given.settings else given.settings[0]], several, given.cores, given.minutes // 5)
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
