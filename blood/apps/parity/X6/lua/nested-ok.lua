local s = "return " .. string.rep("(", 190) .. "1" .. string.rep(")", 190)
NDefines = { A = { loadstring(s) ~= nil, select(2, loadstring("return " .. string.rep("(", 250) .. "1" .. string.rep(")", 250))) } }
