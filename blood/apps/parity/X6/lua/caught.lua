local ok, why = pcall(function() error({ code = 5 }) end)
local ok2, why2 = xpcall(function() error("first") end, function(m) return "handled " .. m end)
NDefines = { A = { ok = ok, code = why.code, ok2 = ok2, why2 = why2, pcall("x"), pcall(error), pcall(error, nil), xpcall(error, error) } }
