//! What each ribbon tab holds: its groups, and the buttons in them.
//!
//! A button names its icon (see `ribbon_icons`), its caption and what it
//! does: run a command, or act as one of the formatting and paragraph
//! toolbar controls, which keep their pop-ups and their on/off look.

use crate::bars::Hit;
use crate::commands::Cmd;
use crate::ribbon::{Btn, Cell, Col, Group, Tab, What};
use quill_core::Align;

// A button's caption comes from its command's name table (`Cmd::caption`)
// or its control's (`bars::control`), never from here.

const fn cmd(icon: &'static str, c: Cmd) -> Btn {
    Btn {
        icon,
        what: What::Cmd(c),
    }
}

const fn bar(icon: &'static str, h: Hit) -> Btn {
    Btn {
        icon,
        what: What::Bar(h),
    }
}

const fn big(icon: &'static str, c: Cmd) -> Col {
    Col::Large(cmd(icon, c))
}

const fn small(icon: &'static str, c: Cmd) -> Cell {
    Cell::Btn(cmd(icon, c))
}

const fn group(name: &'static str, cols: &'static [Col]) -> Group {
    Group { name, cols }
}

const HOME: &[Group] = &[
    group(
        "Clipboard",
        &[
            big("paste", Cmd::Paste),
            Col::Stack(&[small("cut", Cmd::Cut), small("copy", Cmd::Copy)]),
            Col::Stack(&[
                small("paste", Cmd::PasteSpecial),
                small("paste-text", Cmd::PasteText),
            ]),
        ],
    ),
    group(
        "Undo",
        &[Col::Stack(&[
            small("undo", Cmd::Undo),
            small("redo", Cmd::Redo),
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
                bar("bold", Hit::Bold),
                bar("italic", Hit::Italic),
                bar("underline", Hit::Underline),
                cmd("strikethrough", Cmd::Strikethru),
                bar("subscript", Hit::Subscript),
                bar("superscript", Hit::Superscript),
                cmd("case", Cmd::ChangeCase),
                cmd("clear-formatting", Cmd::ClearFormatting),
            ]),
        ])],
    ),
    group(
        "Paragraph",
        &[Col::Stack(&[
            Cell::Icons(&[
                bar("align-left", Hit::Align(Align::Left)),
                bar("align-center", Hit::Align(Align::Center)),
                bar("align-right", Hit::Align(Align::Right)),
                bar("align-justify", Hit::Align(Align::Justify)),
                cmd("line-spacing", Cmd::ParagraphDialog),
            ]),
            Cell::Icons(&[
                cmd("bullets", Cmd::Bullet),
                cmd("numbering", Cmd::NumberedList),
                cmd("outdent", Cmd::Unnest),
                cmd("indent", Cmd::Nest),
                cmd("marks", Cmd::ShowMarks),
            ]),
        ])],
    ),
    group(
        "Styles",
        &[Col::Stack(&[
            Cell::Fields(&[(Hit::StylePopup, 120.0)]),
            small("stylesheets", Cmd::ShowStylesheets),
        ])],
    ),
    group(
        "Edit",
        &[Col::Stack(&[
            small("find", Cmd::Find),
            small("replace", Cmd::Replace),
        ])],
    ),
];

const INSERT: &[Group] = &[
    group(
        "Pages",
        &[
            big("page-break", Cmd::PageBreak),
            big("column-break", Cmd::ColumnBreak),
            big("section-break", Cmd::SectionBreak),
        ],
    ),
    group("Tables", &[big("table", Cmd::InsertTable)]),
    group(
        "Illustrations",
        &[
            big("picture", Cmd::InsertPicture),
            big("frame", Cmd::InsertFrame),
        ],
    ),
    group(
        "Auto Text",
        &[
            Col::Stack(&[
                small("date", Cmd::InsertDate),
                small("clock", Cmd::InsertTime),
            ]),
            Col::Stack(&[
                small("page-number", Cmd::InsertPageNumber),
                small("pages", Cmd::InsertPageCount),
            ]),
        ],
    ),
    group(
        "Links",
        &[
            big("link", Cmd::Hyperlink),
            big("new-note", Cmd::InsertAnnotation),
        ],
    ),
    group(
        "Header & Footer",
        &[Col::Stack(&[
            small("header", Cmd::Header),
            small("footer", Cmd::Footer),
        ])],
    ),
];

const LAYOUT: &[Group] = &[
    group(
        "Page",
        &[
            big("size", Cmd::PageSetup),
            big("section-break", Cmd::SectionDialog),
            big("hyphenation", Cmd::Hyphenation),
        ],
    ),
    group(
        "Columns",
        &[
            Col::Stack(&[
                Cell::Btn(bar("columns-1", Hit::Columns(1))),
                Cell::Btn(bar("columns-2", Hit::Columns(2))),
            ]),
            Col::Stack(&[
                Cell::Btn(bar("columns-3", Hit::Columns(3))),
                small("columns", Cmd::ColumnsDialog),
            ]),
        ],
    ),
    group("Borders", &[big("borders", Cmd::BorderDialog)]),
    group("Document", &[big("document", Cmd::DocumentDialog)]),
];

const REVIEW: &[Group] = &[
    group(
        "Proofing",
        &[
            big("spelling", Cmd::Spelling),
            big("thesaurus", Cmd::Thesaurus),
        ],
    ),
    group(
        "Changes",
        &[
            big("track-changes", Cmd::TrackChanges),
            Col::Stack(&[
                small("show-markup", Cmd::ShowChanges),
                small("review", Cmd::ReviewChanges),
            ]),
        ],
    ),
    group(
        "Accept/Reject",
        &[
            Col::Stack(&[
                small("accept", Cmd::AcceptChange),
                small("reject", Cmd::RejectChange),
            ]),
            Col::Stack(&[
                small("previous-change", Cmd::PreviousChange),
                small("next-change", Cmd::NextChange),
            ]),
        ],
    ),
    group(
        "Comments",
        &[
            big("new-note", Cmd::InsertAnnotation),
            big("reply", Cmd::ReplyToAnnotation),
            Col::Stack(&[
                small("show-markup", Cmd::ViewAnnotations),
                small("accept", Cmd::ResolveAnnotation),
            ]),
        ],
    ),
];

const REFERENCES: &[Group] = &[
    group(
        "Table of Contents",
        &[
            big("contents", Cmd::InsertToc),
            Col::Stack(&[small("update", Cmd::UpdateToc), small("add", Cmd::TocEntry)]),
        ],
    ),
    group("Footnotes", &[big("footnote", Cmd::InsertFootnote)]),
    group(
        "Citations & Bibliography",
        &[
            big("citation", Cmd::InsertCitation),
            Col::Stack(&[
                small("sources", Cmd::ManageSources),
                small("bibliography", Cmd::InsertBibliography),
            ]),
            big("update-bibliography", Cmd::UpdateBibliography),
        ],
    ),
    group(
        "Index",
        &[Col::Stack(&[
            small("index-mark", Cmd::IndexEntry),
            small("index-build", Cmd::InsertIndex),
        ])],
    ),
    // Word has a Mailings tab for these; one more tab would not fit beside
    // the others in a narrow window.
    group(
        "Mail Merge",
        &[Col::Stack(&[
            small("print", Cmd::PrintMerge),
            small("add", Cmd::PrintMergeHelper),
        ])],
    ),
];

/// Shown only while the insertion point is in a table. The row and column
/// buttons share icons until Quill has its own for them.
const TABLE: &[Group] = &[
    group(
        "Table",
        &[
            big("table", Cmd::SelectTable),
            big("document", Cmd::TableProperties),
        ],
    ),
    group(
        "Rows & Columns",
        &[
            Col::Stack(&[
                small("add", Cmd::InsertRowAbove),
                small("add", Cmd::InsertRowBelow),
            ]),
            Col::Stack(&[
                small("add", Cmd::InsertColumnLeft),
                small("add", Cmd::InsertColumnRight),
            ]),
            Col::Stack(&[
                small("reject", Cmd::DeleteRows),
                small("reject", Cmd::DeleteColumns),
            ]),
        ],
    ),
    group(
        "Merge",
        &[Col::Stack(&[
            small("expand", Cmd::MergeCells),
            small("collapse", Cmd::SplitCell),
        ])],
    ),
    group("Borders", &[big("borders", Cmd::BorderCells)]),
];

const VIEW: &[Group] = &[
    group(
        "Document View",
        &[
            big("size", Cmd::NormalView),
            big("page-layout", Cmd::PageLayoutView),
            big("outline-view", Cmd::OutlineView),
        ],
    ),
    group(
        "Show",
        &[
            big("stylesheets", Cmd::ShowStylesheets),
            Col::Stack(&[
                small("marks", Cmd::ShowMarks),
                small("footnote", Cmd::ViewFootnotes),
            ]),
        ],
    ),
    group(
        "Zoom",
        &[
            Col::Stack(&[small("zoom", Cmd::ZoomIn), small("zoom-out", Cmd::ZoomOut)]),
            Col::Stack(&[
                small("zoom-reset", Cmd::Zoom100),
                small("gutter", Cmd::ZoomFillHorizontal),
            ]),
        ],
    ),
    group(
        "Window",
        &[Col::Stack(&[
            small("split", Cmd::SplitWindow),
            small("new-window", Cmd::NewWindow),
        ])],
    ),
];

const PICTURE: &[Group] = &[
    group(
        "Picture",
        &[
            big("picture", Cmd::PictureProperties),
            big("alt-text", Cmd::PictureMetadata),
        ],
    ),
    group(
        "Adjust",
        &[Col::Stack(&[
            small("crop", Cmd::CropInPlace),
            small("reset-size", Cmd::ResizeInPlace),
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
        Tab::References => REFERENCES,
        Tab::Table => TABLE,
        Tab::View => VIEW,
        Tab::Picture => PICTURE,
    }
}
