//! Quill's document model and editing engine. No UI, no files: just the
//! text, its formatting, and every edit the original can make to them.

#![forbid(unsafe_code)]

pub mod adopt;
mod app_name;
pub use app_name::APP_NAME;

pub mod bibstyle;
mod bibstyle_chicago;
mod bibstyle_ieee;
mod bibstyle_mla;
pub mod bookmark;
pub mod character_styles;
pub mod contents;
pub mod control;
pub mod document;
pub mod find;
pub mod hyphen;
pub mod identity;
pub mod kept;
pub mod limits;
pub mod link;
pub mod merge;
pub mod notes;
pub mod numbering;
pub mod numfmt;
pub mod para;
pub mod picture;
pub mod process;
pub mod props;
mod real_path;
pub use real_path::real_path;
pub mod revision;
mod shared_table;
pub mod sources;
pub mod spell;
mod spell_replace;
pub mod story;
pub mod styles;
pub mod table;
pub mod text;
pub mod thesaurus;
pub mod tools;
pub mod tracking;
pub mod word_settings;
pub mod word_toc;
pub mod zotero;

pub use document::{
    Change, Document, DocumentProps, Fragment, LineNumbering, PageNumberFormat, SectionMargins,
    SectionProps, SectionStart, StoryId, SummaryInfo, default_font,
};
pub use kept::{Kept, KeptFile, KeptKind, KeptLink, KeptTarget};
pub use link::Link;
pub use para::{Mark, Paragraph, Run};
pub use picture::{Crop, ImageFormat, Object, Picture};
pub use props::{
    Align, CellPad, CellProps, CharProps, Frame, FrameH, FrameRel, FrameV, LineSpacing, ParaProps,
    Rgb, RowHeight, RowProps, Script, ScriptSizes, TABLE_GAP, TabAlign, TabLeader, TabStop, Twips,
    Underline, VMerge,
};
pub use story::{Position, Selection, Story};
pub use styles::{Style, StyleSheet};
