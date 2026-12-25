"""Draws the cases of unit M9 from fixed seeds: crowds of figures that come, go and play under moving cameras, and pictures of them.

A list of scenes: the names of the entities and states, the kinds of figures, then steps with a camera, clocks, lights and what changed."""
import importlib.util
from pathlib import Path
import random
import struct

spec = importlib.util.spec_from_file_location("m5_cases", Path(__file__).parents[1] / "M5/cases.py")
m5 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m5)

FRAME, SPRAWL, BUILDINGS, UNITS, BRIDGES, AIRCRAFT, TRAINS = range(7)
IDLE, MOVE, ATTACK, DEFEND, RETREAT, SUPPORT, TRAINING, TRAIN, BUILDING_IDLE, BUILDING_DAMAGED, AMBIENT_IDLE, STOPPED, DEFAULT, STAGE, DIRECT = range(15)


class Out(m5.Out):
    def text(self, text):
        data = text.encode("utf-8")
        self.u(len(data))
        self.bytes += data + b"\0" * (-len(data) % 4)

    def texts(self, texts):
        self.u(len(texts))
        for text in texts:
            self.text(text)


def told(path):
    """The models of a Rust answer to `models`: name, state names, whether it has pieces, whether its files are odd."""
    out, own = [], None
    for line in Path(path).read_text(encoding="utf-8", errors="replace").split("\n"):
        word = line.split(" ", 2)
        if word[0] == "model":
            own = {"name": word[1], "states": [], "pieces": 0, "skinned": False, "events": 0, "levels": 1, "bodies": 0}
            own["bound"] = struct.unpack(">f", bytes.fromhex(line.split(" bound=")[1][:8]))[0]
            out.append(own)
        elif word[0] == "piece":
            own["pieces"] += 1
            own["skinned"] |= "skinned=true" in line
        elif word[0] == "body":
            own["bodies"] += 1
            own["levels"] = max(own["levels"], int(line.rsplit("levels=", 1)[1]))
        elif word[0] == "state":
            own["states"].append(line.split(" looping=")[0][6:])
            own["events"] += int(line.split(" events=")[1].split(" ")[0])
    return out


def figure(draw, names, states, x, z, spread, kind, serial):
    at = draw.randrange(len(names))
    play = draw.choice([IDLE, MOVE, ATTACK, DEFEND, DEFAULT, STOPPED, AMBIENT_IDLE, STAGE, DIRECT, BUILDING_IDLE, SUPPORT, RETREAT])
    if kind == TRAINS:
        play = TRAIN
    pitch = draw.choice([0.0, 0.0, draw.uniform(-0.3, 0.3)])
    state, intro = draw.randrange(len(states)), draw.choice([0, 1 + draw.randrange(len(states))])
    return dict(at=at, position=(x + draw.uniform(-spread, spread), draw.choice([9.5, draw.uniform(9, 22), draw.uniform(9, 60)]), z + draw.uniform(-spread * 0.6, spread * 0.6)), turn=draw.uniform(-4, 7), scale=draw.choice([1.0, draw.uniform(0.3, 2.5)]), pitch=pitch,
                clip=[draw.uniform(-300, 300) for _ in range(4)], play=play, state=state, intro=intro, seed=draw.choice([serial, draw.getrandbits(32)]), identity=draw.choice([0, serial + 1]), epoch=draw.choice([0, 0, 3 + serial]), phase=draw.choice([0.0, draw.uniform(0, 4)]), flags=draw.randrange(8) & (7 if play in (STAGE, DIRECT, IDLE) else 6))


def put_figure(out, own):
    out.u(own["at"])
    out.f(*own["position"], own["turn"], own["scale"], own["pitch"], *own["clip"])
    out.u(own["play"], own["state"], own["intro"], own["seed"], own["identity"], own["epoch"])
    out.f(own["phase"])
    out.u(own["flags"])


def key(own):
    return own["at"], own["seed"], own["identity"] or own["epoch"]


def clocks(draw, out, figures, states, now):
    rows, requests = [], []
    for own in figures:
        clock = own.get("clock")
        if clock is None:
            continue
        while len(clock["asked"]) < 4 and (not clock["asked"] or draw.random() < 0.15):
            start = (clock["asked"][-1][0] if clock["asked"] else 0.0) + draw.uniform(0, 3)
            clock["asked"].append((start, draw.randrange(len(states))))
        first = len(requests)
        requests += clock["asked"]
        rows.append((*key(own), clock["since"], clock["start"] if clock["since"] else max(now - clock["start"], 0.0), first, len(clock["asked"]), own))
    out.u(len(requests))
    for at, state in requests:
        out.f(at)
        out.u(state)
    out.u(len(rows))
    for at, seed, identity, since, time, first, count, own in rows:
        out.u(at, seed, identity, since)
        out.f(time)
        out.u(first, count)
        put_figure(out, own)


def scene(draw, out, kinds, states, steps, quality, place, spread, count, size, still=False, stands=None, stride=40.0):
    """`kinds` is a list of (kind, names). `stands` is what holds for every figure whatever was drawn for it."""
    out.u(quality)
    out.texts(states)
    out.u(len(kinds))
    for kind, names in kinds:
        out.u(kind)
        out.texts(names)
    out.u(steps)
    x, z, height, turned = place
    now = draw.uniform(0.5, 4)
    held = {kind: [] for kind, _ in kinds}
    serial = 0
    for step in range(steps):
        if step and not still:
            now += draw.choice([0.016, 0.016, 0.1, draw.uniform(0, 5)]) * (-1 if step % 9 == 8 else 1)
            now = max(now, 0.01)
            if draw.random() < 0.5:
                x, z, height = x + draw.uniform(-6, 6), z + draw.uniform(-6, 6), max(12.0, height * draw.uniform(0.9, 1.12))
        camera = m5.above(x, z, height, size) if turned is None else (x, z, height, 1, turned, size)
        out.camera(camera)
        out.f(float(draw.randrange(43800000, 43800096)), 0.0 if step == 5 else now, draw.uniform(0, 100), draw.choice([0.0, 1.0, draw.random()]))
        out.u(step % 3 != 1)
        out.lights([m5.light(draw, x, z + 60) for _ in range(draw.choice([0, 3, 30]))])
        out.u(draw.random() < 0.6)
        for kind, names in kinds:
            changes = 1 if step == 0 or draw.random() < 0.4 else 2 if draw.random() < 0.5 else 0
            out.u(changes)
            if changes == 2:
                moved = [at for at in range(len(held[kind])) if draw.random() < 0.3]
                out.u(len(moved))
                for at in moved:
                    one = held[kind][at]
                    px, py, pz = one["position"]
                    one["position"], one["turn"] = (px + draw.uniform(-stride, stride), py, pz + draw.uniform(-stride, stride)), draw.uniform(-3, 3)
                    out.u(at)
                    put_figure(out, one)
            if changes == 1:
                own = [one for one in held[kind] if draw.random() < 0.8]
                while len(own) < count:
                    serial += 1
                    own.insert(draw.randrange(len(own) + 1), figure(draw, names, states, x, z + height * 0.35, spread, kind, serial))
                for one in own:
                    if stands and "clock" not in one:
                        one.update(stands, position=(one["position"][0], 9.5 + serial % 5 * 0.3, one["position"][2]))
                    if "clock" not in one:
                        one["clock"] = None if draw.random() < 0.65 or one["play"] == DEFAULT else dict(since=draw.random() < 0.5, start=draw.uniform(0, now), asked=[])
                held[kind] = own
                out.f(draw.choice([64.0, 256.0]))
                out.u(len(own))
                for one in own:
                    put_figure(out, one)
            hidden = [one for one in held[kind] if draw.random() < 0.05]
            out.u(len(hidden))
            for one in hidden:
                out.u(*key(one))
            clocks(draw, out, held[kind], states, now)


def crowds(models, only=()):
    draw = random.Random(9)
    out = Out()
    lively = [own for own in models if len(own["states"]) > 1]
    chosen = [int(at) for at in only] or range(60)
    out.u(len(chosen))
    for turn in chosen:
        draw = random.Random(900 + turn)
        own = draw.sample(lively, min(10, len(lively))) + draw.sample(models, 3)
        states = sorted({state for one in own for state in one["states"]} | {"attack", "idle", "no such state"})[:24]
        kinds = [(kind, [one["name"] for one in own]) for kind in draw.sample([FRAME, BUILDINGS, UNITS, AIRCRAFT, TRAINS], 2)]
        x, z = draw.choice([(3150.0, 1300.0), (4.0, 1000.0), (5630.0, 1500.0), (2600.0, 700.0)])
        place = (x, z, draw.choice([30.0, 90.0, 300.0, 700.0]), None if draw.random() < 0.6 else (draw.uniform(-7, 7), draw.uniform(-1.5, 0.3), 0.0, 0.8, 1.0, 4000.0))
        scene(draw, out, kinds, states, 14, 0, place, draw.choice([30.0, 120.0, 500.0]), draw.choice([5, 25, 60]), draw.choice([(1920, 1080), (640, 480)]))
    return bytes(out.bytes)


def pictures(models, only=()):
    out = Out()
    m5.hour_pictures(out, random.Random(5))
    seen = [own for own in models if own["pieces"] and own["bound"] < 80]
    skinned = [own for own in seen if own["skinned"]]
    levels = [own for own in seen if own["levels"] > 1]
    out.u(2)
    out.u(1, 4)
    chosen = [int(at) for at in only] or range(24)
    out.u(len(chosen))
    for turn in chosen:
        draw = random.Random(7000 + turn)
        kinds = []
        order = [FRAME, SPRAWL, BUILDINGS, UNITS, BRIDGES, AIRCRAFT, TRAINS] if turn % 3 else [UNITS]
        for kind in order:
            pool = skinned if kind == UNITS and draw.random() < 0.7 else levels if levels and draw.random() < 0.3 else seen
            kinds.append((kind, [one["name"] for one in draw.sample(pool, min(len(pool), 9))]))
        states = ["idle", "move", "attack", "defend"]
        x, z = draw.choice([(3150.0, 1300.0), (6.0, 1000.0), (5627.0, 1500.0), (2600.0, 700.0)])
        turned = None if turn % 4 else (draw.uniform(-3, 3), draw.uniform(-0.9, -0.2), 0.0, 0.8, 1.0, 4000.0)
        height = [26.0, 45.0, 80.0, 160.0][turn % 4]
        scene(draw, out, kinds, states, 5, turn % 2, (x, z, height, turned), height * 0.9, 14 if turn % 3 else 40, (960, 540))
    return bytes(out.bytes)


GLASS = ["ENG_train_locomotive_equipment_1_entity", "FRA_train_locomotive_equipment_2_entity", "GER_train_locomotive_equipment_1_entity", "SOV_train_locomotive_equipment_2_entity"]


def glass(models, only=()):
    """Engines of four models that stand within each other and shine through, in no order by model: each pixel shows who was drawn before whom."""
    out = Out()
    m5.hour_pictures(out, random.Random(5))
    out.u(2)
    out.u(1, 4)
    chosen = [int(at) for at in only] or range(4)
    out.u(len(chosen))
    for turn in chosen:
        draw = random.Random(9000 + turn)
        kinds = [(kind, GLASS) for kind in ([TRAINS], [UNITS], [TRAINS, UNITS], [BUILDINGS, TRAINS])[turn]]
        scene(draw, out, kinds, ["idle", "move"], 4, turn % 2, (3150.0, 1300.0, 45.0, None), 3.0, 18, (960, 540), stands=dict(clip=[0.0, 0.0, 1.0, 1.0], scale=1.0, pitch=0.0), stride=2.0)
    return bytes(out.bytes)


def wall(models, only=()):
    """The Great Wall from the spot where it is best seen, and the rim of the table, with houses and units before them."""
    out = Out()
    m5.hour_pictures(out, random.Random(5))
    seen = [own for own in models if own["pieces"] and own["bound"] < 80]
    out.u(2)
    out.u(1, 4)
    spots = [(4560.0, 401.0, 1120.0, (0.0, -1.0471976, 0.0, 0.8, 1.0, 4000.0)), (4560.0, 401.0, 300.0, None), (4500.0, 420.0, 60.0, None), (4620.0, 380.0, 120.0, None), (5600.0, 300.0, 200.0, None),
             (2800.0, 20.0, 700.0, None), (2800.0, 2030.0, 900.0, None), (10.0, 1000.0, 1400.0, None)]
    chosen = [int(at) for at in only] or range(len(spots))
    out.u(len(chosen))
    for turn in chosen:
        draw = random.Random(8000 + turn)
        kinds = [(kind, [one["name"] for one in draw.sample(seen, 6)]) for kind in ([] if turn == 0 else [BUILDINGS, UNITS])]
        x, z, height, turned = spots[turn]
        scene(draw, out, kinds, ["idle", "attack"], 4, turn % 2, (x, z, height, turned), max(height * 0.6, 20.0), 12, (1280, 720), still=turn == 0)
    return bytes(out.bytes)


COST = ("60 units near", "400 units", "3,000 units far", "3,000 buildings", "600 all unlike")
WAYS = ("first", "rests", "pans", "drags", "both")


def cost(models, only=()):
    """For what a picture costs: figures over which the camera rests, moves, whose hour changes in every picture, and both."""
    out = Out()
    m5.hour_pictures(out, random.Random(5))
    seen = [own for own in models if own["pieces"] and own["bound"] < 12 and own["name"].endswith("_entity")]
    units = [own for own in seen if own["skinned"] and len(own["states"]) > 1]
    still = [own for own in seen if not own["skinned"]]
    out.u(1, 1)
    chosen = [int(at) for at in only] or range(len(COST))
    out.u(len(chosen))
    for turn in chosen:
        draw = random.Random(300 + turn)
        kind, pool, count, spread, height = [(UNITS, 8, 60, 45, 90.0), (UNITS, 16, 400, 180, 160.0), (UNITS, 24, 3000, 900, 260.0), (BUILDINGS, 60, 3000, 700, 200.0), (UNITS, 400, 600, 180, 200.0)][turn]
        own = draw.sample(still if turn == 3 else units if turn < 3 else seen, min(pool, len(still if turn == 3 else units if turn < 3 else seen)))
        names, states = [one["name"] for one in own], ["idle", "move", "attack", "defend"]
        out.u(0)
        out.texts(states)
        out.u(1, kind)
        out.texts(names)
        steps = 61
        out.u(steps)
        x, z, now, figures = 3150.0, 1300.0, 2.0, []
        for serial in range(count):
            play = BUILDING_IDLE if turn == 3 else draw.choice([IDLE, IDLE, MOVE, MOVE, ATTACK, DEFEND])
            figures.append(dict(at=draw.randrange(len(names)), position=(x + draw.uniform(-spread, spread), 10.0, z + 60 + draw.uniform(-spread, spread) * 0.7), turn=draw.uniform(-3, 3), scale=1.0, pitch=0.0, clip=[0.0] * 4, play=play, state=0, intro=0, seed=serial * 7919, identity=serial + 1, epoch=0, phase=0.0, flags=0))
        for step in range(steps):
            now += 1 / 60
            way = 0 if step == 0 else 1 + (step - 1) // 15
            if way in (2, 4):
                x += 2.0
            out.camera(m5.above(x, z, height, (1920, 1080)))
            out.f(43800012.0, now, 5.0, 0.5)
            out.u(1)
            out.lights([])
            out.u(0)
            out.u(way in (0, 3, 4))
            if way in (0, 3, 4):
                for one in figures if way else ():
                    px, py, pz = one["position"]
                    if one["play"] == MOVE:
                        one["position"] = (px + 0.4, py, pz + 0.1)
                out.f(256.0)
                out.u(len(figures))
                for one in figures:
                    put_figure(out, one)
            out.u(0, 0, 0)
    return bytes(out.bytes)


def table():
    """Cameras over the table, clocks, impacts and what a person wants to see."""
    draw = random.Random(31)
    out = Out()
    runs = 30
    out.u(runs)
    for run in range(runs):
        now, province, serial = draw.uniform(0, 3), 0, 0
        steps = 40
        out.u(steps)
        for step in range(steps):
            now += draw.choice([0.016, 0.3, draw.uniform(0, 40)])
            if step in (17, 31):
                now *= draw.random()
            camera = m5.any_camera(draw, (1920, 1080)) if step % 4 == 0 or step == 0 else camera
            out.camera(camera)
            out.f(now)
            out.u(draw.random() < 0.8, draw.random() < 0.8, draw.random() < 0.8, draw.random() < 0.8)
            for which in range(2):
                count = draw.choice([0, 0, 1, 3])
                out.u(count, draw.random() < 0.1)
                for _ in range(count):
                    serial += draw.choice([0, 1, 1, 2])
                    x, z = camera[0] + draw.uniform(-200, 200), camera[1] + draw.uniform(-100, 200)
                    out.u(serial, draw.randrange(1, 9), draw.randrange(4))
                    out.f(x, 12.0, z, x - 9, z - 9, x + 9, z + 9)
    return bytes(out.bytes)


def ways():
    """Cameras and ways through the picture, with balls of all sizes around them."""
    draw = random.Random(77)
    out = Out()
    out.u(3000)
    for _ in range(3000):
        camera = m5.any_camera(draw)
        out.camera(camera)
        x, z = camera[0], camera[1]
        for _ in range(2):
            out.f(x + draw.choice([draw.uniform(-300, 300), draw.uniform(-6000, 6000)]), draw.uniform(9, 90), z + draw.uniform(-400, 500))
        out.f(draw.uniform(0, 12), draw.uniform(0, 12), draw.choice([4.0, 430.0 ** 2, 184900.0, 1e9]), draw.uniform(-2, 2), draw.uniform(-3, 3), draw.uniform(-2, 5), draw.uniform(-3, 3))
        out.u(draw.getrandbits(32))
    return bytes(out.bytes)
