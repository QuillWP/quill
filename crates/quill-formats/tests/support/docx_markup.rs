//! Word to Quill and back: WordprocessingML put together from the pieces
//! Word and other programs write, in any order and nesting, read by Quill
//! and saved again. Shared by libFuzzer and the test suite.
//!
//! The plain `docx` target changes bytes of a compressed file, so most of
//! what it makes stops at the ZIP or the XML parser. Everything here is
//! well-formed, so all of it reaches the reader.

use quill_core::Document;

use super::round_trip::{self, common};

/// The fuzz input, read a byte at a time; zeros once it runs out.
struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> u8 {
        let Some((&b, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        b
    }

    /// True about once in `n`; never once the input has run out.
    fn one_in(&mut self, n: u8) -> bool {
        self.byte() % n == 1
    }

    fn pick<'t>(&mut self, from: &[&'t str]) -> &'t str {
        from[usize::from(self.byte()) % from.len()]
    }
}

/// Run settings, as they stand inside `w:rPr`.
const RUN_PROPS: [&str; 54] = [
    r#"<w:lang w:val="fr-FR" w:eastAsia="ja-JP" w:bidi="ar-SA"/>"#,
    r#"<w:lang w:val="en-GB"/>"#,
    r#"<w:bCs/>"#,
    r#"<w:iCs w:val="0"/>"#,
    r#"<w:szCs w:val="28"/>"#,
    r#"<w:kern w:val="28"/>"#,
    r#"<w:kern w:val="0"/>"#,
    r#"<w:noProof/>"#,
    r#"<w:u w:val="wave" w:color="00FF00"/>"#,
    r#"<w:shd w:val="diagStripe" w:color="FF0000" w:fill="FFFF00"/>"#,
    r#"<w:bdr w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:w w:val="150"/>"#,
    r#"<w:emboss/>"#,
    r#"<w:cs/>"#,
    r#"<w:em w:val="dot"/>"#,
    r#"<w:rFonts w:cs="Arial"/>"#,
    r#"<w14:ligatures w14:val="standardContextual"/>"#,
    r#"<w14:shadow w14:blurRad="50800" w14:dist="38100"><w14:srgbClr w14:val="000000"><w14:alpha w14:val="60000"/></w14:srgbClr></w14:shadow>"#,
    r#"<w:b/>"#,
    r#"<w:b w:val="0"/>"#,
    r#"<w:i/>"#,
    r#"<w:i w:val="false"/>"#,
    r#"<w:caps/>"#,
    r#"<w:smallCaps/>"#,
    r#"<w:strike/>"#,
    r#"<w:dstrike/>"#,
    r#"<w:vanish/>"#,
    r#"<w:u w:val="single"/>"#,
    r#"<w:u w:val="none"/>"#,
    r#"<w:u w:val="wavyDouble"/>"#,
    r#"<w:u w:val="words"/>"#,
    r#"<w:color w:val="FF0000"/>"#,
    r#"<w:color w:val="auto"/>"#,
    r#"<w:color w:val="112233" w:themeColor="accent1"/>"#,
    r#"<w:sz w:val="24"/>"#,
    r#"<w:sz w:val="1"/>"#,
    r#"<w:sz w:val="9999"/>"#,
    r#"<w:sz w:val="21.5"/>"#,
    r#"<w:spacing w:val="-10"/>"#,
    r#"<w:spacing w:val="40000"/>"#,
    r#"<w:position w:val="7"/>"#,
    r#"<w:position w:val="-9000"/>"#,
    r#"<w:vertAlign w:val="superscript"/>"#,
    r#"<w:vertAlign w:val="subscript"/>"#,
    r#"<w:vertAlign w:val="baseline"/>"#,
    r#"<w:rFonts w:ascii="Courier New" w:hAnsi="Arial"/>"#,
    r#"<w:rFonts w:asciiTheme="minorHAnsi" w:eastAsia="MS Mincho"/>"#,
    r#"<w:rFonts w:ascii="Symbol" w:hAnsi="Symbol" w:hint="eastAsia"/>"#,
    r#"<w:highlight w:val="yellow"/>"#,
    r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>"#,
    r#"<w:rStyle w:val="Strong"/>"#,
    r#"<w:rStyle w:val="Emphasis"/>"#,
    r#"<w:rStyle w:val="Missing"/>"#,
    r#"<w:rtl/>"#,
];

/// Paragraph settings, as they stand inside `w:pPr`.
const PARA_PROPS: [&str; 58] = [
    r#"<w:pStyle w:val="Heading1"/>"#,
    r#"<w:pStyle w:val="ListOne"/>"#,
    r#"<w:pStyle w:val="Boxed"/>"#,
    r#"<w:pStyle w:val="Missing"/>"#,
    r#"<w:pStyle w:val="TOC1"/>"#,
    r#"<w:pStyle w:val="Index1"/>"#,
    r#"<w:pStyle w:val="Bibliography"/>"#,
    r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#,
    r#"<w:numPr><w:ilvl w:val="2"/><w:numId w:val="2"/></w:numPr>"#,
    r#"<w:numPr><w:ilvl w:val="11"/><w:numId w:val="1"/></w:numPr>"#,
    r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr>"#,
    r#"<w:numPr><w:numId w:val="77"/></w:numPr>"#,
    r#"<w:numPr><w:ilvl w:val="1"/></w:numPr>"#,
    r#"<w:ind w:left="720" w:hanging="360"/>"#,
    r#"<w:ind w:start="100" w:end="-50" w:firstLine="20"/>"#,
    r#"<w:ind w:leftChars="100" w:firstLineChars="200" w:left="5"/>"#,
    r#"<w:ind w:left="999999" w:right="-999999"/>"#,
    r#"<w:ind w:left="0"/>"#,
    r#"<w:spacing w:before="120" w:after="0"/>"#,
    r#"<w:spacing w:beforeAutospacing="1" w:afterAutospacing="1" w:before="7"/>"#,
    r#"<w:spacing w:line="360" w:lineRule="auto"/>"#,
    r#"<w:spacing w:line="-200" w:lineRule="exact"/>"#,
    r#"<w:spacing w:line="0" w:lineRule="exact"/>"#,
    r#"<w:spacing w:line="1" w:lineRule="auto"/>"#,
    r#"<w:spacing w:line="300" w:lineRule="atLeast"/>"#,
    r#"<w:spacing w:beforeLines="100" w:afterLines="50"/>"#,
    r#"<w:contextualSpacing/>"#,
    r#"<w:jc w:val="center"/>"#,
    r#"<w:jc w:val="both"/>"#,
    r#"<w:jc w:val="end"/>"#,
    r#"<w:tabs><w:tab w:val="left" w:pos="720"/><w:tab w:val="clear" w:pos="1440"/></w:tabs>"#,
    r#"<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/><w:tab w:val="num" w:pos="300"/></w:tabs>"#,
    r#"<w:tabs><w:tab w:val="clear" w:pos="720"/><w:tab w:val="bar" w:pos="720"/></w:tabs>"#,
    r#"<w:keepNext/>"#,
    r#"<w:keepLines w:val="0"/>"#,
    r#"<w:pageBreakBefore/>"#,
    r#"<w:widowControl w:val="0"/>"#,
    r#"<w:suppressLineNumbers/>"#,
    r#"<w:outlineLvl w:val="2"/>"#,
    r#"<w:bidi/>"#,
    r#"<w:suppressAutoHyphens/>"#,
    r#"<w:kinsoku w:val="0"/>"#,
    r#"<w:autoSpaceDE w:val="0"/>"#,
    r#"<w:adjustRightInd w:val="0"/>"#,
    r#"<w:snapToGrid w:val="0"/>"#,
    r#"<w:mirrorIndents/>"#,
    r#"<w:textAlignment w:val="center"/>"#,
    r#"<w:jc w:val="distribute"/>"#,
    r#"<w:outlineLvl w:val="9"/>"#,
    r#"<w:shd w:val="horzStripe" w:color="auto" w:fill="CCFFCC"/>"#,
    r#"<w:shd w:val="pct25" w:color="FF0000" w:fill="auto"/>"#,
    r#"<w:shd w:val="clear" w:fill="nil"/>"#,
    r#"<w:pBdr><w:top w:val="single" w:sz="4" w:space="1" w:color="auto"/><w:between w:val="wave" w:sz="6" w:space="40"/></w:pBdr>"#,
    r#"<w:pBdr><w:left w:val="thick" w:sz="200" w:shadow="1"/><w:bottom w:val="nil"/><w:bar w:val="single"/></w:pBdr>"#,
    r#"<w:pBdr><w:top w:val="single" w:sz="2"/><w:right w:val="triple" w:sz="0" w:space="-3"/></w:pBdr>"#,
    r#"<w:framePr w:w="2000" w:hSpace="180" w:wrap="around" w:vAnchor="text" w:hAnchor="page" w:x="1000" w:y="1"/>"#,
    r#"<w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#,
    r#"<w:framePr w:h="0" w:yAlign="inline" w:xAlign="outside" w:x="5" w:y="0"/>"#,
];

/// What a run may hold besides words.
const IN_RUN: [&str; 25] = [
    r#"<w:tab/>"#,
    r#"<w:br/>"#,
    r#"<w:br w:type="page"/>"#,
    r#"<w:br w:type="column"/>"#,
    r#"<w:br w:type="textWrapping" w:clear="all"/>"#,
    r#"<w:cr/>"#,
    r#"<w:noBreakHyphen/>"#,
    r#"<w:softHyphen/>"#,
    r#"<w:sym w:font="Symbol" w:char="F0B7"/>"#,
    r#"<w:sym w:font="Wingdings" w:char="0041"/>"#,
    r#"<w:sym w:char="ZZ"/>"#,
    r#"<w:pgNum/>"#,
    r#"<w:ptab w:relativeTo="margin" w:alignment="right" w:leader="none"/>"#,
    r#"<w:lastRenderedPageBreak/>"#,
    r#"<w:footnoteReference w:id="1"/>"#,
    r#"<w:footnoteReference w:id="2" w:customMarkFollows="1"/><w:t>*</w:t>"#,
    r#"<w:footnoteReference w:id="99"/>"#,
    r#"<w:endnoteReference w:id="1"/>"#,
    r#"<w:commentReference w:id="1"/>"#,
    r#"<w:commentReference w:id="2"/>"#,
    r#"<w:commentReference w:id="98"/>"#,
    r#"<w:drawing><wp:inline><wp:extent cx="127000" cy="0"/><wp:docPr id="1" name="p" descr="a &lt; b" title="t"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdPng"/><a:srcRect l="10000" r="-5"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
    r#"<w:drawing><wp:anchor behindDoc="1"><wp:positionH relativeFrom="page"><wp:posOffset>100000</wp:posOffset></wp:positionH><wp:extent cx="1270000" cy="1270000"/><wp:wrapNone/><wp:docPr id="2" name="p"><a:hlinkClick r:id="rIdLink"/></wp:docPr><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdPng"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
    r#"<w:pict><v:shape style="width:20pt;height:10pt"><v:imagedata r:id="rIdPng"/></v:shape></w:pict>"#,
    r#"<w:pict><v:shape style="width:20pt;height:10pt"><v:textbox><w:txbxContent><w:p><w:r><w:t>box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict>"#,
];

const WORDS: [&str; 14] = [
    "word ",
    " spaced  out ",
    "a &lt; b &amp; c",
    "&quot;q&quot;",
    "é 漢字 𝄞",
    "\u{200B}",
    "",
    "1",
    ";",
    "line\nend",
    "\u{AD}\u{A0}",
    ".quill-field.end;",
    "\u{E004}",
    "]]&gt;",
];

/// Field instructions, whole, cut short and with arguments in odd places.
const FIELDS: [&str; 32] = [
    " PAGE ",
    " NUMPAGES \\* MERGEFORMAT ",
    "PAGE",
    " page \\* roman ",
    " DATE \\@ &quot;d MMMM yyyy&quot; ",
    " TIME ",
    " HYPERLINK &quot;https://example.com/a&quot; ",
    " HYPERLINK \\l &quot;place&quot; ",
    " HYPERLINK &quot;https://example.com&quot; \\l &quot;b&quot; \\t &quot;_blank&quot; ",
    " HYPERLINK ",
    " HYPERLINK &quot;unclosed ",
    " TOC \\o &quot;1-3&quot; \\h \\z \\u ",
    " TOC \\f ",
    " TOC \\o &quot;1-3&quot; ",
    " INDEX ",
    " INDEX \\c &quot;2&quot; ",
    " BIBLIOGRAPHY ",
    " CITATION Tag1 \\l 1033 ",
    " CITATION Tag1 \\p 12 \\m Tag2 ",
    " XE &quot;Entry:Sub&quot; ",
    " XE &quot;a \\&quot;b\\&quot;&quot; \\b ",
    " TC &quot;Heading&quot; \\f C \\l &quot;2&quot; ",
    " SEQ Figure \\* ARABIC ",
    " REF _Ref1 \\h ",
    " FORMTEXT ",
    " FORMCHECKBOX ",
    " IF 1 = 1 &quot;yes&quot; &quot;no&quot; ",
    " = 1 + 2 ",
    " EQ \\f(1,2) ",
    " MACROBUTTON Name Click here ",
    " ADDIN ZOTERO_ITEM CSL_CITATION {&quot;citationID&quot;:&quot;a&quot;} ",
    "",
];

const ROW_PROPS: [&str; 11] = [
    r#"<w:hidden/>"#,
    r#"<w:cantSplit/>"#,
    r#"<w:tblHeader/>"#,
    r#"<w:trHeight w:val="500" w:hRule="exact"/>"#,
    r#"<w:trHeight w:val="0"/>"#,
    r#"<w:trHeight w:val="99999"/>"#,
    r#"<w:jc w:val="right"/>"#,
    r#"<w:gridBefore w:val="1"/><w:wBefore w:w="700" w:type="dxa"/>"#,
    r#"<w:gridAfter w:val="3"/>"#,
    r#"<w:hidden/>"#,
    r#"<w:tblCellSpacing w:w="30" w:type="dxa"/>"#,
];

const CELL_PROPS: [&str; 24] = [
    r#"<w:tcW w:w="2000" w:type="dxa"/>"#,
    r#"<w:tcW w:w="0" w:type="auto"/>"#,
    r#"<w:tcW w:w="2500" w:type="pct"/>"#,
    r#"<w:gridSpan w:val="2"/>"#,
    r#"<w:gridSpan w:val="60"/>"#,
    r#"<w:hMerge w:val="restart"/>"#,
    r#"<w:hMerge/>"#,
    r#"<w:vMerge w:val="restart"/>"#,
    r#"<w:vMerge/>"#,
    r#"<w:vMerge w:val="continue"/>"#,
    r#"<w:tcBorders><w:top w:val="single" w:sz="8" w:color="FF0000"/><w:tl2br w:val="dashed" w:sz="4"/></w:tcBorders>"#,
    r#"<w:tcBorders><w:start w:val="nil"/><w:end w:val="double" w:sz="4" w:space="0"/></w:tcBorders>"#,
    r#"<w:shd w:val="clear" w:color="auto" w:fill="D9D9D9"/>"#,
    r#"<w:shd w:val="solid" w:color="000000"/>"#,
    r#"<w:vAlign w:val="center"/>"#,
    r#"<w:vAlign w:val="both"/>"#,
    r#"<w:hideMark/>"#,
    r#"<w:tcMar><w:top w:w="50" w:type="dxa"/><w:start w:w="0" w:type="dxa"/></w:tcMar>"#,
    r#"<w:textDirection w:val="btLr"/>"#,
    r#"<w:cnfStyle w:val="100000000000"/>"#,
    r#"<w:noWrap/>"#,
    r#"<w:tcFitText/>"#,
    r#"<w:shd w:val="pct10" w:color="auto" w:fill="FFFFFF"/>"#,
    r#"<w:textDirection w:val="tbRl"/>"#,
];

const TABLE_PROPS: [&str; 18] = [
    r#"<w:tblStyle w:val="GridTable"/>"#,
    r#"<w:tblStyle w:val="Missing"/>"#,
    r#"<w:tblW w:w="5000" w:type="pct"/>"#,
    r#"<w:tblW w:w="8000" w:type="dxa"/>"#,
    r#"<w:tblW w:w="0" w:type="auto"/>"#,
    r#"<w:jc w:val="center"/>"#,
    r#"<w:tblInd w:w="-300" w:type="dxa"/>"#,
    r#"<w:tblCellSpacing w:w="40" w:type="dxa"/>"#,
    r#"<w:tblBorders><w:top w:val="single" w:sz="4"/><w:insideH w:val="dotted" w:sz="4"/><w:insideV w:val="single" w:sz="12"/></w:tblBorders>"#,
    r#"<w:tblLayout w:type="fixed"/>"#,
    r#"<w:tblCellMar><w:left w:w="10" w:type="dxa"/><w:right w:w="501" w:type="dxa"/></w:tblCellMar>"#,
    r#"<w:tblCellMar><w:top w:w="33" w:type="dxa"/><w:bottom w:w="-4" w:type="dxa"/></w:tblCellMar>"#,
    r#"<w:tblpPr w:leftFromText="180" w:vertAnchor="text" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="55"/>"#,
    r#"<w:tblpPr w:tblpX="0" w:tblpY="0"/>"#,
    r#"<w:tblOverlap w:val="never"/>"#,
    r#"<w:tblLook w:val="04A0" w:firstRow="1" w:noHBand="0"/>"#,
    r#"<w:bidiVisual/>"#,
    r#"<w:tblCaption w:val="Title"/><w:tblDescription w:val="Words"/>"#,
];

const SECTION_PROPS: [&str; 32] = [
    r#"<w:textDirection w:val="tbRl"/>"#,
    r#"<w:bidi/>"#,
    r#"<w:rtlGutter/>"#,
    r#"<w:noEndnote/>"#,
    r#"<w:formProt w:val="0"/>"#,
    r#"<w:paperSrc w:first="1" w:other="2"/>"#,
    r#"<w:cols w:num="2" w:sep="1" w:space="720"/>"#,
    r#"<w:pgNumType w:chapStyle="1" w:chapSep="colon"/>"#,
    r#"<w:headerReference w:type="default" r:id="rIdHeader"/>"#,
    r#"<w:headerReference w:type="first" r:id="rIdHeader"/>"#,
    r#"<w:footerReference w:type="even" r:id="rIdHeader"/>"#,
    r#"<w:footerReference w:type="default" r:id="rIdNone"/>"#,
    r#"<w:type w:val="continuous"/>"#,
    r#"<w:type w:val="oddPage"/>"#,
    r#"<w:pgSz w:w="11906" w:h="16838"/>"#,
    r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#,
    r#"<w:pgSz w:w="1" w:h="999999"/>"#,
    r#"<w:pgMar w:top="1000" w:right="900" w:bottom="800" w:left="700" w:header="600" w:footer="500" w:gutter="0"/>"#,
    r#"<w:pgMar w:top="-1000" w:right="9000" w:bottom="-1" w:left="9000" w:gutter="9000"/>"#,
    r#"<w:pgNumType w:start="0" w:fmt="lowerRoman"/>"#,
    r#"<w:pgNumType w:fmt="chicago"/>"#,
    r#"<w:cols w:num="3" w:space="300"/>"#,
    r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="100" w:space="50"/><w:col w:w="3000"/></w:cols>"#,
    r#"<w:cols w:num="0"/>"#,
    r#"<w:titlePg/>"#,
    r#"<w:lnNumType w:countBy="5" w:distance="0" w:restart="continuous"/>"#,
    r#"<w:lnNumType w:countBy="500" w:start="3"/>"#,
    r#"<w:pgBorders w:offsetFrom="page"><w:top w:val="single" w:sz="4" w:space="24" w:color="auto"/></w:pgBorders>"#,
    r#"<w:pgBorders><w:left w:val="nil"/></w:pgBorders>"#,
    r#"<w:footnotePr><w:pos w:val="beneathText"/><w:numRestart w:val="eachPage"/></w:footnotePr>"#,
    r#"<w:docGrid w:type="lines" w:linePitch="312"/>"#,
    r#"<w:vAlign w:val="center"/>"#,
];

/// Marks that stand between paragraphs or runs. They need not pair up.
const LOOSE: [&str; 9] = [
    r#"<w:bookmarkStart w:id="1" w:name="place"/>"#,
    r#"<w:bookmarkEnd w:id="1"/>"#,
    r#"<w:commentRangeStart w:id="1"/>"#,
    r#"<w:commentRangeEnd w:id="1"/>"#,
    r#"<w:commentRangeStart w:id="2"/>"#,
    r#"<w:commentRangeEnd w:id="2"/>"#,
    r#"<w:proofErr w:type="spellStart"/>"#,
    r#"<w:moveFromRangeStart w:id="7" w:author="A" w:name="m"/>"#,
    r#"<w:permStart w:id="3" w:edGrp="everyone"/>"#,
];

const AUTHOR: &str = r#"w:id="9" w:author="Ada" w:date="2026-12-27T09:00:00Z""#;

struct Markup<'a> {
    input: Input<'a>,
    out: String,
}

impl Markup<'_> {
    /// Up to `most` of `from`, inside `name`.
    fn props(&mut self, name: &str, from: &[&str], most: u8, more: &str) {
        let count = self.input.byte() % (most + 1);
        if count == 0 && more.is_empty() {
            return;
        }
        self.out.push_str(&format!("<w:{name}>"));
        for _ in 0..count {
            let one = self.input.pick(from);
            self.out.push_str(one);
        }
        self.out.push_str(more);
        self.out.push_str(&format!("</w:{name}>"));
    }

    fn run_props(&mut self) {
        let change = if self.input.one_in(10) {
            let old = self.input.pick(&RUN_PROPS);
            format!("<w:rPrChange {AUTHOR}><w:rPr>{old}</w:rPr></w:rPrChange>")
        } else {
            String::new()
        };
        self.props("rPr", &RUN_PROPS, 3, &change);
    }

    /// A run holding `what`.
    fn run_of(&mut self, what: &str) {
        self.out.push_str("<w:r>");
        if self.input.one_in(3) {
            self.run_props();
        }
        self.out.push_str(what);
        self.out.push_str("</w:r>");
    }

    fn run(&mut self) {
        let what = if self.input.one_in(4) {
            self.input.pick(&IN_RUN).to_string()
        } else {
            let words = self.input.pick(&WORDS);
            let tag = if self.input.one_in(8) { "delText" } else { "t" };
            let space = if self.input.one_in(4) {
                ""
            } else {
                r#" xml:space="preserve""#
            };
            format!("<w:{tag}{space}>{words}</w:{tag}>")
        };
        self.run_of(&what);
    }

    /// One part of a field, which may never be finished or have begun.
    fn field_part(&mut self) {
        let part = match self.input.byte() % 5 {
            0 => r#"<w:fldChar w:fldCharType="begin"/>"#.to_string(),
            1 => format!("<w:instrText>{}</w:instrText>", self.input.pick(&FIELDS)),
            2 => r#"<w:fldChar w:fldCharType="separate"/>"#.to_string(),
            3 => r#"<w:fldChar w:fldCharType="end"/>"#.to_string(),
            _ => r#"<w:fldChar w:fldCharType="begin" w:fldLock="1"/>"#.to_string(),
        };
        self.run_of(&part);
    }

    /// A whole field, whose instruction and result may hold others.
    fn field(&mut self, deep: u8) {
        let instruction = self.input.pick(&FIELDS);
        self.run_of(r#"<w:fldChar w:fldCharType="begin"/>"#);
        // Word splits an instruction over runs wherever it likes.
        let at = usize::from(self.input.byte() % 8);
        match instruction.split_at_checked(at) {
            Some((a, b)) if !a.contains('&') => {
                self.run_of(&format!("<w:instrText>{a}</w:instrText>"));
                if deep < 5 && self.input.one_in(8) {
                    self.field(deep + 1);
                }
                self.run_of(&format!("<w:instrText>{b}</w:instrText>"));
            }
            _ => self.run_of(&format!("<w:instrText>{instruction}</w:instrText>")),
        }
        if !self.input.one_in(6) {
            self.run_of(r#"<w:fldChar w:fldCharType="separate"/>"#);
            self.runs(deep + 1);
        }
        self.run_of(r#"<w:fldChar w:fldCharType="end"/>"#);
    }

    fn within(&mut self, open: &str, close: &str, deep: u8) {
        self.out.push_str(open);
        self.runs(deep + 1);
        self.out.push_str(close);
    }

    fn runs(&mut self, deep: u8) {
        let count = self.input.byte() % if deep > 5 { 2 } else { 5 };
        for _ in 0..count {
            match self.input.byte() % 20 {
                0 => self.field_part(),
                1 | 2 => self.field(deep),
                3 => {
                    let instr = self.input.pick(&FIELDS);
                    let open = format!(r#"<w:fldSimple w:instr="{instr}">"#);
                    self.within(&open, "</w:fldSimple>", deep);
                }
                4 => self.within(r#"<w:hyperlink r:id="rIdLink">"#, "</w:hyperlink>", deep),
                5 => self.within(
                    r#"<w:hyperlink w:anchor="place" w:tgtFrame="_blank" w:tooltip="t">"#,
                    "</w:hyperlink>",
                    deep,
                ),
                6 => self.within(&format!("<w:ins {AUTHOR}>"), "</w:ins>", deep),
                7 => self.within(&format!("<w:del {AUTHOR}>"), "</w:del>", deep),
                8 => self.within(&format!("<w:moveTo {AUTHOR}>"), "</w:moveTo>", deep),
                9 => {
                    let kind = self
                        .input
                        .pick(&["", "<w:citation/>", "<w:date/>", "<w:showingPlcHdr/>"]);
                    let open = format!("<w:sdt><w:sdtPr>{kind}</w:sdtPr><w:sdtContent>");
                    self.within(&open, "</w:sdtContent></w:sdt>", deep);
                }
                10 => self.within(r#"<w:smartTag w:element="x">"#, "</w:smartTag>", deep),
                11 => {
                    let mark = self.input.pick(&LOOSE);
                    self.out.push_str(mark);
                }
                12 => self.out.push_str(
                    "<w:r><w:ruby><w:rt><w:r><w:t>r</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>b</w:t></w:r></w:rubyBase></w:ruby></w:r>",
                ),
                13 => self
                    .out
                    .push_str("<m:oMath><m:r><m:t>x+1</m:t></m:r></m:oMath>"),
                _ => self.run(),
            }
        }
    }

    fn section(&mut self) {
        self.props("sectPr", &SECTION_PROPS, 7, "");
    }

    fn paragraph(&mut self, section: bool) {
        self.out.push_str("<w:p>");
        self.out.push_str("<w:pPr>");
        for _ in 0..self.input.byte() % 4 {
            let one = self.input.pick(&PARA_PROPS);
            self.out.push_str(one);
        }
        if self.input.one_in(4) {
            let mark = match self.input.byte() % 6 {
                0 => format!("<w:ins {AUTHOR}/>"),
                1 => format!("<w:del {AUTHOR}/>"),
                _ => String::new(),
            };
            self.props("rPr", &RUN_PROPS, 3, &mark);
        }
        if section {
            self.section();
        }
        if self.input.one_in(12) {
            let old = self.input.pick(&PARA_PROPS);
            self.out.push_str(&format!(
                "<w:pPrChange {AUTHOR}><w:pPr>{old}</w:pPr></w:pPrChange>"
            ));
        }
        self.out.push_str("</w:pPr>");
        self.runs(0);
        self.out.push_str("</w:p>");
    }

    fn table(&mut self, deep: u8) {
        self.out.push_str("<w:tbl>");
        self.props("tblPr", &TABLE_PROPS, 6, "");
        if !self.input.one_in(5) {
            self.out.push_str("<w:tblGrid>");
            for _ in 0..self.input.byte() % 4 {
                let w = 200 * u32::from(self.input.byte());
                self.out.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
            }
            self.out.push_str("</w:tblGrid>");
        }
        for _ in 0..self.input.byte() % 4 {
            self.out.push_str("<w:tr>");
            if self.input.one_in(6) {
                self.props("tblPrEx", &TABLE_PROPS[5..12], 2, "");
            }
            let change = match self.input.byte() % 12 {
                0 => format!("<w:ins {AUTHOR}/>"),
                1 => format!("<w:del {AUTHOR}/>"),
                _ => String::new(),
            };
            self.props("trPr", &ROW_PROPS, 3, &change);
            for _ in 0..self.input.byte() % 4 {
                self.out.push_str("<w:tc>");
                self.props("tcPr", &CELL_PROPS, 4, "");
                self.blocks(deep + 1);
                self.out.push_str("</w:tc>");
            }
            self.out.push_str("</w:tr>");
        }
        self.out.push_str("</w:tbl>");
    }

    fn blocks(&mut self, deep: u8) {
        let count = 1 + self.input.byte() % if deep == 0 { 7 } else { 2 };
        for _ in 0..count {
            match self.input.byte() % 12 {
                0 | 1 if deep < 4 => self.table(deep),
                2 if deep == 0 => self.paragraph(true),
                3 if deep < 4 => {
                    let gallery = self.input.pick(&[
                        "",
                        r#"<w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj>"#,
                        "<w:bibliography/>",
                    ]);
                    self.out.push_str(&format!(
                        "<w:sdt><w:sdtPr>{gallery}</w:sdtPr><w:sdtContent>"
                    ));
                    self.blocks(deep + 1);
                    self.out.push_str("</w:sdtContent></w:sdt>");
                }
                4 => {
                    let mark = self.input.pick(&LOOSE);
                    self.out.push_str(mark);
                }
                _ => self.paragraph(false),
            }
        }
    }

    /// The rest of the input as `body`, inside a part's root element.
    fn part(&mut self, root: &str, body: impl FnOnce(&mut Self)) -> String {
        self.out = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:{root} xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml">"#
        );
        body(self);
        self.out.push_str(&format!("</w:{root}>"));
        std::mem::take(&mut self.out)
    }

    fn style(&mut self, kind: &str, id: &str, based_on: &str) {
        self.out.push_str(&format!(
            r#"<w:style w:type="{kind}" w:styleId="{id}"><w:name w:val="{id}"/>"#
        ));
        if !based_on.is_empty() {
            self.out
                .push_str(&format!(r#"<w:basedOn w:val="{based_on}"/>"#));
        }
        if self.input.one_in(4) {
            self.out.push_str(self.input.pick(&[
                r#"<w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/>"#,
                r#"<w:uiPriority w:val="9"/><w:qFormat/>"#,
                r#"<w:qFormat/>"#,
                r#"<w:aliases w:val="A &amp; B"/><w:locked/>"#,
            ]));
        }
        if kind != "character" {
            // Not the first ones, which name styles, nor the last, frames:
            // a frame in a style is one its paragraphs cannot be without.
            self.props("pPr", &PARA_PROPS[7..55], 3, "");
        }
        self.props("rPr", &RUN_PROPS[..50], 3, "");
        if kind == "table" {
            self.props("tblPr", &TABLE_PROPS[5..12], 2, "");
            self.out.push_str(r#"<w:tblStylePr w:type="firstRow">"#);
            self.props("rPr", &RUN_PROPS[..50], 2, "");
            self.props("tcPr", &CELL_PROPS[10..], 2, "");
            self.out.push_str("</w:tblStylePr>");
        }
        self.out.push_str("</w:style>");
    }

    fn styles(&mut self) {
        self.out.push_str("<w:docDefaults><w:rPrDefault>");
        self.props("rPr", &RUN_PROPS[..50], 2, "");
        self.out.push_str("</w:rPrDefault><w:pPrDefault>");
        self.props("pPr", &PARA_PROPS[13..30], 2, "");
        self.out.push_str("</w:pPrDefault></w:docDefaults>");
        self.style("paragraph", "Normal", "");
        self.style("paragraph", "Heading1", "Normal");
        // Quill copes with styles based on each other in a circle.
        let base = self.input.pick(&["Normal", "Heading1", "Boxed", ""]);
        self.style("paragraph", "ListOne", base);
        self.style("paragraph", "Boxed", "ListOne");
        self.style("character", "Strong", "");
        self.style("character", "Emphasis", "Strong");
        self.style("table", "GridTable", "");
    }

    fn numbering(&mut self) {
        for id in 0..2 {
            self.out
                .push_str(&format!(r#"<w:abstractNum w:abstractNumId="{id}">"#));
            for level in 0..self.input.byte() % 5 {
                self.out.push_str(&format!(r#"<w:lvl w:ilvl="{level}">"#));
                for _ in 0..self.input.byte() % 5 {
                    let one = self.input.pick(&[
                        r#"<w:start w:val="0"/>"#,
                        r#"<w:start w:val="5"/>"#,
                        r#"<w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/>"#,
                        r#"<w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/>"#,
                        r#"<w:numFmt w:val="lowerRoman"/><w:lvlText w:val="(%9)"/>"#,
                        r#"<w:numFmt w:val="none"/>"#,
                        r#"<w:lvlRestart w:val="0"/>"#,
                        r#"<w:pStyle w:val="ListOne"/>"#,
                        r#"<w:isLgl/>"#,
                        r#"<w:suff w:val="space"/>"#,
                        r#"<w:lvlJc w:val="right"/>"#,
                        r#"<w:lvlText w:val=""/>"#,
                    ]);
                    self.out.push_str(one);
                }
                self.props("pPr", &PARA_PROPS[13..18], 1, "");
                self.props("rPr", &RUN_PROPS[..50], 2, "");
                self.out.push_str("</w:lvl>");
            }
            self.out.push_str("</w:abstractNum>");
        }
        self.out
            .push_str(r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#);
        let change = self.input.pick(&[
            "",
            r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="3"/></w:lvlOverride>"#,
            r#"<w:lvlOverride w:ilvl="2"><w:lvl w:ilvl="2"><w:numFmt w:val="upperLetter"/><w:lvlText w:val="%3)"/></w:lvl></w:lvlOverride>"#,
        ]);
        self.out.push_str(&format!(
            r#"<w:num w:numId="2"><w:abstractNumId w:val="1"/>{change}</w:num>"#
        ));
    }

    /// Notes or comments 1 and 2, each named `name`.
    fn notes(&mut self, name: &str) {
        for id in 1..=2 {
            self.out
                .push_str(&format!(r#"<w:{name} w:id="{id}" w:author="A &lt; B">"#));
            self.blocks(3);
            self.out.push_str(&format!("</w:{name}>"));
        }
    }
}

const TYPES: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#;

/// A relationships part: each one's id, its type's last part and target.
fn relationships(list: &[(&str, &str, &str)]) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (id, kind, target) in list {
        out.push_str(&format!(r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#));
    }
    out.push_str("</Relationships>");
    out
}

/// The .docx file the input describes.
pub fn build(data: &[u8]) -> Vec<u8> {
    let mut m = Markup {
        input: Input(data),
        out: String::new(),
    };
    let settings = m.input.pick(&[
        "",
        "<w:evenAndOddHeaders/><w:mirrorMargins/>",
        r#"<w:defaultTabStop w:val="0"/><w:trackRevisions/>"#,
        r#"<w:footnotePr><w:numStart w:val="0"/></w:footnotePr>"#,
        r#"<w:autoHyphenation/><w:hyphenationZone w:val="425"/><w:compat><w:doNotExpandShiftReturn/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="14"/><w:compatSetting w:name="enableOpenTypeFeatures" w:uri="http://schemas.microsoft.com/office/word" w:val="1"/></w:compat>"#,
        r#"<w:documentProtection w:edit="readOnly" w:enforcement="0"/><m:mathPr><m:mathFont m:val="Cambria Math"/></m:mathPr><w:decimalSymbol w:val=","/><w:listSeparator w:val=";"/>"#,
    ]);
    let settings = m.part("settings", |m| m.out.push_str(settings));
    let styles = m.part("styles", Markup::styles);
    let numbering = m.part("numbering", Markup::numbering);
    let document = m.part("document", |m| {
        m.out.push_str("<w:body>");
        m.blocks(0);
        m.section();
        m.out.push_str("</w:body>");
    });
    let header = m.part("hdr", |m| m.blocks(2));
    let footnotes = m.part("footnotes", |m| m.notes("footnote"));
    let endnotes = m.part("endnotes", |m| m.notes("endnote"));
    let comments = m.part("comments", |m| m.notes("comment"));
    let links = relationships(&[
        ("rId1", "styles", "styles.xml"),
        ("rId2", "numbering", "numbering.xml"),
        ("rId3", "settings", "settings.xml"),
        ("rId4", "footnotes", "footnotes.xml"),
        ("rId5", "endnotes", "endnotes.xml"),
        ("rId6", "comments", "comments.xml"),
        ("rIdHeader", "header", "header1.xml"),
        ("rIdPng", "image", "media/image1.png"),
        ("rIdLink", "hyperlink", "https://example.com/?a=1&amp;b"),
    ]);
    let root = relationships(&[("rId1", "officeDocument", "word/document.xml")]);
    let mut zip = quill_formats::zip::Writer::new(0);
    for (name, part) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", &root),
        ("word/document.xml", &document),
        ("word/_rels/document.xml.rels", &links),
        ("word/styles.xml", &styles),
        ("word/numbering.xml", &numbering),
        ("word/settings.xml", &settings),
        ("word/header1.xml", &header),
        ("word/footnotes.xml", &footnotes),
        ("word/endnotes.xml", &endnotes),
        ("word/comments.xml", &comments),
    ] {
        zip.add(name, part.as_bytes());
    }
    let png = common::png(4, 3, |x, y| [(x * 40) as u8, (y * 40) as u8, 128]);
    zip.add("word/media/image1.png", &png);
    zip.finish()
}

/// A cell that carries on a merge with nothing above it is an ordinary
/// cell, and saves as one (see `quill_core::table::merges`).
fn settle_merges(doc: &mut Document) {
    let width = doc.props.text_width();
    let mut stories = vec![&mut doc.main, &mut doc.notes, &mut doc.annotations];
    stories.extend(doc.headers.iter_mut());
    settle_story_merges(stories, width);
    for p in &mut doc.main.paras {
        if let Some(own) = p.section.as_mut().and_then(|s| s.headers.as_mut()) {
            settle_story_merges(std::sync::Arc::make_mut(own).iter_mut().collect(), width);
        }
    }
    if let Some(own) = &mut doc.section.headers {
        settle_story_merges(std::sync::Arc::make_mut(own).iter_mut().collect(), width);
    }
}

fn settle_story_merges(stories: Vec<&mut quill_core::Story>, width: i32) {
    use quill_core::props::VMerge;
    for story in stories {
        let was = story.paras.clone();
        for (i, p) in story.paras.iter_mut().enumerate() {
            let Some(props) = &mut p.row else { continue };
            let Some(row) = quill_core::table::row_at_level(&was, i, p.pap.level()) else {
                continue;
            };
            let real = quill_core::table::row_props_merged(&was, &row, width);
            for (cell, real) in props.cells.iter_mut().zip(&real.cells) {
                if cell.vmerge == VMerge::Continue && real.vmerge == VMerge::None {
                    cell.vmerge = VMerge::None;
                }
            }
        }
    }
}

/// A comment is read with its tracked changes accepted, which can take away
/// the one paragraph of a row that was not in the frame of the others. The
/// row's end, which .docx has no settings for, reads back in that frame.
fn settle_row_frames(doc: &mut Document) {
    let paras = &mut doc.annotations.paras;
    let mut start = 0;
    for i in 0..paras.len() {
        if paras[i].mark == quill_core::para::Mark::RowEnd {
            let frame = paras[start].pap.frame;
            if paras[start..i].iter().all(|p| p.pap.frame == frame) {
                paras[i].pap.frame = frame;
            }
        }
        if paras[i].mark == quill_core::para::Mark::RowEnd || !paras[i].pap.in_table {
            start = i + 1;
        }
    }
}

/// Deleted text is saved outside the Zotero field it was in, so that
/// rejecting the deletion in Word cannot leave half a field behind.
fn drop_deleted_codes(doc: &mut Document) {
    doc.for_each_story(&mut |_, _, paras| {
        for p in paras {
            p.format_range(0, p.len(), &mut |c| {
                if quill_core::revision::is_deleted(c.rev) {
                    c.zotero = 0;
                }
            });
        }
    });
}

/// Whatever Quill reads from the file, it keeps when it saves it.
pub fn exercise(data: &[u8]) {
    let file = build(data);
    // QUILL_KEEP=/path/file.docx saves the file, to look inside.
    if let Ok(path) = std::env::var("QUILL_KEEP") {
        std::fs::write(path, &file).unwrap();
    }
    let mut doc: Document = quill_formats::docx::read(&file).expect("the file is well-formed");
    doc.keep_in_bounds();
    settle_merges(&mut doc);
    drop_deleted_codes(&mut doc);
    settle_row_frames(&mut doc);
    common::settle_table_settings(&mut doc);
    let doc = round_trip::with_whole_comments(&doc);
    let saved = quill_formats::docx::write(&doc, 0);
    let back = quill_formats::docx::read(&saved).expect("Quill must reopen its own .docx");
    let changes = common::differences(&doc, &back);
    assert!(changes.is_empty(), "DOCX: {}", changes.join("\n"));
}
