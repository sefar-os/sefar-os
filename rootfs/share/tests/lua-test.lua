-- Lua 5.4 on Sefar OS (a Linux program): the kernel tests check each line.
print("lua: " .. _VERSION)

-- Closures, tables, string library, integers and floats.
local function counter()
  local n = 0
  return function() n = n + 1; return n end
end
local c = counter(); c(); c()
local words = {}
for w in ("the quick brown fox"):gmatch("%a+") do words[#words + 1] = w:upper() end
print(string.format("lua: counter %d, words %s, 2^10=%d, pi~%.3f", c(), table.concat(words, ","), 1 << 10, math.pi))

-- Garbage collector under load.
local t = {}
for i = 1, 50000 do t[i] = { i, tostring(i) } end
t = nil
collectgarbage()
print("lua: 50000 tables allocated and collected")

-- Files: io library (open/write/seek/read) and os.remove.
local path = "/tmp/lua-test.txt"
local f = assert(io.open(path, "w"))
f:write("line one\n", "line two\n")
f:close()
f = assert(io.open(path, "r"))
local size = f:seek("end")
f:seek("set", 9)
local second = f:read("l")
f:close()
assert(os.remove(path))
print(string.format("lua: file size %d, second line %q, removed %s", size, second, tostring(io.open(path) == nil)))

-- Errors and pcall.
local ok, err = pcall(function() error("boom") end)
print("lua: pcall caught " .. tostring(not ok) .. " " .. err:match("boom"))
print("lua: time ok " .. tostring(os.time() > 1767225600))
os.exit(7)
