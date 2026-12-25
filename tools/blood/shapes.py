"""Follows the fields that the expressions of a table read (tools/blood/asks.py, Python 3.11+), without running anything.

A field that isn't there is None in a table, so a misspelt one would make every `is None` true. What a command answers is in the
program's own schema, and SEEN is what a snapshot holds: crates/app-runtime/src/snapshot.rs, with crates/app-state/src/snapshot.rs below
`app`. A shape is a dict of its fields, a list of one shape for its elements, VALUE for a text, a number or a truth, or None where
anything may stand. Whatever can't be followed, a lambda's own names for example, counts as anything.
"""
import ast

VALUE = "value"


def of(names, **more):
    return {**dict.fromkeys(names.split(), VALUE), **more}


FOLDERS = of("game user recordings")
WRITE = of("state why")
SEEN = {
    "app": {
        "location": None, "shown": of("role recording name path branch first last"),
        "campaigns": [of("role state path recording name branch why", branches=[of("id first last main fork")])],
        "library": of("state folder why", entries=[None], unread=[None], edit=of("state why")),
        "playback": of("state branch position hour playing hours_per_second speed first last"), "header_countries": [of("role state tag slot")],
        "page": of("id label state layout unsaved derived height expanded", widgets=[of("placement kind view title frame popover undo_seconds", cell=of("x y w h"), rect=None)]),
        "pages": [of("id label unsaved")], "map": of("state recording branch camera why", place=None), "popout": of("state why refused"), "notices": [None],
        "settings": {"folders": FOLDERS, "session": FOLDERS, "appearance": None, "map": None}, "unsaved": [None], "writes": {"settings": WRITE, "layouts": WRITE, "notes": WRITE},
        "export": of("state recording why output", viewport=[VALUE]), "update": of("state version why"), "leaving": of("state", prompt=of("title detail")), "theme_editor": VALUE, "files": VALUE,
        "input": of("state", focus=None), "awaiting": [None]},
    "documents": None,
    "map": of("layersRefused refused opened revived destroyed ending place popoutDrawn fullScreen", showing=of("recording", shown=of("branch hour stale")), given=None, landBattles=of("count indexed"), waits=None, camera=[VALUE]),
    "dashboard": of("arranged placed generation dropped delivered visible", sources=[of("instance rows")], area=[VALUE], turning=[VALUE], stats=of("requests models rebuilt patchBytes"),
                    widgets=[of("placement country counted title name body lookahead reason faults hidden excluded patches source requests campaign", resolved=of("", highlight=None, top=None, country=None), rect=[VALUE], shown=[VALUE],
                                drawn=[of("subject fact shown")], semantics=[of("role name hour value", shown=[VALUE])])]),
    "failedSeen": None, "flags": of("loaded held released placeholders cpuNs reasons fallbacks", reasons=None, fallbacks=None, headerShield=None),
    "tooltips": [of("widget title", rows=[of("label value")])], "intents": None, "keysGiven": [VALUE], "focus": VALUE, "popover": VALUE, "releases": None, "copied": VALUE, "countriesAsked": VALUE,
    "countries": of("hour shownHour", list=[of("tag slot name art")]), "fileFailure": VALUE, "appearanceInUse": of("glass chromeGlass cornerScale glassDrawn", opacity=None), "themeInUse": of("id name mode"),
    "colourUsage": of("asked uses inspected", spotlight=None, inspectBox=None), "pagesSent": VALUE, "repaintCauses": None, "dueFor": None, "heldWhilePlaying": VALUE, "library": of("watching lists refreshesFromWatcher"),
    "files": None, "resources": of("readers readersOpened readersReleased readersDroppedStale recordingReaders", recordingMemory=[None], dashboardParts=[of("role sources")], inFlight=None),
    "frames": of("drawn hidden idle deviceLosses lastFrameCpuNs threadCpuNs seconds", lastDrawnBecause=None, lastLoss=None), "hovered": VALUE, "exit": None, "filesTouchedOnFrame": VALUE, "meter": None,
    "memory": of("privateBytes workingSetBytes privateWorkingSetBytes rendererGpuBytes rendererCpuBytes"), "accessibility": [of("depth role label value focused", bounds=[VALUE], actions=[VALUE])],
    "exportPreview": of("previewHour shownHour generation state renderMs selected from to", size=[VALUE], widgets=[of("id kind title zoom")]), "nextDue": None, "presses": None}
READS = {"widget": SEEN["dashboard"]["widgets"][0], "entry": SEEN["app"]["page"]["widgets"][0], "node": SEEN["accessibility"][0], "nodes": SEEN["accessibility"], "focused": SEEN["accessibility"][0],
         "parts": SEEN["dashboard"]["widgets"][0]["semantics"], "cell": of("x y w h"), "words": [VALUE], "notices": [VALUE], "box": [VALUE], "middle": [VALUE], "text": VALUE, "str": VALUE, "len": VALUE}
SAME = {"sorted", "list", "changed", "without"}
OWN = {None: set(), "dict": set(dir(dict)), "list": set(dir(list)), "value": set(dir(str))}


def answered(schema, defs, inside=()):
    """The shape that a schema of the program describes."""
    if "$ref" in schema:
        name = schema["$ref"].removeprefix("#/$defs/")
        return None if name in inside else answered(defs[name], defs, (*inside, name))
    if "anyOf" in schema:
        forms = [answered(form, defs, inside) for form in schema["anyOf"] if form.get("type") != "null"]
        if forms and all(isinstance(form, dict) for form in forms):
            return {name: next(form[name] for form in forms if name in form) for name in dict.fromkeys(name for form in forms for name in form)}
        return forms[0] if len(forms) == 1 else None
    if "properties" in schema:
        return {name: answered(part, defs, inside) for name, part in schema["properties"].items()}
    if "items" in schema:
        return [answered(schema["items"], defs, inside)]
    kinds = schema.get("type")
    kinds = {kinds} if isinstance(kinds, str) else set(kinds or ())
    return VALUE if kinds and not kinds & {"object", "array"} else None


class Reader:
    """Reads one expression after the other. `names` holds the shape of every name whose shape is known."""

    def __init__(self):
        self.names, self.strays = {}, []

    def member(self, shape, name, whole):
        if shape is None:
            return None
        kind = "dict" if isinstance(shape, dict) else "list" if isinstance(shape, list) else VALUE
        if kind == "dict" and name in shape:
            if isinstance(whole, ast.Attribute) and name in OWN["dict"]:
                self.strays.append(f"{ast.unparse(whole)}: this is what every dict has, the field is written [{name!r}]")
            return shape[name]
        if name not in OWN[kind]:
            self.strays.append(f"{ast.unparse(whole)}: there is no {name}" + (f", only {', '.join(shape)}" if kind == "dict" else f" in a {kind}"))
        return None

    def bound(self, target, shape, names):
        if isinstance(target, ast.Name):
            names[target.id] = shape
        elif isinstance(target, ast.Tuple):
            for part in target.elts:
                self.bound(part, None, names)

    def shape(self, node, names):
        read = lambda part: self.shape(part, names)
        if isinstance(node, ast.Name):
            return names.get(node.id)
        if isinstance(node, ast.Constant):
            return VALUE
        if isinstance(node, ast.Attribute):
            return self.member(read(node.value), node.attr, node)
        if isinstance(node, ast.Subscript):
            held = read(node.value)
            if isinstance(node.slice, ast.Constant) and isinstance(node.slice.value, str):
                return self.member(held, node.slice.value, node)
            read(node.slice)
            return held if isinstance(node.slice, ast.Slice) else held[0] if isinstance(held, list) else None
        if isinstance(node, (ast.ListComp, ast.SetComp, ast.GeneratorExp, ast.DictComp)):
            inner = dict(names)
            for part in node.generators:
                held = self.shape(part.iter, inner)
                self.bound(part.target, held[0] if isinstance(held, list) else None, inner)
                for each in part.ifs:
                    self.shape(each, inner)
            for part in (node.key, node.value) if isinstance(node, ast.DictComp) else (node.elt,):
                found = self.shape(part, inner)
            return [found] if isinstance(node, ast.ListComp) else None
        if isinstance(node, ast.Lambda):
            return None
        if isinstance(node, ast.IfExp):
            read(node.test)
            one, other = read(node.body), read(node.orelse)
            return one if one == other else None
        if isinstance(node, ast.NamedExpr):
            names[node.target.id] = read(node.value)
            return names[node.target.id]
        parts = [read(part) for part in ast.iter_child_nodes(node) if isinstance(part, ast.expr)]
        if isinstance(node, ast.Call):
            for word in node.keywords:
                read(word.value)
            called = node.func.id if isinstance(node.func, ast.Name) else None
            if called == "one":
                return parts[1][0] if isinstance(parts[1], list) else None
            if called == "read_json" and ast.unparse(node.args[0]) == "it.path" and names.get("it is the state"):
                return SEEN
            return parts[1] if called in SAME else READS.get(called)
        return None

    def line(self, expression, name=None):
        """Reads an expression, whose value gets the name, and returns what is wrong with it."""
        self.strays = []
        found = self.shape(ast.parse(expression.strip(), mode="eval").body, self.names)
        if name:
            self.names[name] = found
        return self.strays
