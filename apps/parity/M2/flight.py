"""flight.py ANSWER [--quiet] [--limit MS] [--worst N]
flight.py --run PROGRAM GAME USER RECORDING HOUR "X,Z;X,Z" FOLDER WGPU [--cores N] [--quiet] [--late] [--near] [--over] ..

Judges a flight of `parity_m2 flight` (flight.blood) and fails when a single picture holds up the thread that draws for too long, or when a picture at rest is
not the one that a view draws by itself. With --run it flies first: in a new process, with empty folders for everything that is kept, in FOLDER, which must not
exist. WGPU names the graphics library.

Every picture counts but the first two of a view and those of a camera that flies freely, whose limit is 16.7 ms: none may take 8 ms (--limit), and of 100 at most five over 4. What counts is the time in which the thread really
ran, for on a computer that others use as well nobody knows how long it is held up. --quiet judges the time that passed instead: only for a computer that does
nothing else. --late flies the other course (late.blood): parts of the still map come one after the other into a map that is seen already. --near flies the course
that opens near the ground and plays from its first picture on, then at 24, 60 and 168 hours a second with zoom; there no picture may read the hour from the file, and what is
shown may be BEHIND pictures behind what is asked for at most. all layers of a picture have to be of one hour, but with --dealt, which flies as
until 27 December 2026. --opens N is the first of these flights alone, at N hours a
second, and --drags N drags the time line so fast from the first picture on, and lets it rest. --swings N drags it to and fro over the whole session: once the columns are in the memory
95 of 100 pictures have to show the hour that was asked for.
--paced BEATS with --swings: once everything is held pictures follow each other as those of the app do, each waits for the hand's hour as long as it is still in time for a screen of so many beats a second, and none
may be dropped. --dear N: what a picture does behind the wait takes N times as long. --fixed MS keeps so many ms for it, as until 28 December 2026. --brief leaves out the pictures at rest.
--flings N pulls it N hours a picture for five pictures and lets go at once, twelve times: the last hour comes behind that, and no picture may take the hours between for time that has played.
--leaps N sets the clock N hours on and back again, eight times each, as a key, a date or an agent does it: no picture may take the hours between for time that has played.
--steps N goes N hours on every twentieth picture while the camera comes down from 300 to 50: no step may wait for
its hour for more than BEHIND pictures. --chooses MODE picks another map mode in the 60th picture of --opens or --steps (--opens 0: the time stands): the ground may never be bare, nor the time stand for more than
BEHIND pictures, and the new colours have to come. --clicks N (or held) marks a division, a wing and an air base in the Nth picture of --opens, or as soon as everything is held: no layer that was to be seen may
be gone behind it, no hour may wait for it, no file be read, and what was marked has to come. Beside the thread's own time every flight says the time that passed. --over lays the interface with its counters over the map.
--screen hands no picture over while the card has two of them, as a window does: a card that needs more than 16.7 ms holds up whoever draws.
--even looks where the figure and the counter of each stack are drawn between the hours, in a flight whose cost counts for nothing: when a layer is late they stay with the units that are still there. It needs --over. With it stands how often the counter or figure of a unit leapt while the unit itself did not. --sees TAG looks as another country. --cores N gives the program so many processors; its limit is 16.7 ms, the time of a picture on the screen.
"""
import collections
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import threading
import time

NAMES = "flight leg height all ran go draw send took card bytes bodies half waits made asked shown file behind missing ground vanished unread".split()
NUMBERS = "height all ran go draw send took bytes bodies asked shown file behind missing vanished unread".split()
NEAR = {"opened near": 500, "at 24": 300, "at 60": 300, "at 168": 300, "at 720": 300, "at 1440": 300}
DRAGGED = {"dragged": 250, "let go": 250}
FLUNG = {"flung": 340}
LEAPT = {"leapt": 600}
STEPPED = {"stepped": 500}
BEHIND = 12
FLIGHTS = {"cold": 1000, "warm": 1000, "playing": 300}
MOST_BYTES = 4 << 20
OPENING = 2


def answers(path):
    data, at, out = pathlib.Path(path).read_bytes(), 0, {}
    while at < len(data):
        size = struct.unpack_from("<I", data, at)[0]
        name = data[at + 4:at + 4 + size].decode()
        at += 4 + size
        size = struct.unpack_from("<Q", data, at)[0]
        own = data[at + 8:at + 8 + size]
        out[name] = own if name.endswith((" at rest", " alone", " moving")) or name.startswith("film ") else own.decode("utf-8", "replace")
        at += 8 + size
    return out


def taken(words, name, usual):
    if name not in words:
        return usual
    at = words.index(name)
    value = words[at + 1]
    del words[at:at + 2]
    return value


def farthest(first, second):
    """By how much of 255 two pictures differ where they differ most."""
    return max((abs(a - b) for a, b in zip(first, second) if a != b), default=0)


def weigh(running, weights):
    """Writes down the private memory of the program as long as it runs, in MB, twice a second."""
    import ctypes
    room = (ctypes.c_size_t * 10)()
    while running.poll() is None:
        room[0] = ctypes.sizeof(room)
        if ctypes.windll.kernel32.K32GetProcessMemoryInfo(ctypes.c_void_p(int(running._handle)), ctypes.byref(room), ctypes.sizeof(room)) and room[9]:
            weights.append(room[9] / 1e6)
        time.sleep(0.5)


def fly(words, cores, name, said_too):
    program, game, user, recording, hour, places, folder, library = words
    folder = pathlib.Path(folder).resolve()
    (folder / "env").mkdir(parents=True)
    shutil.copy(library, folder / "wgpu_native.dll")
    shutil.copy(program, folder / "ours.exe")
    kept = str(folder / "env")
    env = dict(os.environ, LOCALAPPDATA=kept, APPDATA=kept, BATTLEPLAN_CACHE=kept)
    command = [str(folder / "ours.exe"), name, game, user, str(folder / "cache"), str(folder / "answer.bin"), recording, hour, places] + said_too
    running = subprocess.Popen(command, cwd=folder, env=env, stderr=subprocess.PIPE, creationflags=getattr(subprocess, "ABOVE_NORMAL_PRIORITY_CLASS", 0))
    if cores:
        import ctypes
        ctypes.windll.kernel32.SetProcessAffinityMask(ctypes.c_void_p(int(running._handle)), ctypes.c_size_t((1 << int(cores)) - 1))
    weights = []
    threading.Thread(target=weigh, args=(running, weights), daemon=True).start()
    _, said = running.communicate(timeout=900)
    if weights:
        print(f"private memory: {max(weights):.0f} MB at most, {weights[-1]:.0f} in the end")
    if running.returncode:
        sys.exit(f"the flight ended with {running.returncode}: {said.decode('utf-8', 'replace')[-1500:]}")
    return folder / "answer.bin"


def paced_progress(paced):
    """Distinct shown hours, transitions, and longest stand (pictures, ms) on one shown hour."""
    if not paced:
        return 0, 0, 0, 0
    distinct = len({row["shown"] for row in paced})
    changes = 0
    stand_pics = 1
    stand_ms = 0
    run_pics = 1
    run_start_ms = paced[0]["ms"]
    prev = paced[0]
    for row in paced[1:]:
        if row["shown"] == prev["shown"]:
            run_pics += 1
            if run_pics > stand_pics:
                stand_pics = run_pics
            span = max(0, row["ms"] - run_start_ms)
            if span > stand_ms:
                stand_ms = span
        else:
            changes += 1
            run_pics = 1
            run_start_ms = row["ms"]
        prev = row
    return distinct, changes, stand_pics, stand_ms


def judge(path, limit, worst, column, requested=()):
    told = answers(path)
    if "flight" not in told:
        sys.exit(f"no flight in {path}: {told.get('refused', 'and no word why')}")
    lines = [line.split("\t") for line in told["flight"].split("\n") if line]
    present = {line[0] for line in lines}
    if "opens" in requested:
        flights = {"opened near": NEAR["opened near"]}
    elif "drags" in requested or "swings" in requested:
        flights = DRAGGED
    elif "leaps" in requested:
        flights = LEAPT
    elif "flings" in requested:
        flights = FLUNG
    elif "steps" in requested:
        flights = STEPPED
    elif "near" in requested:
        flights = NEAR
    elif "late" in present:
        flights = {"late": 600}
    elif "stepped" in present:
        flights = STEPPED
    elif "dragged" in present:
        flights = DRAGGED
    else:
        flights = NEAR if "opened near" in present else FLIGHTS
    is_late = "late" in flights
    is_quiet = column == "all"
    rows = [dict(zip(NAMES, line)) for line in lines if line[0] in flights]
    for row in rows:
        for name in NUMBERS:
            row[name] = int(row[name])
    faults = []
    for flight in flights:
        own = [row for row in rows if row["flight"] == flight]
        free = sorted(row[column] for row in own if row["leg"] == "free")
        own = [row for row in own if row["leg"] != "free"]
        if flight == "cold" or flight in NEAR or flight in STEPPED or flight == "dragged":
            own = own[OPENING:]
        if flight in ("playing", "late") or flight in NEAR or flight in DRAGGED or flight in STEPPED or flight in FLUNG or flight in LEAPT:
            pass
        elif not free:
            faults.append(f"the {flight} flight has no free camera")
        else:
            print(f"{flight}, a free camera at 60: middle {free[len(free) // 2] / 1000:.1f} ms, longest {free[-1] / 1000:.1f}")
            if free[-1] >= 16700:
                faults.append(f"{flight}: a picture of a free camera took {free[-1] / 1000:.1f} ms")
        if len(own) < flights[flight]:
            faults.append(f"the {flight} flight has only {len(own)} pictures")
            continue
        times = sorted(row[column] for row in own)
        middle, high, longest = times[len(times) // 2], times[len(times) * 95 // 100], times[-1]
        over = {bound: sum(time > bound * 1000 for time in times) for bound in (4, 8, 16.7)}
        print(f"{flight}: {len(own)} pictures, middle {middle / 1000:.1f} ms, 95 of 100 under {high / 1000:.1f}, longest {longest / 1000:.1f}; "
              + ", ".join(f"{count} over {bound}" for bound, count in over.items()))
        other = sorted(row["ran" if is_quiet else "all"] for row in own)
        print(f"    {'the time in which the thread ran' if is_quiet else 'the time that passed'}: middle {other[len(other) // 2] / 1000:.1f}, 95 of 100 {other[len(other) * 95 // 100] / 1000:.1f}, longest {other[-1] / 1000:.1f}")
        for low, top in ((0, 150), (150, 400), (400, 800), (800, 1500), (1500, 99999)):
            part = sorted(row[column] for row in own if low <= row["height"] < top)
            if part:
                print(f"    from {low} up: {len(part)}, middle {part[len(part) // 2] / 1000:.1f}, 95 of 100 {part[len(part) * 95 // 100] / 1000:.1f}, longest {part[-1] / 1000:.1f}")
        late, waited, before_it = 0, 0, None
        for row in own:
            waited = waited + 1 if row["shown"] != row["asked"] and row["shown"] in (before_it, 0) else 0
            before_it = row["shown"]
            row["late"] = max(waited, row["behind"])
            row["waited"] = waited
            late = max(late, row["behind"])
        read = [row for row in own if row["file"]]
        ages = sorted(row["late"] for row in own)
        print(f"    behind the hour that is asked for: middle {ages[len(ages) // 2]} pictures, 95 of 100 {ages[len(ages) * 95 // 100]}, longest {ages[-1]}; {len(read)} pictures read the file" + (f", up to {max(row['all'] for row in read) / 1000:.0f} ms" if read else ""))
        gone = sorted(row["missing"] for row in own)
        print(f"    a layer that this height asks for showed nothing, as it was still to come: 95 of 100 under {gone[len(gone) * 95 // 100] + 1} pictures, longest {gone[-1]}")
        stood = max(row["waited"] for row in own)
        print(f"    something in the picture was of an earlier hour than the rest for {late} pictures at most; the whole picture waited for the hour asked for {stood} pictures at most")
        if flight == "dragged":
            last = max((at for at, row in enumerate(own) if "took columns" in row["waits"]), default=-1)
            behind = own[last + 1:]
            right = sum(row["shown"] == row["asked"] for row in behind)
            still = longest_still = 0.0
            for row in own:
                still = 0.0 if row["shown"] == row["asked"] else still + max(row["all"] / 1000, 1000 / 60)
                longest_still = max(longest_still, still)
            print(f"    all columns were in the memory with picture {last + 1}, some {sum(max(row['all'] / 1000, 1000 / 60) for row in own[:last + 1]) / 1000:.1f} s; the map stood for {longest_still / 1000:.1f} s at most; behind that {right} of {len(behind)} pictures showed the hour that was asked for")
            if not behind:
                faults.append("dragged: the columns were not all read while somebody dragged")
            elif right * 100 < len(behind) * 95:
                faults.append(f"dragged: with all columns in the memory only {right} of {len(behind)} pictures showed the hour that was asked for")
        if flight == "leapt":
            for word in ("on", "back"):
                landings = [row for row in own if any(told.split(" ")[0] == word for told in row["waits"].split(", "))]
                spent = sorted(row[column] for row in landings)
                print(f"    {word}: {len(spent)} pictures, " + (f"middle {spent[len(spent) // 2] / 1000:.1f} ms, longest {spent[-1] / 1000:.1f}, all {[round(own / 1000, 1) for own in spent]}" if spent else "none"))
                if len(spent) < 7:
                    faults.append(f"leapt: the clock went {word} {len(spent)} times and not eight")
                if any(" played" in row["waits"] for row in landings):
                    faults.append(f"leapt: a way {word} was taken for time that had played")
        if flight == "flung":
            landed = {word: [row for row in own if any(told.split(" ")[0] == word for told in row["waits"].split(", "))] for word in ("pulled", "late")}
            for word, landings in landed.items():
                spent = sorted(row[column] for row in landings)
                if spent:
                    print(f"    {'the hour came while the hand pulled' if word == 'pulled' else 'it came when the hand had let go'}: {len(spent)} pictures, middle {spent[len(spent) // 2] / 1000:.1f} ms, longest {spent[-1] / 1000:.1f}")
            if not landed["late"]:
                faults.append("flung: no hour came behind the hand, so this proves nothing")
            played = [row for landings in landed.values() for row in landings if " played" in row["waits"]]
            if played:
                faults.append(f"flung: {len(played)} pictures took the hours that were jumped over for time that had played")
        chosen = next((at for at, row in enumerate(own) if row["ground"] != "asked"), None)
        bare = sum(row["ground"] == "bare" for row in own)
        if chosen is not None:
            came = next((at for at in range(chosen, len(own)) if own[at]["ground"] == "asked"), None)
            waited = max(row["waited"] for row in own[chosen:])
            print(f"    another map mode: its colours came after {'more' if came is None else came - chosen} pictures, {bare} of them had none, and the time stood for {waited} at most")
            if came is None:
                faults.append(f"{flight}: the colours of the chosen map mode never came")
        if bare:
            faults.append(f"{flight}: the ground had no colours in {bare} pictures")
        behind = max((row["waited"] for row in own if row["leg"] in ("steps down", "steps low")), default=0) if flight in STEPPED else max((row["waited"] for row in own[chosen:]), default=0) if chosen is not None else 0
        if behind > BEHIND:
            faults.append(f"{flight}: the whole picture was {behind} pictures behind the hour that was asked for, and may be {BEHIND}")
        clicked = next((at for at, row in enumerate(own) if row["waits"].split(", ").count("clicks")), None)
        if clicked is not None:
            before, behind_it = own[max(clicked - 1, 0)], own[clicked:]
            came = next((at for at, row in enumerate(behind_it) if not row["unread"]), None)
            lost = [row["vanished"] for row in behind_it if row["vanished"] > before["vanished"]]
            waited = max(row["waited"] for row in behind_it[:120])
            print(f"    a click: what it marks came after {'more' if came is None else came} pictures; {len(lost)} pictures lacked layers that were to be seen, up to {max(lost, default=0)} of them; the time stood for {waited} at most; the picture of the click took {behind_it[0][column] / 1000:.1f} ms, the longest of the 60 behind it {max(row[column] for row in behind_it[:60]) / 1000:.1f}")
            if came is None:
                faults.append(f"{flight}: what the click marks never came")
            if came == 0:
                faults.append(f"{flight}: the click asked for nothing that was not there, so it proves nothing")
            if lost:
                faults.append(f"{flight}: {len(lost)} pictures behind a click lacked layers that were to be seen before it")
            if waited > max(before["waited"], 1) and not before["waited"]:
                faults.append(f"{flight}: the time stood for {waited} pictures behind a click")
        elif "clicked" in told:
            faults.append(f"{flight}: nobody clicked: the recording was not held in time")
        if stood > BEHIND and flight not in ("opened near", "dragged", "stepped"):
            faults.append(f"{flight}: the whole picture was {stood} pictures behind the hour that was asked for, and may be {BEHIND}")
        if flight.startswith("at ") and "dealt" not in requested:
            hours = sorted(row["asked"] - row["shown"] for row in own)
            print(f"    hours behind the playhead: middle {hours[len(hours) // 2]}, 95 of 100 {hours[len(hours) * 95 // 100]}, most {hours[-1]}")
            if late:
                faults.append(f"{flight}: layers of one picture were of two hours")
        if late > BEHIND:
            faults.append(f"{flight}: something was {late} pictures behind the hour that was asked for, and may be {BEHIND}")
        if read:
            faults.append(f"{flight}: {len(read)} pictures read their hour from the file")
        causes = collections.Counter()
        for row in own:
            if row[column] > 4000:
                cause = row["waits"].split(" ")[0] if row["waits"] else row["made"].split(" ")[0] if row["made"] else "bytes" if row["bytes"] > 1 << 20 else "figures" if row["bodies"] > 100 else "nothing named"
                causes[cause] += 1
        print("    over 4 ms by what the picture did besides:", ", ".join(f"{cause} {count}" for cause, count in causes.most_common()) or "none")
        for row in sorted(own, key=lambda row: -row[column])[:worst]:
            print(f"    {row[column] / 1000:.1f} ms at {row['height']}, {row['leg']}: go {row['go']}, draw {row['draw']}, send {row['send']}, taken in {row['took']}, {row['bytes']} bytes, {row['bodies']} figures; {row['waits']}; {row['made'][:120]}")
        if longest >= limit * 1000:
            faults.append(f"{flight}: a picture took {longest / 1000:.1f} ms, and none may take {limit}")
        if limit <= 8 and high >= 4000:
            faults.append(f"{flight}: 95 of 100 pictures take up to {high / 1000:.1f} ms and not 4")
        largest = max(own, key=lambda row: row["bytes"])
        print(f"    most bytes in one picture: {largest['bytes']} at {largest['height']}, {largest['leg']}")
        if largest["bytes"] >= MOST_BYTES:
            faults.append(f"{flight}: a picture at {largest['height']} ({largest['leg']}) sent {largest['bytes']} bytes, and none may send {MOST_BYTES}")
    if "paced" in requested:
        paced = [dict(zip("ms worked waited dropped age asked shown".split(), map(int, line.split("\t")))) for line in told.get("paced", "").split("\n")[1:] if line]
        ages, works = sorted(row["age"] / 1000 for row in paced if row["age"]), sorted(row["worked"] / 1000 for row in paced)
        if len(paced) < 200:
            faults.append(f"paced: only {len(paced)} pictures, so this proves nothing")
        lost = sum(row["dropped"] for row in paced)
        distinct, changes, stand_pics, stand_ms = paced_progress(paced)
        if not ages:
            faults.append(f"paced: no picture shows an hour that was asked for, and {lost} of {len(paced)} beats went without one")
        else:
            print(f"paced: {len(paced)} pictures, {lost} dropped, {distinct} shown hours ({changes} changes), longest stand {stand_pics} pictures ({stand_ms} ms); "
                  f"the shown hour was {ages[len(ages) // 2]:.0f} ms old in the middle, 95 of 100 under {ages[len(ages) * 95 // 100]:.0f}; "
                  f"behind the wait a picture took {works[len(works) // 2]:.1f} ms, 95 of 100 {works[len(works) * 95 // 100]:.1f}, the dearest {works[-1]:.1f}; "
                  f"{sum(row['waited'] > 200 for row in paced)} waited, {sum(row['asked'] == row['shown'] for row in paced)} show the very hour of the hand")
            if lost:
                faults.append(f"paced: {lost} of {len(paced)} beats went without a picture")
            if len({row["asked"] for row in paced}) > 1 and distinct <= 1:
                faults.append(f"paced: shown hour stood at {paced[0]['shown']} through all {len(paced)} pictures while asked moved")
    for flight, *numbers, cases in [line.split("\t") for line in told.get("leaps", "").split("\n") if line]:
        for what, (steps, leaps, longest) in (("counters", numbers[:3]), ("figures", numbers[3:6]), ("columns of who stands", numbers[6:9])):
            print(f"{flight}: {what} leapt {leaps} times in {steps} steps of a unit, {float(longest):.2f} at most")
        print(f"{flight}: divisions went on in {numbers[9]} steps, {numbers[10]} of them farther than anybody walks, {float(numbers[11]):.2f} at most, and stood still on their way {numbers[12]} times")
    evens = [line.split("\t") for line in told.get("even", "").split("\n") if line]
    for flight, pictures, apart, looks, moving, stacks, splits, far, most, judged, wrong, unknown, walking, unsure, worst, cases in evens:
        print(f"{flight}: figures and counters were built last for different hours in {apart} of {pictures} pictures; {looks} looks at figures and counters, {moving} under way, {stacks} for more than one unit, "
              f"{splits} for a stack whose first unit had left while others stayed; {far} are not with a unit that is there, {float(most):.2f} away at most ({worst}); "
              f"{wrong} of {judged} places are others than those of the layer; {unknown} looks at one that nobody had looked up; {walking} at one that walks to the end of its way; {unsure} could not be judged")
        for case in cases.split("; ") if cases else []:
            print("   ", case)
        if far != "0" or wrong != "0" or unknown != "0":
            faults.append(f"{flight}: stacks do not go evenly, or not where their units are")
    if "even" in requested and not evens:
        faults.append("the flight has no comparison of figures and counters")
    if "even" in requested and flights is NEAR:
        witnessed = {line[0] for line in evens if int(line[1]) > 0}
        for flight in sorted(NEAR.keys() - witnessed):
            faults.append(f"{flight}: no picture was checked for figures and counters")
    if "even" in requested or "even" in told:
        needed = {"at 24", "at 60", "at 168"}.intersection(flights)
        if "opens" in requested and float(requested[requested.index("opens") + 1]) > 0:
            needed.add("opened near")
        moving_in = {line[0] for line in evens if int(line[4]) > 0}
        for flight in sorted(needed - moving_in):
            faults.append(f"{flight}: no moving unit was compared with its recorded positions")
    if evens and all(own[6] == "0" for own in evens):
        faults.append("no stack was seen whose first unit left while others stayed: this flight says nothing about stacks")
    rests = [line for line in lines if line[0] == "rest"]
    if "brief" in requested:
        pass
    elif not rests or not is_late and not any(line[0] == "hasty" for line in lines):
        faults.append("no picture at rest was compared")
    for _, height, differ, first, second, pictures in rests:
        steps = farthest(told[f"{height} at rest"], told[f"{height} alone"]) if differ != "0" and first == second else 0
        print(f"at rest at {height}: {differ} of {first} texels differ, by {steps} of 255 at most, after {pictures} pictures")
        if differ != "0" or first != second or first == "0":
            faults.append(f"the picture at rest at {height} is not the one that is drawn by itself: {differ} texels")
    for _, differ, refused, usual, waited, *pictures in [line for line in lines if line[0] == "hasty"]:
        print(f"a step of the hour while layers waited ({waited}), after {(pictures or [3])[0]} pictures: {differ} texels differ, {refused} layers refused, {usual} otherwise")
        if differ != "0" or refused != usual or waited != "true":
            faults.append("a step to another hour that came while layers waited did not bring the whole hour")
    for _, height, differ, first, _, _ in [line for line in lines if line[0] == "moving"]:
        print(f"with smoke, buildings and a clock that goes on at {height}: {differ} of {first} texels differ, which counts for nothing: whoever begins there begins its movements")
    for _, layer, why in [line for line in lines if line[0] == "refused"]:
        print(f"refused with every part there: {layer}: {why}")
        if "still being read" in why:
            faults.append(f"the layer {layer} did not hear of a part that it reads")
    for fault in faults:
        print("FAULT:", fault)
    return not faults


def main():
    words = sys.argv[1:]
    cores, worst = taken(words, "--cores", None), int(taken(words, "--worst", "6"))
    limit = float(taken(words, "--limit", "16.7" if cores else "8"))
    column = "ran"
    if "--quiet" in words:
        words.remove("--quiet")
        column = "all"
    name = "late" if "--late" in words else "flight"
    if name == "late":
        words.remove("--late")
    said_too = []
    for word in ("over", "near", "even", "films", "dealt", "screen", "brief", "wide"):
        if "--" + word in words:
            words.remove("--" + word)
            said_too.append(word)
    for word in ("opens", "drags", "leaps", "flings", "swings", "steps", "chooses", "clicks", "paced", "dear", "fixed", "sees"):
        speed = taken(words, "--" + word, None)
        if speed:
            said_too += [word, speed]
    is_run = "--run" in words
    if is_run:
        words.remove("--run")
    if len(words) != (8 if is_run else 1):
        sys.exit(__doc__)
    path = fly(words, cores, name, said_too) if is_run else words[0]
    sys.exit(0 if judge(path, limit, worst, column, said_too) else 1)


if __name__ == "__main__":
    main()
