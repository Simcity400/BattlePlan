"""Whether a flight of our program holds more memory than Rust's at the same steps, and whether it takes the map's targets where nobody sees a map.

    python steps.py OURS.txt RUST.txt [MB]        two tables of the same tour, a line a step: `.. private N .. most N card N+ N .. STEP`; MB: how much above Rust is let pass (0)

Exit 1 and the steps when one lies above. The three rules: private memory after each step, the most from the start until the first page is there, and the card's memory on a page whose map lies below the window's edge
(Occupation) against the page before it."""
import re, sys

ROW = re.compile(r"\s*[\d.]+\s+\d+\s+\d+ ms\s+private\s+(\d+) .*?most\s+(\d+)\s+card\s+(\d+)\+.*?cpu\s+[\d.]+\s+(.*)")


def rows(path):
    found = (ROW.match(line) for line in open(path, encoding="utf-8", errors="replace"))
    return [(own[4].strip(), int(own[1]), int(own[2]), int(own[3])) for own in found if own and own[4].strip() != "app shot"]


def main():
    ours, rust = rows(sys.argv[1]), rows(sys.argv[2]); spare = int(sys.argv[3]) if len(sys.argv) > 3 else 0
    if not ours or [own[0] for own in ours] != [own[0] for own in rust]: sys.exit("not the same steps")
    faults = [f"{own[0]}: {own[1]} MB, Rust {other[1]}" for own, other in zip(ours, rust) if own[1] > other[1] + spare]
    # What the opening leaves for later is made with the steps right behind it: the most is told by the last step before the first page.
    opened = next((at for at, own in enumerate(ours) if "page:" in own[0]), len(ours)) - 1
    if ours[opened][2] > rust[opened][2] + spare: faults.insert(0, f"most until the first page: {ours[opened][2]} MB, Rust {rust[opened][2]}")
    faults += [f"{now[0]}: the card holds {now[3]} MB, {before[3]} on the page before" for before, now in zip(ours, ours[1:]) if "page:occupation" in now[0] and "page:" in before[0] and now[3] > before[3] + 40]
    for fault in faults: print("FAIL", fault)
    print(f"{len(faults)} of {len(ours)} steps and two rules"); return 1 if faults else 0


if __name__ == "__main__": sys.exit(main())
