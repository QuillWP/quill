//! Parts of a Word document Quill cannot show or edit, such as a chart or a
//! shape, kept as Word wrote them so that saving as .docx gives them back.
//! To the rest of Quill such an object is a picture (`Picture::kept`): it
//! takes room in the text, and is copied, moved and deleted as one.

use std::sync::Arc;

/// What a kept object is, for the box shown in its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeptKind {
    #[default]
    Shape,
    Chart,
    SmartArt,
    /// A picture in a format Quill cannot show, such as EMF.
    Picture,
}

impl KeptKind {
    /// The words in the box.
    pub fn label(self) -> &'static str {
        match self {
            KeptKind::Shape => "Shape",
            KeptKind::Chart => "Chart",
            KeptKind::SmartArt => "SmartArt",
            KeptKind::Picture => "Picture",
        }
    }
}

/// Where a relationship of a kept object leads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeptTarget {
    /// Outside the document: an address, which is never opened.
    Outside(String),
    /// One of the object's own files, by its place in `Kept::files`.
    File(u32),
}

/// One relationship, as a .docx package has them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeptLink {
    /// The name the XML that uses it knows it by.
    pub id: String,
    /// The relationship type's address.
    pub kind: String,
    pub target: KeptTarget,
}

/// A file a kept object needs, such as a chart's data.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeptFile {
    /// The file name's extension, in letters and digits.
    pub extension: String,
    pub content_type: String,
    pub data: Arc<[u8]>,
    pub links: Vec<KeptLink>,
}

impl KeptFile {
    /// Whether objects in one .docx may share this file. Word opens no file in
    /// which two charts or diagrams do, so only pictures are shared.
    pub fn is_shared(&self) -> bool {
        self.links.is_empty() && self.content_type.starts_with("image/")
    }
}

/// An object as Word wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Kept {
    pub kind: KeptKind,
    /// The object's element, which declares every namespace it uses. It
    /// refers to `links` by their ids.
    pub xml: String,
    pub links: Vec<KeptLink>,
    pub files: Vec<KeptFile>,
    /// It floats over or under the text in Word and takes no room there, so
    /// it is a small mark in the text here, which does not print.
    pub floating: bool,
    /// The picture that holds this shows what the object looks like. Without
    /// one, a box with the kind's name is drawn.
    pub likeness: bool,
}

impl Kept {
    /// Whether every relationship leads to a file the object has.
    pub fn links_hold(&self) -> bool {
        self.files
            .iter()
            .map(|f| &f.links)
            .chain([&self.links])
            .flatten()
            .all(|l| match l.target {
                KeptTarget::File(n) => (n as usize) < self.files.len(),
                KeptTarget::Outside(_) => true,
            })
    }
}
