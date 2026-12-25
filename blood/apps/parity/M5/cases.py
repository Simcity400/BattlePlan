"""The cases of unit M5's comparison, drawn from fixed seeds. Both programs read them; neither makes any."""
import random
import struct

WIDTH, HEIGHT = 5632, 2048
SEA_BED, SHADOWS, LAND, HATCH, TREES, WATER, PARTICLES, SKY, BORDERS = (1 << at for at in range(9))
GROUND = SEA_BED | SHADOWS | LAND | TREES | WATER | PARTICLES | SKY


class Out:
    def __init__(self):
        self.bytes = bytearray()

    def u(self, *values):
        self.bytes += struct.pack(f"<{len(values)}I", *(int(value) & 0xFFFFFFFF for value in values))

    def f(self, *values):
        self.bytes += struct.pack(f"<{len(values)}f", *values)

    def camera(self, camera):
        x, z, height, free, turns, size = camera
        self.f(x, z, height)
        self.u(free)
        self.f(*turns)
        self.u(*size)

    def lights(self, lights):
        self.u(len(lights))
        for light in lights:
            self.f(*light)


STRAIGHT = (0.0, 0.0, 0.0, 0.8, 1.0, 4000.0)


def above(x, z, height, size=(1280, 720)):
    return (x, z, height, 0, STRAIGHT, size)


def free(draw, x, z, height, size):
    return (x, z, height, 1, (draw.uniform(-7, 7), draw.uniform(-1.6, 0.9), draw.choice([0.0, draw.uniform(-0.4, 0.4)]), draw.uniform(0.3, 1.4), draw.choice([1.0, 5.0]), draw.choice([600.0, 4000.0, 20000.0])), size)


def any_camera(draw, size=None):
    x = draw.choice([draw.uniform(0, WIDTH), draw.uniform(-200, 200), draw.uniform(WIDTH - 200, WIDTH + 200), draw.uniform(-WIDTH, 2 * WIDTH)])
    z = draw.choice([draw.uniform(0, HEIGHT), draw.uniform(0, HEIGHT), draw.uniform(-100, 150), draw.uniform(HEIGHT - 150, HEIGHT + 100)])
    height = draw.choice([draw.uniform(12, 150), draw.uniform(50, 600), draw.uniform(200, 1500), draw.uniform(800, 3500)])
    size = size or draw.choice([(1920, 1080), (1280, 720), (3840, 2160), (333, 901), (2560, 1080)])
    return free(draw, x, z, height, size) if draw.random() < 0.35 else above(x, z, height, size)


def cameras(count, seed):
    """Some of them look at the high land that the sea bed leaves out."""
    draw = random.Random(seed)
    out = Out()
    out.u(count)
    for turn in range(count):
        out.camera(above(4000.0 + draw.uniform(0, 300), 1100.0 + draw.uniform(0, 100), draw.uniform(40, 900)) if turn % 40 == 0 else any_camera(draw))
    return out.bytes


def light(draw, x, z):
    return (x + draw.uniform(-300, 300), draw.uniform(5, 30), z + draw.uniform(-250, 250), draw.uniform(0.5, 60), draw.random(), draw.random(), draw.random(), draw.uniform(0.1, 4), draw.uniform(0.2, 3))


def event(draw, key, x, z, age, seed, ends):
    turn, scale = draw.choice([0.0, draw.uniform(-3, 3)]), draw.choice([1.0, draw.uniform(0.2, 2.5)])
    from math import cos, sin
    basis = (cos(turn) * scale, 0.0, -sin(turn) * scale, 0.0, scale, 0.0, sin(turn) * scale, 0.0, cos(turn) * scale)
    return key, basis, (x, draw.uniform(9, 20), z), age, seed, ends


def put_step(out, camera, clock, is_on, field, events):
    out.camera(camera)
    out.f(clock)
    out.u(is_on, field is not None)
    if field is not None:
        line, hour, jumps, kinds = field
        out.u(line, hour, jumps, len(kinds))
        for region, kind in kinds:
            out.u(region, kind)
    out.u(len(events))
    for key, particle, shine, seed, hidden, ends, end, basis, place, age in events:
        out.u(key, particle, shine, seed, hidden, ends)
        out.f(end, *basis, *place, age)


def fields(draw, line, hour, before=None):
    """Kinds for all regions; an hour that follows another one changes a few."""
    kinds = dict(before) if before else {region: draw.randrange(9) for region in range(1, 340) if draw.random() < 0.9}
    if before:
        for _ in range(20):
            region = draw.randrange(1, 340)
            if draw.random() < 0.3:
                kinds.pop(region, None)
            else:
                kinds[region] = draw.randrange(9)
    return line, hour, sorted(kinds.items())


class Hanging:
    """Things with smoke, fire or light on them that come, go on and end."""

    def __init__(self, draw, x, z, count):
        self.draw, self.all = draw, []
        for key in range(count):
            _, basis, place, _, seed, _ = event(draw, key, x + draw.uniform(-60, 60), z + draw.uniform(-40, 40), 0.0, draw.getrandbits(32), None)
            self.all.append(dict(key=key + 1, particle=draw.choice([0, draw.randrange(1, 4000)]), shine=draw.choice([0, 0, draw.randrange(1, 100)]), seed=seed, basis=basis, place=place, born=draw.uniform(-3, 1.5), end=draw.choice([None, None, draw.uniform(0.5, 6)])))

    def at(self, clock):
        out = []
        for own in self.all:
            age = clock - own["born"]
            if age < 0:
                continue
            ends = own["end"] is not None and age >= own["end"]
            hidden = self.draw.random() < 0.03
            place = own["place"] if own["key"] % 3 else (own["place"][0] + age * 2.0, own["place"][1], own["place"][2])
            out.append((own["key"], own["particle"], own["shine"], own["seed"], hidden, ends, own["end"] or 0.0, own["basis"], place, age))
        return out


def sky():
    draw = random.Random(20261225)
    out = Out()
    runs = 10
    out.u(runs)
    for run in range(runs):
        steps = 70
        out.u(steps)
        x, z = draw.uniform(200, WIDTH - 200) if run != 3 else 30.0, draw.uniform(300, HEIGHT - 300)
        height = [60.0, 140.0, 250.0, 90.0, 400.0, 180.0, 700.0, 110.0, 1000.0, 200.0][run]
        hanging = Hanging(draw, x, z, [12, 40, 0, 25, 6, 80, 10, 30, 4, 60][run])
        size = draw.choice([(1920, 1080), (1280, 720)])
        clock, line, hour = 0.0, run + 1, 1000
        last = None
        turns = STRAIGHT
        for step in range(steps):
            field = None
            if step == 0:
                last = fields(draw, line, hour)
                field = (line, hour, 1, last[2])
            elif step % 11 == 0:
                hour += draw.choice([1, 1, 3])
                last = fields(draw, line, hour, dict(last[2]))
                field = (line, hour, 0, last[2])
            elif step == 45:
                line, hour = line + 100, draw.randrange(5000)
                last = fields(draw, line, hour)
                field = (line, hour, run % 2, last[2])
            camera = (x + step * draw.choice([0.0, 0.0, 1.5]), z, height * (1 + 0.3 * (step > 30)), int(run % 4 == 2), (0.4, -0.7, 0.0, 0.9, 1.0, 4000.0) if run % 4 == 2 else turns, size)
            put_step(out, camera, clock, run != 9 or step < 40, field, hanging.at(clock))
            clock += draw.choice([1 / 60, 1 / 60, 1 / 30, 0.2]) if step != 50 else draw.choice([2.5, 0.0])
    count = 300
    out.u(count)
    for _ in range(count):
        camera = any_camera(draw)
        out.camera(camera)
        lights = [light(draw, camera[0], camera[1] + 100) for _ in range(draw.choice([0, 1, 5, 30, 200]))]
        out.lights(lights)
    return out.bytes


def noise(draw, width, height, texel, block):
    """Blocks of one colour, so that filters and borders both have something to do."""
    rows = []
    for _ in range((height + block - 1) // block):
        cells = b"".join(draw.randbytes(texel) * block for _ in range((width + block - 1) // block))[: width * texel]
        rows += [cells] * block
    return b"".join(rows[:height])


SEVEN = (50.0, 150.0, 200.0, 399.0, 800.0, 1050.0, 1450.0)


def hour_pictures(out, draw):
    grid = (WIDTH // 4, HEIGHT // 4)
    out.u(*grid, 0)
    out.bytes += noise(draw, *grid, 4, 5)
    unknown = bytearray(grid[0] * grid[1])
    for _ in range(60):
        x, z, w, h = draw.randrange(grid[0] - 40), draw.randrange(grid[1] - 40), draw.randrange(2, 40), draw.randrange(2, 40)
        for row in range(z, z + h):
            unknown[row * grid[0] + x: row * grid[0] + x + w] = b"\xff" * w
    out.u(*grid, 2)
    out.bytes += unknown
    fog = (WIDTH // 6, HEIGHT // 6)
    out.u(*fog, 0)
    out.bytes += noise(draw, *fog, 4, 4)
    for size in ((WIDTH // 2, 2 * (HEIGHT // 2 + 1)), (WIDTH // 2, 2 * (HEIGHT // 2 + 1)), (WIDTH, HEIGHT)):
        out.u(*size, 1)
        out.bytes += noise(draw, *size, 4, 7)


COASTS = [(2856.0, 1330.0), (2790.0, 1420.0), (3010.0, 1300.0), (850.0, 1250.0), (4980.0, 1180.0), (3320.0, 1500.0), (5000.0, 520.0), (2700.0, 1560.0)]


def pictures(only=()):
    """Each picture draws its numbers from a seed of its own, so that some of them can be asked for alone."""
    draw = random.Random(5)
    out = Out()
    hour_pictures(out, draw)
    qualities = [(1, 1, 1), (4, 1, 1), (1, 0, 1), (4, 1, 0)]
    out.u(len(qualities))
    for quality in qualities:
        out.u(*quality)
    size = (960, 540)
    cases = []
    for at, height in enumerate(SEVEN):
        cases.append((0, GROUND, above(*COASTS[at], height, size)))
    for one in (SEA_BED, SHADOWS, LAND, TREES, WATER | SEA_BED, PARTICLES, SKY, HATCH, WATER):
        for at in (0, 4):
            cases.append((0, one, above(*COASTS[at + 1], SEVEN[at], size)))
    cases.append((0, GROUND, above(4180.0, 1170.0, 160.0, size)))
    cases.append((1, GROUND | HATCH, above(*COASTS[0], 120.0, size)))
    cases.append((1, GROUND | HATCH, above(*COASTS[3], 900.0, size)))
    cases.append((2, GROUND, above(*COASTS[2], 180.0, size)))
    cases.append((2, GROUND | HATCH, above(*COASTS[4], 700.0, size)))
    cases.append((3, GROUND, above(*COASTS[5], 90.0, size)))
    cases.append((3, GROUND | BORDERS, above(*COASTS[6], 300.0, size)))
    cases.append((0, GROUND | HATCH, above(12.0, 1300.0, 500.0, size)))
    cases.append((0, GROUND | HATCH, above(WIDTH - 40.0, 1100.0, 1450.0, size)))
    cases.append((0, GROUND | HATCH, above(3000.0, 1300.0, 3200.0, (901, 333))))
    for _ in range(12):
        x, z = draw.choice(COASTS + [(20.0, 900.0), (WIDTH - 5.0, 1500.0)])
        cases.append((draw.randrange(4), GROUND | draw.choice([0, HATCH]) | draw.choice([0, 0, BORDERS]), free(draw, x, z, draw.uniform(20, 500), draw.choice([size, (640, 480)]))))
    chosen = [int(number) for number in only] or range(len(cases))
    out.u(len(chosen))
    for turn in chosen:
        quality, wanted, camera = cases[turn]
        draw = random.Random(1000 + turn)
        out.u(quality, wanted)
        out.camera(camera)
        clock = draw.uniform(0.5, 400)
        out.f(float(draw.randrange(43800000, 43800096)), clock, draw.uniform(0, 100), draw.choice([0.0, 1.0, draw.random()]))
        out.u(turn % 3 != 1)
        x, z = camera[0], camera[1]
        out.lights([light(draw, x, z + 60) for _ in range(draw.choice([0, 3, 40]))])
        if not wanted & PARTICLES:
            out.u(0)
            continue
        hanging = Hanging(draw, x, z + 40, 40)
        steps = 90
        out.u(steps)
        for step in range(steps):
            field = None
            if step == 0:
                own = fields(draw, turn, 5000)
                field = (turn, 5000, 1, own[2])
            put_step(out, camera, 1.0 + step / 15, 1, field, hanging.at(step / 15))
    hours = [] if only else snow_hours(random.Random(6))
    out.u(len(hours))
    for clock, hour in hours:
        out.f(clock)
        out.u(hour is not None)
        if hour is None:
            continue
        jumps, provinces, edges, refresh, gaps, missing = hour
        out.u(jumps, len(provinces), *provinces)
        out.u(len(edges), *edges)
        out.u(refresh is not None)
        if refresh is not None:
            out.u(*refresh)
        out.u(len(gaps))
        for gap in gaps:
            out.u(*gap)
        out.u(missing is not None)
        if missing is not None:
            out.u(len(missing), *missing)
    return out.bytes


def rows():
    """Pictures one after the other on the same targets, as a view draws them: a camera that rests, pans, jumps, rises above the
    shadows and comes back, a light that moves while the camera rests, other lights, shadows switched off and on again, and
    water without a sea bed to show."""
    draw = random.Random(8)
    out = Out()
    hour_pictures(out, random.Random(5))
    qualities = [(1, 1, 1), (4, 1, 0)]
    out.u(len(qualities))
    for quality in qualities:
        out.u(*quality)
    whole = GROUND & ~PARTICLES
    near, far, third = COASTS[1], COASTS[2], COASTS[0]
    some, others = ([light(draw, near[0], near[1] + 60) for _ in range(count)] for count in (12, 5))
    at = lambda place, height, hour=0, lights=some, wanted=whole, east=0.0: (wanted, place, height, hour, lights, east)
    first = [at(near, 150)] * 3 + [at(near, 150, east=15.0)] * 2 + [at(far, 200)] * 3 + [at(far, 200, hour) for hour in (1, 2, 2, 5)]
    first += [at(third, 50)] * 2 + [at(third, 50, lights=others)] * 2 + [at(third, 800)] * 4 + [at(third, 800, lights=some[:3])] * 2
    first += [at(third, 150)] * 2 + [at(third, 150, wanted=whole & ~SHADOWS)] * 3 + [at(third, 150)] * 2
    plays = [at(near, 120, east=3.0 * step) for step in range(6)] + [at(near, 120, step // 2, east=15.0) for step in range(12)]
    rests = [at(far, 900)] * 12 + [at(far, 390)] * 11 + [at(far, 900)] * 3 + [at(far, 900, wanted=whole & ~SEA_BED)] * 2 + [at(far, 900)]
    made = [(0, (960, 540), first), (1, (640, 480), plays), (0, (800, 450), rests)]
    out.u(len(made))
    clock = 5.0
    for quality, size, steps in made:
        out.u(quality, *size, len(steps))
        for wanted, place, height, hour, lights, east in steps:
            clock += 1 / 60
            out.u(wanted)
            out.camera(above(place[0] + east, place[1], height, size))
            out.f(43800012.0 + hour, clock, clock, 1.0)
            out.u(1)
            out.lights(lights)
            out.u(0)
    return out.bytes


def snow_hours(draw):
    """What a view goes through: the first picture, hours while time runs, pauses, a jump, hours without a recorded refresh,
    and which cells are unknown: none, some, the same again, others, and none after some; at first by cells, then by provinces."""
    boxes = random.Random(7)
    some_gaps, other_gaps = ([(boxes.randrange(1300), boxes.randrange(460), boxes.randrange(1, 100), boxes.randrange(1, 50)) for _ in range(12)] for _ in range(2))
    count, edges = 13500, WIDTH // 4 + HEIGHT // 4 - 1
    some_provinces, other_provinces = (sorted(boxes.sample(range(1, count), number)) for number in (150, 900))

    def hour(jumps, refresh, with_edges=True, gaps=(), missing=None):
        some = [draw.randrange(65536) for _ in range(64)]
        return jumps, [some[at * 7 % 64] for at in range(count)], [draw.randrange(65536) for _ in range(edges)] if with_edges else [], refresh, gaps, missing

    out, clock = [(0.0, hour(1, (150000, 7)))], 0.0
    for step in range(1, 40):
        clock += draw.choice([1 / 60, 0.1, 0.4, 1.7])
        new = None
        if step in (4, 9, 13, 14, 25):
            new = hour(0, (150000, step), True, {4: (), 9: some_gaps, 13: some_gaps, 14: other_gaps, 25: ()}[step])
        elif step == 18:
            new = hour(1, (150000, 90), True, other_gaps)
        elif step in (19, 20):
            new = hour(1, (150000, step), True, some_gaps if step == 20 else other_gaps)
        elif step == 21:
            new = hour(0, None, True, some_gaps)
        elif step == 30:
            new = hour(0, (150000, 91), False, other_gaps)
        elif step == 36:
            new = hour(1, None)
        out.append((clock, new))
    # The same provinces again, others, none, and cells between them; in jumps as a drag makes them and while time runs.
    known = {41: (1, some_provinces), 42: (1, some_provinces), 43: (1, other_provinces), 44: (0, some_provinces), 48: (0, other_provinces), 50: (0, other_provinces), 53: (1, []), 54: (1, some_provinces), 55: (0, other_provinces), 58: (1, None), 59: (1, other_provinces)}
    for step in range(40, 62):
        clock += draw.choice([1 / 60, 0.1, 0.4, 1.7])
        new = None
        if step in known:
            jumps, missing = known[step]
            new = hour(jumps, None if step == 55 else (150000, 100 + step), True, some_gaps if missing is None else (), missing)
        out.append((clock, new))
    return out


def times():
    """One quality, and the seven heights over a coast with everything on."""
    draw = random.Random(5)
    out = Out()
    hour_pictures(out, draw)
    out.u(1, 1, 1, 1)
    out.u(len(SEVEN))
    for height in SEVEN:
        camera = above(2650.0, 1290.0, height, (1920, 1080))
        out.u(0, GROUND)
        out.camera(camera)
        out.f(43800012.0, 5.0, 5.0, 0.5)
        out.u(1)
        out.lights([light(draw, camera[0], camera[1] + 60) for _ in range(12)])
        out.u(0)
    out.u(0)
    return out.bytes
