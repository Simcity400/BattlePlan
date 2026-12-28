"""What a run without a window has written down, for the expressions of a table (tools/blood/asks.py, Python 3.11+): the names of
app-shell/tests/integration/acceptance.rs for the same things. SEEN is always a snapshot. A box is [left, top, right, bottom] in points.

    widget(SEEN, ID)  entry(SEEN, ID)             a widget as it is drawn, and as the page holds it
    parts(SEEN, ID, role=, name=, start=)         what a screen reader is told about a widget, those that fit
    values(SEEN, ID)                              the names with a value among them, sorted
    cell(SEEN, ID)                                where the page holds it: x and w as shares of the page, y and h in rows
    node(SEEN, TEXT, role=)  on(SEEN, TEXT, role=)  the first control with that label or value, and whether there is one
    nodes(SEEN, role=, start=)                    every control with that role whose label or value begins so
    words(SEEN)  notices(SEEN)  focused(SEEN)     every label, every notice's text, the control that has the keyboard
    box(SEEN, TEXT, role=)  middle(BOX)  at(BOX, ACROSS, DOWN)  size(BOX)
    covers(OUTER, INNER)  overlap(A, B)  scaled(SEEN, BOX)      scaled: in pixels of the picture
    share("1/3")                                  a share of the page as a number that is compared exactly
    picture(PATH)                                 .width .height .size, == another; .part(BOX, inside=0) the texels of a box in pixels
    film(PATH)                                    the pictures of a GIF, each with the millisecond at which it ends
    longest(MASK)                                 the longest stretch of true texels in any row
    apart(PART, PART)                             how far two parts of the same size are from each other, 0 to 255
    bare(VALUE, NAME, ..)                         a copy without the fields of these names, however deep
    changed(VALUE, "a.0.b", NEW)  without(VALUE, "a.0.b")       a copy with one place in it changed, or gone
"""
import fractions
from pathlib import Path

INTERFACE = 0.9


def texts_of(node):
    return [text for text in (node.get("label"), node.get("value")) if isinstance(text, str)]


def nodes(seen, role=None, start=""):
    return [each for each in seen["accessibility"] if role in (None, each["role"]) and any(text.startswith(start) for text in texts_of(each) or [""])]


def node(seen, text, role=None):
    return next((each for each in seen["accessibility"] if role in (None, each["role"]) and text in texts_of(each)), None)


def on(seen, text, role=None):
    return node(seen, text, role) is not None


def appearance_controls(tree):
    """The control order in acceptance.rs, stopping at the end of the settings dialog."""
    close = next(index for index, node in enumerate(tree) if node.get("label") == "Close Settings")
    actions = ("Duplicate Theme: ", "Edit Theme: ", "Copy Theme As JSON: ", "Export Theme: ", "Delete Theme: ")
    offered = []
    row = group = None
    for at in range(close + 1, len(tree)):
        item = tree[at]
        if item["depth"] < tree[close]["depth"]:
            break
        if group is not None and item["depth"] <= group:
            group = None
        role = item["role"]
        name = item.get("label") or item.get("value") or ""
        if role == "RadioGroup":
            group = item["depth"]
        elif role == "TextRun" or role == "RadioButton" and group is not None:
            continue
        elif role == "Label":
            row = name
            continue
        elif role == "Button":
            if name in ("New Theme", "Import A Theme", "Reset Pages") or name.startswith(actions):
                continue
            name = row or name
        elif role == "RadioButton":
            name = name.partition(": ")[0]
        elif role == "SpinButton" and tree[at - 1]["role"] == "Slider":
            row = None
            continue
        elif role not in ("SpinButton", "Slider", "CheckBox", "ComboBox", "TextInput", "MultilineTextInput", "Switch"):
            row = None
            continue
        if not offered or offered[-1] != name:
            offered.append(name)
        if role not in ("Button", "RadioGroup"):
            row = None
    return offered


def words(seen):
    return [texts_of(each)[0] for each in seen["accessibility"] if texts_of(each)]


def notices(seen):
    return [notice["text"] for notice in seen["app"]["notices"]]


def focused(seen):
    return next((each for each in seen["accessibility"] if each.get("focused") is True), None)


def widget(seen, placement):
    return next((each for each in seen["dashboard"]["widgets"] if each["placement"] == placement), None) or missing(f"the widget {placement}", [each["placement"] for each in seen["dashboard"]["widgets"]])


def entry(seen, placement):
    return next((each for each in seen["app"]["page"]["widgets"] if each["placement"] == placement), None) or missing(f"the widget {placement} of the page", [each["placement"] for each in seen["app"]["page"]["widgets"]])


def missing(what, there):
    raise LookupError(f"{what} is not there, only {there}")


def parts(seen, placement, role=None, name=None, start=""):
    return [part for part in widget(seen, placement)["semantics"] if role in (None, part["role"]) and name in (None, part.get("name")) and (part.get("name") or "").startswith(start)]


def values(seen, placement):
    return sorted((part["name"], part["value"]) for part in parts(seen, placement) if isinstance(part.get("name"), str) and isinstance(part.get("value"), str))


def share(text):
    return fractions.Fraction(text)


def cell(seen, placement):
    held = entry(seen, placement)["cell"]
    return type(held)({"x": share(held["x"]), "y": held["y"], "w": share(held["w"]), "h": held["h"]})


def box(seen, text, role=None):
    found = node(seen, text, role)
    return (found or {}).get("bounds") or missing(f"“{text}” with a place", words(seen)[:80])


def at(place, across, down):
    return [place[0] + (place[2] - place[0]) * across, place[1] + (place[3] - place[1]) * down]


def middle(place):
    return at(place, 0.5, 0.5)


def size(place):
    return [place[2] - place[0], place[3] - place[1]]


def covers(outer, inner):
    return outer[0] < inner[0] and outer[1] < inner[1] and outer[2] > inner[2] and outer[3] > inner[3]


def overlap(one, other):
    return one[0] < other[2] and other[0] < one[2] and one[1] < other[3] and other[1] < one[3]


def scaled(seen, place):
    zoom = seen["app"]["settings"]["map"]["interface_scale"] / 100 * INTERFACE
    return [side * zoom for side in place]


class Picture:

    def __init__(self, path):
        import alike

        self.texels = alike.pixels(Path(path).read_bytes())
        self.height, self.width = self.texels.shape[:2]
        self.size = [self.width, self.height]

    def __eq__(self, other):
        return self.size == other.size and bool((self.texels == other.texels).all())

    def part(self, place, inside=0):
        left, top, right, bottom = (round(side) for side in place)
        return self.texels[top + inside:bottom - inside, left + inside:right - inside]


def unpacked(least, data):
    """The places in the palette that one picture of a GIF holds, out of its LZW codes."""
    clear, end = 1 << least, (1 << least) + 1
    start = [bytes([place]) for place in range(clear)] + [b"", b""]
    table, wide, held, bits, before, out = list(start), least + 1, 0, 0, None, bytearray()
    for byte in data:
        held |= byte << bits
        bits += 8
        while bits >= wide:
            code = held & (1 << wide) - 1
            held >>= wide
            bits -= wide
            if code == clear:
                table, wide, before = list(start), least + 1, None
                continue
            if code == end:
                return out
            entry = table[code] if code < len(table) else before + before[:1]
            out += entry
            if before is not None and len(table) < 4096:
                table.append(before + entry[:1])
                if len(table) == 1 << wide and wide < 12:
                    wide += 1
            before = entry
    return out


def film(path):
    import numpy

    data = Path(path).read_bytes()
    if data[:3] != b"GIF":
        raise ValueError(f"{path} is no GIF")
    number = lambda place: int.from_bytes(data[place:place + 2], "little")
    colours = lambda place, packed: numpy.frombuffer(data, numpy.uint8, 6 << (packed & 7), place).reshape(-1, 3)
    canvas, place = numpy.zeros((number(8), number(6), 4), numpy.uint8), 13
    shared = None
    if data[10] & 0x80:
        shared = colours(place, data[10])
        place += shared.size
    out, now, how, wait, clear = [], 0, 0, 0, None

    def blocks(place):
        body = bytearray()
        while size := data[place]:
            body += data[place + 1:place + 1 + size]
            place += 1 + size
        return body, place + 1

    while data[place] != 0x3B:
        if data[place] == 0x21:
            body, after = blocks(place + 2)
            if data[place + 1] == 0xF9:
                how, wait, clear = body[0] >> 2 & 7, body[1] + 256 * body[2], body[3] if body[0] & 1 else None
            place = after
            continue
        left, top, wide, high, packed = number(place + 1), number(place + 3), number(place + 5), number(place + 7), data[place + 9]
        place += 10
        palette = shared
        if packed & 0x80:
            palette = colours(place, packed)
            place += palette.size
        body, after = blocks(place + 1)
        places = numpy.frombuffer(bytes(unpacked(data[place], body)[:wide * high]), numpy.uint8).reshape(high, wide)
        if packed & 0x40:
            order = numpy.concatenate([numpy.arange(high)[first::step] for first, step in ((0, 8), (4, 8), (2, 4), (1, 2))])
            places = places[numpy.argsort(order)]
        before, part = canvas.copy(), canvas[top:top + high, left:left + wide]
        seen = places != clear if clear is not None else numpy.ones_like(places, bool)
        part[seen, :3], part[seen, 3] = palette[places[seen]], 255
        now += 10 * wait
        out.append((now, canvas.copy()))
        if how == 2:
            part[:] = 0
        elif how == 3:
            canvas = before
        place = after
    return out


def longest(mask):
    return max((len(stretch) for row in mask for stretch in "".join("x" if part else " " for part in row).split()), default=0)


def apart(one, other):
    if one.shape != other.shape or not one.size:
        raise ValueError(f"parts of {one.shape} and {other.shape} texels are not compared")
    return int(abs(one.astype(int) - other.astype(int)).max())


def bare(value, *names):
    if isinstance(value, dict):
        return type(value)({name: bare(part, *names) for name, part in value.items() if name not in names})
    return [bare(part, *names) for part in value] if isinstance(value, list) else value


def reached(value, path):
    """The holder of the last step of a path, and that step."""
    steps = [int(step) if step.isdigit() else step for step in path.split(".")]
    for step in steps[:-1]:
        value = value[step]
    return value, steps[-1]


def copied(value):
    if isinstance(value, dict):
        return type(value)({name: copied(part) for name, part in value.items()})
    return [copied(part) for part in value] if isinstance(value, list) else value


def changed(value, path, new):
    whole = copied(value)
    holder, step = reached(whole, path)
    holder[step] = new
    return whole


def without(value, path):
    whole = copied(value)
    holder, step = reached(whole, path)
    del holder[step]
    return whole


FUNCTIONS = {part.__name__: part for part in (widget, entry, parts, values, cell, node, on, nodes, words, appearance_controls, notices, focused, box, middle, at, size, covers, overlap, scaled, share, longest, apart, bare, changed, without)} | {"picture": Picture, "film": film}
