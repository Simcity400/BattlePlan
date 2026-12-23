--? A name
setmetatable(_G, { __index = { NDefines = { A = { name = "found behind the globals" } } } })
