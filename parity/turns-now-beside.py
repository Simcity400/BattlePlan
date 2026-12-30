"""Pages whose widgets are laid out beside the turns against the same pages laid out in the turn: every node, word and pixel at rest.

    python parity/turns-now-beside.py BATTLEPLAN_EXE RECORDING GAME USER --out DIR [--pages N] [--seed N] [--part 1/4] [--cores N]

Two hidden sessions of one program do the same, the second with BATTLEPLAN_LAY_BESIDE=1: every view that the program offers, eight on a page, and N pages by chance
(`any_page.by_chance`), each of them
    stands       turned to for the first time
    done to      another hour is set, and in the same moment the pointer goes over a widget, clicks it, turns the wheel over it and leaves: some of that finds the widget away
    keys         the same with a click on the middle and the keys behind it
    played       played for a second and set to an hour
    returned     left for the empty page and turned to again
What is on the screen after each of them is held against the other session's: the nodes with their roles, names, values and boxes, and the picture. A page that differs keeps both in DIR."""
import argparse, hashlib, json, os, random, shutil, sys, time
from pathlib import Path

for folder in (Path(__file__).resolve().parents[1] / "tools" / "blood", Path.cwd()):
    sys.path.insert(0, str(folder))
import any_page, journey

SWITCH = "BATTLEPLAN_LAY_BESIDE"


def here(path):
    """A path that the program told, where this script can open it."""
    return Path(path[2:].replace("\\", "/")) if os.name != "nt" and path[:2] == "Z:" else Path(path)


class Way:
    def __init__(self, name, args, pages, is_beside):
        os.environ.pop(SWITCH, None)
        if is_beside:
            os.environ[SWITCH] = "1"
        self.name, self.out, self.told = name, args.out / name, {}
        self.out.mkdir(parents=True, exist_ok=True)
        self.flight = any_page.Hidden(args.program, args.recording, {"game": args.game, "user": args.user}, self.out, args.cores, pages=pages)

    def ask(self, tool, **given):
        at, reply = self.flight.agent.take(self.flight.agent.send(tool, **given), 90)
        return reply

    def keep(self, step):
        waited = self.ask("app_wait", pictured=True, timeout=60)
        nodes = self.ask("app_ui", limit=0, all=True)
        shot = self.ask("app_shot")
        path = next((value for value in walk(shot) if isinstance(value, str) and value.endswith(".png")), None)
        if path:
            shutil.copyfile(here(path), self.out / f"{step}.png")
        said = [clean(one) for one in walk(nodes) if isinstance(one, dict) and "role" in one]
        (self.out / f"{step}.json").write_text(json.dumps(said, indent=0), encoding="utf-8")
        self.told[step] = {"ok": waited.get("ok"), "nodes": said, "picture": hashlib.sha256((self.out / f"{step}.png").read_bytes()).hexdigest() if path else json.dumps(shot)[:300]}

    def do(self, names, places, hours):
        flight = self.flight
        with flight:
            flight.open()
            for at, name in enumerate(names):
                rng = random.Random(at)
                self.ask("app_playback", seek=hours[0], noSettle=True)
                self.ask("app_show", place=f"page:{name}", noSettle=True)
                self.keep(f"{at}-stands")
                for step in range(3):
                    x, y = rng.choice(places)
                    self.ask("app_playback", seek=hours[1 + step], noSettle=True)
                    self.ask("app_hover", target=f"at:{x},{y}", noSettle=True)
                    if step:
                        self.ask("app_click", target=f"at:{x},{y}", noSettle=True)
                    self.ask("app_scroll", target=f"at:{x},{y}", by=-90 * (step + 1), noSettle=True)
                    if step == 2:
                        self.ask("app_key", combo="Down", noSettle=True)
                        self.ask("app_key", combo="Escape", noSettle=True)
                    self.ask("app_hover", target="at:2,2", noSettle=True)
                    self.keep(f"{at}-{('done to', 'clicked', 'keys')[step]}")
                self.ask("app_playback", play=True, hoursPerSecond=[24, 240, 1440][at % 3], noSettle=True)
                self.ask("app_wait", seconds=1)
                self.ask("app_playback", pause=True, noSettle=True)
                self.ask("app_playback", seek=hours[4], noSettle=True)
                self.keep(f"{at}-played")
                self.ask("app_show", place=f"page:{any_page.EMPTY}", noSettle=True)
                self.ask("app_show", place=f"page:{name}", noSettle=True)
                self.keep(f"{at}-returned")
                print(self.name, at, name, flush=True)
            flight.end()


def walk(value):
    yield value
    for one in value.values() if isinstance(value, dict) else value if isinstance(value, list) else ():
        yield from walk(one)


def clean(node):
    return {name: value for name, value in node.items() if name not in ("ref", "children", "nodes", "generation", "id")}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for name in ("program", "recording", "game", "user"):
        parser.add_argument(name)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--pages", type=int, default=9)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--part", default="1/1")
    parser.add_argument("--cores", type=int, default=0)
    args = parser.parse_args()
    args.out = args.out.resolve()
    args.out.mkdir(parents=True, exist_ok=True)
    told = any_page.asked_of_program(any_page.Hidden, (args.program, args.recording, {"game": args.game, "user": args.user}, args.out, args.cores), args.out)
    tags, (first, last) = any_page.of_campaign(told["state"])
    views, plain = any_page.order(told["views"], args.seed), random.Random(args.seed)
    pages = [(f"views {at // 8 + 1}", [any_page.widget(n + 1, view, told["views"][view], plain, tags, (first, last), {"x": f"{n % 4}/4" if n % 4 else "0", "y": n // 4 * 9, "w": "1/4", "h": 9}, plain=True) for n, view in enumerate(views[at:at + 8])]) for at in range(0, len(views), 8)]
    pages += any_page.by_chance(told["views"], args.seed, args.pages, tags, (first, last))
    part, parts = map(int, args.part.split("/"))
    pages = pages[part - 1::parts]
    names = [name for name, _ in pages]
    rng = random.Random(args.seed)
    places = [(rng.randrange(80, journey.SIZE[0] - 80), rng.randrange(120, journey.SIZE[1] - 160)) for _ in range(40)]
    hours = [first + (last - first) * share // 16 for share in (11, 9, 12, 5, 13)]
    ways = [Way("turn", args, pages, False), Way("beside", args, pages, True)]
    for way in ways:
        began = time.perf_counter()
        way.do(names, places, hours)
        print(f"{way.name}: {time.perf_counter() - began:.0f} s", flush=True)
    one, two, bad, seen = ways[0].told, ways[1].told, 0, 0
    for step in one:
        seen += len(one[step]["nodes"])
        faults = [what for what in ("ok", "nodes", "picture") if one[step][what] != two[step][what]]
        if faults:
            bad += 1
            lost = [node for node in one[step]["nodes"] if node not in two[step]["nodes"]]
            more = [node for node in two[step]["nodes"] if node not in one[step]["nodes"]]
            print(f"DIFFERS {step} ({names[int(step.split('-')[0])]}): {', '.join(faults)}; only in the turn {json.dumps(lost)[:300]}; only beside {json.dumps(more)[:300]}")
        else:
            for way in ways:
                for end in ("png", "json"):
                    (way.out / f"{step}.{end}").unlink(missing_ok=True)
    marks = (ways[1].out / "program.log").read_text(encoding="utf-8", errors="replace").count("laid out beside the turns")
    print(f"{len(one)} steps on {len(names)} pages, {seen} nodes, {bad} differ; {marks} widgets were laid out beside the turns, {(ways[0].out / 'program.log').read_text(encoding='utf-8', errors='replace').count('laid out beside the turns')} in the other session")
    return 1 if bad or not marks or len(two) != len(one) else 0


if __name__ == "__main__":
    sys.exit(main())
