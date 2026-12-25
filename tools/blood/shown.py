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
    apart(PART, PART)                             how far two parts of the same size are from each other, 0 to 255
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
        import agree

        self.texels = agree.pixels(Path(path).read_bytes())
        self.height, self.width = self.texels.shape[:2]
        self.size = [self.width, self.height]

    def __eq__(self, other):
        return self.size == other.size and bool((self.texels == other.texels).all())

    def part(self, place, inside=0):
        left, top, right, bottom = (round(side) for side in place)
        return self.texels[top + inside:bottom - inside, left + inside:right - inside]


def apart(one, other):
    if one.shape != other.shape or not one.size:
        raise ValueError(f"parts of {one.shape} and {other.shape} texels are not compared")
    return int(abs(one.astype(int) - other.astype(int)).max())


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


FUNCTIONS = {part.__name__: part for part in (widget, entry, parts, values, cell, node, on, nodes, words, notices, focused, box, middle, at, size, covers, overlap, scaled, share, apart, changed, without)} | {"picture": Picture}
