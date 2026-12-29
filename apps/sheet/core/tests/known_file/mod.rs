// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A file as another program writes it, by hand.

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
const M: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const P: &str = "http://schemas.openxmlformats.org/package/2006";

/// `id kind target` for each file named.
fn links(all: &[(&str, &str, &str)]) -> String {
    let mut s = format!("{HEAD}<Relationships xmlns=\"{P}/relationships\">");
    for (id, kind, to) in all {
        let mode = if to.contains("://") {
            " TargetMode=\"External\""
        } else {
            ""
        };
        s += &format!("<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{to}\"{mode}/>");
    }
    s + "</Relationships>"
}

/// A file as a well-known program writes them, with much this one has not.
pub fn parts() -> Vec<(&'static str, String)> {
    let kind = |n: &str, k: &str| format!("<Override PartName=\"/xl/{n}\" ContentType=\"{k}\"/>");
    let types = [
        ("workbook.xml", "sheet.main+xml"),
        ("worksheets/sheet1.xml", "worksheet+xml"),
        ("worksheets/sheet2.xml", "worksheet+xml"),
        ("worksheets/sheet3.xml", "worksheet+xml"),
        ("chartsheets/sheet1.xml", "chartsheet+xml"),
        ("styles.xml", "styles+xml"),
        ("sharedStrings.xml", "sharedStrings+xml"),
        ("calcChain.xml", "calcChain+xml"),
        ("comments1.xml", "comments+xml"),
        ("tables/table1.xml", "table+xml"),
    ]
    .map(|(n, k)| {
        kind(
            n,
            &format!("application/vnd.openxmlformats-officedocument.spreadsheetml.{k}"),
        )
    })
    .concat();
    let sheet = |inner: &str| {
        format!(
            "{HEAD}<worksheet xmlns=\"{M}\" xmlns:r=\"{R}\" xmlns:xdr=\"d\">{inner}</worksheet>"
        )
    };
    vec![
        ("[Content_Types].xml", format!(
            "{HEAD}<Types xmlns=\"{P}/content-types\"><Default Extension=\"bin\" ContentType=\"b/s\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"vml\" ContentType=\"v/v\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{types}{}{}{}</Types>",
            kind("theme/theme1.xml", "t"), kind("drawings/drawing1.xml", "d"), kind("charts/chart1.xml", "c"))),
        ("_rels/.rels", links(&[("rId1", "officeDocument", "xl/workbook.xml"), ("rId3", "extended-properties", "docProps/app.xml")])),
        ("docProps/app.xml", format!("{HEAD}<Properties/>")),
        ("xl/workbook.xml", format!(
            "{HEAD}<workbook xmlns=\"{M}\" xmlns:r=\"{R}\" xmlns:mc=\"mc\" mc:Ignorable=\"x15\"><fileVersion appName=\"xl\" lastEdited=\"7\"/><workbookPr defaultThemeVersion=\"166925\" codeName=\"Book\"/><mc:AlternateContent><mc:Choice Requires=\"x15\"><x15ac:absPath url=\"C:\\\"/></mc:Choice></mc:AlternateContent><workbookProtection lockStructure=\"0\"/><bookViews><workbookView xWindow=\"0\" yWindow=\"5\" activeTab=\"2\"/></bookViews><sheets><sheet name=\"Sales\" sheetId=\"4\" r:id=\"rId1\"/><sheet name=\"Graph\" sheetId=\"9\" r:id=\"rId7\"/><sheet name=\"Two words\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Third\" sheetId=\"3\" state=\"hidden\" r:id=\"rId3\"/></sheets><definedNames><definedName name=\"_xlnm.Print_Area\" localSheetId=\"0\">Sales!$A$1:$D$8</definedName><definedName name=\"_xlnm.Print_Titles\" localSheetId=\"2\">'Two words'!$A:$A,'Two words'!$1:$2</definedName><definedName name=\"Rate\" comment=\"tax\">Sales!$H$1</definedName><definedName name=\"Twice\" hidden=\"1\">Rate*2</definedName></definedNames><calcPr calcId=\"191029\"/><extLst><ext uri=\"u\"/></extLst></workbook>")),
        ("xl/_rels/workbook.xml.rels", links(&[
            ("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"),
            ("rId3", "worksheet", "/xl/worksheets/sheet3.xml"), ("rId4", "theme", "theme/theme1.xml"),
            ("rId5", "styles", "styles.xml"), ("rId6", "sharedStrings", "sharedStrings.xml"),
            ("rId7", "chartsheet", "chartsheets/sheet1.xml"), ("rId8", "calcChain", "calcChain.xml")])),
        ("xl/theme/theme1.xml", "<a:theme xmlns:a=\"a\"><a:clrScheme><a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"44546A\"/></a:dk2><a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2><a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1></a:clrScheme></a:theme>".into()),
        ("xl/calcChain.xml", "<calcChain/>".into()),
        ("xl/styles.xml", format!(
            "{HEAD}<styleSheet xmlns=\"{M}\"><numFmts count=\"1\"><numFmt numFmtId=\"170\" formatCode=\"0.000\"/></numFmts><fonts count=\"3\" x14ac:knownFonts=\"1\"><font><sz val=\"10\"/><name val=\"Arial\"/><family val=\"2\"/></font><font><b/><sz val=\"11\"/><color theme=\"4\"/><name val=\"Calibri\"/><family val=\"2\"/><scheme val=\"minor\"/></font><font><vertAlign val=\"superscript\"/><sz val=\"10\"/><name val=\"Arial\"/></font></fonts><fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor theme=\"4\" tint=\"0.8\"/><bgColor indexed=\"64\"/></patternFill></fill></fills><borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border diagonalUp=\"1\"><left style=\"mediumDashDot\"><color theme=\"4\"/></left><right/><top/><bottom/><diagonal style=\"thin\"/></border></borders><cellStyleXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/><xf numFmtId=\"9\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"5\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"170\" fontId=\"1\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyNumberFormat=\"1\"><alignment horizontal=\"center\" textRotation=\"45\"/><protection locked=\"0\"/></xf><xf numFmtId=\"9\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"1\"/><xf numFmtId=\"0\" fontId=\"2\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" quotePrefix=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles><dxfs count=\"1\"><dxf><font><color rgb=\"FF9C0006\"/></font><numFmt numFmtId=\"171\" formatCode=\"0.0\"/></dxf></dxfs></styleSheet>")),
        ("xl/sharedStrings.xml", format!(
            "{HEAD}<sst xmlns=\"{M}\" count=\"6\" uniqueCount=\"6\"><si><t>Item</t></si><si><t>Amount</t></si><si><t xml:space=\"preserve\">Net of tax</t></si><si><r><t>H</t></r><r><rPr><vertAlign val=\"subscript\"/><sz val=\"10\"/></rPr><t>2</t></r><r><t>O</t></r></si><si><t>Total</t></si><si><t>H2O</t></si></sst>")),
        ("xl/worksheets/sheet1.xml", sheet(&(String::from(
            "<sheetPr codeName=\"S1\"><tabColor theme=\"4\"/><outlinePr summaryBelow=\"0\"/><pageSetUpPr fitToPage=\"1\"/></sheetPr><dimension ref=\"A1:K9\"/><sheetViews><sheetView showGridLines=\"0\" zoomScale=\"90\" zoomScaleNormal=\"90\" workbookViewId=\"0\"><pane xSplit=\"1\" ySplit=\"2\" topLeftCell=\"B3\" activePane=\"bottomRight\" state=\"frozen\"/><selection pane=\"bottomRight\" activeCell=\"C3\"/></sheetView></sheetViews><sheetFormatPr baseColWidth=\"10\" defaultRowHeight=\"15\" outlineLevelRow=\"1\"/><cols><col min=\"2\" max=\"2\" width=\"20.7109375\" style=\"1\" customWidth=\"1\"/><col min=\"5\" max=\"5\" width=\"9\" hidden=\"1\" customWidth=\"1\"/></cols><sheetData>\
             <row r=\"1\" spans=\"1:8\"><c r=\"A1\" s=\"1\" t=\"s\"><v>3</v></c><c r=\"B1\"/><c r=\"H1\" s=\"2\"><v>0.19</v></c></row>\
             <row r=\"2\"><c r=\"A2\" t=\"s\"><v>0</v></c><c r=\"B2\" t=\"s\"><v>1</v></c><c r=\"C2\" t=\"s\"><v>2</v></c></row>\
             <row r=\"3\" outlineLevel=\"1\"><c r=\"A3\" t=\"s\"><v>5</v></c><c r=\"B3\"><v>10</v></c><c r=\"C3\"><f>Table1[[#This Row],[Amount]]*(1-Rate)</f></c></row>\
             <row r=\"4\" outlineLevel=\"1\" collapsed=\"1\"><c r=\"A4\" t=\"s\"><v>5</v></c><c r=\"B4\"><v>20</v></c><c r=\"C4\"><f>Table1[[#This Row],[Amount]]*(1-Rate)</f><v>16.2</v></c></row>\
             <row r=\"5\"><c r=\"A5\" t=\"s\"><v>4</v></c><c r=\"B5\"><f>SUBTOTAL(109,Table1[Amount])</f><v>30</v></c><c r=\"C5\"><f>SUM(Table1[[#Data],[Amount]:[Net of tax]])</f><v>54.3</v></c></row>\
             <row r=\"7\"><c r=\"F7\"><f t=\"array\" ref=\"F7:F8\">B3:B4*2</f><v>20</v></c><c r=\"G7\"><f>SUM('Two words:Third'!A1)</f><v>11</v></c><c r=\"H7\"><f>[1]Other!$A$1+B3</f><v>5</v></c><c r=\"I7\"><f>Twice</f><v>0.38</v></c></row>\
             <row r=\"8\"><c r=\"F8\"><v>40</v></c></row></sheetData>") +
            "<sheetProtection sheet=\"0\"/><mergeCells count=\"1\"><mergeCell ref=\"A1:C1\"/></mergeCells><conditionalFormatting sqref=\"B3:B4 D3\"><cfRule type=\"expression\" dxfId=\"0\" priority=\"1\"><formula>AND($B3&gt;Rate,'Two words'!$A$1=1)</formula></cfRule></conditionalFormatting><dataValidations count=\"2\"><dataValidation type=\"list\" allowBlank=\"1\" sqref=\"A3:A4\"><formula1>'Two words'!$A$1:$A$3</formula1></dataValidation><dataValidation type=\"whole\" sqref=\"K7\"><formula1>1</formula1></dataValidation></dataValidations><hyperlinks><hyperlink ref=\"D3\" r:id=\"rId1\"/><hyperlink ref=\"D4\" location=\"'Two words'!A3\" display=\"x\"/></hyperlinks><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\" r:id=\"rId2\"/><headerFooter><oddFooter>&amp;P</oddFooter></headerFooter><drawing r:id=\"rId3\"/><legacyDrawing r:id=\"rId4\"/><tableParts count=\"1\"><tablePart r:id=\"rId6\"/></tableParts><extLst><ext uri=\"{05C60535}\" xmlns:x14=\"x\"><x14:sparklineGroups><x14:sparklineGroup><x14:sparklines><x14:sparkline><xm:f>Sales!B3:B4</xm:f><xm:sqref>J3</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"))),
        ("xl/worksheets/_rels/sheet1.xml.rels", links(&[
            ("rId1", "hyperlink", "http://example.org/?a=1&amp;b=2"), ("rId2", "printerSettings", "../printerSettings/printerSettings1.bin"),
            ("rId3", "drawing", "../drawings/drawing1.xml"), ("rId4", "vmlDrawing", "../drawings/vmlDrawing1.vml"),
            ("rId5", "comments", "../comments1.xml"), ("rId6", "table", "../tables/table1.xml")])),
        ("xl/printerSettings/printerSettings1.bin", "\u{1}\u{2}".into()),
        ("xl/drawings/drawing1.xml", format!("{HEAD}<xdr:wsDr xmlns:xdr=\"d\" xmlns:r=\"{R}\"><xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>9</xdr:colOff><xdr:row>5</xdr:row><xdr:rowOff>1</xdr:rowOff></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>20</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><c:chart r:id=\"rId1\"/></xdr:graphicFrame></xdr:twoCellAnchor><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:row>1</xdr:row></xdr:from><xdr:pic><a:blip r:embed=\"rId2\"/></xdr:pic></xdr:oneCellAnchor></xdr:wsDr>")),
        ("xl/drawings/_rels/drawing1.xml.rels", links(&[("rId1", "chart", "../charts/chart1.xml"), ("rId2", "image", "../media/image1.png")])),
        ("xl/media/image1.png", "PNG".into()),
        ("xl/charts/chart1.xml", format!("{HEAD}<c:chartSpace xmlns:c=\"c\"><c:ser><c:cat><c:f>Sales!$A$3:$A$4</c:f></c:cat><c:val><c:f>(Sales!$B$3:$B$4,'Two words'!$A$1)</c:f></c:val></c:ser></c:chartSpace>")),
        ("xl/drawings/vmlDrawing1.vml", "<xml xmlns:v=\"v\" xmlns:x=\"x\"><v:shapetype id=\"t\"/><v:shape id=\"s1\"><x:ClientData ObjectType=\"Note\"><x:Anchor>\r\n 1, 15, 2, 4, 3, 15, 6, 9</x:Anchor><x:Row>2</x:Row><x:Column>0</x:Column></x:ClientData></v:shape><v:shape id=\"s2\"><x:ClientData ObjectType=\"Note\"><x:Row>6</x:Row><x:Column>8</x:Column></x:ClientData></v:shape></xml>".into()),
        ("xl/comments1.xml", format!("{HEAD}<comments xmlns=\"{M}\"><authors><author>A</author></authors><commentList><comment ref=\"A3\" authorId=\"0\"><text><t xml:space=\"preserve\">look </t></text></comment><comment ref=\"I7\" authorId=\"0\"><text><t>two</t></text></comment></commentList></comments>")),
        ("xl/tables/table1.xml", format!("{HEAD}<table xmlns=\"{M}\" id=\"1\" name=\"Table1\" displayName=\"Table1\" ref=\"A2:C5\" totalsRowCount=\"1\"><autoFilter ref=\"A2:C4\"><filterColumn colId=\"1\"><filters><filter val=\"10\"/></filters></filterColumn></autoFilter><tableColumns count=\"3\"><tableColumn id=\"1\" name=\"Item\" totalsRowLabel=\"Total\"/><tableColumn id=\"2\" name=\"Amount\" totalsRowFunction=\"sum\"/><tableColumn id=\"3\" name=\"Net of tax\" totalsRowFunction=\"custom\" dataDxfId=\"0\"><calculatedColumnFormula>Table1[[#This Row],[Amount]]*(1-Rate)</calculatedColumnFormula><totalsRowFormula>SUM(Table1[[#Data],[Amount]:[Net of tax]])</totalsRowFormula></tableColumn></tableColumns><tableStyleInfo name=\"TableStyleMedium2\" showRowStripes=\"1\"/></table>")),
        ("xl/worksheets/sheet2.xml", sheet("<sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"B1\"><f>Sales!B4</f><v>20</v></c></row><row r=\"3\"><c r=\"A3\" t=\"str\"><f>_xlfn.SEFAR(Sales!B3)</f><v>kept</v></c></row></sheetData><autoFilter ref=\"A1:C3\"><filterColumn colId=\"2\"/></autoFilter>")),
        ("xl/worksheets/sheet3.xml", sheet("<sheetData><row r=\"1\"><c r=\"A1\"><v>10</v></c></row></sheetData>")),
        ("xl/chartsheets/sheet1.xml", format!("{HEAD}<chartsheet xmlns=\"{M}\"/>")),
    ]
}
