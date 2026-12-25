"""content.py OURS RUST GAME USER WORK [ROUNDS] [RAN]   what the check of the game's content costs before a recording may begin, both recorders in turn.

Ours is asked as the recorder asks it: a helper of its own for each recording, from its start to its answer. Rust checks within the recorder: `dev content`
(oracle/content.rs), without the start of a program. Each program has a cache folder of its own in WORK, empty in the first round. RAN goes before each program
(`wine` on Linux). Fails where the two name other files, mounts, descriptors or demands, and where ours takes longer once the files are known."""
import json, os, pathlib, re, statistics, subprocess, sys, time

ours, rust, game, user, work = sys.argv[1:6]
rounds = int(sys.argv[6]) if len(sys.argv) > 6 else 4
before = sys.argv[7:]
work = pathlib.Path(work).resolve()


def place(name):
    folder = work / name
    folder.mkdir(parents=True, exist_ok=True)
    return "Z:" + str(folder) if before else str(folder)


def long(path):
    """In the form that the recorder gives its folders."""
    return "\\\\?\\" + path.replace("/", "\\")


env = {**os.environ, "LOCALAPPDATA": place("local"), "APPDATA": place("roaming")}


def ask_ours(number):
    order = {"gather": {"program": game + "/hoi4.exe", "running": game + "/hoi4.exe", "recorder_version": "1", "installation": {"game_dir": game, "user_dir": user, "cache_dir": long(place("ours")), "why": None}}}
    began = time.perf_counter()
    helper = subprocess.Popen([*before, ours, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
    helper.stdin.write(json.dumps(order).encode() + b"\n")
    helper.stdin.flush()
    line = b""
    while not line.startswith(b"\x01"):
        line = helper.stdout.readline()
        if not line: sys.exit(f"our helper ended: {helper.wait()}")
    ready = (time.perf_counter() - began) * 1000
    helper.stdin.close()
    helper.wait(60)
    news = json.loads(line[1:])
    if "gathered" not in news: sys.exit(f"ours refused: {str(news)[:600]}")
    news = news["gathered"]
    said = re.search(r"Content: (\d+) files, ([\d.]+) MB covered, (\d+) cache hits, ([\d.]+) s", "\n".join(news["lines"]))
    return {"checked": float(said[4]) * 1000, "ready": ready, "hits": int(said[3]), "answers": answers(int(said[1]), float(said[2]), news)}


def ask_rust(number):
    done = subprocess.run([*before, rust, "dev", "content", game, user, place("rust"), "1"], capture_output=True, env=env)
    rows = [json.loads(line) for line in done.stdout.decode("utf-8", "replace").splitlines() if line.startswith('{"') and '"checked"' in line]
    if not rows: sys.exit(f"Rust refused: {done.returncode} {done.stdout[-600:]} {done.stderr[-600:]}")
    return {"checked": rows[0]["checked"], "ready": rows[0]["ready"], "hits": rows[0]["hits"], "answers": answers(rows[0]["files"], round(rows[0]["bytes"] / 1e6, 1), rows[0])}


def answers(files, size, told):
    plain = lambda path: path.replace("\\\\?\\", "").replace("/", "\\").lower()
    return {"files": files, "size": size, "mounts": [plain(one) for one in told.get("expected_mounts", told.get("mounts"))], "descriptors": told.get("mod_descriptors", told.get("descriptors")), "demand": told["scripted_maps"]}


rows = {"ours": [], "rust": []}
for number in range(rounds):
    for name, ask in (("ours", ask_ours), ("rust", ask_rust)) if number % 2 == 0 else (("rust", ask_rust), ("ours", ask_ours)):
        rows[name].append(ask(number))
        own = rows[name][-1]
        print(f"round {number} {name}: checked after {own['checked']:.0f} ms, may begin after {own['ready']:.0f} ms, {own['hits']} files known", flush=True)
differs = [key for key in rows["ours"][0]["answers"] for one in rows["ours"] + rows["rust"] if one["answers"][key] != rows["rust"][0]["answers"][key]]
for name, all in rows.items():
    later = [one["ready"] for one in all[1:]]
    if later: print(f"{name}: first {all[0]['ready']:.0f} ms, later {statistics.median(later):.0f} ({min(later):.0f} to {max(later):.0f})")
if differs:
    for key in dict.fromkeys(differs): print("DIFFERENT", key, str(rows["ours"][0]["answers"][key])[:900], "|", str(rows["rust"][0]["answers"][key])[:900])
    sys.exit(1)
print("the same files, mounts, descriptors and demands")
if rounds > 1 and statistics.median(one["ready"] for one in rows["ours"][1:]) > statistics.median(one["ready"] for one in rows["rust"][1:]): sys.exit("SLOWER than Rust once the files are known")
