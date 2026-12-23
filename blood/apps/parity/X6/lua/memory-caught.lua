local ok, why = pcall(function() local s = "x" while true do s = s .. s end end)
NDefines = { ok = ok, why = why }
