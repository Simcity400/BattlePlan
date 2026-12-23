local function inner(x) error("wrong " .. x) end
local function outer(x) inner(x) end
NDefines = { A = 1 }
outer("value")
