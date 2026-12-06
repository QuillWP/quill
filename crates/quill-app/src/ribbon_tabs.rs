//! What each ribbon tab holds: its groups, and the buttons in them.
//!
//! A button names its icon (see `ribbon_icons`), its caption and what it
//! does: run a command, or act as one of the formatting and paragraph
//! toolbar controls, which keep their pop-ups and their on/off look.

use crate::bars::Hit;
use crate::commands::Cmd;
use crate::ribbon::{Btn, Cell, Col, Group, Tab, What};
use quill_core::Align;

const fn cmd(icon: &'static str, label: &'static str, c: Cmd) -> Btn {
    Btn {
        icon,
        label,
        what: What::Cmd(c),
    }
}

const fn bar(icon: &'static str, label: &'static str, h: Hit) -> Btn {
    Btn {
        icon,
        label,
        what: What::Bar(h),
    }
}

const fn big(icon: &'static str, label: &'static str, c: Cmd) -> Col {
    Col::Large(cmd(icon, label, c))
}

const fn small(icon: &'static str, label: &'static str, c: Cmd) -> Cell {
    Cell::Btn(cmd(icon, label, c))
}

const fn group(name: &'static str, cols: &'static [Col]) -> Group {
    Group { name, cols }
}

const HOME: &[Group] = &[
    group(
        "Clipboard",
        &[
            big("paste", "Paste", Cmd::Paste),
            Col::Stack(&[
                small("cut", "Cut", Cmd::Cut),
                small("copy", "Copy", Cmd::Copy),
            ]),
        ],
    ),
    group(
        "Undo",
        &[Col::Stack(&[
            small("undo", "Undo", Cmd::Undo),
            small("redo", "Redo", Cmd::Redo),
        ])],
    ),
    group(
        "Font",
        &[Col::Stack(&[
            Cell::Fields(&[
                (Hit::FontPopup, 116.0),
                (Hit::SizePopup, 46.0),
                (Hit::ColorPopup, 40.0),
            ]),
            Cell::Icons(&[
                bar("bold", "Bold", Hit::Bold),
                bar("italic", "Italic", Hit::Italic),
                bar("underline", "Underline", Hit::Underline),
                cmd("strikethrough", "Strikethrough", Cmd::Strikethru),
                bar("subscript", "Subscript", Hit::Subscript),
                bar("superscript", "Superscript", Hit::Superscript),
            ]),
            Cell::Labeled(&[cmd("case", "Case", Cmd::ChangeCase)]),
        ])],
    ),
    group(
        "Paragraph",
        &[Col::Stack(&[
            Cell::Icons(&[
                bar("align-left", "Align left", Hit::Align(Align::Left)),
                bar("align-center", "Center", Hit::Align(Align::Center)),
                bar("align-right", "Align right", Hit::Align(Align::Right)),
                bar("align-justify", "Justify", Hit::Align(Align::Justify)),
                cmd("bullets", "Bullets", Cmd::Bullet),
                cmd("numbering", "Numbers", Cmd::NumberedList),
                cmd("outdent", "Outdent", Cmd::Unnest),
                cmd("indent", "Indent", Cmd::Nest),
            ]),
            small("document", "Paragraph...", Cmd::ParagraphDialog),
        ])],
    ),
    group(
        "Styles",
        &[Col::Stack(&[
            Cell::Fields(&[(Hit::StylePopup, 120.0)]),
            small("font", "Style sheet...", Cmd::StyleDialog),
        ])],
    ),
    group(
        "Edit",
        &[Col::Stack(&[
            small("find", "Find", Cmd::Find),
            small("replace", "Replace", Cmd::Replace),
            small("grep", "Grep", Cmd::Grep),
        ])],
    ),
];

const INSERT: &[Group] = &[
    group(
        "Pages",
        &[Col::Stack(&[
            small("page-break", "Page break", Cmd::PageBreak),
            small("columns", "Column break", Cmd::ColumnBreak),
            small("section-break", "Section break", Cmd::SectionBreak),
        ])],
    ),
    group("Tables", &[big("table", "Table", Cmd::InsertTable)]),
    group(
        "Illustrations",
        &[
            big("picture", "Picture", Cmd::InsertPicture),
            big("frame", "Frame", Cmd::InsertFrame),
        ],
    ),
    group(
        "Auto text",
        &[
            Col::Stack(&[
                small("date", "Date", Cmd::InsertDate),
                small("clock", "Time", Cmd::InsertTime),
            ]),
            Col::Stack(&[
                small("page-number", "Page number", Cmd::InsertPageNumber),
                small("pages", "Page count", Cmd::InsertPageCount),
            ]),
        ],
    ),
];

const LAYOUT: &[Group] = &[
    group(
        "Page",
        &[
            big("margins", "Page setup", Cmd::PageSetup),
            big("size", "Section", Cmd::SectionDialog),
        ],
    ),
    group(
        "Columns",
        &[Col::Stack(&[
            Cell::Btn(bar("columns", "1 column", Hit::Columns(1))),
            Cell::Btn(bar("columns", "2 columns", Hit::Columns(2))),
            Cell::Btn(bar("columns", "3 columns", Hit::Columns(3))),
        ])],
    ),
    group(
        "Paragraph",
        &[Col::Stack(&[
            small("line-spacing", "Spacing...", Cmd::ParagraphDialog),
            small("hyphenation", "Hyphenation", Cmd::Hyphenation),
        ])],
    ),
    group("Borders", &[big("borders", "Borders", Cmd::BorderDialog)]),
    group(
        "Document",
        &[big("document", "Document", Cmd::DocumentDialog)],
    ),
];

const REVIEW: &[Group] = &[
    group(
        "Proofing",
        &[
            big("spelling", "Spelling", Cmd::Spelling),
            Col::Stack(&[
                small("thesaurus", "Thesaurus", Cmd::Thesaurus),
                small("word-count", "Word count", Cmd::WordCount),
            ]),
        ],
    ),
    group(
        "Changes",
        &[
            big("track-changes", "Track changes", Cmd::TrackChanges),
            Col::Stack(&[
                small("show-markup", "Show markup", Cmd::ShowChanges),
                small("hidden-text", "Review...", Cmd::ReviewChanges),
            ]),
        ],
    ),
    group(
        "Resolve",
        &[Col::Stack(&[
            small("accept", "Accept", Cmd::AcceptChange),
            small("reject", "Reject", Cmd::RejectChange),
            small("next-change", "Next change", Cmd::NextChange),
        ])],
    ),
    group("Notes", &[big("footnote", "Footnote", Cmd::InsertFootnote)]),
    group(
        "Comments",
        &[
            big("new-note", "Comment", Cmd::InsertAnnotation),
            Col::Stack(&[
                small("show-markup", "View notes", Cmd::ViewAnnotations),
                small("accept", "Resolve", Cmd::ResolveAnnotation),
                small("new-note", "Reply", Cmd::ReplyToAnnotation),
            ]),
        ],
    ),
];

const CITE: &[Group] = &[
    group(
        "Citations",
        &[
            big("citation", "Insert citation", Cmd::InsertCitation),
            big("sources", "Sources", Cmd::ManageSources),
        ],
    ),
    group(
        "Bibliography",
        &[
            big("bibliography", "Bibliography", Cmd::InsertBibliography),
            big("update", "Update", Cmd::UpdateBibliography),
        ],
    ),
    group(
        "Contents",
        &[
            big("contents", "Table of contents", Cmd::InsertToc),
            Col::Stack(&[
                small("update", "Update", Cmd::UpdateToc),
                small("add", "Add entry", Cmd::TocEntry),
            ]),
        ],
    ),
    group(
        "Index",
        &[Col::Stack(&[
            small("index-mark", "Mark entry", Cmd::IndexEntry),
            small("index-build", "Build index", Cmd::InsertIndex),
        ])],
    ),
];

const VIEW: &[Group] = &[
    group(
        "Document view",
        &[
            big("size", "Normal", Cmd::NormalView),
            big("page-layout", "Page layout", Cmd::PageLayoutView),
            big("outline-view", "Outline", Cmd::OutlineView),
        ],
    ),
    group(
        "Show",
        &[Col::Stack(&[
            small("marks", "Marks", Cmd::ShowMarks),
            small("footnote", "Footnotes", Cmd::ViewFootnotes),
        ])],
    ),
    group(
        "Zoom",
        &[Col::Stack(&[
            small("zoom", "Zoom in", Cmd::ZoomIn),
            small("zoom-out", "Zoom out", Cmd::ZoomOut),
            small("zoom-reset", "100%", Cmd::Zoom100),
        ])],
    ),
    group(
        "Window",
        &[Col::Stack(&[
            small("split", "Split", Cmd::SplitWindow),
            small("new-window", "New window", Cmd::NewWindow),
        ])],
    ),
];

const PICTURE: &[Group] = &[
    group(
        "Picture",
        &[
            big("picture", "Properties", Cmd::PictureProperties),
            big("alt-text", "Alt text", Cmd::PictureMetadata),
        ],
    ),
    group(
        "Adjust",
        &[Col::Stack(&[
            small("crop", "Crop", Cmd::CropInPlace),
            small("reset-size", "Resize", Cmd::ResizeInPlace),
        ])],
    ),
];

/// The groups on a tab, left to right.
pub fn groups(tab: Tab) -> &'static [Group] {
    match tab {
        Tab::Home => HOME,
        Tab::Insert => INSERT,
        Tab::Layout => LAYOUT,
        Tab::Review => REVIEW,
        Tab::Cite => CITE,
        Tab::View => VIEW,
        Tab::Picture => PICTURE,
    }
}
