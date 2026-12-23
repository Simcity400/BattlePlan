local function a() error("no place", 0) end
local function b() a() end
b()
