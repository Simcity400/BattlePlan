"""The Rust app itself opens two recordings of the same campaign and draws the same moments:   python window.py APP ONE OTHER WORK GAME USER HOUR ..

APP is battleplan.exe. It runs without a window, with settings, caches and an agent folder in WORK only. For each hour: a dashboard page and the map. Compared are the
pictures, pixel for pixel, and everything that the app says is on its screen (its accessibility tree) and of its state. Each file is opened twice from one home, under the
same name. The first opening of OTHER works the app's own tables out, which a file of ours does not carry, and may still ask while it draws; the second is compared.
Where the app differs from itself between the two openings of ONE (clouds and counts of its own work) nothing can be told of OTHER."""
import json, os, pathlib, shutil, subprocess, sys, time
from PIL import Image, ImageChops, ImageFilter

app, one, other, work, game, user, *hours = sys.argv[1:]
work = pathlib.Path(work).resolve()


def drawn(name, recording, home):
    out = work / name
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    home = work / home
    home.mkdir(exist_ok=True)
    os.link(recording, out / "Spain.battleplan")
    steps = [{"scratch": str(out)}, {"frames": {"count": 3, "dt": 1 / 60}}, "settle"]
    for hour in hours:
        for place, wanted in (("Analytics", "dashboard"), ("Map", "map")):
            steps += [{"app": {"Go": place}}, {"app": {"Playback": {"Seek": int(hour)}}}, "settle", {"until-pictured": {"name": wanted, "seconds": 240}}, {"wait": 3000}, "settle",
                      {"shot": f"{place}-{hour}.png"}, {"snapshot": f"{place}-{hour}.json"}]
    (out / "script.json").write_text(json.dumps(steps))
    env = dict(os.environ, LOCALAPPDATA=str(home), APPDATA=str(home), BATTLEPLAN_CACHE=str(home), BATTLEPLAN_AGENT_DIR=str(home / "agent"))
    begun = time.monotonic()
    with open(out / "app.log", "wb") as log:
        code = subprocess.run([app, "--headless", "--script", str(out / "script.json"), "--shot", str(out / "end.png"), "--snapshot", str(out / "end.json"), "--data", str(home / "data"),
                               "--recording", str(out / "Spain.battleplan"), "--game", game, "--user", user], cwd=out, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, timeout=900).returncode
    print(f"{name}: exit {code} after {time.monotonic() - begun:.0f} s", flush=True)
    if code: print((out / "app.log").read_text(encoding="utf-8", errors="replace")[-2500:])
    return out


def leaves(value, at=""):
    if isinstance(value, dict):
        for key in value: yield from leaves(value[key], f"{at}.{key}")
    elif isinstance(value, list):
        for i, part in enumerate(value): yield from leaves(part, f"{at}[{i}]")
    else: yield at, value


def unlike(a, b, picture):
    """Which pixels and which values differ. The folder of a run is no difference."""
    x, y = (Image.open(side / picture).convert("RGB") for side in (a, b))
    assert x.size == y.size, f"{picture}: {x.size} and {y.size}"
    apart = ImageChops.difference(x, y).convert("L").point(lambda v: 255 if v else 0)
    p, q = (dict(leaves(json.loads((side / picture.replace(".png", ".json")).read_text(encoding="utf-8").replace(json.dumps(str(side))[1:-1], "HERE").replace("home-other", "home-one")))) for side in (a, b))
    return apart, {key: (p.get(key), q.get(key)) for key in p.keys() | q.keys() if p.get(key) != q.get(key)}, len(p)


shutil.rmtree(work, ignore_errors=True)
work.mkdir(parents=True)
again, a = drawn("one-first", one, "home-one"), drawn("one", one, "home-one")
_, b = drawn("other-first", other, "home-other"), drawn("other", other, "home-other")
worst = 0
for picture in sorted(p.name for p in a.glob("*-*.png")):
    noise, own, _ = unlike(a, again, picture)
    apart, values, count = unlike(a, b, picture)
    # A cloud is never twice at the same place, so the pixels around one that moved by itself count as moved too.
    beyond = ImageChops.subtract(apart, noise.filter(ImageFilter.MaxFilter(9)))
    new = {key: said for key, said in values.items() if key not in own and not key.endswith(".patches")}
    worst += bool(beyond.histogram()[255] or new)
    print(f"{picture}: against itself {noise.histogram()[255]} pixels and {len(own)} of {count} values differ; the other file {apart.histogram()[255]} pixels, "
          f"{beyond.histogram()[255]} of them where the app is steady {beyond.getbbox() or ''}, and {len(new)} values more")
    for key in sorted(new)[:12]: print("   ", key[-90:], "|", str(new[key][0])[:80], "|", str(new[key][1])[:80])
sys.exit(worst > 0)
