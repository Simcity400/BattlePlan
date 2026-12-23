Tools = { helper = function() string.gsub("x", "x", function() error("inside gsub") end) end }
function globalfn() Tools.helper() end
local t = { method = function(self) globalfn() end }
t:method()
