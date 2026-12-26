# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

# Run by the kernel tests with MicroPython: micropython mp-test.py
import json, os, socket, sys
print("mp:", sys.implementation.name, sys.version_info[0])
print(sum(i * i for i in range(100)))
print(json.dumps([1, "a", {"b": 2}]))
try:
    1 / 0
except ZeroDivisionError:
    print("caught")
with open("/tmp/mp.txt", "w") as f:
    f.write("written by micropython\n")
print(open("/tmp/mp.txt").read().strip())
print("listdir:", "mp.txt" in os.listdir("/tmp"))


class P:
    def __init__(self, x):
        self.x = x

    def __repr__(self):
        return "P(%d)" % self.x


print([P(i) for i in range(3)])
s = socket.socket()
s.connect(socket.getaddrinfo("10.0.2.2", 17778)[0][-1])
s.send(b"py echo\n")
print(s.recv(64))
s.close()
print("mp: done")
