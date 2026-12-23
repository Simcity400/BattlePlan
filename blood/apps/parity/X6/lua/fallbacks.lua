--? Deep name
--? Deeper name
--? False name
--? Half name
--? Thread name
--? Text name
--? Text len
--? Proxy name
--? Raises name
NDefines = {}
local function chain(tables)
	local last = { name = tables }
	for _ = 2, tables do last = setmetatable({}, { __index = last }) end
	return last
end
NDefines.Deep = chain(100)
NDefines.Deeper = chain(101)
NDefines.False = setmetatable({}, { __index = false })
NDefines.Half = setmetatable({}, { __index = 0.5 })
NDefines.Thread = setmetatable({}, { __index = coroutine.create(function() end) })
NDefines.Text = setmetatable({}, { __index = "text" })
NDefines.Proxy = setmetatable({}, { __index = newproxy(true) })
NDefines.Raises = setmetatable({}, { __index = function() error("no such define") end })
