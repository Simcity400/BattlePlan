local c = coroutine.create(function() error("in a coroutine") end)
local ok, why = coroutine.resume(c)
NDefines = { A = { ok, why, coroutine.status(c) } }
coroutine.wrap(function() local x = nil + 1 end)()
