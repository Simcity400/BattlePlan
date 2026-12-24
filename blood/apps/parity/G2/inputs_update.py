"""Draws the cases of the updater: python inputs_update.py OUT. One JSON object a line, the same for the same seed."""
import base64
import hashlib
import json
from pathlib import Path
import random
import sys

from signing import L, Key, b64, number, packed, wrapped

draw = random.Random(20261225)
cases = []


def add(do, **given):
    cases.append({"do": do, **given})


VERSIONS = ["0.0.0", "1.2.3", "1.2.4", "1.10.0", "0.1.1-nightly.20261220.5000", "0.1.1-nightly.20261220.5001", "0.1.1-nightly.20261219.9999", "0.1.1", "0.1.1-alpha", "0.1.1-alpha.1", "0.1.1-alpha.beta", "0.1.1-1", "0.1.1-1.2", "0.1.1-a-b.c",
            "1.0.0+build", "1.0.0+001", "1.0.0+01", "1.0.0+1", "1.0.0+a.b", "1.0.0-x+y.z", "18446744073709551615.0.0", "1.0.0-0", "1.0.0-00a", "1.0.0--", "1.0.0-99", "1.0.0-100", "1.0.0-A", "1.0.0-a"]
WRONG = ["", "1", "1.", "1.2", "1.2.", "1.2.3.", "1.2.3.4", "v1.2.3", "01.2.3", "1.02.3", "1.2.03", "1.2.3-", "1.2.3+", "1.2.3-+x", "1.2.3-a..b", "1.2.3-.a", "1.2.3-a.", "1.2.3-01", "1.2.3-a.00", "1.2.3+a..b", "1.2.3-a_b", "1.2.3 ", " 1.2.3", "a.b.c", "1.x.3", "1.2.3-é", "é.1.2",
         "18446744073709551616.0.0", "1.18446744073709551615.99999999999999999999", "1.2.3+é", "1.'.3", '1.".3', "1.\0.3", "1.\n.3", "1.2.3\u0301", "1.\u0301.3", "1.2.3/4", "-1.2.3", "1.2.3-a+b+c", "00.1.2", "1.2.3-0a.01"]
for text in VERSIONS + WRONG:
    add("version", text=text)
    add("label", text=text)
for a in VERSIONS:
    for b in VERSIONS:
        add("order", a=a, b=b)
for _ in range(1500):
    text = draw.choice(VERSIONS + WRONG)
    at = draw.randrange(len(text) + 1)
    add("version", text=text[:at] + draw.choice(["", ".", "-", "+", "0", "1", "a", "é", " "]) + text[at + draw.randint(0, 1):])

NOTES = {"version": "1.2.3", "since": "1.2.2", "date": "2026-12-24", "changes": 3, "highlights": [{"label": "Map", "detail": "Faster \u00e9"}], "more": 2, "pulls": [{"number": 7, "title": "A \"title\""}]}
ENTRY = {"url": "https://example.org/a/battleplan.exe", "signature": "c2ln", "sha256": hashlib.sha256(b"x").hexdigest(), "bytes": 1}
KEYS = {"windows": "windows-x86_64", "appimage": "appimage-x86_64", "deb": "deb-amd64"}
FEED = {"version": "1.2.3", "releases": [NOTES, {**NOTES, "version": "1.2.2", "since": "1.2.1", "highlights": None, "more": None}, {**NOTES, "version": "1.2.1", "since": None}], "platforms": {key: ENTRY for key in KEYS.values()}}


def offer(body, system="windows", current="1.2.1", **given):
    add("offer", body=body if isinstance(body, str) else json.dumps(body, ensure_ascii=draw.random() < 0.5, indent=draw.choice([None, None, 2])), system=system, current=current, **given)


for system in KEYS:
    for current in ("1.2.0", "1.2.1", "1.2.2", "1.2.3", "1.2.4", "1.2.3-nightly.1", "2.0.0", "0.0.1"):
        for switching in (True, False):
            for floor in (None, "1.2.3", "1.2.4", "1.0.0"):
                offer(FEED, system, current, switching=switching, floor=floor)
for value in (None, 3, -1, 1.5, "x", "", True, [], {}, [1], {"a": 1}, 4294967296, 18446744073709551616, -0.0, 1e400 if False else 1e300, "é", ["1.2.3", [], {}], "1.2.3"):
    for key in FEED:
        offer({**FEED, key: value})
    for key in NOTES:
        offer({**FEED, "releases": [{**NOTES, key: value}]})
        offer({**FEED, "releases": [NOTES, {**NOTES, "version": draw.choice(VERSIONS + WRONG), key: value}]}, current="0.0.0")
    for key in ENTRY:
        for system in KEYS:
            offer({**FEED, "platforms": {KEYS[system]: {**ENTRY, key: value}}}, system)
    offer({**FEED, "platforms": {KEYS["windows"]: value}})
    offer({**FEED, "releases": [{**NOTES, "highlights": [value]}]})
    offer({**FEED, "releases": [{**NOTES, "highlights": [{"label": value, "detail": "d"}]}]})
    offer({**FEED, "releases": [{**NOTES, "pulls": [value]}]})
    offer({**FEED, "releases": [{**NOTES, "pulls": [{"title": "t", "number": value}]}]})
    offer(value)
    offer({**FEED, "extra": value})
for whole, put in ((FEED, lambda part: part), (NOTES, lambda part: {**FEED, "releases": [part]}), (ENTRY, lambda part: {**FEED, "platforms": {KEYS["deb"]: part}})):
    for key in whole:
        part = {k: v for k, v in whole.items() if k != key}
        offer(put(part), "deb")
        offer(json.dumps(put(part)).replace('"version"', '"version": "9.9.9", "version"', 1), "deb")
        offer(json.dumps(put(whole)).replace(json.dumps(key), f'{json.dumps(key)}: {json.dumps(whole[key])} , {json.dumps(key)}  ', 1), "deb")
as_list = lambda whole, count: [*whole.values(), 1, 2][:count]
for count in range(9):
    offer({**FEED, "releases": [as_list({**NOTES, "highlights": [["a", "b"]], "pulls": [[1, "t"]]}, count)]})
    offer({**FEED, "platforms": {KEYS["windows"]: as_list(ENTRY, count)}})
    offer(as_list(FEED, count))
    offer({**FEED, "releases": [{**NOTES, "pulls": [[1, "t", 3][:count]]}]})
    offer(json.dumps(as_list(FEED, count))[:-1] + draw.choice([",]", "", "}", " x]"]))
for url in ("http://127.0.0.1:80/x", "http://[::1]:80/x", "http://127.0.0.1/x", "http://localhost:80/x", "https://", "HTTPS://x", "ftp://x", "", "http://example.org"):
    add("allowed", url=url)
    for loopback in (True, False):
        offer({**FEED, "platforms": {KEYS["windows"]: {**ENTRY, "url": url}}}, loopback=loopback)
for digest in ("0" * 63, "0" * 64, "G" * 64, "+1" * 32, "1+" * 32, "A" * 64, "aB" * 32, "é" * 32, "+" * 64):
    offer({**FEED, "platforms": {KEYS["windows"]: {**ENTRY, "sha256": digest}}})
small = json.dumps({"version": "1.2.3", "extra": [{"a\\u12": [1.5e3, "\u00e9", None]}, "\U0001f600"], "releases": [NOTES], "platforms": {KEYS["windows"]: ENTRY}}, ensure_ascii=False, indent=1)
for end in range(len(small)):
    offer(small[:end])
for _ in range(3000):
    text = small
    for _ in range(draw.randint(1, 2)):
        at = draw.randrange(len(text))
        text = text[:at] + draw.choice(["", '"', ",", ":", "]", "}", "[", "{", "\\", "1", "e", ".", "-", " ", "\n", "n", "\u0001", "\\u", "0"]) + text[at + draw.randint(0, 2):]
    offer(text)
for _ in range(600):
    history = [{**NOTES, "version": draw.choice(VERSIONS + ["x"]), "since": draw.choice([None, *VERSIONS, "x"]), "title": 1} for _ in range(draw.randint(0, 6))]
    offer({**FEED, "version": draw.choice(VERSIONS), "releases": history}, draw.choice(list(KEYS)), draw.choice(VERSIONS), switching=draw.choice([True, False]), floor=draw.choice([None, *VERSIONS]))

key, other = Key(b"one"), Key(b"two")
twin = Key(b"three", key.id)
DATA = bytes(draw.randrange(256) for _ in range(3000))
VERSION = "timestamp:1733120000\tfile:battleplan.exe\tversion:1.2.3"


def verify(signature, package=DATA, held=key, version="1.2.3", wrap=wrapped, public=None, **given):
    add("verify", key=public if public is not None else wrapped(held.text()), release={"version": version, "signature": wrap(signature), **given}, package=b64(package))


good = key.signed(DATA, VERSION)
verify(good, bytes=len(DATA), sha256=hashlib.sha256(DATA).hexdigest())
verify(good)
for size in (0, 1, 63, 64, 111, 112, 127, 128, 129, 255, 256, 257, 1000):
    verify(key.signed(DATA[:size], VERSION), DATA[:size], sha256=hashlib.sha256(DATA[:size]).hexdigest(), bytes=size)
verify(good, bytes=len(DATA) + 1)
verify(good, bytes=0)
verify(good, sha256=hashlib.sha256(b"other").hexdigest())
verify(good, held=other)
verify(good, held=twin)
verify(twin.signed(DATA, VERSION))
verify(other.signed(DATA, VERSION))
verify(good, public="")
for public in ("x", wrapped("x"), wrapped("a\nb"), wrapped(key.text(kind=b"ED")), wrapped(key.text(kind=b"XX")), wrapped(key.text(end="\r\n")), "  " + wrapped(key.text()) + "\n", wrapped(key.text())[:-4], wrapped(key.text() + "more"), wrapped(key.text()[:-3]), b64(b"\xff\xfe"),
               "\u00a0" + wrapped(key.text())):
    verify(good, public=public)
for made in (key.signed(DATA, VERSION, kind=b"Ed"), key.signed(DATA, VERSION, kind=b"XX"), key.signed(DATA, VERSION, end="\r\n"), key.signed(DATA, VERSION, id=other.id), key.signed(DATA, VERSION, head="trusted comment:"), key.signed(DATA, VERSION, head="Trusted comment: "),
             good + "more\n", good.replace("\n", "\n\n", 1), good.rstrip("\n"), "", "\n\n\n\n", "a", "a\nb\nc\nd"):
    verify(made)
for wrap in (lambda text: text, lambda text: " " + wrapped(text) + "\r\n", lambda text: wrapped(text)[:-1], lambda text: wrapped(text) + "=", lambda text: wrapped(text).replace("=", "")):
    verify(good, wrap=wrap)
lines = good.split("\n")
for count in range(5):
    verify("\n".join(lines[:count]))
for trusted in ("", "version:1.2.3", "version:1.2.4", "version:01.2.3", "version:", "version:1.2.3+b", "Version:1.2.3", "file:version:1.2.3", "timestamp:1\tversion:1.2.4\tversion:1.2.3", "version:1.2.3\r", "version:1.2.3 ", "x\tversion:1.2.3\ty", "é\tversion:1.2.3"):
    verify(key.signed(DATA, trusted))
for version in ("1.2.3", "1.2.4", "1.2.3+b", "x", ""):
    verify(key.signed(DATA, "version:" + version), version=version)
    verify(good, version=version)
first, second = base64.b64decode(lines[1]), base64.b64decode(lines[3])
for bit in range(74 * 8):
    spoiled = bytearray(first)
    spoiled[bit // 8] ^= 1 << bit % 8
    if bit < 80 or bit % 3 == 0:
        verify("\n".join([lines[0], b64(bytes(spoiled)), *lines[2:]]))
for bit in range(0, 64 * 8, 5):
    spoiled = bytearray(second)
    spoiled[bit // 8] ^= 1 << bit % 8
    verify("\n".join([*lines[:3], b64(bytes(spoiled)), ""]))
for part in (first[10:], second):
    higher = part[:32] + (int.from_bytes(part[32:], "little") + L).to_bytes(32, "little")
    verify("\n".join([lines[0], b64(first[:10] + higher), *lines[2:]]) if part is not second else "\n".join([*lines[:3], b64(higher), ""]))
for _ in range(200):
    at = draw.randrange(len(DATA))
    verify(good, DATA[:at] + bytes([DATA[at] ^ 1 << draw.randrange(8)]) + DATA[at + 1:])
verify(good, DATA[:-1])
verify(good, DATA + b"\0")


class Careless(Key):
    """Signs with the random number 0, which gives the secret key away and is a right signature all the same."""

    def sign(self, message):
        point = packed((0, 1, 1, 0))
        return point + (number(point, self.public, message) % L * self.a % L).to_bytes(32, "little")


careless = Careless(b"careless")
verify(careless.signed(DATA, VERSION), held=careless)
verify(careless.signed(DATA, VERSION), DATA + b"x", held=careless)
for text in ("", "=", "====", "A", "AA", "AAA", "AAAA", "AA==", "AAA=", "AB==", "AAB=", "A===", "AA=A", "AAAA====", "AAAA=", "AA==AAAA", "+/+/", "-_-_", "AAAA\n", " AAAA", "é===", "Zm9v", "Zm8=", "Zg==", "Zh==", "Zm9="):
    add("base64", text=text)
for _ in range(500):
    add("base64", text="".join(draw.choice("AQgwz09+/=") for _ in range(draw.randint(0, 9))))

SAVED = ['{"channel":"stable"}', '{"channel":"nightly"}', '{"channel":null}', "{}", '{"channel":"Stable"}', '{"channel":"beta"}', '{"channel":3}', '{"channel":{"stable":null}}', '{"channel":{"nightly":1}}', '{"channel":{"x":null}}', '{"channel":{}}', '{"channel":["stable"]}',
         '["stable"]', "[]", "[null]", '["stable",1]', "null", "", "x", '{"channel":"stable","channel":"nightly"}', '{"channel":"stable","other":[1,{"a":"\\ud800"}]}', '{"channel":"stable"} x', '{\n  "channel": "nightly"\n}\n', '{"channel":"sta', '{"channel":"st\\u0061ble"}', '{"channel":{"stable":null', '{"channel":{"stable":null,"x":1}}',
         '"stable"', '{"Channel":"stable"}', "\ufeff{}"]
for text in SAVED:
    add("channel", text=text)
    for end in range(len(text)):
        add("channel", text=text[:end])
for channel in ("stable", "nightly"):
    add("save", channel=channel)
add("missing", folder="there is no such folder")
add("missing", folder="Cargo.toml")

Path(sys.argv[1]).write_text("".join(json.dumps(case, ensure_ascii=False).replace("\u2028", "\\u2028") + "\n" for case in cases), encoding="utf-8", newline="\n")
print(len(cases), "cases of the updater")
