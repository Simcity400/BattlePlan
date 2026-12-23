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
