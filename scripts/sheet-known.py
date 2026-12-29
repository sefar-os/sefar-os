#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Ask LibreOffice what every formula of apps/sheet/core/tests/cases.txt comes
to, and keep the answers in known.txt beside it, for `cargo test`.

    python3 -I scripts/sheet-known.py [SOFFICE]
"""
import pathlib
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from xml.sax.saxutils import escape

HERE = pathlib.Path(__file__).resolve().parent.parent / "apps/sheet/core/tests"
SOFFICE = sys.argv[1] if len(sys.argv) > 1 else "/Applications/LibreOffice.app/Contents/MacOS/soffice"
# In files, functions newer than 2007 have a mark before their names.
NEWER = """XOR( IFNA( CONCAT( TEXTJOIN( DAYS( XLOOKUP( XMATCH( IFS( SWITCH( ISOWEEKNUM( MAXIFS( MINIFS(
CEILING.MATH( FLOOR.MATH( UNICHAR( UNICODE( NUMBERVALUE( ISFORMULA(""".split()
COLUMN = 11  # the cases stand in column K


def cell(ref, typed):
    if typed.startswith("="):
        f = typed[1:]
        for n in NEWER:
            f = re.sub(r"(?<![A-Z.])" + re.escape(n), "_xlfn." + n, f)
        return f'<c r="{ref}"><f>{escape(f)}</f></c>'
    try:
        float(typed)
        return f'<c r="{ref}"><v>{typed}</v></c>'
    except ValueError:
        return f'<c r="{ref}" t="inlineStr"><is><t>{escape(typed)}</t></is></c>'


def workbook(path, data, cases):
    rows = {}
    for ref, typed in data:
        rows.setdefault(int(ref[1:]), []).append((ref, typed))
    for i, c in enumerate(cases):
        rows.setdefault(i + 1, []).append((f"K{i + 1}", c))
    xml = "".join(
        f'<row r="{r}">' + "".join(cell(*c) for c in sorted(rows[r])) + "</row>" for r in sorted(rows)
    )
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pack = "http://schemas.openxmlformats.org/package/2006"
    kind = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{pack}/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        f'<Override PartName="/xl/workbook.xml" ContentType="{kind}.sheet.main+xml"/>'
        f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{kind}.worksheet+xml"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="{pack}/relationships">'
        f'<Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook xmlns="{main}" xmlns:r="{rel}"><sheets>'
        '<sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{pack}/relationships">'
        f'<Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>',
        "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{main}"><sheetData>{xml}</sheetData></worksheet>',
    }
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in parts.items():
            z.writestr(name, '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n' + text)


def answers(path, count):
    """What each case came to: `n 1.5`, `t text`, `b 1`, `e #N/A`."""
    ns = {
        "t": "urn:oasis:names:tc:opendocument:xmlns:table:1.0",
        "o": "urn:oasis:names:tc:opendocument:xmlns:office:1.0",
        "x": "urn:oasis:names:tc:opendocument:xmlns:text:1.0",
        "c": "urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0",
    }
    q = lambda p, n: f"{{{ns[p]}}}{n}"
    out, row = {}, 0
    for r in ET.parse(path).getroot().iter(q("t", "table-row")):
        col = 0
        for c in r:
            many = int(c.get(q("t", "number-columns-repeated"), 1))
            if col <= COLUMN - 1 < col + many and row < count:
                kind = c.get(q("o", "value-type"))
                text = "\n".join("".join(p.itertext()) for p in c.findall(q("x", "p")))
                if c.get(q("c", "value-type")) == "error" or text.startswith(("#", "Err:")):
                    out[row] = "e " + text
                elif kind == "boolean":
                    out[row] = "b " + str(int(c.get(q("o", "boolean-value")) == "true"))
                elif kind == "string":
                    out[row] = "t " + (c.get(q("o", "string-value")) or text)
                elif kind == "date":
                    out[row] = "d " + c.get(q("o", "date-value"))
                elif kind == "time":
                    out[row] = "h " + c.get(q("o", "time-value"))
                elif kind:
                    out[row] = "n " + c.get(q("o", "value"))
                else:
                    out[row] = "t "  # an empty text has no kind there
            col += many
        row += int(r.get(q("t", "number-rows-repeated"), 1))
    return out


def main():
    data, cases = [], []
    for line in (HERE / "cases.txt").read_text().splitlines():
        if line.startswith("="):
            cases.append(line)
        elif line and not line.startswith("#"):
            data.append(tuple(line.split("\t")))
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        workbook(tmp / "cases.xlsx", data, cases)
        subprocess.run(
            [SOFFICE, f"-env:UserInstallation=file://{tmp}/profile", "--headless",
             "--convert-to", "fods", "--outdir", tmp, tmp / "cases.xlsx"],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
        found = answers(tmp / "cases.fods", len(cases))
    lines = [f"{c}\t{found.get(i, '?')}" for i, c in enumerate(cases)]
    (HERE / "known.txt").write_text("\n".join(lines) + "\n")
    print(len(lines), "answers,", sum(v == "?" for v in found.values()), "without one")


main()
