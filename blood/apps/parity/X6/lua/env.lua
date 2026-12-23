local env = setmetatable({}, { __index = _G })
setfenv(1, env)
NDefines = { hidden = true }
