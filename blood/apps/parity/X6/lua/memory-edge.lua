-- The largest text there is room for, to a kilobyte, and what an empty Lua holds.
collectgarbage() collectgarbage()
local held = collectgarbage("count") * 1024
local low, high = 0, 300 * 1024 * 1024
while high - low > 1 do
	local middle = math.floor((low + high) / 2)
	collectgarbage() collectgarbage()
	if pcall(string.rep, "a", middle) then low = middle else high = middle end
end
collectgarbage() collectgarbage()
NDefines = { most = math.floor(low / 1024 + 0.5), held = held }
