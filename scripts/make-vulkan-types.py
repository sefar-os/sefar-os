#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Write crates/sefar-vk/src/vk.rs: the Vulkan types of the functions that
crate answers, from Khronos' registry (vk.xml, Apache-2.0 OR MIT).

usage: make-vulkan-types.py vk.xml < names > vk.rs
With --check FILE.c also writes a C program that prints every size and
offset, and FILE.c.rs with the same lines for Rust, to compare.
"""
import re
import sys
import xml.etree.ElementTree as ET

xml = ET.parse(sys.argv[1]).getroot()
check = sys.argv[sys.argv.index("--check") + 1] if "--check" in sys.argv else None
wanted = [n for n in sys.stdin.read().split() if n]


def here(e):
    return "vulkan" in (e.get("api") or "vulkan").split(",")


def text(e):
    return "".join(t for t in e.itertext())


types = {}
for t in xml.find("types"):
    if here(t):
        name = t.find("name") if t.find("name") is not None else t.find("proto/name")
        types.setdefault(t.get("name") or getattr(name, "text", None), t)
commands = {}
for c in xml.find("commands"):
    if here(c):
        commands[c.get("name") or c.find("proto/name").text] = c
constants = {}
for group in xml.findall("enums"):
    for e in group.findall("enum"):
        constants[e.get("name")] = e
number = {}
for ext in xml.find("extensions"):
    number[ext.get("name")] = int(ext.get("number"))
for place in [*xml.findall("feature"), *xml.find("extensions")]:
    if not (here(place) or "vulkan" in (place.get("supported") or "").split(",")):
        continue
    for e in place.iter("enum"):
        if e.get("name") and e.get("name") not in constants and (e.get("extends") or e.get("value")):
            if e.get("offset") and not e.get("extnumber"):
                e.set("extnumber", str(number.get(place.get("name"), 0)))
            constants[e.get("name")] = e


def value(name):
    e = constants[name]
    if e.get("alias"):
        return value(e.get("alias"))
    if e.get("bitpos"):
        return 1 << int(e.get("bitpos"))
    if e.get("offset"):
        v = 1000000000 + (int(e.get("extnumber")) - 1) * 1000 + int(e.get("offset"))
        return -v if e.get("dir") == "-" else v
    v = e.get("value")
    plain = re.sub(r"[()UL F]", "", v.replace("LL", ""))
    if plain.startswith("~"):
        return (1 << (64 if "LL" in v else 32)) - 1 - int(plain[1:])
    try:
        return int(plain, 0)
    except ValueError:
        return None


BASE = {"void": "c_void", "char": "c_char", "float": "f32", "double": "f64", "int8_t": "i8", "uint8_t": "u8",
        "int16_t": "i16", "uint16_t": "u16", "uint32_t": "u32", "uint64_t": "u64", "int32_t": "i32",
        "int64_t": "i64", "size_t": "usize", "int": "i32"}
WORDS = {"type": "ty", "in": "in_"}
out, done, layouts = [], set(), []


def snake(n):
    n = re.sub(r"(?<=[a-z0-9])([A-Z])", r"_\1", n).lower()
    return WORDS.get(n, n)


def field(m):
    """Name and Rust type of a member or a parameter."""
    before = re.sub(r"\s+", " ", (m.text or "") + m.find("type").text + (m.find("type").tail or ""))
    name = m.find("name").text
    after = (m.find("name").tail or "") + "".join(text(c) + (c.tail or "") for c in m.findall("enum"))
    kind = need(m.find("type").text)
    stars = before.count("*")
    r = kind
    for n in range(stars):
        r = ("*const " if "const" in before else "*mut ") + r
    if ":" in after:
        raise SystemExit(f"bits in {name}")
    for size in reversed(re.findall(r"\[(\w+)\]", after)):
        r = f"[{r}; {size if size.isdigit() else value(size)}]"
    return name, r


def need(name):
    if name in BASE:
        return BASE[name]
    t = types[name]
    if t.get("alias"):
        return need(t.get("alias"))
    kind = t.get("category")
    short = name.removeprefix("Vk")
    if kind == "handle":
        short += "Handle"
    elif name == "VkResult":
        short = "Code"
    if name in done:
        return short
    done.add(name)
    if kind == "enum":
        out.append(f"pub type {short} = {'u32' if 'FlagBits' in name else 'i32'};")
    elif kind in ("bitmask", "basetype"):
        inner = t.find("type")
        under = {"VkFlags": "u32", "VkFlags64": "u64"}.get(getattr(inner, "text", None)) or BASE.get(getattr(inner, "text", None), "u32")
        out.append(f"pub type {short} = {under};")
    elif kind == "handle":
        # What a program holds: ours are addresses of our own objects.
        out.append(f"pub type {short} = {'u64' if 'NON_DISPATCHABLE' in text(t) else 'usize'};")
    elif kind == "funcpointer":
        out.append(f"pub type {short} = *const c_void;")
    elif kind in ("struct", "union"):
        members = [field(m) for m in t.findall("member") if here(m)]
        copy = "#[derive(Clone, Copy)]\n#[repr(C)]\n"
        body = "".join(f"    pub {snake(n)}: {r},\n" for n, r in members)
        out.append(f"{copy}pub {kind} {short} {{\n{body}}}")
        layouts.append((name, short, [n for n, _ in members]))
    else:
        raise SystemExit(f"{name}: {kind}?")
    return short


for n in wanted:
    if n.startswith("vk"):
        c = commands[n]
        while c.get("alias"):
            c = commands[c.get("alias")]
        for p in c.findall("param"):
            if here(p):
                need(p.find("type").text)
    elif n.startswith("VK_"):
        v = value(n)
        kind = "u64" if v > 0xFFFFFFFF else "u32" if v > 0x7FFFFFFF else "i32"
        if "_BIT" in n or n.startswith(("VK_API", "VK_MAX", "VK_QUEUE_FAMILY", "VK_ATTACHMENT_UNUSED", "VK_REMAINING", "VK_CULL")):
            kind = "u64" if kind == "u64" else "u32"
        out.append(f"pub const {n.removeprefix('VK_')}: {kind} = {v:#x};" if kind != "i32" else f"pub const {n.removeprefix('VK_')}: i32 = {v};")
    else:
        need(n)
print("//! Vulkan's types for what this crate answers. Made by\n//! scripts/make-vulkan-types.py from Khronos' registry vk.xml\n"
      "//! (Copyright The Khronos Group Inc., Apache-2.0 OR MIT). Not edited by hand.\n"
      "#![allow(dead_code)]\nuse core::ffi::{c_char, c_void};\n")
print("\n".join(out))
if check:
    names = [(a, b, f) for a, b, f in layouts]
    with open(check, "w") as f:
        f.write("#include <stdio.h>\n#include <stddef.h>\n#include <vulkan/vulkan.h>\nint main() {\n")
        for a, b, fields in names:
            f.write(f'printf("{b} %zu", sizeof({a}));\n' + "".join(f'printf(" %zu", offsetof({a}, {n}));\n' for n in fields) + 'puts("");\n')
        f.write("}\n")
    with open(check + ".rs", "w") as f:
        for a, b, fields in names:
            f.write(f'    println!("{b} {{}}{" {}" * len(fields)}", size_of::<{b}>(), ' + ", ".join(f"offset_of!({b}, {snake(n)})" for n in fields) + ");\n")
