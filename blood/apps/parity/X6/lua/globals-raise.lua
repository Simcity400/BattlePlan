setmetatable(_G, { __index = function(_, key) if key == "NDefines" then error("no defines here") end end })
