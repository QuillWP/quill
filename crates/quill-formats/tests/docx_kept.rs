//! Charts, SmartArt, shapes and pictures Quill cannot show, kept from a
//! .docx and given back when it is saved.

use quill_core::{Document, KeptKind, Picture};
use quill_formats::docx::read::read_reported;
use quill_formats::docx::{read, write};
use quill_formats::{native, report, zip};

const HEAD: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" mc:Ignorable="wp14 w14" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;

const CHART: &str = r#"<w:drawing><wp:inline wp14:anchorId="1A"><wp:extent cx="1270000" cy="635000"/><wp:docPr id="1" name="Chart 1" descr="Sales"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId9"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#;

const TYPES: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="xlsx" ContentType="application/x-sheet"/><Default Extension="emf" ContentType="image/x-emf"/><Override PartName="/word/charts/chart1.xml" ContentType="application/x-chart"/></Types>"#;

const RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://x/chart" Target="charts/chart1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/a.emf"/><Relationship Id="rId4" Type="http://x/hyperlink" Target="https://example.com/?a=1&amp;b=2" TargetMode="External"/></Relationships>"#;

const CHART_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://x/package" Target="../embeddings/book.xlsx"/></Relationships>"#;

/// A .docx whose text is `body`, with a chart and its workbook and an EMF
/// picture beside it.
fn package(start: &str, body: &str) -> Vec<u8> {
    let text = format!("{start}<w:document {HEAD}><w:body>{body}</w:body></w:document>");
    let mut z = zip::Writer::new(0);
    z.add("[Content_Types].xml", TYPES.as_bytes());
    z.add("word/document.xml", text.as_bytes());
    z.add("word/_rels/document.xml.rels", RELS.as_bytes());
    z.add("word/charts/chart1.xml", b"<chart>data</chart>");
    z.add("word/charts/_rels/chart1.xml.rels", CHART_RELS.as_bytes());
    z.add("word/embeddings/book.xlsx", b"workbook");
    z.add("word/media/a.emf", b"metafile");
    z.finish()
}

fn in_text(object: &str) -> String {
    format!("<w:p><w:r><w:t>a</w:t>{object}<w:t>b</w:t></w:r></w:p>")
}

fn part(file: &[u8], name: &str) -> String {
    let z = zip::Archive::open(file).unwrap();
    let bytes = z.read(name).unwrap().unwrap_or_else(|| panic!("no {name}"));
    String::from_utf8(bytes).unwrap()
}

fn only_picture(doc: &Document) -> &Picture {
    assert_eq!(doc.objects.len(), 1);
    doc.picture(1).unwrap()
}

#[test]
fn a_chart_comes_back_with_its_files() {
    let (doc, report) = read_reported(&package("", &in_text(CHART))).unwrap();
    assert_eq!(report.notes(), [report::KEPT]);
    assert_eq!(doc.main.paras[0].text, "a\u{FFFC}b");
    let pic = only_picture(&doc);
    assert_eq!(
        (pic.size, pic.description.as_str()),
        ((2000, 1000), "Sales")
    );
    let kept = pic.kept.as_ref().unwrap();
    assert_eq!((kept.kind, kept.floating), (KeptKind::Chart, false));

    let saved = write(&doc, 0);
    let text = part(&saved, "word/document.xml");
    assert!(text.contains(r#"wp14:anchorId="1A""#) && text.contains(r#"mc:Ignorable="wp14""#));
    assert!(text.contains(r#"r:id="rIdKept1x0""#));
    let rels = part(&saved, "word/_rels/document.xml.rels");
    assert!(rels.contains(r#"Id="rIdKept1x0" Type="http://x/chart" Target="kept/object1-1.xml""#));
    assert_eq!(
        part(&saved, "word/kept/object1-1.xml"),
        "<chart>data</chart>"
    );
    let inner = part(&saved, "word/kept/_rels/object1-1.xml.rels");
    assert!(inner.contains(r#"Id="rId1" Type="http://x/package" Target="object1-2.xlsx""#));
    assert_eq!(part(&saved, "word/kept/object1-2.xlsx"), "workbook");
    let types = part(&saved, "[Content_Types].xml");
    assert!(
        types.contains(r#"PartName="/word/kept/object1-1.xml" ContentType="application/x-chart""#)
    );
    assert!(types.contains(r#"object1-2.xlsx" ContentType="application/x-sheet""#));

    // And the saved file reads as the same object.
    let again = read(&saved).unwrap();
    assert_eq!(only_picture(&again), pic);
    assert_eq!(write(&again, 0), saved);
}

#[test]
fn a_qwp_file_holds_a_kept_object() {
    let doc = read(&package("", &in_text(CHART))).unwrap();
    let again = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(only_picture(&again), only_picture(&doc));
    assert_eq!(write(&again, 0), write(&doc, 0));
}

#[test]
fn an_object_is_found_after_a_byte_order_mark() {
    let doc = read(&package("\u{FEFF}<?xml version=\"1.0\"?>", &in_text(CHART))).unwrap();
    assert!(only_picture(&doc).kept.is_some());
}

#[test]
fn a_picture_in_another_format_and_its_link_are_kept() {
    let emf = r#"<w:drawing><wp:inline><wp:extent cx="635000" cy="635000"/><wp:docPr id="1" name="p"><a:hlinkClick r:id="rId4"/></wp:docPr><a:blip r:embed="rId3"/></wp:inline></w:drawing>"#;
    let doc = read(&package("", &in_text(&format!("{emf}{emf}")))).unwrap();
    // Two places, each with its own copy of the same text.
    let saved = write(&doc, 0);
    let rels = part(&saved, "word/_rels/document.xml.rels");
    assert!(rels.contains(r#"Target="https://example.com/?a=1&amp;b=2" TargetMode="External""#));
    assert_eq!(part(&saved, "word/kept/object1-1.emf"), "metafile");
    let again = read(&saved).unwrap();
    let kept = again.picture(1).unwrap().kept.as_ref().unwrap();
    assert_eq!(kept.kind, KeptKind::Picture);
}

#[test]
fn a_shape_over_the_text_takes_no_room_and_leaves_other_formats() {
    let line = r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor behindDoc="0"><wp:extent cx="6350000" cy="0"/><wp:wrapNone/><wps:wsp><wps:bodyPr/></wps:wsp></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:line from="0,0"/></w:pict></mc:Fallback></mc:AlternateContent>"#;
    let doc = read(&package("", &in_text(line))).unwrap();
    let pic = only_picture(&doc);
    assert!(pic.is_floating_mark() && pic.size.0 <= 200);
    use quill_formats::{Format, save_warning::save_format_warning};
    for format in [Format::Rtf, Format::Odt, Format::Html] {
        let warning = save_format_warning(&doc, format, true).unwrap();
        assert!(warning.contains("labeled boxes"), "{warning}");
    }
    assert!(save_format_warning(&doc, Format::Docx, true).is_none());
    // The namespace only an attribute's value names is declared too.
    assert!(pic.kept.as_ref().unwrap().xml.contains("xmlns:wps="));
    assert!(part(&write(&doc, 0), "word/document.xml").contains("<mc:Fallback><w:pict><v:line"));
    let html = String::from_utf8(quill_formats::html::write(&doc)).unwrap();
    assert!(!html.contains("<img"));
    let rtf = String::from_utf8_lossy(&quill_formats::rtf::write(&doc)).into_owned();
    assert!(!rtf.contains("\\pict") && !rtf.contains("65532"));
}

#[test]
fn a_vml_line_brings_the_shape_type_it_uses() {
    let kind = r##"<v:shapetype id="_x0000_t99" path="m"><v:stroke/></v:shapetype>"##;
    let first = format!(
        r##"<w:pict>{kind}<v:shape type="#_x0000_t99" style="width:9pt;height:9pt"/></w:pict>"##
    );
    let second =
        r##"<w:pict><v:shape type="#_x0000_t99" style="width:18pt;height:9pt"/></w:pict>"##;
    let doc = read(&package("", &in_text(&format!("{first}{second}")))).unwrap();
    let xml = &doc.picture(2).unwrap().kept.as_ref().unwrap().xml;
    assert_eq!(xml.matches("<v:shapetype ").count(), 1);
    assert_eq!(doc.picture(2).unwrap().size, (360, 180));
}

#[test]
fn text_in_a_shape_is_still_read_and_a_broken_object_left_out() {
    let boxed = r#"<w:pict><v:shape style="width:90pt;height:9pt"><v:textbox><w:txbxContent><w:p><w:r><w:t>words</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict>"#;
    let (doc, report) = read_reported(&package("", &in_text(boxed))).unwrap();
    assert!(doc.objects.is_empty() && report.notes() == [report::TEXT_BOXES]);
    assert!(doc.main.paras.iter().any(|p| p.text == "words"));

    // Nothing can be written back for a relationship that is not there.
    let lost = CHART.replace("rId9", "rId77");
    let (doc, report) = read_reported(&package("", &in_text(&lost))).unwrap();
    assert!(doc.objects.is_empty() && report.notes() == [report::OBJECTS]);
}

#[test]
fn each_copy_of_a_chart_has_files_of_its_own() {
    // Word does not open a file in which two charts share one.
    let emf = CHART.replace("<c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId9\"/>",
        "<a:blip r:embed=\"rId3\"/>");
    let body = in_text(CHART) + &in_text(&emf);
    let mut doc = read(&package("", &body)).unwrap();
    let once = doc.size();
    let paras = doc.main.paras.clone();
    doc.main.paras.splice(0..0, paras.clone());
    doc.headers[0].paras.splice(0..0, paras);
    let file = write(&doc, 0);
    let z = zip::Archive::open(&file).unwrap();
    let charts: Vec<_> = z
        .names()
        .filter(|n| n.starts_with("word/kept/object1"))
        .collect();
    // A chart and its workbook three times, and one picture for all.
    assert_eq!(charts.len(), 6, "{charts:?}");
    assert_eq!(z.names().filter(|n| n.ends_with(".emf")).count(), 1);
    let text = part(&file, "word/document.xml");
    let rels = part(&file, "word/_rels/document.xml.rels");
    for id in ["rIdKept1x0", "rIdKept1c1x0"] {
        assert_eq!(text.matches(&format!("r:id=\"{id}\"")).count(), 1, "{id}");
        assert_eq!(rels.matches(&format!("Id=\"{id}\"")).count(), 1, "{id}");
    }
    // What the limits count is what the file holds when it is read again.
    let back = read(&file).unwrap();
    assert_eq!(back.main.paras.len(), doc.main.paras.len());
    let (now, then) = (doc.size(), back.size());
    assert!(now.pictures > once.pictures);
    assert!(now.pictures >= then.pictures, "{now:?} {then:?}");
    assert!(now.picture_bytes >= then.picture_bytes, "{now:?} {then:?}");
}
