NDefines = {}
for k, v in pairs(_G) do NDefines[#NDefines + 1] = k .. " " .. type(v) end
for _, name in ipairs { "string", "table", "math", "coroutine" } do for k, v in pairs(_G[name]) do NDefines[#NDefines + 1] = name .. "." .. k .. " " .. type(v) end end
NDefines.version = _VERSION
