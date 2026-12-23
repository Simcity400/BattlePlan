-- The way around the guard: a closure that ends normally after the last step.
NDefines = { n = 0 }
local c = coroutine.wrap(function() local ok = pcall(function() while true do end end) NDefines.n = 1 end)
c()
