// Phase3 拆分：自 src/v10.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------- XLSX ----------
fn col_name(mut idx: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    s
}

fn sheet_xml(headers: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews><sheetData>",
    );
    let write_row = |r: usize, cells: &[String], out: &mut String| {
        out.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, val) in cells.iter().enumerate() {
            let cell_ref = format!("{}{}", col_name(c), r + 1);
            // 純數字寫數值型，否則 inlineStr（免 sharedStrings 表）
            if let Ok(n) = val.trim().parse::<f64>() {
                if val.trim() == n.to_string()
                    || val.trim().parse::<i64>().is_ok()
                {
                    out.push_str(&format!("<c r=\"{}\"><v>{}</v></c>", cell_ref, n));
                    continue;
                }
            }
            out.push_str(&format!(
                "<c r=\"{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                cell_ref,
                xml_escape(val)
            ));
        }
        out.push_str("</row>");
    };
    let mut r = 0usize;
    if !headers.is_empty() {
        write_row(r, headers, &mut out);
        r += 1;
    }
    for row in rows {
        write_row(r, row, &mut out);
        r += 1;
    }
    out.push_str("</sheetData></worksheet>");
    out
}


pub(super) fn render_xlsx(doc: &DocInput) -> Result<Vec<u8>, String> {
    let n = doc.tables.len();
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
    );
    let mut sheets = String::new();
    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for i in 0..n {
        content_types.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
            i + 1
        ));
        let name = if doc.tables[i].0.is_empty() {
            format!("Sheet{}", i + 1)
        } else {
            doc.tables[i].0.chars().take(31).collect::<String>()
                .replace(['[', ']', ':', '*', '?', '/', '\\'], " ")
        };
        sheets.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
            xml_escape(&name),
            i + 1,
            i + 1
        ));
        rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>",
            i + 1,
            i + 1
        ));
    }
    content_types.push_str("</Types>");
    rels.push_str("</Relationships>");
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
<sheets>{}</sheets></workbook>",
        sheets
    );
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>";
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), content_types.into_bytes()),
        ("_rels/.rels".into(), root_rels.as_bytes().to_vec()),
        ("xl/workbook.xml".into(), workbook.into_bytes()),
        ("xl/_rels/workbook.xml.rels".into(), rels.into_bytes()),
    ];
    for (i, (_, headers, rows)) in doc.tables.iter().enumerate() {
        entries.push((
            format!("xl/worksheets/sheet{}.xml", i + 1),
            sheet_xml(headers, rows).into_bytes(),
        ));
    }
    zip_write(&entries)
}


// ---------- DOCX ----------
pub(super) fn render_docx(doc: &DocInput) -> Result<Vec<u8>, String> {
    let para = |text: &str, style: Option<&str>, size_half_pt: u32, bold: bool| -> String {
        let style_xml = style
            .map(|s| format!("<w:pStyle w:val=\"{}\"/>", s))
            .unwrap_or_default();
        format!(
            "<w:p><w:pPr>{}</w:pPr><w:r><w:rPr>{}<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/></w:rPr>\
<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            style_xml,
            if bold { "<w:b/>" } else { "" },
            size_half_pt,
            size_half_pt,
            xml_escape(text)
        )
    };
    let mut body = String::new();
    body.push_str(&para(&doc.title, Some("Title"), 44, true));
    for (heading, paras, bullets) in &doc.sections {
        if !heading.is_empty() {
            body.push_str(&para(heading, Some("Heading1"), 32, true));
        }
        for p in paras {
            body.push_str(&para(p, None, 24, false));
        }
        for b in bullets {
            body.push_str(&para(&format!("• {}", b), None, 24, false));
        }
    }
    for (title, headers, rows) in &doc.tables {
        if !title.is_empty() {
            body.push_str(&para(title, Some("Heading1"), 32, true));
        }
        body.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/></w:tblPr>");
        let write_tr = |cells: &[String], bold: bool, body: &mut String| {
            body.push_str("<w:tr>");
            for c in cells {
                body.push_str(&format!(
                    "<w:tc>{}</w:tc>",
                    para(c, None, 22, bold)
                ));
            }
            body.push_str("</w:tr>");
        };
        if !headers.is_empty() {
            write_tr(headers, true, &mut body);
        }
        for r in rows {
            write_tr(r, false, &mut body);
        }
        body.push_str("</w:tbl>");
    }
    for (t, bullets, notes) in &doc.slides {
        if !t.is_empty() {
            body.push_str(&para(t, Some("Heading1"), 32, true));
        }
        for b in bullets {
            body.push_str(&para(&format!("• {}", b), None, 24, false));
        }
        if !notes.is_empty() {
            body.push_str(&para(&format!("備註：{}", notes), None, 20, false));
        }
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:body>{}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
<w:pgMar w:top=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:right=\"1134\"/></w:sectPr></w:body></w:document>",
        body
    );
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/></w:style>\
<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/>\
<w:tblPr><w:tblBorders>\
<w:top w:val=\"single\" w:sz=\"4\"/><w:left w:val=\"single\" w:sz=\"4\"/>\
<w:bottom w:val=\"single\" w:sz=\"4\"/><w:right w:val=\"single\" w:sz=\"4\"/>\
<w:insideH w:val=\"single\" w:sz=\"4\"/><w:insideV w:val=\"single\" w:sz=\"4\"/>\
</w:tblBorders></w:tblPr></w:style></w:styles>";
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    let doc_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>";
    zip_write(&[
        ("[Content_Types].xml".into(), content_types.as_bytes().to_vec()),
        ("_rels/.rels".into(), root_rels.as_bytes().to_vec()),
        ("word/document.xml".into(), document.into_bytes()),
        ("word/styles.xml".into(), styles.as_bytes().to_vec()),
        ("word/_rels/document.xml.rels".into(), doc_rels.as_bytes().to_vec()),
    ])
}


// ---------- PPTX ----------
fn slide_xml(title: &str, bullets: &[String], is_title_slide: bool) -> String {
    let mut shapes = String::new();
    let (tx, ty, tcx, tcy, tsize) = if is_title_slide {
        (685800, 1828800, 10972800, 1371600, 4000)
    } else {
        (685800, 457200, 10972800, 914400, 3200)
    };
    shapes.push_str(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Title\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/><a:p><a:r><a:rPr lang=\"zh-TW\" sz=\"{}\" b=\"1\"/>\
<a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>",
        tx, ty, tcx, tcy, tsize, xml_escape(title)
    ));
    if !bullets.is_empty() {
        let mut paras = String::new();
        for b in bullets {
            paras.push_str(&format!(
                "<a:p><a:pPr lvl=\"0\"/><a:r><a:rPr lang=\"zh-TW\" sz=\"2000\"/>\
<a:t>{}</a:t></a:r></a:p>",
                xml_escape(b)
            ));
        }
        shapes.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Content\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"685800\" y=\"1600200\"/><a:ext cx=\"10972800\" cy=\"4800600\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/>{}</p:txBody></p:sp>",
            paras
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{}</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        shapes
    )
}


pub(super) fn render_pptx(doc: &DocInput) -> Result<Vec<u8>, String> {
    let slides: Vec<(String, Vec<String>, String)> = if !doc.slides.is_empty() {
        doc.slides.clone()
    } else {
        let mut v = vec![(doc.title.clone(), Vec::new(), String::new())];
        for (h, paras, bullets) in &doc.sections {
            let mut b = bullets.clone();
            b.extend(paras.iter().cloned());
            v.push((if h.is_empty() { doc.title.clone() } else { h.clone() }, b, String::new()));
        }
        v
    };
    let n = slides.len();
    let (presentation, pres_rels) = pptx_presentation(n);
    let (master, master_rels, layout, layout_rels, theme) = pptx_static_xml();
    let content_types = pptx_content_types(n);
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>";
    let slide_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/></Relationships>";
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), content_types.into_bytes()),
        ("_rels/.rels".into(), root_rels.as_bytes().to_vec()),
        ("ppt/presentation.xml".into(), presentation.into_bytes()),
        ("ppt/_rels/presentation.xml.rels".into(), pres_rels.into_bytes()),
        ("ppt/slideMasters/slideMaster1.xml".into(), master.as_bytes().to_vec()),
        ("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(), master_rels.as_bytes().to_vec()),
        ("ppt/slideLayouts/slideLayout1.xml".into(), layout.as_bytes().to_vec()),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), layout_rels.as_bytes().to_vec()),
        ("ppt/theme/theme1.xml".into(), theme.as_bytes().to_vec()),
    ];
    for (i, (t, bullets, _notes)) in slides.iter().enumerate() {
        entries.push((
            format!("ppt/slides/slide{}.xml", i + 1),
            slide_xml(t, bullets, i == 0 && bullets.is_empty()).into_bytes(),
        ));
        entries.push((
            format!("ppt/slides/_rels/slide{}.xml.rels", i + 1),
            slide_rels.as_bytes().to_vec(),
        ));
    }
    zip_write(&entries)
}

/// Phase5：render_pptx 階段抽出（本體逐字搬移）
fn pptx_presentation(n: usize) -> (String, String) {
// presentation.xml：slide 尺寸 16:9（12192000 x 6858000 EMU）
let mut sld_ids = String::new();
let mut pres_rels = String::from(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>",
);
for i in 0..n {
    sld_ids.push_str(&format!(
        "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
        256 + i,
        i + 2
    ));
    pres_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{}.xml\"/>",
        i + 2,
        i + 1
    ));
}
pres_rels.push_str("</Relationships>");
let presentation = format!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:presentation xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
<p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
<p:sldIdLst>{}</p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/>\
<p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
    sld_ids
);
    (presentation, pres_rels)
}

/// Phase5：render_pptx 階段抽出（本體逐字搬移）
fn pptx_static_xml() -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
let master = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sldMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" \
accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst>\
<p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>";
let master_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/></Relationships>";
let layout = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sldLayout xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" type=\"blank\">\
<p:cSld name=\"Blank\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>";
let layout_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>";
let theme = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Meowse\">\
<a:themeElements><a:clrScheme name=\"Meowse\">\
<a:dk1><a:sysClr val=\"windowText\" lastClr=\"000000\"/></a:dk1>\
<a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1>\
<a:dk2><a:srgbClr val=\"44546A\"/></a:dk2><a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"2563EB\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2>\
<a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4>\
<a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink>\
</a:clrScheme><a:fontScheme name=\"Meowse\">\
<a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"Microsoft JhengHei\"/></a:majorFont>\
<a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"Microsoft JhengHei\"/></a:minorFont>\
</a:fontScheme><a:fmtScheme name=\"Meowse\">\
<a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst>\
<a:lnStyleLst><a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>\
<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>\
<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst>\
<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle>\
<a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>\
<a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst>\
</a:fmtScheme></a:themeElements></a:theme>";
    (master, master_rels, layout, layout_rels, theme)
}

/// Phase5：render_pptx 階段抽出（本體逐字搬移）
fn pptx_content_types(n: usize) -> String {
let mut content_types = String::from(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
<Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
<Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
<Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
);
for i in 0..n {
    content_types.push_str(&format!(
        "<Override PartName=\"/ppt/slides/slide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>",
        i + 1
    ));
}
content_types.push_str("</Types>");
    content_types
}


// ============================================================
// 更新機制：版本檢查 / 下載 / checksum / 替換 / 回退
// ============================================================

const DEFAULT_UPDATE_REPO: &str = "ytingchou/meowse";


#[derive(Clone, Debug)]
pub struct UpdateSettings {
    pub enabled: bool,
    pub repo: String,       // owner/repo（GitHub）
    pub api_base: String,   // 預設 https://api.github.com；測試/內網鏡像可改
    pub last_check_ms: i64,
    pub last_latest: String,
    pub last_error: String,
    /// v0.14 更新模式三檔：notify（只通知，預設）| download（自動下載校驗
    /// 暫存，不套用）| auto（自動下載+套用+supervisor 重啟，失敗回退）
    pub mode: String,
    /// 已自動下載暫存的版本（home/updates/ 下，套用時優先用暫存檔）
    pub downloaded_version: String,
    pub downloaded_at: i64,
    /// 最近一次套用並經新版啟動確認的版本
    pub last_applied_version: String,
}


pub(crate) fn valid_update_mode(mode: &str) -> bool {
    ["notify", "download", "auto"].contains(&mode)
}


impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            // v0.23.1 B5：預設關——公司離線環境不非預期外連 GitHub；
            // 使用者可在 設定＞一般 開啟每日自動檢查（既有 update.json
            // 明確 enabled 值照舊保留，不被預設覆蓋）
            enabled: false,
            repo: DEFAULT_UPDATE_REPO.into(),
            api_base: "https://api.github.com".into(),
            last_check_ms: 0,
            last_latest: String::new(),
            last_error: String::new(),
            mode: "notify".into(),
            downloaded_version: String::new(),
            downloaded_at: 0,
            last_applied_version: String::new(),
        }
    }
}


pub fn load_update_settings(home: &Path) -> UpdateSettings {
    let mut s = UpdateSettings::default();
    if let Some(text) = util::cached_file_text(&home.join("update.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(b) = v["enabled"].as_bool() { s.enabled = b; }
            if let Some(r) = v["repo"].as_str() { if !r.trim().is_empty() { s.repo = r.trim().into(); } }
            if let Some(a) = v["apiBase"].as_str() { if !a.trim().is_empty() { s.api_base = a.trim().trim_end_matches('/').into(); } }
            s.last_check_ms = v["lastCheckMs"].as_i64().unwrap_or(0);
            s.last_latest = v["lastLatest"].as_str().unwrap_or("").into();
            s.last_error = v["lastError"].as_str().unwrap_or("").into();
            if let Some(m) = v["mode"].as_str() {
                if valid_update_mode(m) { s.mode = m.into(); }
            }
            s.downloaded_version = v["downloadedVersion"].as_str().unwrap_or("").into();
            s.downloaded_at = v["downloadedAt"].as_i64().unwrap_or(0);
            s.last_applied_version = v["lastAppliedVersion"].as_str().unwrap_or("").into();
        }
    }
    // 環境變數覆寫（公司內網鏡像/測試用；不寫回檔案）
    if let Ok(r) = effects::env_var("MEOWSE_UPDATE_REPO") {
        if !r.trim().is_empty() { s.repo = r.trim().into(); }
    }
    if let Ok(a) = effects::env_var("MEOWSE_UPDATE_API") {
        if !a.trim().is_empty() { s.api_base = a.trim().trim_end_matches('/').into(); }
    }
    s
}


pub(crate) fn save_update_settings(home: &Path, s: &UpdateSettings) -> Result<(), String> {
    let v = json!({"enabled": s.enabled, "repo": s.repo, "apiBase": s.api_base,
        "lastCheckMs": s.last_check_ms, "lastLatest": s.last_latest,
        "lastError": s.last_error, "mode": s.mode,
        "downloadedVersion": s.downloaded_version, "downloadedAt": s.downloaded_at,
        "lastAppliedVersion": s.last_applied_version});
    util::atomic_write(&home.join("update.json"),
        serde_json::to_string_pretty(&v).unwrap().as_bytes())
        .map_err(|e| e.to_string())
}


/// 版本比較：回 -1/0/1（a<b / a==b / a>b）。容忍 v 前綴與 -suffix。
pub fn compare_versions(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> Vec<u64> {
        s.trim().trim_start_matches('v')
            .split('-').next().unwrap_or("")
            .split('.')
            .map(|p| p.chars().take_while(|c| c.is_ascii_digit())
                .collect::<String>().parse::<u64>().unwrap_or(0))
            .collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    0
}


/// 本平台 release asset 檔名（與 dist/ 命名一致）。
pub fn platform_asset_name() -> &'static str {
    if cfg!(windows) {
        "meowse-windows-x86_64.exe"
    } else {
        "meowse-linux-x86_64"
    }
}


/// 二進位 HTTP(S) GET（更新下載用）：http 直連、https 走 OS TLS
/// （mcp::connect_tls，系統 CA + MEOWSE_CA_FILE）。跟 redirect 最多 5 次
/// （GitHub asset 下載會 redirect 到 CDN）。上限 64MB。
/// 回 (status, body bytes)。離線/DNS/TLS 失敗誠實報錯（公司離線明示）。
pub fn http_get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    http_get_bytes_inner(url, 5)
}


fn http_get_bytes_inner(url: &str, redirects_left: u8) -> Result<(u16, Vec<u8>), String> {
    use std::net::ToSocketAddrs;
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支援 http/https URL：{}", url));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }))
        }
        _ => (authority.to_string(), if https { 443 } else { 80 }),
    };
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS 解析 {} 失敗：{}（離線或內網無此主機時更新不可用）", host, e))?
        .next()
        .ok_or_else(|| format!("DNS 解析 {} 無結果（離線時更新不可用）", host))?;
    let tcp = effects::tcp_connect_timeout(&addr, Duration::from_secs(10))
        .map_err(|e| format!("連線 {}:{} 失敗：{}（公司離線/防火牆擋外網時更新不可用，請手動 sync 新版）", host, port, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(60))).ok();
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Meowse/{} (local assistant)\r\n\
Accept: application/vnd.github+json, application/octet-stream, */*\r\n\
Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
        path,
        authority,
        env!("CARGO_PKG_VERSION")
    );
    let raw = if https {
        let ca_file = effects::env_var("MEOWSE_CA_FILE").ok()
            .filter(|v| !v.trim().is_empty()).map(PathBuf::from);
        let mut stream = crate::mcp::connect_tls(tcp, &crate::mcp::TlsOptions {
            host: host.clone(),
            ca_file,
            insecure_skip_verify: false, client_cert: None, revocation_check: false,
        })
        .map_err(|e| format!("TLS 連線 {} 失敗：{}（{}）", host, e.message, e.hint))?;
        stream.write_all(req.as_bytes()).map_err(|e| format!("送出請求失敗：{}", e))?;
        read_all_capped(&mut stream)?
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes()).map_err(|e| format!("送出請求失敗：{}", e))?;
        read_all_capped(&mut stream)?
    };
    parse_http_bytes(url, authority, https, &raw, redirects_left)
}


fn read_all_capped<S: Read>(stream: &mut S) -> Result<Vec<u8>, String> {
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > 64 * 1024 * 1024 {
                    return Err("回應超過 64MB 上限，已中止".into());
                }
            }
            Err(e) => return Err(format!("讀取回應失敗：{}", e)),
        }
    }
    Ok(raw)
}


fn parse_http_bytes(
    url: &str,
    authority: &str,
    https: bool,
    raw: &[u8],
    redirects_left: u8,
) -> Result<(u16, Vec<u8>), String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")
        .ok_or("HTTP 回應格式不完整（無 header 結尾）")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();
    let status: u16 = head.split_whitespace().nth(1)
        .and_then(|s| s.parse().ok()).unwrap_or(0);
    let header = |name: &str| -> String {
        head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case(name) {
                Some(v.trim().to_string())
            } else {
                None
            }
        }).unwrap_or_default()
    };
    if [301, 302, 303, 307, 308].contains(&status) {
        let loc = header("location");
        if loc.is_empty() {
            return Err(format!("HTTP {} redirect 無 Location", status));
        }
        if redirects_left == 0 {
            return Err("redirect 次數過多".into());
        }
        let next = if loc.starts_with("http://") || loc.starts_with("https://") {
            loc
        } else if let Some(p) = loc.strip_prefix('/') {
            format!("{}://{}/{}", if https { "https" } else { "http" }, authority, p)
        } else {
            format!("{}://{}/{}", if https { "https" } else { "http" }, authority, loc)
        };
        return http_get_bytes_inner(&next, redirects_left - 1);
    }
    if header("transfer-encoding").to_lowercase().contains("chunked") {
        body = decode_chunked_bytes(&body);
    }
    if status >= 400 {
        let snippet: String = String::from_utf8_lossy(&body).chars().take(300).collect();
        return Err(format!("HTTP {} 抓取 {} 失敗：{}", status, url, snippet));
    }
    Ok((status, body))
}


fn decode_chunked_bytes(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let Some(nl) = data[pos..].windows(2).position(|w| w == b"\r\n") else { break };
        let size_str = String::from_utf8_lossy(&data[pos..pos + nl]).to_string();
        let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or(""), 16)
            .unwrap_or(0);
        pos += nl + 2;
        if size == 0 {
            break;
        }
        let end = (pos + size).min(data.len());
        out.extend_from_slice(&data[pos..end]);
        pos = end + 2;
    }
    out
}


/// 查 GitHub 最新 release：回 {current, latest, updateAvailable, assetName,
/// assetUrl, assetSize, checksumsUrl, htmlUrl, publishedAt, notes}。
/// asset 依本平台檔名挑；SHA256SUMS.txt 一併找（校驗用，找不到誠實標示）。
pub fn check_update(settings: &UpdateSettings, current: &str) -> Result<Value, String> {
    if !settings.enabled {
        return Err("版本檢查已關閉（設定＞一般 可開啟）".into());
    }
    let url = format!("{}/repos/{}/releases/latest", settings.api_base, settings.repo);
    let (_status, body) = http_get_bytes(&url)?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("GitHub release 回應不是 JSON：{}", e))?;
    parse_release(&v, current)
}


fn parse_release(v: &Value, current: &str) -> Result<Value, String> {
    let tag = v["tag_name"].as_str().unwrap_or("").trim().to_string();
    if tag.is_empty() {
        return Err("release 回應缺 tag_name".into());
    }
    let latest = tag.trim_start_matches('v').to_string();
    let asset_name = platform_asset_name();
    let mut asset_url = String::new();
    let mut asset_size = 0i64;
    let mut checksums_url = String::new();
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            let name = a["name"].as_str().unwrap_or("");
            if name == asset_name {
                asset_url = a["browser_download_url"].as_str().unwrap_or("").into();
                asset_size = a["size"].as_i64().unwrap_or(0);
            }
            if name == "SHA256SUMS.txt" {
                checksums_url = a["browser_download_url"].as_str().unwrap_or("").into();
            }
        }
    }
    Ok(json!({
        "current": current,
        "latest": latest,
        "tag": tag,
        "updateAvailable": compare_versions(current, &latest) < 0,
        "assetName": asset_name,
        "assetUrl": asset_url,
        "assetSize": asset_size,
        "checksumsUrl": checksums_url,
        "htmlUrl": v["html_url"].as_str().unwrap_or(""),
        "publishedAt": v["published_at"].as_str().unwrap_or(""),
        "notes": v["body"].as_str().unwrap_or("").chars().take(2000).collect::<String>(),
    }))
}


/// 從 SHA256SUMS.txt 內容找某檔的 sha256（格式：<hex>  <檔名>，容忍 * 前綴）。
pub fn checksum_for(sums_text: &str, file_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hex), Some(name)) = (parts.next(), parts.next()) else { continue };
        let name = name.trim_start_matches('*');
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if base == file_name && hex.len() == 64
            && hex.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hex.to_lowercase());
        }
    }
    None
}
