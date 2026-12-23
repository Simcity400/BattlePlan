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
