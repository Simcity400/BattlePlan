xpcall(function() while true do end end, function(m) NDefines = { type = type(m), text = tostring(m), meta = getmetatable(m) } return m end)
