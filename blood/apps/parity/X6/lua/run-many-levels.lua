local function f(n) if n == 0 then error("bottom") end f(n - 1) return end
f(60)
