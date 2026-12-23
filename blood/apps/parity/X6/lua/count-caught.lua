NDefines = { A = 1 }
local ok, why = pcall(function() while true do end end)
NDefines.why = tostring(why)
