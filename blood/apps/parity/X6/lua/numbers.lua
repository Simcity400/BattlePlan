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
