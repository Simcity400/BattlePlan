local function f(n) return 1 + f(n + 1) end
local ok, why = pcall(f, 1)
NDefines = { A = { ok, why } }
