#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Files of another program, there and back.

LibreOffice makes files with much the spreadsheet does not show (charts,
notes, rules for colours, lists to choose from…). The spreadsheet's engine
reads and writes them, as they are and with rows and columns put in and
taken out. LibreOffice opens the result, and everything in it must be as in
its own file after the same change.

    python3 -I scripts/sheet-foreign.py [MORE.xlsx…]

Run it with the build environment (`. build/env.sh`). Files go to
`build/sheet/foreign/`.
"""
import json
import os
import pathlib
import re
import subprocess
import sys
import traceback

# As a macro it has no file of its own.
ROOT = pathlib.Path(globals().get("__file__", "/none/none")).resolve().parent.parent
OUT = ROOT / "build/sheet/foreign"
APP = pathlib.Path("/Applications/LibreOffice.app/Contents")
CHANGES = {
    "as it is": [],
    "rows in": ["+rows:4:2"],
    "a row out": ["-rows:4:1"],
    "the first of a rule out": ["-rows:3:1"],
    "a column in": ["+cols:2:1"],
    "a column out": ["-cols:3:1"],
    "all of it": ["+rows:1:3", "-rows:6:1", "+cols:1:2", "-cols:5:1", "+rows:7:1"],
}


# ---- in LibreOffice, as a macro of it


def prop(name, value):
    from com.sun.star.beans import PropertyValue

    p = PropertyValue()
    p.Name, p.Value = name, value
    return p


def url(path):
    import uno

    return uno.systemPathToFileUrl(str(path))


def format_of(doc, code):
    from com.sun.star.lang import Locale

    all, here = doc.getNumberFormats(), Locale("en", "US", "")
    k = all.queryKey(code, here, False)
    return k if k >= 0 else all.addNew(code, here)


def make(desktop, path):
    """A budget with a little of everything."""
    import uno
    from com.sun.star.awt import Rectangle
    from com.sun.star.sheet.ConditionOperator import FORMULA, GREATER
    from com.sun.star.sheet.ValidationType import LIST, WHOLE
    from com.sun.star.table import BorderLine2, CellRangeAddress
    from com.sun.star.table.CellHoriJustify import CENTER
    from com.sun.star.util import Date

    doc = desktop.loadComponentFromURL("private:factory/scalc", "_blank", 0, (prop("Hidden", True),))
    sheets = doc.Sheets
    s = sheets.getByIndex(0)
    s.Name = "ميزانية"
    sheets.insertNewByName("Lists & more", 1)
    sheets.insertNewByName("Hidden", 2)
    other = sheets.getByIndex(1)
    for i, t in enumerate(["أجور", "نقل", "كراء", "Eau < gaz"]):
        other.getCellByPosition(0, i).String = t
        other.getCellByPosition(1, i).Value = 1.5 * (i + 1)
    sheets.getByIndex(2).getCellByPosition(0, 0).Value = 42
    sheets.getByIndex(2).IsVisible = False
    s.TableLayout = 1  # from right to left
    rows = [
        ["ميزانية التسيير 2026", "", "", "", "", ""],
        ["البند", "السعر", "الكمية", "المبلغ", "النسبة", "التاريخ"],
        ["أجور", 1250.5, 12, "=B3*C3", "=D3/$D$9", 46023],
        ["نقل", 99.99, 3, "=B4*C4", "=D4/$D$9", 46054],
        ["كراء", 45000, 1, "=B5*C5", "=D5/$D$9", 46082],
        ["Eau", 0.333, 7, "=B6*C6", "=D6/$D$9", 46113],
        ["نقل", 10, 2.5, "=B7*C7", "=D7/$D$9", 46143],
        ["", "", "", "", "", ""],
        ["المجموع", "", "", "=SUM(D3:D7)", "=SUM(E3:E7)", ""],
        ["بحث", "=VLOOKUP(A4;'Lists & more'.A1:B4;2;0)", "=Tax*D9", "=SUMIF(A3:A7;\"نقل\";D3:D7)", "=IF(D9>1000;\"كبير\";\"صغير\")", "=AVERAGE(B$3:B$7)"],
    ]
    for r, row in enumerate(rows):
        for c, v in enumerate(row):
            cell = s.getCellByPosition(c, r)
            if isinstance(v, str):
                if v.startswith("="):
                    cell.Formula = v.replace(";", ";")
                elif v:
                    cell.String = v
            else:
                cell.Value = v
    top = s.getCellRangeByPosition(0, 0, 5, 0)
    top.merge(True)
    top.HoriJustify, top.CharWeight, top.CharHeight = CENTER, 150, 16
    top.CellBackColor, top.CharColor = 0x0B7083, 0xFFFFFF
    head = s.getCellRangeByPosition(0, 1, 5, 1)
    head.CharWeight, head.IsTextWrapped, head.CharFontName = 150, True, "Times New Roman"
    line = BorderLine2()
    line.OuterLineWidth = line.LineWidth = 26
    line.Color = 0x336699
    b = head.TableBorder2
    for n in ("TopLine", "BottomLine", "LeftLine", "RightLine"):
        setattr(b, n, line)
        setattr(b, "Is" + n + "Valid", True)
    head.TableBorder2 = b
    side = s.getCellRangeByPosition(0, 4, 0, 6)
    side.RotateAngle = 4500
    s.getCellRangeByPosition(1, 2, 3, 9).NumberFormat = format_of(doc, '#,##0.00 "DA"')
    s.getCellRangeByPosition(4, 2, 4, 8).NumberFormat = format_of(doc, "0.0%")
    s.getCellRangeByPosition(5, 2, 5, 6).NumberFormat = format_of(doc, "DD/MM/YYYY")
    s.getCellRangeByPosition(3, 2, 3, 6).CharUnderline = 1
    cols, lines = s.Columns, s.Rows
    cols.getByIndex(0).Width = 5210
    cols.getByIndex(3).Width = 4113
    cols.getByIndex(6).IsVisible = False
    lines.getByIndex(0).Height = 1200
    lines.getByIndex(7).IsVisible = False
    s.group(uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 0, 0, 2, 0, 3), uno.Enum("com.sun.star.table.TableOrientation", "ROWS"))
    names = doc.NamedRanges
    at = uno.createUnoStruct("com.sun.star.table.CellAddress", 0, 0, 0)
    names.addNewByName("Tax", "$'Lists & more'.$B$1", at, 0)
    names.addNewByName("Amounts", "$'ميزانية'.$D$3:$D$7", at, 0)
    s.getCellByPosition(1, 8).Formula = "=MAX(Amounts)"

    # Rules for colours.
    red = doc.StyleFamilies.getByName("CellStyles")
    style = doc.createInstance("com.sun.star.style.CellStyle")
    red.insertByName("Red", style)
    style.CharColor, style.CellBackColor = 0x9C0006, 0xFFC7CE
    r = s.getCellRangeByPosition(3, 2, 3, 6)
    f = r.ConditionalFormat
    f.addNew((prop("Operator", GREATER), prop("Formula1", "$D$9/3"), prop("StyleName", "Red")))
    r.ConditionalFormat = f
    r = s.getCellRangeByPosition(0, 2, 2, 6)
    f = r.ConditionalFormat
    f.addNew((prop("Operator", FORMULA), prop("Formula1", "$C3>5"), prop("StyleName", "Red")))
    r.ConditionalFormat = f
    # What may be typed.
    r = s.getCellRangeByPosition(0, 2, 0, 6)
    v = r.Validation
    v.Type = LIST
    v.setFormula1("$'Lists & more'.$A$1:$A$4")
    r.Validation = v
    r = s.getCellRangeByPosition(2, 2, 2, 6)
    v = r.Validation
    v.Type = WHOLE
    v.setOperator(GREATER)
    v.setFormula1("0")
    v.ShowErrorMessage, v.ErrorTitle, v.ErrorMessage = True, "خطأ", "عدد موجب"
    r.Validation = v
    # Notes, a link, a chart, a filter, what is printed, what stays in sight.
    for c, r, t in [(1, 2, "سعر جديد"), (3, 6, "to check")]:
        s.Annotations.insertNew(uno.createUnoStruct("com.sun.star.table.CellAddress", 0, c, r), t)
    link = doc.createInstance("com.sun.star.text.TextField.URL")
    link.URL, link.Representation = "http://example.org/a?b=1&c=2", "site"
    cell = other.getCellByPosition(3, 0)
    cell.insertTextContent(cell.createTextCursor(), link, False)
    box = Rectangle(16000, 6000, 9000, 6000)
    data = uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 0, 0, 1, 1, 6)
    s.Charts.addNewByName("Prices", box, (data,), True, True)
    s.Charts.addNewByName("Amounts", Rectangle(16000, 13000, 9000, 6000), (uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 0, 3, 2, 3, 6),), False, False)
    doc.DatabaseRanges.addNewByName("Filtered", uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 1, 0, 0, 1, 3))
    doc.DatabaseRanges.getByName("Filtered").AutoFilter = True
    s.setPrintAreas((uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 0, 0, 0, 5, 9),))
    s.setPrintTitleRows(True)
    s.setTitleRows(uno.createUnoStruct("com.sun.star.table.CellRangeAddress", 0, 0, 0, 0, 1))
    many = s.getCellRangeByPosition(7, 12, 7, 14)
    many.setArrayFormula("=B3:B5*C3:C5")
    # A text in several colours.
    cell = other.getCellByPosition(4, 0)
    cell.String = "two colours"
    cursor = cell.createTextCursor()
    cursor.gotoStart(False)
    cursor.goRight(3, True)
    cursor.CharColor, cursor.CharWeight = 0xFF0000, 150
    save(doc, path)
    doc.close(True)


def save(doc, path):
    doc.storeToURL(url(path), (prop("FilterName", "Calc MS Excel 2007 XML"),))


def change(s, how):
    what, i, n = how[1:].split(":")
    lines = s.Rows if what == "rows" else s.Columns
    (lines.insertByIndex if how[0] == "+" else lines.removeByIndex)(int(i) - 1, int(n))


def line(b):
    return (b.OuterLineWidth and (b.OuterLineWidth, b.Color, b.LineStyle)) or None


def area(a):
    return f"{a.Sheet}:{a.StartColumn},{a.StartRow}:{a.EndColumn},{a.EndRow}"


def dump(doc):
    """All that is compared."""
    out = {}
    formats = doc.getNumberFormats()
    for s in doc.Sheets:
        o = out[s.Name] = {}
        o["about"] = (s.IsVisible, s.TableLayout, [area(a) for a in s.getPrintAreas()], area(s.getTitleRows()) if s.getPrintTitleRows() else None)
        c = s.createCursor()
        c.gotoEndOfUsedArea(False)
        last = c.RangeAddress
        for i in range(last.EndColumn + 2):
            col = s.Columns.getByIndex(i)
            o[f"column {i}"] = (col.IsVisible, col.Width)
        for r in range(last.EndRow + 2):
            row = s.Rows.getByIndex(r)
            o[f"row {r}"] = (row.IsVisible, row.Height)
            for i in range(last.EndColumn + 2):
                k = s.getCellByPosition(i, r)
                v = k.Validation
                f = k.ConditionalFormat
                parts = []
                if k.Type.value == "TEXT":
                    for p in k.createEnumeration():
                        for q in p.createEnumeration():
                            parts.append((q.String, q.CharColor, q.CharWeight, q.TextPortionType))
                o[f"cell {i},{r}"] = (
                    k.Formula if not k.ArrayFormula else k.ArrayFormula, k.String, round(k.Value, 9),
                    formats.getByKey(k.NumberFormat).FormatString,
                    k.CharFontName, k.CharHeight, k.CharWeight, k.CharPosture.value, k.CharUnderline, k.CharColor,
                    k.CellBackColor, k.HoriJustify.value, k.VertJustify, k.IsTextWrapped, k.RotateAngle, k.IsMerged,
                    line(k.TopBorder2), line(k.BottomBorder2), line(k.LeftBorder2), line(k.RightBorder2),
                    (v.Type.value, v.getFormula1(), v.getOperator().value, v.ErrorMessage),
                    [(f.getByIndex(j).getOperator().value, f.getByIndex(j).getFormula1()) for j in range(f.Count)],
                    parts,
                )
        o["notes"] = sorted((a.Position.Column, a.Position.Row, a.String) for a in s.Annotations)
        charts = []
        for i in range(s.Charts.Count):
            h = s.Charts.getByIndex(i)
            of = []
            for d in h.EmbeddedObject.getDataSequences() if hasattr(h.EmbeddedObject, "getDataSequences") else []:
                for q in (d.Values, d.Label):
                    of.append(q and q.getSourceRangeRepresentation())
            charts.append((sorted(map(str, of)), [area(a) for a in h.Ranges]))
        o["charts"] = charts
        shapes = []
        for i in range(s.DrawPage.Count):
            p = s.DrawPage.getByIndex(i)
            if p.ShapeType == "com.sun.star.drawing.OLE2Shape":
                at = p.Anchor
                shapes.append((at.CellAddress.Column, at.CellAddress.Row) if hasattr(at, "CellAddress") else None)
        o["shapes"] = shapes
    out["names"] = {n.Name: n.Content for n in doc.NamedRanges}
    ranges = doc.DatabaseRanges
    out["filters"] = [(area(ranges.getByName(n).DataArea), ranges.getByName(n).AutoFilter) for n in ranges.ElementNames]
    return out


def inside(*_):
    desktop = XSCRIPTCONTEXT.getDesktop()  # noqa: F821
    try:
        do_jobs(desktop)
    except Exception:
        (pathlib.Path(os.environ["SHEET_JOBS"]).parent / "error.txt").write_text(traceback.format_exc())
    desktop.terminate()


def do_jobs(desktop):
    jobs = json.loads(pathlib.Path(os.environ["SHEET_JOBS"]).read_text())
    hidden = (prop("Hidden", True),)
    for j in jobs:
        if j["do"] == "make":
            make(desktop, j["to"])
            continue
        doc = desktop.loadComponentFromURL(url(j["from"]), "_blank", 0, hidden)
        if doc is None:
            pathlib.Path(j["to"]).write_text("null")
            continue
        for c in j["changes"]:
            change(doc.Sheets.getByIndex(0), c)
        if j["changes"]:
            # Compared as both are read from a file; it leaves charts out of
            # those it writes from here.
            doc.calculateAll()
            before = dump(doc)
            save(doc, j["to"] + ".xlsx")
            doc.close(True)
            doc = desktop.loadComponentFromURL(url(j["to"] + ".xlsx"), "_blank", 0, hidden)
        doc.calculateAll()
        now = dump(doc)
        for name, o in now.items():
            if j["changes"] and "charts" in o:
                o["charts"], o["shapes"] = before[name]["charts"], before[name]["shapes"]
        pathlib.Path(j["to"]).write_text(json.dumps(now, ensure_ascii=False, indent=1, default=str))
        doc.close(True)


# ---- outside


def office(jobs):
    f, error = OUT / "jobs.json", OUT / "error.txt"
    f.write_text(json.dumps(jobs))
    error.unlink(missing_ok=True)
    macros = OUT / "profile/user/Scripts/python"
    macros.mkdir(parents=True, exist_ok=True)
    (macros / "foreign.py").write_text(pathlib.Path(__file__).read_text())
    profile = "file://" + str(OUT / "profile").replace(" ", "%20")
    subprocess.run([str(APP / "MacOS/soffice"), f"-env:UserInstallation={profile}", "--headless", "--norestore",
                    "vnd.sun.star.script:foreign.py$inside?language=Python&location=user"],
                   env={**os.environ, "SHEET_JOBS": str(f)}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=300)
    if error.exists():
        raise SystemExit(error.read_text())


def new_lines(how, what):
    """Which lines are new after the changes."""
    lines = [False] * 200
    for c in how:
        kind, i, n = c[1:].split(":")
        i, n = int(i) - 1, int(n)
        if kind == what:
            lines[i:i if c[0] == "+" else i + n] = [True] * n if c[0] == "+" else []
    return {i for i, new in enumerate(lines) if new}


def plain(v):
    """The same words for what is only written otherwise."""
    t = json.dumps(v, ensure_ascii=False)
    t = re.sub(r"(\$[A-Z]+\$[0-9]+):\1(?![0-9])", r"\1", t)
    return re.sub(r"\$?[A-Z]*\$?#REF!\$?[0-9]*", "#REF!", t)


def no_rules(v):
    """Rules told from a row that is gone are no more there; here they are
    told from the next, as in the program these files are of."""
    if isinstance(v, list) and len(v) > 21 and any("#REF!" in str(f) for f in v[21]):
        return v[:21] + v[22:]
    return v


def compare(a, b, how):
    """What is not the same, in words."""
    wrong = []
    # In lines put in, LibreOffice goes on with the size of the line before
    # and with what may be typed there; other programs do not.
    rows, cols = new_lines(how, "rows"), new_lines(how, "cols")

    def is_new(k):
        kind, _, n = k.partition(" ")
        n = [int(x) for x in n.split(",")] if n[:1].isdigit() else []
        if kind == "cell":
            return n[0] in cols or n[1] in rows
        return bool(n) and n[0] in {"row": rows, "column": cols}[kind]

    for s in sorted(set(a) | set(b)):
        x, y = a.get(s), b.get(s)
        if not (isinstance(x, dict) and isinstance(y, dict)):
            if x != y:
                wrong.append(f"{s}: {x} is {y}")
            continue
        for k in sorted(set(x) | set(y)):
            u, v = x.get(k), y.get(k)
            if no_rules(u) != u:
                u, v = no_rules(u), v and v[:21] + v[22:]
            if not is_new(k) and plain(u) != plain(v):
                wrong.append(f"{s}, {k}:\n    {x.get(k)}\n    {y.get(k)}")
    return wrong


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    core = ROOT / "apps/sheet/core"
    subprocess.run(["cargo", "build", "--release", "--quiet", "--example", "resave"], cwd=core, check=True)
    resave = core / "target/release/examples/resave"
    failed = 0
    files = [pathlib.Path(a) for a in sys.argv[1:]]
    made = OUT / "budget.xlsx"
    office([{"do": "make", "to": str(made)}])
    jobs, pairs = [], []
    for f in [made] + files:
        for n, (name, how) in enumerate(CHANGES.items()):
            ours = OUT / f"{f.stem}-{n}.xlsx"
            r = subprocess.run([str(resave), str(f), str(ours)] + how, capture_output=True, text=True)
            if r.returncode:
                print(f"FAIL: {f.name}, {name}: {(r.stdout + r.stderr).strip()[-300:]}")
                failed += 1
                continue
            if n == 0:
                print(f"{f.name} holds: " + "; ".join(r.stdout.split("\n")[:-1]))
            a, b = OUT / f"{f.stem}-{n}.theirs.json", OUT / f"{f.stem}-{n}.ours.json"
            jobs += [{"do": "dump", "from": str(f), "changes": how, "to": str(a)},
                     {"do": "dump", "from": str(ours), "changes": [], "to": str(b)}]
            pairs.append((f"{f.name}, {name}", a, b, how))
    office(jobs)
    for name, a, b, how in pairs:
        wrong = compare(json.loads(a.read_text()), json.loads(b.read_text()) or {}, how)
        print(f"{'FAIL' if wrong else 'PASS'}: {name}" + (f": {len(wrong)} not the same" if wrong else ""))
        for w in wrong[:12]:
            print("  " + w[:700])
        failed += bool(wrong)
    print(f"{failed} failed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
