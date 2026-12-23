local c = coroutine.create(function() while true do end end)
local ok, why = coroutine.resume(c)
