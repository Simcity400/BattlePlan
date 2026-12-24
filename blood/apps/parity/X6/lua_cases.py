"""Writes the Lua cases and their list: lua_cases.py FOLDER GAME [MOD...] > LIST. The scripts go into FOLDER; GAME and MOD
are folders that hold common/defines.

Every script is a case; so are the game's defines alone and together with each mod's. A line `--? section name` in a script
is a question that both sides answer once it has run."""
import pathlib
import sys

SCRIPTS = r'''
=== behind
--? A name
setmetatable(_G, { __index = { NDefines = { A = { name = "found behind the globals" } } } })
=== binary
NDefines = { A = { loadstring(string.dump(function() return 5 end))() } }
=== caught
local ok, why = pcall(function() error({ code = 5 }) end)
local ok2, why2 = xpcall(function() error("first") end, function(m) return "handled " .. m end)
NDefines = { A = { ok = ok, code = why.code, ok2 = ok2, why2 = why2, pcall("x"), pcall(error), pcall(error, nil), xpcall(error, error) } }
=== circles
--? A name
--? Fallback name
--? Fallback other
--? Fallback third
--? Loop name
--? Asked name
--? Broken name
NDefines = { A = { name = 1 } }
NDefines.A.self = NDefines.A
NDefines.up = NDefines
NDefines.Keyed = { [NDefines.A] = "table as key" }
NDefines.Fallback = setmetatable({ name = 2 }, { __index = setmetatable({ other = 3 }, { __index = { third = 4 } }) })
NDefines.Calls = { print, pcall, function() end, coroutine.create(function() end), newproxy(true), select(2, pcall(error, "x")) }
NDefines.OnlyMeta = setmetatable({}, { __metatable = "hidden", __index = { a = 1 } })
NDefines.Loop = setmetatable({}, { __index = setmetatable({}, {}) })
getmetatable(getmetatable(NDefines.Loop).__index).__index = NDefines.Loop
NDefines.Asked = setmetatable({}, { __index = function(_, key) return "asked for " .. key end })
NDefines.Broken = setmetatable({}, { __index = 5 })
=== count-caught-loop
NDefines = {}
while true do pcall(function() while true do end end) end
=== count-caught
NDefines = { A = 1 }
local ok, why = pcall(function() while true do end end)
NDefines.why = tostring(why)
=== count-coroutine-wrap
coroutine.wrap(function() while true do end end)()
=== count-coroutine
local c = coroutine.create(function() while true do end end)
local ok, why = coroutine.resume(c)
=== count-endless
NDefines = { A = 1 }
while true do end
=== count-exact-over
NDefines = {}
for i = 1, 101000500 do end
NDefines.done = true
=== count-exact
-- One loop of an empty numeric for is one instruction.
NDefines = {}
for i = 1, 100999000 do end
NDefines.done = true
=== count-function-again
NDefines.again = true
spin()
=== count-function
function spin() for i = 1, 60000000 do end end
NDefines = { A = 1 }
spin()
=== count-raw-pcall
-- The way around the guard: a closure that ends normally after the last step.
NDefines = { n = 0 }
local c = coroutine.wrap(function() local ok = pcall(function() while true do end end) NDefines.n = 1 end)
c()
=== count-xpcall
xpcall(function() while true do end end, function(m) NDefines = { type = type(m), text = tostring(m), meta = getmetatable(m) } return m end)
=== data
--? Mixed 4
--? Mixed 0.5
--? Mixed -1
--? Mixed 77
--? Plain text
--? Plain minus_zero
--? Plain big
--? Holes 2
--? Nested 2
--? Plain two
--? Plain missing
--? Missing two
--? Shared deep
NDefines = {
	Plain = { one = 1, two = 2.5, minus = -3, zero = 0, minus_zero = -0.0, half = 0.5, tenth = 0.1, big = 2^53, bigger = 2^53 + 1, edge = 2^63, below = -2^63, under = -2^63 - 2048, huge = 1e300, tiny = 5e-324, inf = 1/0, minus_inf = -1/0, nan = 0/0, hex = 0x1F, yes = true, no = false, text = "a\0b\200\n", empty = "", long = string.rep("xy", 40) },
	List = { 10, 20, 30, 40, 50 },
	Holes = { 1, nil, 3, nil, nil, 6 },
	Mixed = { 1, 2, three = 3, [4] = 4, [-1] = -1, [0.5] = 0.5, [true] = "yes", [false] = "no", ["4"] = "text four" },
	Nested = { { 1, 2 }, { 3, { 4, { 5 } } }, {} },
	Empty = {},
}
local shared = { 1, 2, deep = { x = 1 } }
NDefines.Shared = shared
NDefines.Again = { shared, shared.deep }
NDefines.Plain.two = NDefines.Plain.two * 3
NDefines.List[3] = 33
NDefines.List[6] = 60
NDefines.List[8] = 80
NDefines.Plain.one = nil
for i = 1, 200 do NDefines.Mixed["key" .. i] = i end
for i = 1, 200, 3 do NDefines.Mixed["key" .. i] = nil end
for i = 100, 1, -1 do NDefines.Holes[i * 2] = i end
=== env
local env = setmetatable({}, { __index = _G })
setfenv(1, env)
NDefines = { hidden = true }
=== fallbacks
--? Deep name
--? Deeper name
--? False name
--? Half name
--? Thread name
--? Text name
--? Text len
--? Proxy name
--? Raises name
NDefines = {}
local function chain(tables)
	local last = { name = tables }
	for _ = 2, tables do last = setmetatable({}, { __index = last }) end
	return last
end
NDefines.Deep = chain(100)
NDefines.Deeper = chain(101)
NDefines.False = setmetatable({}, { __index = false })
NDefines.Half = setmetatable({}, { __index = 0.5 })
NDefines.Thread = setmetatable({}, { __index = coroutine.create(function() end) })
NDefines.Text = setmetatable({}, { __index = "text" })
NDefines.Proxy = setmetatable({}, { __index = newproxy(true) })
NDefines.Raises = setmetatable({}, { __index = function() error("no such define") end })
=== globals-broken
setmetatable(_G, { __index = 7 })
=== globals-endless
setmetatable(_G, { __index = function() while true do end end })
=== globals-raise
setmetatable(_G, { __index = function(_, key) if key == "NDefines" then error("no defines here") end end })
=== globals
NDefines = {}
for k, v in pairs(_G) do NDefines[#NDefines + 1] = k .. " " .. type(v) end
for _, name in ipairs { "string", "table", "math", "coroutine" } do for k, v in pairs(_G[name]) do NDefines[#NDefines + 1] = name .. "." .. k .. " " .. type(v) end end
NDefines.version = _VERSION
=== hash
#!/usr/bin/lua
NDefines = {}
=== memory-caught
local ok, why = pcall(function() local s = "x" while true do s = s .. s end end)
NDefines = { ok = ok, why = why }
=== memory-edge
-- The largest text there is room for, to a kilobyte, and what an empty Lua holds.
collectgarbage() collectgarbage()
local held = collectgarbage("count") * 1024
local low, high = 0, 300 * 1024 * 1024
while high - low > 1 do
	local middle = math.floor((low + high) / 2)
	collectgarbage() collectgarbage()
	if pcall(string.rep, "a", middle) then low = middle else high = middle end
end
collectgarbage() collectgarbage()
NDefines = { most = math.floor(low / 1024 + 0.5), held = held }
=== memory-first
-- What Lua holds before it has collected anything, and after.
local held = collectgarbage("count") * 1024
collectgarbage() collectgarbage()
NDefines = { uncollected = held, collected = collectgarbage("count") * 1024 }
=== memory-fits
local s = string.rep("x", 60 * 1024 * 1024)
NDefines = { len = #s }
=== memory-many
local t = {}
for i = 1, 1e8 do t[i] = { i } end
=== memory-table
local t = {}
for i = 1, 1e9 do t[i] = i end
=== memory-text
local s = "x"
while true do s = s .. s end
=== nested-ok
local s = "return " .. string.rep("(", 190) .. "1" .. string.rep(")", 190)
NDefines = { A = { loadstring(s) ~= nil, select(2, loadstring("return " .. string.rep("(", 250) .. "1" .. string.rep(")", 250))) } }
=== none
--? A name
local NDefines = {}
=== numbered
--? Many 1
--? Many 1000000
--? Many 1000001
--? Many -0
--? Many -7
--? Many 0.5
--? Many 0.25
--? Many nan
NDefines = { Many = { [0] = "zero", [true] = "yes", [false] = "no", [0.5] = "half" } }
for i = 1, 1000000 do NDefines.Many[i] = i * 2 end
for i = 1, 1000 do NDefines.Many[-i] = i end
=== numbers
local texts = {}
for _, x in ipairs { 1, 0.1, 1/3, 1e15, 1e16, 123456789012345678, 1e100, 5e-324, 2^53, -0.0, 1e14, 0.00001, 1/0, -1/0, 100, 1e5 } do texts[#texts + 1] = tostring(x) end
NDefines = {
	texts = texts,
	parsed = { tonumber("0x10"), tonumber("  12  "), tonumber("1e2"), tonumber("abc") or "none", tonumber("10", 2), tonumber("zz", 36), tonumber("0x") or "none", tonumber("1e") or "none", tonumber("inf") or "none", tonumber("nan") or "none", tonumber("0x1p4") or "none", tonumber("1_0") or "none", tonumber(".5"), tonumber("5."), tonumber("") or "none" },
	math = { math.sin(1), math.cos(1), math.tan(1), math.exp(1), math.log(2), math.log10(2), math.pow(2, 0.5), math.sqrt(2), math.atan2(1, 2), math.asin(0.3), math.acos(0.3), math.sinh(1), math.cosh(1), math.tanh(1), math.fmod(7, 3), math.fmod(-7, 3), -7 % 3, 7 % -3, math.floor(-0.5), math.ceil(0.2), math.modf(3.7), math.frexp(10), math.ldexp(1, 5), math.pi, math.huge, math.max(1, 5, 3), math.min(4, 2), math.deg(1), math.rad(180), 2 ^ 0.3, 10 ^ -5 },
	formats = { string.format("%5.2f|%g|%d|%x|%s|%q|%c|%e|%i|%u|%o|%X|%G|%E|%%", 3.14159, 1e20, 42.9, 255, "text", 'quo"te\n\0', 65, 12345.678, -3, 7, 8, 255, 1e-10, 0.5) },
	strings = { ("hello"):upper(), ("Hello"):lower(), ("hello"):sub(2, -2), ("hello"):byte(1, -1), ("a,b,c"):gsub(",", ";"), ("key = value"):match("(%w+) = (%w+)"), ("hello"):find("l"), ("abc"):reverse(), #"abc", string.char(200, 65), ("%d"):rep(3), ("x y  z"):gsub("%s+", "_"), ("THE (quick) fox"):find("%((%a+)%)") },
	tables = { table.concat({ 1, 2, 3 }, "-"), table.getn({ 1, 2 }), table.maxn({ 1, 2, [10] = 1 }), unpack({ 7, 8, 9 }) },
}
local sorted = { 5, 2, 8, 1, 9, 3 }
table.sort(sorted)
NDefines.sorted = sorted
table.insert(NDefines.tables, 1, "first")
table.remove(NDefines.tables)
=== removed
-- Keys that are taken out and set again. Where they come to stand depends on whether Lua has collected in between.
NDefines = { Kept = {}, Collected = {} }
for section, t in pairs(NDefines) do
	collectgarbage() collectgarbage("stop")
	for i = 1, 40 do t["key" .. i] = i end
	for i = 1, 40, 3 do t["key" .. i] = nil end
	if section == "Collected" then collectgarbage() collectgarbage("stop") end
	for i = 40, 1, -3 do t["key" .. i] = -i end
end
=== run-add
x = {} + 1
=== run-argument-self
("x"):rep({})
=== run-argument
string.rep()
=== run-argument2
string.format("%d", "x")
=== run-call-field
string.nothing("x")
=== run-call-method
local s = "x"
s:nothing()
=== run-call-nil
undefined_function(1)
=== run-compare-tables
x = {} < {}
=== run-compare
x = "a" < 1
=== run-concat
x = "a" .. {}
=== run-coroutine
local c = coroutine.create(function() error("in a coroutine") end)
local ok, why = coroutine.resume(c)
NDefines = { A = { ok, why, coroutine.status(c) } }
coroutine.wrap(function() local x = nil + 1 end)()
=== run-dofile
dofile("x")
=== run-float
error(4.5)
=== run-for
for i = 1, "x" do end
=== run-global-names
Tools = { helper = function() string.gsub("x", "x", function() error("inside gsub") end) end }
function globalfn() Tools.helper() end
local t = { method = function(self) globalfn() end }
t:method()
=== run-index-field
NDefines = {}
NDefines.A.b = 1
=== run-index-local
local t = {}
t.x.y.z = 1
=== run-index-nil
NDefines.A.b = 1
=== run-key-nan
t = {}
t[0/0] = 1
=== run-key-nil
t = {}
t[nil] = 1
=== run-length
x = #5
=== run-level2
local function a() error("caller's place", 2) end
a()
=== run-levels
local function a() error("no place", 0) end
local function b() a() end
b()
=== run-long-name
error("the chunk's name is long")
=== run-many-levels
local function f(n) if n == 0 then error("bottom") end f(n - 1) return end
f(60)
=== run-name
error(setmetatable({}, { __name = "Named" }), 0)
=== run-next
next({}, "nothing")
=== run-nil
error()
=== run-number
error(42)
=== run-os
os.exit()
=== run-overflow-c
local function f(s) return (string.gsub(s, ".", f)) end
f("x")
=== run-overflow-caught
local function f(n) return 1 + f(n + 1) end
local ok, why = pcall(f, 1)
NDefines = { A = { ok, why } }
=== run-overflow
local function f(n) return 1 + f(n + 1) end
f(1)
=== run-print
print("x")
=== run-require
require("os")
=== run-setmeta
setmetatable(1, {})
=== run-sort
table.sort({ 3, 1, 2, 5, 4 }, function(a, b) error("in sort") end)
=== run-string
local function inner(x) error("wrong " .. x) end
local function outer(x) inner(x) end
NDefines = { A = 1 }
outer("value")
=== run-table
error({})
=== run-tail
local function c() error("deep") end
local function b() return c() end
local function a() return b() end
a()
=== run-tostring-bad
error(setmetatable({}, { __tostring = function() return {} end }))
=== run-tostring-fails
error(setmetatable({}, { __tostring = function() error("again") end }))
=== run-tostring
error(setmetatable({}, { __tostring = function() return "told by itself" end }))
=== run-true
error(true)
=== utf8
--? Bad t0
--? Bad t1
--? Bad t2
--? Bad t3
--? Bad t4
--? Bad t5
--? Bad t6
--? Bad t7
--? Bad t8
--? Bad t9
--? Bad t10
--? Bad t11
--? Bad t12
--? Bad t13
--? Bad t14
--? Bad t15
--? Bad t16
--? Bad t17
NDefines = { Bad = {
	t0 = "\128",
	t1 = "abc\255",
	t2 = "\194",
	t3 = "\194x",
	t4 = "\192\128",
	t5 = "\224\160",
	t6 = "\224\128\128",
	t7 = "\224\160x",
	t8 = "\237\160\128",
	t9 = "\237\159\191\255",
	t10 = "\240\144\128",
	t11 = "\240\128\128\128",
	t12 = "\244\143\191\191\200",
	t13 = "\244\144\128\128",
	t14 = "\245\128",
	t15 = "\240\159\152x",
	t16 = "\195\169\195",
	t17 = "ok \195\169",
} }
'''

WITHOUT_LINE_END = {
    "syntax-01": 'NDefines = {',
    "syntax-02": 'NDefines = { a = }',
    "syntax-03": 'x = = 1',
    "syntax-04": 'for i = 1 do end',
    "syntax-05": 'if x then',
    "syntax-06": 'local 5 = 3',
    "syntax-07": 'x = "unfinished',
    "syntax-08": 'x = [[unfinished',
    "syntax-09": '--[[ unfinished',
    "syntax-10": 'x = 1 2',
    "syntax-11": 'goto here',
    "syntax-12": 'x = 0x',
    "syntax-13": 'x = 3..4',
    "syntax-14": 'x = 1e',
    "syntax-15": 'break',
    "syntax-16": 'return return',
    "syntax-17": "x = '\\400'",
    "syntax-18": 'f(\n(x)',
    "syntax-19": 'NDefines = { A = { b = 1, c = 2 }\n\nNDefines.A.d = 3',
    "syntax-20": 'x = \x01',
    "syntax-21": 'return ...',
    "syntax-22": 'x = a.b:c = 3',
    "syntax-23": 'x = }',
    "syntax-24": 'local function f() end end',
    "syntax-25": 'x = "a\xff" y',
}

MADE = {
    "bom": "\xef\xbb\xbfNDefines = {}\n",
    "bytes": 'NDefines = { A = "caf\xe9", ["\xff"] = 1 }\nerror("bad bytes \xe9\xa0 and \xf0\x9f\x98 end")\n',
    "empty": "",
    "many": "NDefines = { Many = {\n" + "".join(f"  K{n} = {n}.{n % 7},\n" for n in range(3000)) + "} }\n",
    "syntax-deep": "x = " + "(" * 210 + "1" + ")" * 210 + "\n",
    "syntax-deep-tables": "x = " + "{" * 199 + "1" + "}" * 199 + "\n",
    "syntax-many-locals": "".join(f"local a{n}\n" for n in range(210)),
}


def scripts():
    parts = [part.split("\n", 1) for part in SCRIPTS.split("\n=== ")[1:]]
    return {**{name: text + "\n" for name, text in parts[:-1]}, parts[-1][0]: parts[-1][1], **WITHOUT_LINE_END, **MADE}


def case(files, name=None):
    return "\t".join(f"{name or 'common/defines/' + file.name}>{file.as_posix()}" for file in files)


def defines(folder):
    return sorted((pathlib.Path(folder) / "common" / "defines").glob("*.lua"))


def main(folder, game, *mods):
    own = pathlib.Path(folder)
    own.mkdir(parents=True, exist_ok=True)
    for name, text in scripts().items():
        (own / f"{name}.lua").write_bytes(text.encode("latin-1"))
    lists = [case([own / f"{name}.lua"]) for name in sorted(scripts())]
    lists.append(case([own / name for name in ("data.lua", "circles.lua", "many.lua")]))
    lists.append(case([own / name for name in ("count-function.lua", "count-function-again.lua", "data.lua")]))
    for name in ("a name that is longer than the sixty bytes Lua keeps of a chunk name.lua", "@file.lua", "=plain", "x", "a\0b"):
        lists.append(case([own / "run-tail.lua"], name))
    lists += [case(defines(game))] + [case(defines(game) + defines(mod)) for mod in mods]
    sys.stdout.reconfigure(newline="\n")
    print("\n".join(lists))


if __name__ == "__main__":
    main(*sys.argv[1:])
