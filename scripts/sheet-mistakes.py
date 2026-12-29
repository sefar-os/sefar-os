#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Put one mistake at a time into a copy of apps/sheet/core and see that its
tests notice. A mistake that is not noticed means a test is missing.

    python3 -I scripts/sheet-mistakes.py [WORDS OF THE MISTAKES TO TRY]
"""
import concurrent.futures
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

CORE = pathlib.Path(__file__).resolve().parent.parent / "apps/sheet/core"
MISTAKES = [
    ("num.rs", "if same(q, near) { near } else { floor(q) }", "floor(q)"),
    ("calc.rs", "if a == 0.0 && b <= 0.0 {", "if a == 0.0 && b < 0.0 {"),
    ("calc.rs", "let early = i64::from(y.day < x.day);", "let early = 0;"),
    ("calc.rs", "(1, Ordering::Greater) | (-1, Ordering::Less) => true,", "(1, Ordering::Greater) => true,"),
    ("calc.rs", "if self.missing.len() > before {", "if false {"),
    ("calc.rs", "Val::Bool(b) => Ok(f64::from(u8::from(*b))),", "Val::Bool(_) => Ok(0.0),"),
    ("calc.rs", "let less = usize::from(matches!(f, F::StDev | F::Var));", "let less = 1;"),
    ("calc.rs", "(low(*c) == low(t[j]), 1)", "(*c == t[j], 1)"),
    ("calc.rs", "if rows == 1 { 0 } else { place.row }", "place.row"),
    ("calc.rs", "if !a.has(self.here) || a.count() > FILLED {", "if !a.has(self.here) {"),
    ("calc.rs", "(self.items, self.here) = (&items[..items.len() - 1], from);", "self.items = &items[..items.len() - 1];"),
    ("calc.rs", "first.contains(\" t=\\\"array\\\"\").then_some(from)", "Some(from)"),
    ("book.rs", "|| c.value == Value::Error(Error::Circle)", ""),
    ("book.rs", "|| self.formulas.is_restless(c.formula)", ""),
    ("book.rs", "|| self.needs_touched(c.formula, p, 0)", ""),
    ("book.rs", "t.area = t.area.with(&one)", "t.area = one"),
    ("book.rs", "let keep = c.value != Value::Empty && self.is_strange(c.formula, p.sheet, 0);", "let keep = false;"),
    ("kept.rs", "if gone(to) { i.checked_sub(1)? } else { line(to) }", "if gone(to) { i } else { line(to) }"),
    ("kept.rs", "if from == 0 && to == most - 1 {", "if false {"),
    ("edit.rs", "let sheet = if a.sheet == 0 && id == to.sheet { 0 } else { id };", "let sheet = a.sheet;"),
    ("edit.rs", "b.note(Change::Axis(id, down, was));\n            b.note(Change::Lines", "b.note(Change::Lines"),
    ("edit.rs", "let i = if back { -1 - k } else", "let i = if back { -2 - k } else"),
    ("formula.rs", "out.push_str(\"_xlfn.\");", ""),
    ("formula.rs", ".replace(\"''\", \"'\")", ".replace(\"'!'\", \"'\")"),
    ("format.rs", "let v = if own { v.abs() } else { v };", ""),
    ("format.rs", "if v < 0.0 && !nothing {", "if v < 0.0 {"),
    ("format.rs", "let up = d[digits] >= b'5';", "let up = d[digits] > b'5';"),
    ("format.rs", "minutes(&mut s.parts);", ""),
    ("dates.rs", "if n <= 60 { n - 1 } else { n }", "n"),
    ("dates.rs", "d.day.min(days_in(y, m))", "d.day.min(28)"),
    ("input.rs", "if y > year + 30 { y - 100 } else { y }", "y"),
    ("input.rs", "let first = (1..=3).contains(&whole[0].1.len());", "let first = true;"),
    ("input.rs", "let after = if point { parts[last].1.as_str() } else { \"\" };", "let after = parts[last].1.as_str();"),
    ("store.rs", "self.free.push(id as u32);", ""),
    ("sheet.rs", "self.used = self.used + u16::from(!c.is_nothing()) - u16::from(was);", "self.used += u16::from(!c.is_nothing());"),
    ("sheet.rs", "to: (r.to + n).min(most - 1),", "to: r.to + n,"),
    ("deflate.rs", "if back >= len {", "if back + 1 >= len {"),
    ("zip.rs", "if out.len() != e.size || crc(&out) != e.crc {", "if out.len() != e.size {"),
    ("xml.rs", "if self.open[self.deep] != name {", "if false {"),
    ("kept.rs", "let back = (-base.now.0, -base.now.1);", "let back = (0, 0);"),
    ("edit.rs", "if self.sheets[s].merges.iter().any(cuts) {", "if false {"),
    ("edit.rs", "if self.sheets[s].own.arrays().any(|m| cuts(&m)) {", "if false {"),
    ("edit.rs", "if look.side == Side::Usual && a.cols() > 1 {", "if false {"),
    ("save.rs", "if like { \"_x005F_x\" } else { \"_x\" }", "\"_x\""),
    ("save.rs", "if t.starts_with(edge) || t.ends_with(edge)", "if false"),
    ("save.rs", "if c.value == Value::Error(Error::Circle) { Value::Num(0.0) } else { c.value }", "c.value"),
    ("csv.rs", "if t.contains([mark, '\"', '\\n', '\\r'])", "if t.contains([mark, '\"'])"),
    ("csv.rs", "quoted ^= c == '\"';", ""),
]


if len(sys.argv) > 1:
    MISTAKES = [m for m in MISTAKES if any(w in " ".join(m[:2]) for w in sys.argv[1:])]


def trial(room, n, files):
    name, old, new = MISTAKES[n]
    if new is None:
        return None
    text = files[name]
    # The formatter may break the lines elsewhere.
    place = re.compile(r"\s*".join(re.escape(w) for w in re.findall(r"\w+|[^\w\s]", old)))
    changed, found = place.subn(lambda _: new, text)
    if found != 1:
        return f"cannot be put in ({found} places): {name}: {old}"
    (room / "src" / name).write_text(changed)
    r = subprocess.run(["cargo", "test", "--release", "--quiet"], cwd=room, capture_output=True, text=True, timeout=600)
    (room / "src" / name).write_text(text)
    if r.returncode == 0:
        return f"NOT NOTICED: {name}: {old!r} -> {new!r}"
    if "error[" in r.stderr or "could not compile" in r.stderr and "test failed" not in r.stderr:
        return f"does not compile: {name}: {old!r}\n" + r.stderr[-800:]
    return None


def main():
    files = {p.name: p.read_text() for p in (CORE / "src").iterdir()}
    with tempfile.TemporaryDirectory() as tmp:
        rooms = []
        for i in range(2):
            room = pathlib.Path(tmp) / f"room{i}" / "core"
            shutil.copytree(CORE, room, ignore=shutil.ignore_patterns("target"))
            shutil.copy(CORE.parent / "rust-toolchain.toml", room)
            rooms.append(room)

        def half(i):
            return [trial(rooms[i], n, files) for n in range(i, len(MISTAKES), 2)]

        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            told = [t for part in pool.map(half, range(2)) for t in part if t]
    count = sum(m[2] is not None for m in MISTAKES)
    print("\n".join(told))
    print(f"{count - len(told)} of {count} mistakes noticed")
    sys.exit(bool(told))


main()
