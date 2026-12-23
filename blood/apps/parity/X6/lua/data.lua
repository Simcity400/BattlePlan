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
