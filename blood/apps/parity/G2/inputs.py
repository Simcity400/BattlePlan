"""Draws the cases of the agent contract: python inputs.py OUT. One JSON object a line, the same for the same seed.

The commands, their arguments and examples come from the Rust app's own schema-v3.json, never from Blood.
"""
import json
from pathlib import Path
import random
import sys

ROOT = Path(__file__).resolve().parents[4]
draw = random.Random(20261224)
contract = json.loads((ROOT / "crates" / "app-agent" / "schema-v3.json").read_text(encoding="utf-8"))
commands = contract["commands"]
names = [command["name"] for command in commands]
hidden = ["mcp", "dev widgets-job"]
cases = []
WINDOWS = "C:\\work"


def add(do, **given):
    cases.append({"do": do, **given})


def kebab(key):
    return "".join("-" + c.lower() if c.isupper() else c for c in key)


WORDS = ["", "a", "Play", "map", "é ü", "日本", "x,y", " a , b ,,", "a=b", "=b", "a=", "a=b=c", "1", "-1", "+5", "0", "007", "3.5", "1e3", "-0", "1e999", "nan", "inf", "0x10", "1920x1080", "0x0", "99999x99999",
         "7680x4320", "7681x4320", "1x", "x1", "+1x2", "true", "false", "True", "map:1,2", "at:3,4", "ref:e1", "window", "default", "Bad Id", "a-b-c", "C:\\x\\y.battleplan", "C:rel", "\\root", "/root", "..\\up", "\\\\srv\\share\\f",
         "a\tb", "quote\"d", "back\\slash", "1939.9.1", "9223372036854775807", "9223372036854775808", "ctrl", "ctrl,shift", "ctrl,meta", "json", "table", "point", "all", "\u00a0nbsp\u00a0", "none", "--", "-x", "\U0001f600"]


def value_for(schema):
    """A value that fits an argument, as its text."""
    kind = schema.get("type")
    if kind == "array":
        items = schema["items"]
        return ",".join(value_for(items) for _ in range(draw.randint(1, 3))) if draw.random() < 0.5 else value_for(items)
    if "enum" in schema:
        return draw.choice(schema["enum"])
    if "pattern" in schema:
        return draw.choice(["1920x1080", "800x600", "1x1"])
    if kind == "integer":
        return str(draw.choice([0, 1, 2, 5, 24, -3, 100]))
    if kind == "number":
        return draw.choice(["0", "1", "2.5", "0.25", "1440", "3600", "-1", "1e2"])
    if kind == "boolean":
        return draw.choice(["true", "false"])
    if kind == "object":
        return draw.choice(["metric=manpower", "a=1", "a=2", "b=x=y"])
    return draw.choice(["land.army", "spain.battleplan", "map", "1939.9.1", "default", "x"])


def line_for(command, wrong):
    words = command["name"].split(" ")
    args = command["args"]["properties"]
    positional = command["positional"]
    for key in positional:
        if key in command["args"]["required"] or draw.random() < 0.5:
            words += [value_for(args[key]) for _ in range(draw.randint(1, 2) if args[key].get("type") == "array" else 1)]
    for key, schema in args.items():
        needed = key in command["args"]["required"]
        if key in positional or not needed and draw.random() > 0.25:
            continue
        for _ in range(draw.choice([1, 1, 1, 2])):
            if schema.get("type") == "boolean":
                words.append("--" + kebab(key))
            elif draw.random() < 0.3:
                words.append(f"--{kebab(key)}={value_for(schema)}")
            else:
                words += ["--" + kebab(key), value_for(schema)]
    for flag in ("--pretty", "--progress", "--data", "--schema-version", "--json"):
        if draw.random() < 0.06:
            words.append(flag)
            if flag == "--data":
                words.append(draw.choice(["data", "C:\\data", "/data"]))
            if flag == "--schema-version":
                words.append(draw.choice(["3", "3", "2", "4", "x", "-1", "99999999999"]))
    for _ in range(wrong):
        at = draw.randrange(len(words) + 1)
        how = draw.random()
        if how < 0.35:
            words.insert(at, draw.choice(WORDS))
        elif how < 0.6 and at < len(words):
            words[at] = draw.choice(WORDS)
        elif how < 0.8 and at < len(words):
            del words[at]
        elif at < len(words) and words[at]:
            spot = draw.randrange(len(words[at]))
            words[at] = words[at][:spot] + draw.choice(["", "x", words[at][spot] * 2]) + words[at][spot + 1:]
    return words


for command in commands:
    add("parse", argv=command["example"], cwd=WINDOWS)
    for asked in (["--help"], ["--help", "--json"], ["-h"]):
        add("parse", argv=command["name"].split(" ") + asked, cwd=WINDOWS)
    add("parse", argv=["help", *command["name"].split(" ")], cwd=WINDOWS)
    for _ in range(40):
        add("parse", argv=line_for(command, 0), cwd=WINDOWS)
    for _ in range(80):
        add("parse", argv=line_for(command, draw.randint(1, 3)), cwd=draw.choice([WINDOWS, "C:\\work\\", "C:", "\\\\srv\\share\\dir", ""]))
for argv in ([], ["--version"], ["-V"], ["version"], ["help"], ["help", "bogus"], ["help", "data"], ["data"], ["data", "raed"], ["dta", "read"], ["zzzzzzzzzz"], ["--json"], ["--pretty", "schema"], ["app"], ["app", "--help"],
             ["help", "app", "clik", "x"], ["data.battleplan"], ["mcp", "--groups", "bogus"], ["mcp", "--groups", "library,data"], ["dev"], ["dev", "record", "--out", "x", "--pretty", "--json"], ["hidden"], ["record", "stat"], ["", "x"], ["É"]):
    add("parse", argv=argv, cwd=WINDOWS)


def any_value(deep=0):
    how = draw.random()
    if how < 0.35:
        return draw.choice(WORDS)
    if how < 0.6:
        return draw.choice([0, 1, -1, 5, 2.5, 3.0, -7.0, 1e20, 9223372036854775807, 9223372036854775808, 18446744073709551615, 0.1, 1e-7, 123456789012345680000])
    if how < 0.7:
        return draw.choice([True, False, None])
    if deep > 2:
        return []
    if how < 0.85:
        return [any_value(deep + 1) for _ in range(draw.randint(0, 3))]
    return {draw.choice(["a", "b", "partial", "reason", "atLeast", "code", "é", "Z"]): any_value(deep + 1) for _ in range(draw.randint(0, 3))}


def json_for(schema):
    text = value_for(schema)
    kind = schema.get("type")
    if draw.random() < 0.2:
        return any_value()
    if kind == "integer":
        return draw.choice([int(text), float(text), text])
    if kind == "number":
        return float(text)
    if kind == "boolean":
        return text == "true"
    if kind == "array":
        return [json_for(schema["items"]) for _ in range(draw.randint(0, 3))]
    if kind == "object":
        return {draw.choice(["metric", "a", "b"]): any_value(2) for _ in range(draw.randint(0, 2))}
    return text


for command in commands + [{"name": name, "args": {"properties": {}}} for name in hidden]:
    for _ in range(60):
        args = {key: json_for(schema) for key, schema in command["args"]["properties"].items() if key in command["args"].get("required", []) and draw.random() < 0.97 or draw.random() < 0.3}
        if draw.random() < 0.2:
            args[draw.choice(["data", "limt", "hour", "nothing", "noSettle", "Out"])] = any_value()
        add("from_json", command=command["name"], args=args, cwd=WINDOWS)
        add("changes", command=command["name"], args=args)
        if draw.random() < 0.3:
            add("from_wire", value={"schemaVersion": 3, "command": command["name"], "args": args, "data": draw.choice([None, "d", 3]), "progress": draw.choice([True, None, "x"])})
for value in ({}, [], None, {"command": 3}, {"command": "bogus"}, {"command": "app ui"}, {"command": "app ui", "args": [1]}):
    add("from_wire", value=value)
for _ in range(400):
    add("getters", args={draw.choice(["a", "b", "c", "limit"]): any_value() for _ in range(3)})
    add("cell", value=any_value())
letters = "abcde -_ÄäßéİıΣςσ日"
for _ in range(600):
    a, b = ("".join(draw.choice(letters) for _ in range(draw.randint(0, 9))) for _ in range(2))
    add("distance", a=a, b=b)
    add("nearest", name=draw.choice([a, draw.choice(names)[1:], draw.choice(names).upper()]), among=[b, a[:-1], b, *draw.sample(names, 6)])
    add("camel", text=draw.choice([a, "-" + a, a.replace(" ", "-"), "max-edge", "a--b", "-ß", "x-ŉ"]))
    add("words", text=draw.choice([a, f'x "{a}" y', '"', '""', 'a""b', '  a  b ', '"a b" c\td']))
    add("id", text=draw.choice([a, "a" * 32, "a" * 33, "window", "a-1", ""]))
    add("reasons", texts=[draw.choice("abc") for _ in range(draw.randint(0, 6))])
    add("iso", seconds=draw.choice([draw.randrange(2 ** 34), draw.randrange(10 ** 6), draw.randrange(253402300800, 10 ** 13)]))
for text in WORDS:
    add("size", text=text, most=[7680, 4320])
    add("size", text=text, most=[4294967295, 4294967295])
for _ in range(500):
    words = draw.choice(names).split(" ")
    more = [*words, *draw.choice([[], [draw.choice(names)], [draw.choice(names).replace(" ", "_")], [draw.choice(WORDS)], draw.choice(names).split(" ")])]
    add("resolve", words=more)

GOOD = ["null", "true", "false", "0", "-0", "1", "-12", "1.0", "1.50", "1e5", "1E5", "1e+5", "1E-5", "0.1", "123456789012345678901234567890", "1e400", "-1e400", "1e-400", "9223372036854775808", '""', '"a\\u00e9\\n\\/\\b\\f\\r\\t\\\\\\""',
        '"\\ud83d\\ude00"', "[]", "{}", "[1,[2,{}]]", '{"b":1,"a":2,"b":3}', '{"a":{"z":[],"b":null}}', " \n\t[ 1 , 2 ]\r ", '{"é":"日本"}', "[" * 127 + "]" * 127]
BAD = ["", " ", "nul", "nulx", "tru", "fals", "+1", "01", "-", "-a", "1.", "1.e5", "1e", "1e+", "1ex", ".5", '"a', '"\\', '"\\x"', '"\\u12"', '"\\u12G4"', '"\\ud800"', '"\\ud800\\n"', '"\\ud800\\u0041"', '"\\udc00"', '"a\nb"', "[1", "[1,", "[1,]",
       "[1 2]", "[,1]", "{", '{"a"', '{"a":', '{"a":1', '{"a":1,', '{"a":1,}', '{"a" 1}', "{a:1}", '{"a":1 "b":2}', "{1:2}", "1 2", "[] x", "[" * 128 + "]" * 128, '{"a":[1,{"b":tru}]}', "\ufeff1", "'a'", "[1,\n 2,\n  x]", '\n\n{"a":\n"b\\q"}', "]", "}"]
for text in GOOD + BAD:
    add("read", text=text)
for _ in range(3000):
    text = json.dumps(any_value(), ensure_ascii=draw.random() < 0.5, indent=draw.choice([None, 1]))
    for _ in range(draw.randint(0, 2)):
        at = draw.randrange(len(text) + 1)
        text = text[:at] + draw.choice(["", "", '"', ",", ":", "]", "}", "\\", "1", "e", ".", "-", " ", "\n", "u", "\u0001"]) + text[at + draw.randint(0, 1):]
    add("read", text=text)

defs = contract["$defs"]


def fitting(schema, deep=0):
    """A value that a schema of the contract allows."""
    if "$ref" in schema:
        return fitting(defs[schema["$ref"].removeprefix("#/$defs/")], deep + 1)
    if "anyOf" in schema:
        return fitting(draw.choice(schema["anyOf"]), deep + 1)
    if "enum" in schema:
        return draw.choice(schema["enum"])
    kind = schema.get("type")
    kind = draw.choice(kind) if isinstance(kind, list) else kind
    if kind == "object":
        return {key: fitting(field, deep + 1) for key, field in schema.get("properties", {}).items() if key in schema.get("required", []) or draw.random() < 0.4 and deep < 6}
    if kind == "array":
        return [fitting(schema["items"], deep + 1) for _ in range(draw.randint(0, 2) if deep < 6 else 0)]
    return {"string": "x", "integer": 3, "number": 1.5, "boolean": True, "null": None}.get(kind, 7)


def spoiled(value):
    if isinstance(value, dict) and value and draw.random() < 0.8:
        key = draw.choice(list(value))
        how = draw.random()
        if how < 0.3:
            return {k: v for k, v in value.items() if k != key}
        if how < 0.5:
            return {**value, draw.choice(["extra", "Extra"]): 1}
        return {**value, key: spoiled(value[key])}
    if isinstance(value, list) and value and draw.random() < 0.8:
        at = draw.randrange(len(value))
        return value[:at] + [spoiled(value[at])] + value[at + 1:]
    return any_value()


for command in commands:
    for _ in range(12):
        answer = fitting(command["result"])
        add("validate", value=answer, schema=command["result"])
        add("validate", value=spoiled(answer), schema=command["result"])
for schema in ({}, {"type": ["string", "null"]}, {"enum": [1, "a", None, True, [1, "b"], {"k": 1.5}]}, {"$ref": "#/$defs/None"}, {"type": "number"}, {"type": "array", "items": {"type": "integer"}}):
    for _ in range(12):
        add("validate", value=any_value(), schema=schema)

HINTS = ["m", "Run `battleplan-cli data read x y --limit 3`.", "Give --max-edge or --no-settle.", "add --overwrite to it", "add --out here", "a--b", "é--state", "x --", "--a-", "`x", "`dev --help` or `--help`", "`battleplan-cli bogus --thing`",
         "Run `battleplan-cli app click --help`.", "`app click Play --button`", "`data read a b c d --desc --keys GER,ITA --bogus 1`", "`app map --move`", "`battleplan-cli mcp`", "-- --state--ui", "日--ui", "add --state--"]
HINTS += [f"`battleplan-cli {' '.join(command['example'])}`" for command in commands]
for _ in range(900):
    value = {"ok": draw.choice([True, True, False, None]), "result": draw.choice([any_value(), {"path": "p", "png": draw.choice(["aGk=", 3])}]), "error": draw.choice([{"code": "a.b", "class": draw.choice(["failed", "usage", "busy", "odd"]), "message": draw.choice(HINTS), "hint": draw.choice(HINTS + [None, 3])}, {}, None]),
             "warnings": draw.choice([None, [], [{"code": "w", "message": "m"}], [{"code": 1}, {"code": "w"}]]), "session": draw.choice([None, "s", 1]), "command": "x"}
    for key in list(value):
        if draw.random() < 0.15:
            del value[key]
    if value.get("error") and draw.random() < 0.3:
        value["error"]["details"] = any_value()
    add("reply", value=value, command=draw.choice(["data read", "dev inspect", "app shot"]))
    add("failure", value=value.get("error"))
RECORD = {"id": "default", "pid": 12, "pipe": "p", "build": "1.0+x", "schemaVersion": 3, "started": "2026-01-01T00:00:00Z", "idleMinutes": 15, "keep": True, "run": 2, "size": [1500, 950], "scale": 1.25, "gpu": {"software": False, "adapter": "é"},
          "startedBy": 7, "stopIfIdle": True}
add("record", text=json.dumps(RECORD))
for key in RECORD:
    add("record", text=json.dumps({k: v for k, v in RECORD.items() if k != key}))
    for other in (None, "x", 3, -1, 1.5, 4294967296, True, [], [1], [1, 2], [1, 2, 3], [1, -2], {}, 0.1, 1e10):
        add("record", text=json.dumps({**RECORD, key: other}))
add("record", text=json.dumps({**RECORD, "extra": [1, {"a": None}]}))
add("record", text=json.dumps(RECORD)[:-5])
add("record", text="[]")
add("letter")

Path(sys.argv[1]).write_text("".join(json.dumps(case, ensure_ascii=False).replace("\u2028", "\\u2028") + "\n" for case in cases), encoding="utf-8", newline="\n")
print(len(cases), "cases")
