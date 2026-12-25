"""python whole.py OURS RUST: compares two outputs of `whole` hour by hour. Hours that only one of them tells are counted, not compared."""
import sys


def hours(path):
    lines = (line.rstrip("\n").split(" ", 2) for line in open(path, encoding="utf-8"))
    return {(line[0], line[1]): line[2] for line in lines if len(line) == 3}


def main():
    ours, rust = hours(sys.argv[1]), hours(sys.argv[2])
    both = sorted(set(ours) & set(rust), key=lambda at: (int(at[0]), int(at[1])))
    differ = [at for at in both if ours[at] != rust[at]]
    for at in differ[:8]:
        print("run", at[0], "hour", at[1], "ours", ours[at], "Rust", rust[at])
    rows = sum(int(ours[at].split(" ")[0]) for at in both)
    print(f"{len(both)} hours with {rows} marks compared, {len(differ)} differ; only ours {len(set(ours) - set(rust))}, only Rust {len(set(rust) - set(ours))}")
    sys.exit(bool(differ) or not both)


if __name__ == "__main__":
    main()
