//! Installed fonts: finding them, loading them on demand, and measuring.
//!
//! Font files are parsed lazily when used. Fonts you installed are copied into
//! private memory, which stays valid if the file is replaced or truncated; the
//! Mac's read-only system fonts are memory-mapped.

use ab_glyph::{Font, FontRef, GlyphId, VariableFont};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use unicode_segmentation::UnicodeSegmentation;

pub type FaceId = u16;

/// A face style that is actually installed for a font family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontVariant {
    pub bold: bool,
    pub italic: bool,
}

/// One visible system font family and its installed faces, for menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFamilyInfo {
    pub name: String,
    /// Each face the family has, lightest first, upright before slanted.
    pub faces: Vec<FaceChoice>,
    /// The family's name reads as words in its own face. False for symbol
    /// fonts and fonts with no Latin letters, whose names a menu shows in
    /// ordinary text.
    pub draws_name: bool,
}

/// One face of a family as a menu offers it: what it is called, and the
/// font name, Bold and Italic that choose it. That is how Word names a face
/// in a document: Avenir's Light Oblique is the font "Avenir Light" in
/// italic, so a document made in Quill opens the same in Word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceChoice {
    /// The face's own name in its family: "Book", "Light Oblique", "Bold".
    pub label: String,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    /// The face's PostScript name, which draws exactly this face in a
    /// menu. Empty for faces given by hand.
    pub postscript: String,
}

impl FontFamilyInfo {
    /// What a font list shows for a font that is not installed, so a
    /// dialog can show it and keep it: the name, as one plain face.
    pub fn missing(name: &str) -> FontFamilyInfo {
        FontFamilyInfo {
            name: name.to_string(),
            faces: vec![FaceChoice {
                label: "Regular".into(),
                font: name.to_string(),
                bold: false,
                italic: false,
                postscript: String::new(),
            }],
            draws_name: false,
        }
    }

    /// The family with no faces listed, for a pop-up that chooses the
    /// family alone (a Style pop-up beside it chooses the face).
    pub fn without_faces(&self) -> FontFamilyInfo {
        FontFamilyInfo {
            faces: Vec::new(),
            ..self.clone()
        }
    }

    /// The place in `faces` of the face that font `font` in `bold` and
    /// `italic` chooses, if it is one of this family's.
    pub fn face_of(&self, font: &str, bold: bool, italic: bool) -> Option<usize> {
        self.faces
            .iter()
            .position(|f| f.font.eq_ignore_ascii_case(font) && f.bold == bold && f.italic == italic)
    }

    /// Whether font name `font` names this family or one of its faces.
    pub fn has_font(&self, font: &str) -> bool {
        self.name.eq_ignore_ascii_case(font)
            || self.faces.iter().any(|f| f.font.eq_ignore_ascii_case(font))
    }
}

/// A loaded face plus the styling we have to fake because the family has
/// no real bold or italic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FaceKey {
    pub face: FaceId,
    pub fake_bold: bool,
    pub fake_italic: bool,
}

/// The visible outline of a glyph from its pen position and baseline, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkBounds {
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub top: f32,
}

#[derive(Clone, Debug)]
struct FaceSource {
    path: PathBuf,
    index: u32,
    weight: u16,
    italic: bool,
    /// 0 for a family's plain faces, more for condensed or decorative ones
    /// (Hoefler Text's Ornaments, Iowan Old Style's Titling), so a face of
    /// the same weight that draws ordinary text is chosen first.
    oddity: u8,
    /// The face's PostScript name, such as "HelveticaNeue-Bold". Empty
    /// for faces given by hand.
    postscript: String,
    /// The face's family in the font's older naming (name ID 1), which is
    /// the name Word writes in a document: "Avenir Book" for Avenir's Book
    /// and Book Oblique. Up to four faces share one, told apart by `role`.
    legacy: String,
    /// The face's part in its `legacy` family: plain, bold, italic or both.
    role: FontVariant,
    /// What the face is called within its family, for menus: "Book",
    /// "Light Oblique", "Bold Italic".
    label: String,
    /// The face's full name (name ID 4): "Avenir Book Oblique".
    full: String,
}

/// A face's names from its `name` table, in English where it has several
/// languages: its older family (ID 1), subfamily (ID 2), typographic
/// subfamily (ID 17) and full name (ID 4).
#[derive(Default)]
struct FaceNames {
    family: String,
    subfamily: String,
    typographic: String,
    full: String,
}

fn face_names(data: &[u8], index: u32) -> Option<FaceNames> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    let get = |id: u16| {
        let mut best: Option<(u8, String)> = None;
        for name in face.names() {
            if name.name_id != id {
                continue;
            }
            let Some(text) = name.to_string() else {
                continue;
            };
            let rank = match (name.platform_id, name.language_id) {
                (ttf_parser::PlatformId::Windows, 0x409) => 0,
                (ttf_parser::PlatformId::Macintosh, 0) => 1,
                (ttf_parser::PlatformId::Unicode, _) => 2,
                _ => 3,
            };
            if best.as_ref().is_none_or(|(r, _)| rank < *r) {
                best = Some((rank, text));
            }
        }
        best.map(|(_, text)| text.trim().to_string())
            .unwrap_or_default()
    };
    Some(FaceNames {
        family: get(1),
        subfamily: get(2),
        typographic: get(17),
        full: get(4),
    })
}

/// A face's part in its older family, from its subfamily name ("Bold
/// Italic", "Oblique", "Regular"), or from its weight and slant when it has
/// none.
fn role_of(subfamily: &str, weight: u16, italic: bool) -> FontVariant {
    let s = subfamily.to_lowercase();
    if s.is_empty() {
        return FontVariant {
            bold: weight >= 600,
            italic,
        };
    }
    FontVariant {
        bold: s.contains("bold"),
        italic: s.contains("italic") || s.contains("oblique"),
    }
}

/// What a face without names of its own is called in a menu.
fn plain_label(weight: u16, italic: bool) -> String {
    match (weight >= 600, italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    }
    .to_string()
}

#[derive(Clone, Debug)]
struct Family {
    name: String,
    faces: Vec<FaceSource>,
    /// A system interface font, such as macOS's "System Font", whose
    /// faces have private names starting with a dot. It still lays out
    /// text, but stays out of the Font menu: asking AppKit for it by name
    /// gets Times instead, with a console warning.
    hidden: bool,
}

/// The installed font families, found by scanning the system. Scanning can
/// take a moment on a cold start, so it can run on a background thread.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    families: Vec<Family>,
    /// The search of the extra font sources stopped at its folder or file
    /// limit, so some of their fonts may be missing.
    sources_cut_short: bool,
    /// Each older family name (lower case) and its faces, by family and
    /// face. See `FaceSource::legacy`.
    legacy: HashMap<String, Vec<(usize, usize)>>,
    /// Each face's full and PostScript names (lower case), for a document
    /// that names one face.
    exact: HashMap<String, (usize, usize)>,
}

impl Catalog {
    /// Scan the system's font folders.
    pub fn scan_system() -> Catalog {
        // A browser keeps the device's fonts to itself, so these are the ones
        // that come with the page (docs/web.md).
        if cfg!(target_os = "wasi") {
            return Catalog::default().with_folders(&["/usr/share/fonts".into()], 3);
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut catalog = Catalog::default();
        catalog.add_faces(&db, &HashSet::new());
        catalog
    }

    /// This catalog plus the fonts found in `folders`, each searched down
    /// `levels` folder levels below it. A source that is a font file gives
    /// that file alone. Families already here (the system's)
    /// come first, then each folder in the order given, so the oldest source
    /// wins. A family keeps the faces of the first place that has it, and a
    /// later copy of it is left out whole, so two versions of a font never
    /// mix. Nothing is installed: drop the folder and call this again to
    /// take the fonts away.
    pub fn with_folders(&self, folders: &[PathBuf], levels: u8) -> Catalog {
        let mut catalog = self.clone();
        // One search for every folder, so the limits cover them all.
        let mut scan = FontScan::default();
        for folder in folders {
            let start = scan.files.len();
            collect_source(folder, levels, &mut scan);
            if scan.files.len() == start {
                continue;
            }
            let mut db = fontdb::Database::new();
            for file in &scan.files[start..] {
                // A broken or unreadable font file is skipped, not fatal.
                let _ = db.load_font_file(file);
            }
            let earlier = catalog.family_keys();
            catalog.add_faces(&db, &earlier);
        }
        catalog.sources_cut_short = scan.cut_short;
        catalog
    }

    /// Whether the last search of the extra font sources stopped at its
    /// limit of folders or font files.
    pub fn sources_cut_short(&self) -> bool {
        self.sources_cut_short
    }

    /// Fold the font files in `db` into the family list, keeping it sorted.
    /// Faces of the families in `taken` (lower case) are left out.
    fn add_faces(&mut self, db: &fontdb::Database, taken: &HashSet<String>) {
        let mut index: HashMap<String, usize> = self
            .families
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.to_lowercase(), i))
            .collect();
        for face in db.faces() {
            let fontdb::Source::File(path) = &face.source else {
                continue;
            };
            let Some((name, _)) = face.families.first() else {
                continue;
            };
            let key = name.to_lowercase();
            if taken.contains(&key) {
                continue;
            }
            let fam = *index.entry(key).or_insert_with(|| {
                self.families.push(Family {
                    name: name.clone(),
                    faces: Vec::new(),
                    hidden: name.starts_with('.'),
                });
                self.families.len() - 1
            });
            if face.post_script_name.starts_with('.') {
                self.families[fam].hidden = true;
            }
            if self.families[fam]
                .faces
                .iter()
                .any(|f| f.path == *path && f.index == face.index)
            {
                continue;
            }
            let style = face_style(
                name,
                &face.post_script_name,
                face.weight.0,
                face.style != fontdb::Style::Normal,
                face.stretch != fontdb::Stretch::Normal,
            );
            let names = db
                .with_face_data(face.id, face_names)
                .flatten()
                .unwrap_or_default();
            let legacy = if names.family.is_empty() {
                name.clone()
            } else {
                names.family
            };
            let label = [&names.typographic, &names.subfamily]
                .into_iter()
                .find(|l| !l.is_empty())
                .cloned()
                .unwrap_or_else(|| plain_label(style.weight, style.italic));
            let role = role_of(
                label_or(&names.subfamily, &label),
                style.weight,
                style.italic,
            );
            self.families[fam].faces.push(FaceSource {
                path: path.clone(),
                index: face.index,
                weight: style.weight,
                italic: style.italic,
                oddity: style.oddity,
                postscript: face.post_script_name.clone(),
                role,
                legacy,
                label,
                full: names.full,
            });
        }
        self.families.sort_by_key(|f| f.name.to_lowercase());
        self.reindex();
    }

    /// Rebuild the indexes of older family names and face names, after the
    /// family list changes.
    fn reindex(&mut self) {
        self.legacy.clear();
        self.exact.clear();
        for (f, family) in self.families.iter().enumerate() {
            for (k, face) in family.faces.iter().enumerate() {
                self.legacy
                    .entry(face.legacy.to_lowercase())
                    .or_default()
                    .push((f, k));
                for name in [&face.full, &face.postscript] {
                    if !name.is_empty() {
                        self.exact.entry(name.to_lowercase()).or_insert((f, k));
                    }
                }
            }
        }
    }

    /// A catalog of specific font files, for tests and for bundled fonts.
    pub fn from_files(files: &[(&str, PathBuf, u32, u16, bool)]) -> Catalog {
        let mut catalog = Catalog::default();
        for (name, path, index, weight, italic) in files {
            let source = FaceSource {
                path: path.clone(),
                index: *index,
                weight: *weight,
                italic: *italic,
                oddity: 0,
                postscript: String::new(),
                legacy: name.to_string(),
                role: FontVariant {
                    bold: *weight >= 600,
                    italic: *italic,
                },
                label: plain_label(*weight, *italic),
                full: String::new(),
            };
            match catalog.families.iter_mut().find(|f| f.name == *name) {
                Some(f) => f.faces.push(source),
                None => catalog.families.push(Family {
                    name: name.to_string(),
                    faces: vec![source],
                    hidden: name.starts_with('.'),
                }),
            }
        }
        catalog.reindex();
        catalog
    }

    /// Every font family here, in lower case.
    pub fn family_keys(&self) -> HashSet<String> {
        self.families
            .iter()
            .map(|f| f.name.to_lowercase())
            .collect()
    }

    /// The family names a person can use, in lower case. A system font kept
    /// under a private name counts under its plain one: macOS has New York as
    /// ".New York", and Quill shows it for "New York", so "New York" is not
    /// missing. This is the same rule `Fonts::substitute` follows.
    pub fn usable_names(&self) -> HashSet<String> {
        self.families
            .iter()
            .map(|f| f.name.trim_start_matches('.').to_lowercase())
            .collect()
    }

    /// The font name and style each installed face's PostScript name stands
    /// for, keyed in lower case: "helveticaneue-bold" is Helvetica Neue in
    /// bold, and "avenir-lightoblique" is Avenir Light in italic (see
    /// `choice`). Rich text copied from other Mac apps names its fonts this
    /// way.
    /// Names that are also a family's own name are left out, as are the
    /// system's hidden interface fonts.
    pub fn postscript_names(&self) -> HashMap<String, (String, FontVariant)> {
        let families = self.family_keys();
        let mut out = HashMap::new();
        for (f, family) in self.families.iter().enumerate().filter(|(_, f)| !f.hidden) {
            for (k, face) in family.faces.iter().enumerate() {
                let key = face.postscript.to_lowercase();
                if key.is_empty() || families.contains(&key) {
                    continue;
                }
                let (font, bold, italic) = self.choice(f, k);
                out.entry(key)
                    .or_insert_with(|| (font, FontVariant { bold, italic }));
            }
        }
        out
    }

    fn find(&self, name: &str) -> Option<&Family> {
        self.families
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// The faces a font name chooses among, as `resolve` reads a name:
    ///
    /// - An older family name (name ID 1), as Word writes in a document:
    ///   "Avenir Book" is Avenir's Book and Book Oblique, and Bold and
    ///   Italic choose among those by their part in it. A part it lacks is
    ///   drawn by slanting or thickening, as Word does.
    /// - Else a family as the system lists it: "Avenir", every face.
    /// - Else a face's full or PostScript name: that face alone.
    fn find_named(&self, name: &str) -> Option<Cow<'_, Family>> {
        let key = name.to_lowercase();
        if let Some(members) = self.legacy.get(&key) {
            let mut faces: Vec<(u16, FaceSource)> = members
                .iter()
                .map(|&(f, k)| {
                    let mut face = self.families[f].faces[k].clone();
                    let weight = if face.role.bold { 700 } else { 400 };
                    // How far the face is from what its part stands for, so
                    // that of two faces with one part the nearer is chosen.
                    let off = face.weight.abs_diff(weight);
                    face.weight = weight;
                    face.italic = face.role.italic;
                    (off, face)
                })
                .collect();
            faces.sort_by_key(|(off, face)| (*off, face.oddity));
            let (f, _) = members[0];
            return Some(Cow::Owned(Family {
                name: name.to_string(),
                faces: faces.into_iter().map(|(_, face)| face).collect(),
                hidden: self.families[f].hidden,
            }));
        }
        if let Some(family) = self.find(name) {
            return Some(Cow::Borrowed(family));
        }
        let &(f, k) = self.exact.get(&key)?;
        let mut face = self.families[f].faces[k].clone();
        // One face is the plain one; Bold and Italic thicken and slant it.
        face.weight = 400;
        face.italic = false;
        Some(Cow::Owned(Family {
            name: name.to_string(),
            faces: vec![face],
            hidden: self.families[f].hidden,
        }))
    }

    /// Whether `find_named` finds anything for `name`, without copying.
    fn knows(&self, name: &str) -> bool {
        let key = name.to_lowercase();
        self.legacy.contains_key(&key) || self.find(name).is_some() || self.exact.contains_key(&key)
    }

    /// The font name, Bold and Italic that choose face `k` of family `f`
    /// exactly: its older family and its part in it, as Word names it, or
    /// where that family has two faces with the same part, its full name or
    /// else its PostScript name, whichever names it alone (a full name can
    /// also be an older family's, which `find_named` reads first).
    fn choice(&self, f: usize, k: usize) -> (String, bool, bool) {
        let face = &self.families[f].faces[k];
        let alike = self
            .legacy
            .get(&face.legacy.to_lowercase())
            .map_or(0, |members| {
                members
                    .iter()
                    .filter(|&&(g, j)| self.families[g].faces[j].role == face.role)
                    .count()
            });
        if alike <= 1 {
            return (face.legacy.clone(), face.role.bold, face.role.italic);
        }
        let alone = |n: &&String| {
            !n.is_empty() && !self.legacy.contains_key(&n.to_lowercase()) && self.find(n).is_none()
        };
        match [&face.full, &face.postscript].into_iter().find(alone) {
            Some(name) => (name.clone(), false, false),
            None => (
                self.families[f].name.clone(),
                face.weight >= 600,
                face.italic,
            ),
        }
    }
}

/// The face of `family` nearest to `bold` and `italic`: the right slant
/// first, then the nearest weight, then the plainest design. The first of
/// equals wins, so the order of a family's faces settles a tie.
fn best_face(family: &Family, bold: bool, italic: bool) -> &FaceSource {
    let want: i32 = if bold { 700 } else { 400 };
    family
        .faces
        .iter()
        .min_by_key(|f| {
            let w = (f.weight as i32 - want).unsigned_abs();
            let i = if f.italic == italic { 0 } else { 10_000 };
            (w + i, f.oddity)
        })
        .expect("families have faces")
}

/// `subfamily` if the font has one, else `label`.
fn label_or<'a>(subfamily: &'a str, label: &'a str) -> &'a str {
    if subfamily.is_empty() {
        label
    } else {
        subfamily
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FaceStyle {
    weight: u16,
    italic: bool,
    oddity: u8,
}

/// A face's weight, slant and how unusual it is, from what the font file
/// says and from the style words in its PostScript name. Many of Apple's
/// older fonts give every face the regular weight and an upright slant
/// ("Courier-Bold" says 400), so their bold faces would pass for regular
/// ones; the name tells them apart.
fn face_style(
    family: &str,
    postscript: &str,
    weight: u16,
    italic: bool,
    stretched: bool,
) -> FaceStyle {
    let squeezed: String = family.chars().filter(|c| c.is_alphanumeric()).collect();
    let suffix = match postscript.get(..squeezed.len()) {
        Some(head) if !squeezed.is_empty() && head.eq_ignore_ascii_case(&squeezed) => {
            &postscript[squeezed.len()..]
        }
        _ => postscript.rsplit_once('-').map_or("", |(_, s)| s),
    };
    // "BoldOblique" is two words, "Outline6Dot" three and "PSBoldMT" three:
    // a run of capitals is one word, less the last when lower case follows.
    let chars: Vec<char> = suffix.chars().filter(|c| c.is_alphanumeric()).collect();
    let mut words: Vec<String> = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        let starts = match i.checked_sub(1).map(|p| chars[p]) {
            None => true,
            Some(prev) if c.is_ascii_digit() != prev.is_ascii_digit() => true,
            Some(prev) if c.is_uppercase() && !prev.is_uppercase() => true,
            Some(_) => c.is_uppercase() && chars.get(i + 1).is_some_and(|n| n.is_lowercase()),
        };
        if starts {
            words.push(String::new());
        }
        words.last_mut().unwrap().extend(c.to_lowercase());
    }
    let mut named_weight = None;
    let mut named_italic = false;
    let mut odd = false;
    let mut prefix = "";
    for w in &words {
        let w = w.as_str();
        let value = match (prefix, w) {
            ("semi" | "demi", "bold") => Some(600),
            ("extra" | "ultra", "bold") => Some(800),
            ("extra" | "ultra", "light") => Some(200),
            (_, "thin" | "hairline") => Some(100),
            (_, "ultralight" | "extralight") => Some(200),
            (_, "light") => Some(300),
            (_, "medium") => Some(500),
            (_, "semibold" | "demibold" | "demi") => Some(600),
            (_, "bold") => Some(700),
            (_, "extrabold" | "ultrabold") => Some(800),
            (_, "black" | "heavy") => Some(900),
            _ => None,
        };
        if value.is_some() {
            named_weight = value;
        } else if matches!(w, "italic" | "it" | "oblique" | "inclined" | "slanted") {
            named_italic = true;
        } else if !matches!(
            w,
            "regular"
                | "roman"
                | "plain"
                | "normal"
                | "book"
                | "semi"
                | "demi"
                | "extra"
                | "ultra"
                | "mt"
                | "ps"
                | "std"
                | "pro"
        ) {
            odd = true;
        }
        prefix = w;
    }
    FaceStyle {
        // Trust a weight the file gives; read the name only when it gives
        // the default.
        weight: if weight == 400 {
            named_weight.unwrap_or(400)
        } else {
            weight
        },
        italic: italic || named_italic,
        oddity: u8::from(odd) + 2 * u8::from(stretched),
    }
}

/// Most font files Quill will pick up from the extra sources in one go, so
/// pointing a source at a whole disk can't hang the scan.
pub const MAX_SOURCE_FONT_FILES: usize = 20_000;
/// Most folders Quill will look in across all the extra sources. A big
/// font library with a folder per family fits; a whole disk does not.
pub const MAX_SOURCE_FOLDERS: usize = 2_000;

fn is_font_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "ttf" | "otf" | "ttc" | "otc"
        )
    })
}

/// A search of the extra font sources: the font files found, and how much
/// of the folder and file allowance it has used.
#[derive(Debug, Default)]
pub struct FontScan {
    pub files: Vec<PathBuf>,
    folders: usize,
    /// It stopped at a limit before looking everywhere.
    pub cut_short: bool,
}

/// The only places inside a macOS application bundle that hold its fonts,
/// with how many levels below the bundle each one is. The rest of a bundle
/// (Frameworks, above all) can hold thousands of files and no fonts.
const BUNDLE_FONT_FOLDERS: [(&str, u8); 2] =
    [("Contents/Resources", 2), ("Contents/Library/Fonts", 3)];

fn is_bundle(dir: &Path) -> bool {
    dir.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// The font files of one source: the file itself when the source is a
/// font file, or what `collect_font_files` finds in a folder or app.
pub fn collect_source(source: &Path, levels: u8, scan: &mut FontScan) {
    if source.is_file() {
        if scan.cut_short || !is_font_file(source) {
            return;
        }
        if scan.files.len() >= MAX_SOURCE_FONT_FILES {
            scan.cut_short = true;
            return;
        }
        scan.files.push(source.to_path_buf());
        return;
    }
    collect_font_files(source, levels, scan);
}

/// Font files in `dir` and in folders up to `levels` below it (0 means the
/// folder itself only). Shortcuts to folders are not followed, so a loop can't
/// trap the search; hidden files and folders are skipped. Inside an
/// application bundle only its font folders are searched, at their own
/// depth. The search stops at the folder and file limits.
pub fn collect_font_files(dir: &Path, levels: u8, scan: &mut FontScan) {
    if scan.cut_short {
        return;
    }
    if scan.folders >= MAX_SOURCE_FOLDERS {
        scan.cut_short = true;
        return;
    }
    scan.folders += 1;
    if is_bundle(dir) {
        for (inner, depth) in BUNDLE_FONT_FOLDERS {
            if let Some(rest) = levels.checked_sub(depth) {
                collect_font_files(&dir.join(inner), rest, scan);
            }
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if scan.cut_short {
            return;
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if levels > 0 {
                collect_font_files(&path, levels - 1, scan);
            }
        } else if is_font_file(&path) && (kind.is_file() || path.is_file()) {
            if scan.files.len() >= MAX_SOURCE_FONT_FILES {
                scan.cut_short = true;
                return;
            }
            scan.files.push(path);
        }
    }
}

/// Why `path` cannot be a font source, or None when it can. A file must be
/// a font file, anywhere but in a folder the system already loads fonts from.
/// A folder source may not be the top of a disk, the home folder or a folder holding it, a
/// folder the system already loads fonts from (or one holding such a
/// folder), or one of the big program and system folders. Those would take
/// a long search for little, or load the system's fonts twice.
pub fn source_refusal(path: &Path) -> Option<&'static str> {
    let home = ["HOME", "USERPROFILE"]
        .iter()
        .find_map(std::env::var_os)
        .map(PathBuf::from);
    let home = home.map(|h| real(&h));
    if path.is_file() {
        if !is_font_file(path) {
            return Some("It is not a font file (.ttf, .otf, .ttc or .otc).");
        }
        let (fonts, _) = system_folders(home.as_deref());
        let path = real(path);
        return fonts
            .iter()
            .any(|f| path.starts_with(f))
            .then_some("The system already loads this font.");
    }
    refusal(&real(path), home.as_deref())
}

/// The path with links and `..` worked out, so the comparisons below see
/// the same folder however it was named. A path that cannot be resolved
/// is taken as it is.
fn real(path: &Path) -> PathBuf {
    quill_core::real_path(path).unwrap_or_else(|_| path.to_path_buf())
}

fn refusal(path: &Path, home: Option<&Path>) -> Option<&'static str> {
    const DISK: &str = "It is the top of a disk.";
    let parent = path.parent();
    if parent.is_none() || path.as_os_str().is_empty() {
        return Some(DISK);
    }
    // Where removable disks and other volumes appear.
    let mounts = parent.is_some_and(|p| {
        ["/Volumes", "/mnt", "/media"]
            .iter()
            .any(|m| p == Path::new(m))
            || p.parent()
                .is_some_and(|g| g == Path::new("/media") || g == Path::new("/run/media"))
    });
    if mounts {
        return Some(DISK);
    }
    if let Some(home) = home
        && home.starts_with(path)
    {
        return Some("It is your home folder, or holds it.");
    }
    let (fonts, broad) = system_folders(home);
    if fonts
        .iter()
        .any(|f| path.starts_with(f) || f.starts_with(path))
    {
        return Some("The system already loads the fonts in it.");
    }
    if broad.iter().any(|b| b.starts_with(path)) {
        return Some("It is too large a folder to search for fonts.");
    }
    None
}

/// The folders the system loads fonts from, and the big program and system
/// folders that are too large to search.
fn system_folders(home: Option<&Path>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut fonts: Vec<PathBuf> = Vec::new();
    let mut broad: Vec<PathBuf> = Vec::new();
    let in_home = |rest: &str| home.map(|h| h.join(rest));
    if cfg!(target_os = "macos") {
        fonts.extend(
            [
                "/System/Library/Fonts",
                "/Library/Fonts",
                "/Network/Library/Fonts",
            ]
            .map(PathBuf::from),
        );
        fonts.extend(in_home("Library/Fonts"));
        broad.extend(
            ["/Applications", "/System", "/Library", "/Users", "/Volumes"].map(PathBuf::from),
        );
    } else if cfg!(windows) {
        if let Some(windows) = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot"))
        {
            let windows = real(Path::new(&windows));
            fonts.push(windows.join("Fonts"));
            broad.push(windows);
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            fonts.push(real(Path::new(&local)).join("Microsoft\\Windows\\Fonts"));
        }
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
            if let Some(dir) = std::env::var_os(var) {
                broad.push(real(Path::new(&dir)));
            }
        }
    } else {
        fonts.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        fonts.extend(in_home(".fonts"));
        fonts.extend(in_home(".local/share/fonts"));
        broad.extend(
            [
                "/usr", "/opt", "/home", "/snap", "/var", "/mnt", "/media", "/run",
            ]
            .map(PathBuf::from),
        );
    }
    (fonts, broad)
}

/// Host interface font role, independent of imported document font names.
pub const UI_FONT: &str = "Quill UI";

/// Installed look-alikes for the classic Mac fonts the original's documents use,
/// for the fonts current Office documents use (which Office carries inside
/// itself, so other apps don't have them), and the usual cross-platform
/// stand-ins. Tried in order after the name itself. Free fonts with the
/// same widths (Carlito for Calibri, Caladea for Cambria, Arimo, Tinos,
/// Cousine and Gelasio for Arial, Times New Roman, Courier New and Georgia)
/// come first when someone has installed them, so lines break where they
/// did in Word.
/// Stand-ins for the interface fonts and the Mac's system font.
#[cfg(target_os = "macos")]
const UI_SANS: &[&str] = &[
    // The system font's file is named "System Font" (San Francisco);
    // ".SF NS" is not a family on current macOS.
    "System Font",
    ".SF NS",
    ".SF Compact",
    "Helvetica Neue",
    "Helvetica",
    "Arial",
];

/// Stand-ins for the interface fonts and the Mac's system font.
#[cfg(windows)]
const UI_SANS: &[&str] = &["Segoe UI", "Arial"];

/// Stand-ins for the interface fonts and the Mac's system font.
#[cfg(target_os = "wasi")]
const UI_SANS: &[&str] = &["Arimo", "Noto Sans"];

/// Stand-ins for the interface fonts and the Mac's system font.
#[cfg(not(any(target_os = "macos", target_os = "wasi", windows)))]
const UI_SANS: &[&str] = &["Noto Sans", "DejaVu Sans", "Liberation Sans", "Arial"];

/// The font of the same widths that comes with the browser page, so lines
/// break where they do with the font the document names (docs/web.md).
#[cfg(any(test, target_os = "wasi"))]
pub fn same_widths(name: &str) -> Option<&'static [&'static str]> {
    Some(match name.to_ascii_lowercase().as_str() {
        "calibri" => &["Carlito"],
        "cambria" => &["Caladea"],
        "arial" | "helvetica" | "liberation sans" => &["Arimo"],
        "times new roman" | "times" | "liberation serif" => &["Tinos"],
        "courier new" | "courier" | "liberation mono" => &["Cousine"],
        "georgia" => &["Gelasio"],
        _ => return None,
    })
}

fn aliases(name: &str) -> &'static [&'static str] {
    #[cfg(target_os = "wasi")]
    if let Some(same) = same_widths(name) {
        return same;
    }
    match name.to_ascii_lowercase().as_str() {
        "quill ui" | ".applesystemuifont" | ".sfns-regular" | ".sf ns" | ".sf compact" => UI_SANS,
        "new york" => &[
            ".New York",
            "Times",
            "Times New Roman",
            "Liberation Serif",
            "DejaVu Serif",
        ],
        "georgia" => &[
            "Georgia",
            "Gelasio",
            "Charter",
            "Noto Serif",
            "Liberation Serif",
            "DejaVu Serif",
            "Times",
        ],
        // Legacy document font substitutions; the interface has its own role.
        "geneva" => &[
            ".SF NS",
            ".SF Compact",
            "Segoe UI",
            "Noto Sans",
            "Helvetica Neue",
            "Lucida Grande",
            "Verdana",
            "DejaVu Sans",
            "Arial",
            "Liberation Sans",
        ],
        "chicago" | "charcoal" => &[
            ".SF NS",
            ".SF Compact",
            "Segoe UI",
            "Noto Sans",
            "Helvetica Neue",
            "Lucida Grande",
            "DejaVu Sans",
            "Arial",
        ],
        "monaco" => &["Menlo", "Consolas", "DejaVu Sans Mono", "Courier New"],
        "times" => &["Times New Roman", "Liberation Serif", "DejaVu Serif"],
        "times new roman" => &["Tinos", "Times", "Liberation Serif", "DejaVu Serif"],
        "helvetica" => &["Arial", "Liberation Sans", "DejaVu Sans"],
        "arial" => &["Arimo", "Helvetica", "Liberation Sans", "DejaVu Sans"],
        "courier" => &["Courier New", "Liberation Mono", "DejaVu Sans Mono"],
        "courier new" => &["Cousine", "Courier", "Liberation Mono", "DejaVu Sans Mono"],
        "palatino" => &[
            "Palatino Linotype",
            "Book Antiqua",
            "TeX Gyre Pagella",
            "DejaVu Serif",
            "Times",
        ],
        "symbol" => &["Symbol", "Standard Symbols PS"],
        // Office's sans-serif faces.
        "calibri" | "calibri light" => &[
            "Carlito",
            "Helvetica Neue",
            "Avenir Next",
            "Segoe UI",
            "Arial",
            "Liberation Sans",
            "DejaVu Sans",
        ],
        "aptos" | "aptos display" | "aptos narrow" | "segoe ui" | "candara" | "corbel" => &[
            "Helvetica Neue",
            "Avenir Next",
            "Segoe UI",
            "Arial",
            "Liberation Sans",
            "DejaVu Sans",
        ],
        "century gothic" => &["Avenir Next", "Futura", "Helvetica Neue", "Arial"],
        // Office's serif faces.
        "cambria" => &[
            "Caladea",
            "Charter",
            "Georgia",
            "Times New Roman",
            "Liberation Serif",
            "DejaVu Serif",
            "Times",
        ],
        "constantia" => &[
            "Charter",
            "Georgia",
            "Times New Roman",
            "Liberation Serif",
            "Times",
        ],
        "book antiqua" | "palatino linotype" => {
            &["Palatino", "TeX Gyre Pagella", "DejaVu Serif", "Times"]
        }
        "garamond" => &[
            "EB Garamond",
            "Baskerville",
            "Times New Roman",
            "Liberation Serif",
            "Times",
        ],
        "consolas" | "lucida console" => &["Menlo", "Monaco", "DejaVu Sans Mono", "Courier New"],
        // Japanese and Chinese faces Office documents name.
        "ms mincho" | "ms pmincho" | "yu mincho" | "ＭＳ 明朝" | "游明朝" => {
            &["Hiragino Mincho ProN", "Noto Serif CJK JP", "Noto Serif JP"]
        }
        "ms gothic" | "ms pgothic" | "meiryo" | "yu gothic" | "ＭＳ ゴシック" | "游ゴシック" => {
            &[
                "Hiragino Sans",
                "Hiragino Kaku Gothic ProN",
                "Noto Sans CJK JP",
                "Noto Sans JP",
            ]
        }
        "simsun" | "nsimsun" | "宋体" => &["Songti SC", "STSong", "Noto Serif CJK SC"],
        "microsoft yahei" | "simhei" | "dengxian" | "微软雅黑" | "黑体" | "等线" => {
            &["PingFang SC", "Hiragino Sans GB", "Noto Sans CJK SC"]
        }
        _ => &[],
    }
}

/// Used when a font and all its aliases are missing, after the system's
/// default document font and then the system's own font.
const LAST_RESORT: &[&str] = &[
    "Times",
    "Times New Roman",
    "Liberation Serif",
    "DejaVu Serif",
    "Georgia",
    "Helvetica",
    "Arial",
    "DejaVu Sans",
];

/// Searched, in order, for characters the chosen font lacks.
const FALLBACKS: &[&str] = &[
    "Apple Symbols",
    "Segoe UI Symbol",
    "DejaVu Sans",
    "Arial Unicode MS",
    "Lucida Grande",
    "Hiragino Sans",
    "Microsoft YaHei",
    "Noto Sans CJK SC",
    "Apple Color Emoji",
];

/// One piece of a glyph outline, in font units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Line((f32, f32), (f32, f32)),
    Quad((f32, f32), (f32, f32), (f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32), (f32, f32)),
}

/// Latin standard ligatures, longest first. Drawing only looks for
/// ligatures that start with "f", so every entry must.
const STANDARD_LIGATURES: [&str; LIGATURE_COUNT] = [
    "ffi", "ffl", "ffj", "ffb", "ffh", "ffk", "fft", "ff", "fi", "fl", "fj", "fb", "fh", "fk", "ft",
];
const LIGATURE_COUNT: usize = 15;

fn standard_ligatures(data: &[u8], index: u32) -> [Option<GlyphId>; LIGATURE_COUNT] {
    use ttf_parser::{Face, Tag, gsub::SubstitutionSubtable};

    let Ok(face) = Face::parse(data, index) else {
        return [None; LIGATURE_COUNT];
    };
    let Some(table) = face.tables().gsub else {
        return [None; LIGATURE_COUNT];
    };
    let language = [b"latn", b"DFLT"]
        .into_iter()
        .filter_map(|tag| table.scripts.find(Tag::from_bytes(tag)))
        .find_map(|script| script.default_language);
    let Some(feature) = language.and_then(|language| {
        language
            .feature_indices
            .into_iter()
            .filter_map(|i| table.features.get(i))
            .find(|feature| feature.tag == Tag::from_bytes(b"liga"))
    }) else {
        return [None; LIGATURE_COUNT];
    };

    STANDARD_LIGATURES.map(|text| {
        let mut chars = text.chars();
        let first = face.glyph_index(chars.next()?)?;
        let rest: Vec<_> = chars.map(|c| face.glyph_index(c)).collect::<Option<_>>()?;
        for lookup in feature
            .lookup_indices
            .into_iter()
            .filter_map(|i| table.lookups.get(i))
        {
            for subtable in lookup.subtables.into_iter::<SubstitutionSubtable>() {
                let SubstitutionSubtable::Ligature(sub) = subtable else {
                    continue;
                };
                if let Some(set) = sub
                    .coverage
                    .get(first)
                    .and_then(|i| sub.ligature_sets.get(i))
                    && let Some(ligature) = set
                        .into_iter()
                        .find(|ligature| ligature.components.into_iter().eq(rest.iter().copied()))
                    && ligature.glyph.0 != 0
                    && ligature.glyph.0 < face.number_of_glyphs()
                {
                    return Some(GlyphId(ligature.glyph.0));
                }
            }
        }
        None
    })
}

/// Most GPOS kerning pairs one face remembers. A few hundred kilobytes at
/// most, and many times the pairs a page of Latin text uses.
const KERN_PAIRS_KEPT: usize = 16_384;

/// The GPOS lookups behind a font's `kern` feature, for every script's
/// default language. Most modern fonts keep their pair kerning here and
/// have no old `kern` table at all. Empty when the font has none.
fn gpos_kern_lookups(face: &ttf_parser::Face) -> Vec<u16> {
    use ttf_parser::Tag;

    let Some(table) = face.tables().gpos else {
        return Vec::new();
    };
    let kern = Tag::from_bytes(b"kern");
    let mut found = Vec::new();
    for script in table.scripts {
        let Some(language) = script.default_language else {
            continue;
        };
        for feature in language
            .feature_indices
            .into_iter()
            .filter_map(|i| table.features.get(i))
            .filter(|feature| feature.tag == kern)
        {
            for lookup in feature.lookup_indices {
                if !found.contains(&lookup) {
                    found.push(lookup);
                }
            }
        }
    }
    found
}

/// The horizontal adjustment to the first glyph's advance that the font's
/// GPOS pair kerning makes between `a` and `b`, in font units. Each lookup
/// uses the first of its subtables that has the pair.
fn gpos_pair_kern(face: &ttf_parser::Face, lookups: &[u16], a: GlyphId, b: GlyphId) -> f32 {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};

    let Some(table) = face.tables().gpos else {
        return 0.0;
    };
    let (a, b) = (ttf_parser::GlyphId(a.0), ttf_parser::GlyphId(b.0));
    let mut total = 0.0;
    for lookup in lookups.iter().filter_map(|&i| table.lookups.get(i)) {
        for subtable in lookup.subtables.into_iter::<PositioningSubtable>() {
            let PositioningSubtable::Pair(pair) = subtable else {
                continue;
            };
            let adjustment = match pair {
                PairAdjustment::Format1 { coverage, sets } => coverage
                    .get(a)
                    .and_then(|i| sets.get(i))
                    .and_then(|set| set.get(b)),
                PairAdjustment::Format2 {
                    coverage,
                    classes,
                    matrix,
                } => coverage
                    .get(a)
                    .and_then(|_| matrix.get((classes.0.get(a), classes.1.get(b)))),
            };
            if let Some((first, _)) = adjustment {
                total += f32::from(first.x_advance);
                break;
            }
        }
    }
    total
}

/// Whether `c` is what makes several characters one emoji: the joiner, the
/// emoji selector, the keycap mark, a flag letter, a skin tone or a tag.
fn joins_emoji(c: char) -> bool {
    matches!(c,
        '\u{200D}' | '\u{FE0F}' | '\u{20E3}'
        | '\u{1F1E6}'..='\u{1F1FF}'
        | '\u{1F3FB}'..='\u{1F3FF}'
        | '\u{E0020}'..='\u{E007F}')
}

/// Text that the color emoji font draws as a single picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmojiSequence {
    /// The bytes of the text it covers.
    pub start: usize,
    pub end: usize,
    pub face: FaceKey,
    pub glyph: GlyphId,
}

/// A face ready for measuring and drawing.
pub struct LoadedFace {
    pub font: FontRef<'static>,
    /// The font file's bytes and the face's index in it (a collection
    /// holds several), for reading tables `font` does not show.
    pub data: &'static [u8],
    pub index: u32,
    /// A name for the face: its file's name, with the weight it was
    /// loaded at when that is not the default. For PDF font names.
    pub name: String,
    pub units_per_em: f32,
    /// Distance above the baseline, in font units (positive).
    pub ascent: f32,
    /// Distance below the baseline, in font units (positive).
    pub descent: f32,
    pub line_gap: f32,
    /// The ascent and descent a line is given, in ems, where they are not
    /// the font's own; see `word_line`.
    line_em: Option<(f32, f32)>,
    /// For a symbol font, the glyph for each one-byte code: Wingdings'
    /// pictures, or Zapf Dingbats' and Symbol's in their old Mac table.
    /// Word stores a symbol as the letter it is typed with ("J" in
    /// Wingdings is a smiley), so these codes draw the symbol, not a
    /// letter borrowed from another font. 0 where the font has nothing.
    symbols: Option<Box<[u16; 256]>>,
    standard_ligatures: [Option<GlyphId>; LIGATURE_COUNT],
    /// The face parsed for the tables `font` does not show: GPOS, `morx`.
    parsed: Option<ttf_parser::Face<'static>>,
    /// How this face draws a superscript or subscript; see `script_sizes_of`.
    scripts: quill_core::ScriptSizes,
    /// The lookups of the GPOS `kern` feature. When there are any they
    /// replace the old `kern` table.
    gpos_kern: Vec<u16>,
    /// Pairs already looked up, since reading GPOS for every pair of a long
    /// document is slow. In font units. Holds at most `KERN_PAIRS_KEPT`
    /// pairs: see `Fonts::kern`.
    gpos_pairs: std::sync::Mutex<HashMap<(u16, u16), f32>>,
}

impl LoadedFace {
    pub fn standard_ligatures(&self, text: &str) -> impl Iterator<Item = (usize, GlyphId)> {
        STANDARD_LIGATURES
            .into_iter()
            .zip(self.standard_ligatures)
            .filter_map(move |(letters, glyph)| {
                glyph
                    .filter(|_| text.starts_with(letters))
                    .map(|glyph| (letters.len(), glyph))
            })
    }

    /// Every standard ligature this face has, with the letters it stands for.
    pub fn standard_ligature_glyphs(&self) -> impl Iterator<Item = (&'static str, GlyphId)> {
        STANDARD_LIGATURES
            .into_iter()
            .zip(self.standard_ligatures)
            .filter_map(|(letters, glyph)| glyph.map(|glyph| (letters, glyph)))
    }

    /// The glyph for `c` in this face; 0 if it has none.
    pub fn glyph_id(&self, c: char) -> GlyphId {
        if let Some(map) = &self.symbols {
            let code = c as u32;
            // Word writes symbols as F0xx too, Unicode's private use area.
            let byte = match code {
                0x20..=0xFF => Some(code),
                0xF020..=0xF0FF => Some(code - 0xF000),
                _ => None,
            };
            if let Some(g) = byte.map(|b| map[b as usize]).filter(|&g| g != 0) {
                return GlyphId(g);
            }
        }
        self.font.glyph_id(c)
    }
}

/// The one-byte codes of a symbol font, or None for an ordinary one. A
/// font is a symbol font when it says so (a Windows symbol table, as in
/// Wingdings and Webdings), or when its Unicode table draws no plain
/// letters but its old Mac table does: Apple's Zapf Dingbats and Symbol,
/// whose letters are dingbats and Greek.
fn symbol_codes(data: &[u8], index: u32) -> Option<Box<[u16; 256]>> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    let tables: Vec<_> = face.tables().cmap?.subtables.into_iter().collect();
    let windows = tables
        .iter()
        .find(|t| t.platform_id == ttf_parser::PlatformId::Windows && t.encoding_id == 0);
    let mac = tables
        .iter()
        .find(|t| t.platform_id == ttf_parser::PlatformId::Macintosh && t.encoding_id == 0);
    // A font that draws plain letters through Unicode is a text font,
    // whatever other tables it carries.
    if ('a'..='z').any(|c| face.glyph_index(c).is_some_and(|g| g.0 != 0)) {
        return None;
    }
    let lookup: Box<dyn Fn(u32) -> Option<ttf_parser::GlyphId>> = match (windows, mac) {
        (Some(w), _) => Box::new(move |b| w.glyph_index(0xF000 + b).or_else(|| w.glyph_index(b))),
        (None, Some(m)) => {
            let letters = ('a'..='z')
                .filter(|&c| m.glyph_index(c as u32).is_some_and(|g| g.0 != 0))
                .count();
            if letters < 13 {
                return None;
            }
            Box::new(move |b| m.glyph_index(b))
        }
        (None, None) => return None,
    };
    let mut map = Box::new([0u16; 256]);
    for b in 0x20..=0xFFu32 {
        map[b as usize] = lookup(b).map_or(0, |g| g.0);
    }
    Some(map)
}

/// Whether the face at `index` in the font file at `path` draws `name`
/// as words: whether its Unicode table has every letter of the name. A
/// symbol font does not: Wingdings, Webdings and Word's Symbol map their
/// pictures only through a Windows symbol table, and Apple's Zapf Dingbats
/// and Symbol only through an old Mac one. Nor do Arabic, Hebrew or other
/// fonts named in letters they do not have. (The OS/2 character sets were
/// tried first and are no guide: Courier has no OS/2 table, and STIX
/// General draws text but claims the Symbol set.) So a name never comes
/// out as pictures, boxes or stand-in letters. Only the table directory
/// and cmap are read, not the whole file.
fn draws_name(path: &std::path::Path, index: u32, name: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut read = |at: u64, len: usize| -> Option<Vec<u8>> {
        // A cmap bigger than this is no ordinary font's.
        if len > 16 << 20 {
            return None;
        }
        let mut buf = vec![0; len];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut buf).ok()?;
        Some(buf)
    };
    let u32_at = |b: &[u8], i: usize| -> Option<u32> {
        Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
    };
    let Some(head) = read(0, 12) else {
        return false;
    };
    // A collection lists where each face's table directory starts.
    let start = if &head[..4] == b"ttcf" {
        match read(12 + 4 * index as u64, 4).and_then(|b| u32_at(&b, 0)) {
            Some(at) => at as u64,
            None => return false,
        }
    } else {
        0
    };
    let Some(dir) = read(start, 12) else {
        return false;
    };
    let tables = u16::from_be_bytes([dir[4], dir[5]]) as usize;
    let Some(records) = read(start + 12, tables.min(512) * 16) else {
        return false;
    };
    let Some(cmap) = records
        .as_chunks::<16>()
        .0
        .iter()
        .find(|r| &r[..4] == b"cmap")
        .and_then(|r| Some((u32_at(r, 8)? as u64, u32_at(r, 12)? as usize)))
    else {
        return false;
    };
    let Some(cmap) = read(cmap.0, cmap.1) else {
        return false;
    };
    let Some(cmap) = ttf_parser::cmap::Table::parse(&cmap) else {
        return false;
    };
    name.chars().filter(|c| !c.is_whitespace()).all(|c| {
        cmap.subtables
            .into_iter()
            .filter(|t| t.is_unicode())
            .any(|t| t.glyph_index(c as u32).is_some_and(|g| g.0 != 0))
    })
}

/// The line Word gives three Mac fonts whose own measurements leave none of
/// the usual room between lines: Helvetica gets 1.2 times its size, and
/// Times and Courier the lines of their Windows namesakes. Measured in
/// Word, which agrees with the other fonts' own measurements.
fn word_line(path: &std::path::Path) -> Option<(f32, f32)> {
    match path.file_name()?.to_str()? {
        "Helvetica.ttc" => Some((0.95, 0.25)),
        "Times.ttc" => Some((0.90, 0.25)),
        "Courier.ttc" => Some((0.833, 0.30)),
        _ => None,
    }
}

/// Vertical metrics of a face at a size, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

pub struct Fonts {
    catalog: Catalog,
    faces: Vec<LoadedFace>,
    loaded: HashMap<(PathBuf, u32, u16), FaceId>,
    resolved: HashMap<(String, bool, bool), FaceKey>,
    fallback_faces: Option<Vec<FaceId>>,
    /// The color emoji font, once looked for (None inside: there is none).
    emoji_face: Option<Option<FaceKey>>,
    /// List the system's private fonts too (see `family_names`).
    show_private: bool,
}

/// Font bytes live for the whole run, so faces can borrow them as `'static`.
/// A file is read once however many faces use it. Fonts you installed get a
/// private copy: they can be replaced or truncated while Quill is open, which
/// can turn a live memory map into a process-killing SIGBUS. The Mac's own
/// fonts sit on the sealed system volume and cannot change under us, so they
/// are mapped instead: only the pages a document touches are read in, which
/// matters for a 190 MB emoji font or a 55 MB CJK one.
fn map_file(path: &PathBuf) -> Option<&'static [u8]> {
    static MAPS: OnceLock<std::sync::Mutex<HashMap<PathBuf, &'static [u8]>>> = OnceLock::new();
    let maps = MAPS.get_or_init(Default::default);
    let mut maps = maps.lock().ok()?;
    if let Some(data) = maps.get(path) {
        return Some(data);
    }
    let data = match map_immutable(path) {
        Some(data) => data,
        None => Box::leak(std::fs::read(path).ok()?.into_boxed_slice()),
    };
    maps.insert(path.clone(), data);
    Some(data)
}

/// Map a font file from the Mac's read-only system volume.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn map_immutable(path: &Path) -> Option<&'static [u8]> {
    if !path.starts_with("/System/") {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: the file is on the sealed system volume, which nothing can
    // modify or truncate while the process runs.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let map: &'static memmap2::Mmap = Box::leak(Box::new(map));
    Some(&map[..])
}

#[cfg(not(target_os = "macos"))]
fn map_immutable(_: &Path) -> Option<&'static [u8]> {
    None
}

impl Fonts {
    pub fn new(catalog: Catalog) -> Fonts {
        Fonts {
            catalog,
            faces: Vec::new(),
            loaded: HashMap::new(),
            resolved: HashMap::new(),
            fallback_faces: None,
            emoji_face: None,
            show_private: false,
        }
    }

    /// Whether the font lists include the private system fonts (names that
    /// start with a dot). Text can use them either way; this only decides
    /// whether a person picks them from a menu.
    pub fn set_show_private(&mut self, on: bool) {
        self.show_private = on;
    }

    /// Family names for the Font menu, sorted, without private system fonts
    /// unless `set_show_private` turned them on.
    pub fn family_names(&self) -> Vec<&str> {
        self.catalog
            .families
            .iter()
            .filter(|f| !f.hidden || self.show_private)
            .map(|f| f.name.as_str())
            .collect()
    }

    /// The visible installed families, each with every one of its faces
    /// and the font name, Bold and Italic that choose it (see `choice`).
    pub fn family_info(&self) -> Vec<FontFamilyInfo> {
        let catalog = &self.catalog;
        catalog
            .families
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.hidden || self.show_private)
            .map(|(i, f)| {
                let mut order: Vec<usize> = (0..f.faces.len()).collect();
                order.sort_by_key(|&k| {
                    let face = &f.faces[k];
                    (face.weight, face.italic, face.oddity, face.label.clone())
                });
                let faces = order
                    .into_iter()
                    .map(|k| {
                        let face = &f.faces[k];
                        let (font, bold, italic) = catalog.choice(i, k);
                        FaceChoice {
                            label: face.label.clone(),
                            font,
                            bold,
                            italic,
                            postscript: face.postscript.clone(),
                        }
                    })
                    .collect();
                // The plain face is the one a menu shows the name in.
                let face = f
                    .faces
                    .iter()
                    .min_by_key(|face| (face.italic, face.oddity, face.weight.abs_diff(400)));
                FontFamilyInfo {
                    name: f.name.clone(),
                    faces,
                    draws_name: face
                        .is_some_and(|face| draws_name(&face.path, face.index, &f.name)),
                }
            })
            .collect()
    }

    /// True when a family by this name (or a look-alike) is installed.
    pub fn has_family(&self, name: &str) -> bool {
        self.catalog.knows(name)
    }

    pub fn face(&self, id: FaceId) -> &LoadedFace {
        &self.faces[id as usize]
    }

    /// What shows in place of a font that is not installed and has no
    /// look-alike: the default document font, else the system's own font,
    /// else any font a person can see in the font menu. Private system fonts
    /// are not chosen by name, so a missing font never reads as ".Something".
    fn last_resort(&self) -> Option<&Family> {
        let public = |n: &&str| self.catalog.find(n).filter(|f| !f.hidden);
        std::iter::once(quill_core::default_font())
            .chain(aliases(UI_FONT).iter().copied())
            .chain(LAST_RESORT.iter().copied())
            .find_map(|n| public(&n))
            .or_else(|| self.catalog.families.iter().find(|f| !f.hidden))
            .or_else(|| self.catalog.families.first())
    }

    /// The installed family shown in place of `name`, chosen the way
    /// `resolve` chooses it. None when `name` is installed, or when the
    /// stand-in is the same design under a private name (macOS keeps New
    /// York as ".New York").
    pub fn substitute(&self, name: &str) -> Option<&str> {
        if self.catalog.knows(name) {
            return None;
        }
        // A private system font a Mac app named in copied text is the Mac's
        // own font, not a missing one.
        if cfg!(target_os = "macos") && name.starts_with('.') {
            return None;
        }
        let found = aliases(name)
            .iter()
            .find_map(|n| self.catalog.find(n))
            .or_else(|| self.last_resort())?;
        if found
            .name
            .trim_start_matches('.')
            .eq_ignore_ascii_case(name)
        {
            return None;
        }
        Some(&found.name)
    }

    /// The face to use for `name` in bold and/or italic.
    pub fn resolve(&mut self, name: &str, bold: bool, italic: bool) -> FaceKey {
        let key = (name.to_lowercase(), bold, italic);
        if let Some(k) = self.resolved.get(&key) {
            return *k;
        }
        let found = self
            .catalog
            .find_named(name)
            .map(Cow::into_owned)
            .or_else(|| {
                aliases(name)
                    .iter()
                    .find_map(|n| self.catalog.find(n).cloned())
            })
            .or_else(|| self.last_resort().cloned());
        let result = match found {
            Some(family) => {
                self.pick_face(&family, bold, italic, name.eq_ignore_ascii_case(UI_FONT))
            }
            None => FaceKey::default(),
        };
        self.resolved.insert(key, result);
        result
    }

    /// A glyph's outline in font units (y up), for drawing it as vectors,
    /// and the face's units per em. None for glyphs with no outline.
    pub fn outline(&self, key: FaceKey, id: GlyphId) -> Option<(f32, Vec<Curve>)> {
        let face = self.face(key.face);
        let o = face.font.outline(id)?;
        let p = |q: ab_glyph::Point| (q.x, q.y);
        let curves = o
            .curves
            .iter()
            .map(|c| match *c {
                ab_glyph::OutlineCurve::Line(a, b) => Curve::Line(p(a), p(b)),
                ab_glyph::OutlineCurve::Quad(a, b, c) => Curve::Quad(p(a), p(b), p(c)),
                ab_glyph::OutlineCurve::Cubic(a, b, c, d) => Curve::Cubic(p(a), p(b), p(c), p(d)),
            })
            .collect();
        Some((face.units_per_em, curves))
    }

    /// A face `resolve` has already found, for drawing code that cannot
    /// load new ones. Falls back to the first face.
    pub fn find_resolved(&self, name: &str, bold: bool, italic: bool) -> FaceKey {
        self.resolved
            .get(&(name.to_lowercase(), bold, italic))
            .copied()
            .unwrap_or_default()
    }

    fn pick_face(&mut self, family: &Family, bold: bool, italic: bool, interface: bool) -> FaceKey {
        let want = if bold { 700 } else { 400 };
        let best = best_face(family, bold, italic);
        let mut real_bold = best.weight >= 600;
        let real_italic = best.italic;
        let mut weight_axis = 0;
        if interface && self.is_variable_weight(best) {
            // System variable fonts need an explicit regular UI instance;
            // their file default is not necessarily the platform's regular weight.
            weight_axis = want as u16;
            real_bold = bold;
        } else if bold && !real_bold && self.is_variable_weight(best) {
            weight_axis = 700;
            real_bold = true;
        }
        let Some(face) = self.load(best, weight_axis) else {
            return FaceKey::default();
        };
        FaceKey {
            face,
            fake_bold: bold && !real_bold,
            fake_italic: italic && !real_italic,
        }
    }

    fn is_variable_weight(&self, src: &FaceSource) -> bool {
        map_file(&src.path)
            .and_then(|data| FontRef::try_from_slice_and_index(data, src.index).ok())
            .is_some_and(|f| {
                f.variations()
                    .iter()
                    .any(|a| &a.tag == b"wght" && a.max_value >= 700.0)
            })
    }

    fn load(&mut self, src: &FaceSource, weight_axis: u16) -> Option<FaceId> {
        let key = (src.path.clone(), src.index, weight_axis);
        if let Some(id) = self.loaded.get(&key) {
            return Some(*id);
        }
        let data = map_file(&src.path)?;
        let mut font = FontRef::try_from_slice_and_index(data, src.index).ok()?;
        if weight_axis != 0 {
            font.set_variation(b"wght", weight_axis as f32);
        }
        // Variable fonts with an optical size axis (like macOS's New York)
        // default to their display design; text sizes read better.
        font.set_variation(b"opsz", 12.0);
        let units_per_em = font.units_per_em().unwrap_or(1000.0);
        let stem = src
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = match (src.index, weight_axis) {
            (0, 0) => stem,
            (i, 0) => format!("{stem}-{i}"),
            (i, w) => format!("{stem}-{i}-{w}"),
        };
        let parsed = ttf_parser::Face::parse(data, src.index).ok();
        let gpos_kern = parsed.as_ref().map(gpos_kern_lookups).unwrap_or_default();
        let scripts = parsed
            .as_ref()
            .map_or(quill_core::ScriptSizes::WORD, script_sizes_of);
        let face = LoadedFace {
            parsed,
            scripts,
            gpos_kern,
            gpos_pairs: Default::default(),
            data,
            index: src.index,
            name,
            ascent: font.ascent_unscaled(),
            descent: -font.descent_unscaled(),
            line_gap: font.line_gap_unscaled(),
            line_em: word_line(&src.path),
            units_per_em,
            symbols: symbol_codes(data, src.index),
            standard_ligatures: standard_ligatures(data, src.index),
            font,
        };
        self.faces.push(face);
        let id = (self.faces.len() - 1) as FaceId;
        self.loaded.insert(key, id);
        Some(id)
    }

    /// The glyph for `c` in `key`, or in a fallback font when `key`'s face
    /// lacks it. Returns the face actually used.
    pub fn glyph(&mut self, key: FaceKey, c: char) -> (FaceKey, GlyphId) {
        let id = self.faces.get(key.face as usize).map(|f| f.glyph_id(c));
        match id {
            Some(id) if id.0 != 0 => (key, id),
            _ => {
                for face in self.fallbacks() {
                    let g = self.faces[face as usize].glyph_id(c);
                    if g.0 != 0 {
                        return (FaceKey { face, ..key }, g);
                    }
                }
                (key, GlyphId(0))
            }
        }
    }

    fn fallbacks(&mut self) -> Vec<FaceId> {
        if self.fallback_faces.is_none() {
            let mut list = Vec::new();
            for name in FALLBACKS {
                if let Some(family) = self.catalog.find(name).cloned() {
                    list.push(self.pick_face(&family, false, false, false).face);
                }
            }
            self.fallback_faces = Some(list);
        }
        self.fallback_faces.clone().unwrap_or_default()
    }

    /// The color emoji font, if the system has one that keeps its sequences
    /// in a `morx` table (Apple Color Emoji).
    fn emoji_face(&mut self) -> Option<FaceKey> {
        if self.emoji_face.is_none() {
            let family = self.catalog.find("Apple Color Emoji").cloned();
            let found = family
                .map(|family| self.pick_face(&family, false, false, false))
                .filter(|key| {
                    self.faces[key.face as usize]
                        .parsed
                        .as_ref()
                        .is_some_and(|parsed| parsed.tables().morx.is_some())
                });
            self.emoji_face = Some(found);
        }
        self.emoji_face.flatten()
    }

    /// The parts of `text` that the color emoji font draws as one picture:
    /// a flag, a family, a skin tone, a symbol in its emoji form, a keycap.
    /// Single characters are not listed; they draw as themselves.
    pub fn emoji_sequences(&mut self, text: &str) -> Vec<EmojiSequence> {
        let mut found = Vec::new();
        if text.is_ascii() {
            return found;
        }
        let candidates: Vec<(usize, &str)> = text
            .grapheme_indices(true)
            .filter(|(_, g)| g.chars().nth(1).is_some() && g.chars().any(joins_emoji))
            .collect();
        if candidates.is_empty() {
            return found;
        }
        let Some(key) = self.emoji_face() else {
            return found;
        };
        let face = &self.faces[key.face as usize];
        let Some(parsed) = &face.parsed else {
            return found;
        };
        for (start, grapheme) in candidates {
            let ids: Vec<u16> = grapheme.chars().map(|c| face.glyph_id(c).0).collect();
            // Every character must be one the emoji font has, or the
            // sequence is ordinary text with marks, such as an accent.
            if ids.contains(&0) {
                continue;
            }
            if let Some(&[one]) = crate::morx::shape(parsed, &ids).as_deref()
                && one.glyph != 0
            {
                found.push(EmojiSequence {
                    start,
                    end: start + grapheme.len(),
                    face: key,
                    glyph: GlyphId(one.glyph),
                });
            }
        }
        found
    }

    /// The glyph for `c` in exactly this face (no fallback); 0 if missing.
    pub fn glyph_in(&self, key: FaceKey, c: char) -> GlyphId {
        self.faces
            .get(key.face as usize)
            .map_or(GlyphId(0), |f| f.glyph_id(c))
    }

    /// Advance width of a glyph at `size` points, in points.
    pub fn advance(&self, key: FaceKey, glyph: GlyphId, size: f32) -> f32 {
        let face = &self.faces[key.face as usize];
        let adv = face.font.h_advance_unscaled(glyph) * size / face.units_per_em;
        if key.fake_bold {
            adv + bold_offset(size)
        } else {
            adv
        }
    }

    /// A glyph's actual visible outline at `size` points. This includes the
    /// synthetic slant and weight used when the family lacks that face.
    pub fn ink_bounds(&self, key: FaceKey, glyph: GlyphId, size: f32) -> Option<InkBounds> {
        let face = &self.faces[key.face as usize];
        let outline = face.font.outline(glyph)?;
        let scale = size / face.units_per_em;
        let shear = if key.fake_italic {
            crate::ITALIC_SHEAR
        } else {
            0.0
        };
        let b = outline.bounds;
        let xs = [
            b.min.x + b.min.y * shear,
            b.max.x + b.min.y * shear,
            b.min.x + b.max.y * shear,
            b.max.x + b.max.y * shear,
        ];
        let left = xs.into_iter().fold(f32::INFINITY, f32::min) * scale;
        let mut right = xs.into_iter().fold(f32::NEG_INFINITY, f32::max) * scale;
        let bottom = b.min.y.min(b.max.y) * scale;
        let top = b.min.y.max(b.max.y) * scale;
        if key.fake_bold {
            right += bold_offset(size);
        }
        Some(InkBounds {
            left,
            bottom,
            right,
            top,
        })
    }

    /// Kerning between two glyphs of the same face, in points.
    pub fn kern(&self, key: FaceKey, a: GlyphId, b: GlyphId, size: f32) -> f32 {
        let face = &self.faces[key.face as usize];
        let units = match &face.parsed {
            Some(parsed) if !face.gpos_kern.is_empty() => {
                let mut pairs = face.gpos_pairs.lock().unwrap_or_else(|e| e.into_inner());
                match pairs.get(&(a.0, b.0)) {
                    Some(&units) => units,
                    None => {
                        let units = gpos_pair_kern(parsed, &face.gpos_kern, a, b);
                        // A font with thousands of glyphs (CJK) can meet
                        // millions of different pairs in one document, so
                        // start over when the cache is full rather than let
                        // it grow without end. Ordinary text needs far fewer.
                        if pairs.len() >= KERN_PAIRS_KEPT {
                            pairs.clear();
                        }
                        pairs.insert((a.0, b.0), units);
                        units
                    }
                }
            }
            _ => face.font.kern_unscaled(a, b),
        };
        units * size / face.units_per_em
    }

    /// How a superscript or subscript in this face is drawn.
    pub fn script_sizes(&self, key: FaceKey) -> quill_core::ScriptSizes {
        self.faces
            .get(key.face as usize)
            .map_or(quill_core::ScriptSizes::WORD, |f| f.scripts)
    }

    pub fn vmetrics(&self, key: FaceKey, size: f32) -> VMetrics {
        let face = &self.faces[key.face as usize];
        if let Some((ascent, descent)) = face.line_em {
            return VMetrics {
                ascent: ascent * size,
                descent: descent * size,
                line_gap: 0.0,
            };
        }
        let s = size / face.units_per_em;
        VMetrics {
            ascent: face.ascent * s,
            descent: face.descent * s,
            line_gap: face.line_gap * s,
        }
    }
}

/// A face's superscript and subscript amounts. Word draws them from the
/// font's OS/2 table: the size it gives, and offsets that the usual
/// amounts cap (35% up, 7.5% down). Measured from Word for Mac's PDFs, this
/// matches Arial, Times New Roman, Verdana, Georgia and Aptos exactly and
/// Calibri and Courier New within a few percent; fonts that say nothing
/// get the usual amounts.
fn script_sizes_of(face: &ttf_parser::Face) -> quill_core::ScriptSizes {
    let usual = quill_core::ScriptSizes::WORD;
    let upem = face.units_per_em() as f32;
    let (Some(sup), Some(sub)) = (face.superscript_metrics(), face.subscript_metrics()) else {
        return usual;
    };
    let fraction = |v: i16| v as f32 / upem;
    let size = |v: i16, usual: f32| {
        let f = fraction(v);
        if (0.5..=0.8).contains(&f) { f } else { usual }
    };
    let offset = |v: i16, cap: f32| {
        let f = fraction(v);
        if f > 0.0 { f.min(cap) } else { cap }
    };
    quill_core::ScriptSizes {
        raise: offset(sup.y_offset, usual.raise),
        super_size: size(sup.y_size, usual.super_size),
        drop: offset(sub.y_offset, usual.drop),
        sub_size: size(sub.y_size, usual.sub_size),
    }
}

/// How far synthetic bold smears a glyph to the right, in points. QuickDraw
/// used one pixel at screen sizes; this scales the same idea.
pub fn bold_offset(size: f32) -> f32 {
    (size / 24.0).max(0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> Fonts {
        Fonts::new(Catalog::scan_system())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_old_mac_fonts_have_word_line_heights() {
        let mut fonts = system();
        let mut line = |name: &str| {
            let face = fonts.resolve(name, false, false);
            let m = fonts.vmetrics(face, 20.0);
            m.ascent + m.descent + m.line_gap
        };
        assert!((line("Helvetica") - 24.0).abs() < 0.05);
        assert!((line("Times") - 23.0).abs() < 0.05);
        assert!((line("Courier") - 22.66).abs() < 0.05);
        // Others keep their own.
        assert!((line("Arial") - 23.0).abs() < 0.05);
    }

    #[test]
    fn resolves_something_for_any_name() {
        let mut fonts = system();
        if fonts.family_names().is_empty() {
            return; // no fonts on this machine (a bare CI container)
        }
        let k = fonts.resolve("No Such Font Anywhere", false, false);
        let face = fonts.face(k.face);
        assert!(face.units_per_em > 0.0);
    }

    fn font_folder_tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("quill-fonts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for sub in ["", "a", "a/b", "a/b/c", ".hidden"] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
            std::fs::write(root.join(sub).join("x.ttf"), b"not a font").unwrap();
            std::fs::write(root.join(sub).join("notes.txt"), b"text").unwrap();
        }
        root
    }

    #[test]
    fn folder_search_stops_at_the_chosen_depth_and_takes_only_font_files() {
        let root = font_folder_tree("depth");
        for (levels, expected) in [(0u8, 1usize), (1, 2), (2, 3), (7, 4)] {
            let mut scan = FontScan::default();
            collect_font_files(&root, levels, &mut scan);
            let found = scan.files;
            assert_eq!(found.len(), expected, "levels {levels}");
            assert!(!scan.cut_short);
            assert!(
                found
                    .iter()
                    .all(|p| !p.to_string_lossy().contains(".hidden"))
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fonts_in_an_application_bundle_join_the_catalog() {
        let base = Catalog::scan_system();
        let Some(source) = base
            .families
            .iter()
            .flat_map(|f| f.faces.iter())
            .map(|f| f.path.clone())
            .find(|p| is_font_file(p))
        else {
            return;
        };
        let root = font_folder_tree("app-bundle");
        let bundle = root.join("Example.app");
        let fonts = bundle.join("Contents/Resources/Fonts");
        std::fs::create_dir_all(&fonts).unwrap();
        let copy = fonts.join(source.file_name().unwrap());
        std::fs::copy(&source, &copy).unwrap();

        // An empty catalog stands in for the system, which already has
        // this font and would keep its own copy.
        let empty = Catalog::default();
        let shallow = empty.with_folders(std::slice::from_ref(&bundle), 2);
        let loaded = empty.with_folders(std::slice::from_ref(&bundle), 4);
        let has_copy = |catalog: &Catalog| {
            catalog
                .families
                .iter()
                .flat_map(|family| &family.faces)
                .any(|face| face.path == copy)
        };
        assert!(!has_copy(&shallow), "bundle fonts respect the search depth");
        assert!(has_copy(&loaded), "bundle fonts load at the default depth");
        assert!(!has_copy(&empty.with_folders(&[], 4)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_font_file_source_loads_that_file_alone() {
        let base = Catalog::scan_system();
        let Some(source) = base
            .families
            .iter()
            .flat_map(|f| f.faces.iter())
            .map(|f| f.path.clone())
            .find(|p| is_font_file(p))
        else {
            return;
        };
        let root = font_folder_tree("file-source");
        let ext = source.extension().unwrap().to_string_lossy().into_owned();
        let chosen = root.join(format!("chosen.{ext}"));
        let other = root.join(format!("other.{ext}"));
        std::fs::copy(&source, &chosen).unwrap();
        std::fs::copy(&source, &other).unwrap();
        std::fs::write(root.join("notes.txt"), "not a font").unwrap();

        let mut scan = FontScan::default();
        collect_source(&chosen, 4, &mut scan);
        assert_eq!(scan.files, std::slice::from_ref(&chosen));
        let mut scan = FontScan::default();
        collect_source(&root.join("notes.txt"), 4, &mut scan);
        assert!(
            scan.files.is_empty(),
            "a file that is not a font gives nothing"
        );
        assert!(source_refusal(&root.join("notes.txt")).is_some());

        let loaded = Catalog::default().with_folders(std::slice::from_ref(&chosen), 0);
        let paths: Vec<_> = loaded
            .families
            .iter()
            .flat_map(|f| &f.faces)
            .map(|f| f.path.clone())
            .collect();
        assert!(paths.contains(&chosen));
        assert!(!paths.contains(&other));
        assert_eq!(source_refusal(&chosen), None);
        if cfg!(target_os = "macos") {
            // The system's own copy is loaded already.
            assert!(source_refusal(&source).is_some(), "{}", source.display());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extra_folders_add_families_and_dropping_them_takes_them_away() {
        let base = Catalog::scan_system();
        let Some(source) = base
            .families
            .iter()
            .flat_map(|f| f.faces.iter())
            .map(|f| f.path.clone())
            .find(|p| is_font_file(p))
        else {
            return;
        };
        let name = format!("copy.{}", source.extension().unwrap().to_string_lossy());
        let root = font_folder_tree("merge");
        let deep = root.join("a/b");
        std::fs::copy(&source, deep.join(&name)).unwrap();
        let empty = Catalog::default();
        let shallow = empty.with_folders(std::slice::from_ref(&root), 1);
        let deeper = empty.with_folders(std::slice::from_ref(&root), 3);
        let count = |c: &Catalog| c.families.iter().map(|f| f.faces.len()).sum::<usize>();
        assert_eq!(count(&shallow), 0, "too deep for one level");
        assert!(count(&deeper) > 0, "the copied font joined the list");
        assert_eq!(count(&empty.with_folders(&[], 4)), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_bundles_font_folders_are_searched() {
        let root = font_folder_tree("bundle-parts");
        let bundle = root.join("Big.app");
        for (dir, file) in [
            ("Contents/Resources/Fonts", "a.ttf"),
            ("Contents/Library/Fonts", "b.otf"),
            ("Contents/Frameworks/Thing.framework", "c.ttf"),
            ("Contents/MacOS", "d.ttf"),
        ] {
            std::fs::create_dir_all(bundle.join(dir)).unwrap();
            std::fs::write(bundle.join(dir).join(file), b"font").unwrap();
        }
        for source in [&bundle, &root] {
            let mut scan = FontScan::default();
            let levels = if source == &bundle { 4 } else { 5 };
            collect_font_files(source, levels, &mut scan);
            let names: Vec<_> = scan
                .files
                .iter()
                .filter(|p| p.starts_with(&bundle))
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names, ["a.ttf", "b.otf"], "from {}", source.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_folder_limit_stops_a_search_and_says_so() {
        let root = font_folder_tree("many-folders");
        let wide = root.join("wide");
        for i in 0..MAX_SOURCE_FOLDERS + 5 {
            std::fs::create_dir_all(wide.join(format!("f{i:05}"))).unwrap();
        }
        let mut scan = FontScan::default();
        collect_font_files(&wide, 1, &mut scan);
        assert!(scan.cut_short);
        let mut small = FontScan::default();
        collect_font_files(&root, 7, &mut small);
        assert!(small.cut_short, "the wide folder is inside it too");
        let _ = std::fs::remove_dir_all(&wide);
        let mut small = FontScan::default();
        collect_font_files(&root, 7, &mut small);
        assert!(!small.cut_short);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sources_that_are_too_broad_are_refused() {
        let home = if cfg!(windows) {
            PathBuf::from("C:\\Users\\pat")
        } else {
            PathBuf::from("/home/pat")
        };
        let at = |p: &str| refusal(Path::new(p), Some(&home));
        if cfg!(windows) {
            assert!(at("C:\\").is_some());
            assert!(at("C:\\Users").is_some());
            assert!(at("C:\\Users\\pat").is_some());
            assert!(at("C:\\Users\\pat\\Fonts").is_none());
        } else {
            for p in [
                "/",
                "/home",
                "/home/pat",
                "/Volumes/Disk",
                "/media/pat/Disk",
                "/mnt/disk",
            ] {
                assert!(at(p).is_some(), "{p}");
            }
            assert!(at("/home/pat/Fonts").is_none());
            assert!(at("/home/pat/Fonts/Families/Serif").is_none());
            assert!(at("/Volumes/Disk/Fonts").is_none());
        }
        if cfg!(target_os = "macos") {
            for p in [
                "/System/Library/Fonts",
                "/Library",
                "/Library/Fonts/Sub",
                "/Applications",
            ] {
                assert!(at(p).is_some(), "{p}");
            }
            assert!(at("/home/pat/Library/Fonts").is_some());
            assert!(at("/Applications/Word.app").is_none());
        }
        if cfg!(target_os = "linux") {
            for p in ["/usr", "/usr/share", "/usr/share/fonts/truetype", "/opt"] {
                assert!(at(p).is_some(), "{p}");
            }
            assert!(at("/home/pat/.local/share/fonts").is_some());
            assert!(at("/opt/SomeApp/fonts").is_none());
        }
    }

    #[test]
    fn the_system_then_the_oldest_source_wins_a_family() {
        let base = Catalog::scan_system();
        let Some(source) = base
            .families
            .iter()
            .flat_map(|f| f.faces.iter())
            .map(|f| f.path.clone())
            .find(|p| is_font_file(p))
        else {
            return;
        };
        let root = font_folder_tree("priority");
        let (first, second) = (root.join("first"), root.join("second"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::copy(&source, dir.join(source.file_name().unwrap())).unwrap();
        }
        let from = |c: &Catalog, dir: &Path| {
            c.families
                .iter()
                .flat_map(|f| &f.faces)
                .any(|face| face.path.starts_with(dir))
        };
        // The system has the font, so neither copy is used.
        let both = [first.clone(), second.clone()];
        let with_system = base.with_folders(&both, 1);
        assert!(!from(&with_system, &first) && !from(&with_system, &second));
        let count = |c: &Catalog| c.families.iter().map(|f| f.faces.len()).sum::<usize>();
        assert_eq!(count(&with_system), count(&base));
        // Without it, the source added first wins, whichever order the
        // files would sort in.
        let empty = Catalog::default();
        let one = empty.with_folders(&both, 1);
        assert!(from(&one, &first) && !from(&one, &second));
        let other = empty.with_folders(&[second.clone(), first.clone()], 1);
        assert!(from(&other, &second) && !from(&other, &first));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn classic_mac_names_resolve() {
        let mut fonts = system();
        if fonts.family_names().is_empty() {
            return;
        }
        for name in [
            "New York",
            "Geneva",
            "Chicago",
            "Monaco",
            "Helvetica",
            "Times",
            "Courier",
        ] {
            let k = fonts.resolve(name, false, false);
            let (_, g) = fonts.glyph(k, 'A');
            assert_ne!(g.0, 0, "{name} has no 'A'");
            assert!(fonts.advance(k, g, 12.0) > 3.0, "{name} 'A' too narrow");
        }
    }

    #[test]
    fn bold_is_real_or_faked() {
        let mut fonts = system();
        if fonts.family_names().is_empty() {
            return;
        }
        let regular = fonts.resolve("Times", false, false);
        let bold = fonts.resolve("Times", true, false);
        assert!(bold.face != regular.face || bold.fake_bold);
    }

    #[test]
    fn a_privately_named_system_font_is_usable_under_its_plain_name() {
        let path = PathBuf::from("unused.ttf");
        let catalog = Catalog::from_files(&[
            ("Times", path.clone(), 0, 400, false),
            (".New York", path, 0, 400, false),
        ]);
        let names = catalog.usable_names();
        assert!(names.contains("new york"));
        assert!(names.contains("times"));
        assert!(!names.contains("zapfino"));
    }

    #[test]
    fn private_fonts_are_listed_only_when_asked_for() {
        let path = PathBuf::from("unused.ttf");
        let mut fonts = Fonts::new(Catalog::from_files(&[
            (".SF NS", path.clone(), 0, 400, false),
            ("Arial", path, 0, 400, false),
        ]));
        assert_eq!(fonts.family_names(), ["Arial"]);
        assert_eq!(fonts.family_info().len(), 1);
        fonts.set_show_private(true);
        assert_eq!(fonts.family_names(), [".SF NS", "Arial"]);
        assert_eq!(fonts.family_info().len(), 2);
        // Naming one in text is not a missing font on the Mac.
        #[cfg(target_os = "macos")]
        assert_eq!(fonts.substitute(".AppleSystemUIFont"), None);
    }

    #[test]
    fn a_missing_font_shows_in_the_default_font_and_never_a_private_one() {
        let path = PathBuf::from("unused.ttf");
        let default = quill_core::default_font();
        let fonts = Fonts::new(Catalog::from_files(&[
            (".AardvarkUI", path.clone(), 0, 400, false),
            ("Times", path.clone(), 0, 400, false),
            (default, path.clone(), 0, 400, false),
        ]));
        assert_eq!(fonts.substitute("Zapfino"), Some(default));
        // With the default font gone, a public font stands in, not the
        // private one that sorts first.
        let fonts = Fonts::new(Catalog::from_files(&[
            (".AardvarkUI", path.clone(), 0, 400, false),
            ("Zebra Sans", path, 0, 400, false),
        ]));
        assert_eq!(fonts.substitute("Zapfino"), Some("Zebra Sans"));
    }

    /// Some of Avenir's faces as macOS has them: each with its older
    /// family (name ID 1), subfamily (ID 2) and own name (ID 17).
    fn avenir() -> Catalog {
        let face = |legacy: &str, sub: &str, label: &str, weight: u16, italic: bool, ps: &str| {
            FaceSource {
                path: PathBuf::from("unused.ttf"),
                index: 0,
                weight,
                italic,
                oddity: 0,
                postscript: ps.to_string(),
                legacy: legacy.to_string(),
                role: role_of(sub, weight, italic),
                label: label.to_string(),
                full: format!("{legacy} {}", if sub == "Regular" { "" } else { sub })
                    .trim()
                    .to_string(),
            }
        };
        let mut catalog = Catalog {
            families: vec![Family {
                name: "Avenir".into(),
                faces: vec![
                    face("Avenir Book", "Regular", "Book", 400, false, "Avenir-Book"),
                    face(
                        "Avenir Book",
                        "Oblique",
                        "Book Oblique",
                        400,
                        true,
                        "Avenir-BookOblique",
                    ),
                    face(
                        "Avenir Black",
                        "Regular",
                        "Black",
                        800,
                        false,
                        "Avenir-Black",
                    ),
                    face(
                        "Avenir Heavy",
                        "Regular",
                        "Heavy",
                        900,
                        false,
                        "Avenir-Heavy",
                    ),
                    face(
                        "Avenir Heavy",
                        "Oblique",
                        "Heavy Oblique",
                        900,
                        true,
                        "Avenir-HeavyOblique",
                    ),
                    face("Avenir", "Oblique", "Oblique", 400, true, "Avenir-Oblique"),
                    face("Avenir", "Roman", "Roman", 400, false, "Avenir-Roman"),
                ],
                hidden: false,
            }],
            ..Default::default()
        };
        catalog.reindex();
        catalog
    }

    /// The PostScript name of the face `name` draws in, and whether it is
    /// thickened or slanted to look bold or italic.
    fn drawn(catalog: &Catalog, name: &str, bold: bool, italic: bool) -> (String, bool, bool) {
        let family = catalog.find_named(name).expect("a font by that name");
        let face = best_face(&family, bold, italic);
        (
            face.postscript.clone(),
            bold && face.weight < 600,
            italic && !face.italic,
        )
    }

    #[test]
    fn a_document_naming_a_face_as_word_does_gets_that_face() {
        let catalog = avenir();
        let ps = |name, bold, italic| drawn(&catalog, name, bold, italic);
        // Word writes the older family name, and Bold and Italic choose
        // within it.
        assert_eq!(
            ps("Avenir Book", false, false),
            ("Avenir-Book".into(), false, false)
        );
        assert_eq!(
            ps("avenir book", false, true),
            ("Avenir-BookOblique".into(), false, false)
        );
        assert_eq!(
            ps("Avenir Heavy", false, true),
            ("Avenir-HeavyOblique".into(), false, false)
        );
        // A part the family lacks is drawn by thickening or slanting, as in
        // Word: Avenir Book has no bold, Avenir Black no italic.
        assert_eq!(
            ps("Avenir Book", true, false),
            ("Avenir-Book".into(), true, false)
        );
        assert_eq!(
            ps("Avenir Black", false, true),
            ("Avenir-Black".into(), false, true)
        );
        // "Avenir" is also an older family: its Roman and Oblique.
        assert_eq!(
            ps("Avenir", false, false),
            ("Avenir-Roman".into(), false, false)
        );
        assert_eq!(
            ps("Avenir", false, true),
            ("Avenir-Oblique".into(), false, false)
        );
        // A face's own PostScript or full name is that face alone.
        assert_eq!(
            ps("Avenir-HeavyOblique", false, false),
            ("Avenir-HeavyOblique".into(), false, false)
        );
        assert_eq!(
            ps("Avenir Heavy Oblique", false, false),
            ("Avenir-HeavyOblique".into(), false, false)
        );
        assert!(catalog.find_named("Avenir Light").is_none());
        let fonts = Fonts::new(catalog);
        assert!(fonts.has_family("Avenir Book"));
        assert_eq!(fonts.substitute("Avenir Book"), None);
        assert_eq!(fonts.substitute("Avenir Light"), Some("Avenir"));
    }

    #[test]
    fn the_font_menu_lists_each_real_face_and_how_to_choose_it() {
        let fonts = Fonts::new(avenir());
        let family = &fonts.family_info()[0];
        let listed: Vec<(&str, &str, bool, bool)> = family
            .faces
            .iter()
            .map(|f| (f.label.as_str(), f.font.as_str(), f.bold, f.italic))
            .collect();
        assert_eq!(
            listed,
            [
                ("Book", "Avenir Book", false, false),
                ("Roman", "Avenir", false, false),
                ("Book Oblique", "Avenir Book", false, true),
                ("Oblique", "Avenir", false, true),
                ("Black", "Avenir Black", false, false),
                ("Heavy", "Avenir Heavy", false, false),
                ("Heavy Oblique", "Avenir Heavy", false, true),
            ]
        );
        // Each choice draws the face it is listed as.
        for f in &family.faces {
            assert_eq!(
                drawn(&fonts.catalog, &f.font, f.bold, f.italic),
                (f.postscript.clone(), false, false),
                "{}",
                f.label
            );
        }
        assert_eq!(family.face_of("avenir heavy", false, true), Some(6));
        assert!(family.has_font("Avenir Book") && !family.has_font("Avenir Light"));
        // A face its older family cannot tell from another is named by its
        // full name, which chooses it alone.
        let mut catalog = avenir();
        catalog.families[0].faces[2].legacy = "Avenir Heavy".into();
        catalog.reindex();
        let fonts = Fonts::new(catalog);
        let faces = &fonts.family_info()[0].faces;
        let black = &faces[4];
        assert_eq!(
            (black.label.as_str(), black.font.as_str()),
            ("Black", "Avenir Black")
        );
        // Heavy's full name, "Avenir Heavy", is that older family's name,
        // so its PostScript name is the one that names it alone.
        let heavy = &faces[5];
        assert_eq!(
            (heavy.label.as_str(), heavy.font.as_str()),
            ("Heavy", "Avenir-Heavy")
        );
        for f in faces {
            assert_eq!(
                drawn(&fonts.catalog, &f.font, f.bold, f.italic).0,
                f.postscript,
                "{}",
                f.label
            );
        }
    }

    #[test]
    fn installed_avenir_is_found_by_the_names_word_writes() {
        let catalog = Catalog::scan_system();
        if catalog.find("Avenir").is_none() {
            return;
        }
        for name in [
            "Avenir Book",
            "Avenir Heavy",
            "Avenir Light",
            "Avenir Black",
        ] {
            assert!(catalog.knows(name), "{name}");
        }
        assert_eq!(
            drawn(&catalog, "Avenir Book", false, true).0,
            "Avenir-BookOblique"
        );
        assert_eq!(
            drawn(&catalog, "Avenir Heavy", false, false).0,
            "Avenir-Heavy"
        );
        let fonts = Fonts::new(catalog);
        let avenir = fonts
            .family_info()
            .into_iter()
            .find(|f| f.name == "Avenir")
            .unwrap();
        let labels: Vec<&str> = avenir.faces.iter().map(|f| f.label.as_str()).collect();
        assert!(
            labels.contains(&"Light Oblique") && labels.contains(&"Book"),
            "{labels:?}"
        );
        for f in &avenir.faces {
            assert_eq!(
                drawn(&fonts.catalog, &f.font, f.bold, f.italic).0,
                f.postscript
            );
        }
    }

    #[test]
    fn every_installed_face_a_menu_lists_draws_itself() {
        let fonts = Fonts::new(Catalog::scan_system());
        let mut wrong = Vec::new();
        for family in fonts.family_info() {
            for f in &family.faces {
                let drew = drawn(&fonts.catalog, &f.font, f.bold, f.italic);
                if (drew.0.as_str(), drew.1, drew.2) != (f.postscript.as_str(), false, false) {
                    wrong.push(format!("{} {}: {drew:?}", family.name, f.label));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn substitutes_name_the_font_shown_instead() {
        let path = PathBuf::from("unused.ttf");
        let fonts = Fonts::new(Catalog::from_files(&[
            ("Times", path.clone(), 0, 400, false),
            ("Arial", path.clone(), 0, 400, false),
            (".New York", path, 0, 400, false),
        ]));
        assert_eq!(fonts.substitute("Arial"), None);
        assert_eq!(fonts.substitute("New York"), None);
        // Office's fonts get a face of their kind, sans or serif.
        assert_eq!(fonts.substitute("Calibri"), Some("Arial"));
        assert_eq!(fonts.substitute("Cambria"), Some("Times"));
        // A font with no look-alike shows in the system's own font, not a
        // serif: the default document font when installed, else the system's.
        assert_eq!(fonts.substitute("Zapfino"), Some("Arial"));
        assert_eq!(fonts.substitute("Helvetica"), Some("Arial"));
    }

    #[test]
    fn family_info_reports_only_installed_style_combinations() {
        let path = PathBuf::from("unused.ttf");
        let fonts = Fonts::new(Catalog::from_files(&[
            ("Arial", path.clone(), 0, 400, false),
            ("Arial", path.clone(), 1, 700, false),
            ("Arial", path.clone(), 2, 400, true),
            ("Wingdings", path, 0, 400, false),
        ]));
        let families = fonts.family_info();
        assert_eq!(families[0].name, "Arial");
        let faces: Vec<(&str, &str, bool, bool)> = families[0]
            .faces
            .iter()
            .map(|f| (f.label.as_str(), f.font.as_str(), f.bold, f.italic))
            .collect();
        assert_eq!(
            faces,
            [
                ("Regular", "Arial", false, false),
                ("Italic", "Arial", false, true),
                ("Bold", "Arial", true, false),
            ]
        );
        assert_eq!(families[1].faces.len(), 1);
    }

    #[test]
    fn face_names_supply_styles_the_file_leaves_out() {
        let style = |family, ps, weight, italic, stretched| {
            let s = face_style(family, ps, weight, italic, stretched);
            (s.weight, s.italic, s.oddity)
        };
        // Apple's Courier says 400 and upright for every face.
        assert_eq!(
            style("Courier", "Courier", 400, false, false),
            (400, false, 0)
        );
        assert_eq!(
            style("Courier", "Courier-Bold", 400, false, false),
            (700, false, 0)
        );
        assert_eq!(
            style("Courier", "Courier-BoldOblique", 400, false, false),
            (700, true, 0)
        );
        assert_eq!(
            style("Raanana", "RaananaBold", 400, false, false),
            (700, false, 0)
        );
        assert_eq!(
            style("Avenir Next", "AvenirNext-DemiBold", 400, false, false),
            (600, false, 0)
        );
        assert_eq!(
            style(
                "Times New Roman",
                "TimesNewRomanPS-BoldItalicMT",
                700,
                true,
                false
            ),
            (700, true, 0)
        );
        // A weight the file does give is kept.
        assert_eq!(
            style("Futura", "Futura-Medium", 500, false, false),
            (500, false, 0)
        );
        // Decorative and condensed faces come after plain ones.
        assert_eq!(
            style("Hoefler Text", "HoeflerText-Ornaments", 400, false, false).2,
            1
        );
        assert_eq!(
            style(
                "Apple Braille",
                "AppleBraille-Outline6Dot",
                400,
                false,
                false
            )
            .2,
            1
        );
        assert_eq!(
            style("Futura", "Futura-CondensedMedium", 500, false, true).2,
            3
        );
        assert_eq!(
            style("Hoefler Text", "HoeflerText-Regular", 400, false, false).2,
            0
        );
    }

    #[test]
    fn a_plain_face_wins_over_a_decorative_one_of_the_same_weight() {
        let fonts = Catalog::scan_system();
        let Some(hoefler) = fonts.find("Hoefler Text") else {
            return; // not installed here
        };
        let mut fonts = Fonts::new(fonts.clone());
        let key = fonts.resolve("Hoefler Text", false, false);
        let face = fonts.face(key.face);
        assert_ne!(face.font.glyph_id('a').0, 0, "{hoefler:?}");
        let courier = fonts.resolve("Courier", true, false);
        if fonts.has_family("Courier") {
            assert!(!courier.fake_bold, "Courier's own bold face is used");
        }
    }

    #[test]
    fn symbol_and_non_latin_fonts_do_not_draw_their_names() {
        let fonts = Fonts::new(Catalog::scan_system());
        let info = fonts.family_info();
        let draws = |name: &str| info.iter().find(|f| f.name == name).map(|f| f.draws_name);

        for (name, expected) in [
            ("Helvetica", true),
            ("Georgia", true),
            ("Times New Roman", true),
            ("Courier", true),
            ("STIXGeneral", true),
            ("Arial Hebrew", false),
            ("Wingdings", false),
            ("Webdings", false),
            ("Zapf Dingbats", false),
            ("Symbol", false),
        ] {
            if let Some(d) = draws(name) {
                assert_eq!(d, expected, "{name}");
            }
        }
    }

    #[test]
    fn symbol_fonts_draw_their_symbols_for_typed_letters() {
        let mut fonts = system();
        for family in ["Wingdings", "Zapf Dingbats", "Symbol"] {
            if !fonts.has_family(family) {
                continue;
            }
            let key = fonts.resolve(family, false, false);
            // The font itself, not a stand-in: only symbol fonts carry a
            // symbol table. (Face names come from file names, which differ
            // by system: Windows keeps Wingdings in wingding.ttf.)
            let face = fonts.face(key.face);
            assert!(face.symbols.is_some(), "{family} resolved to {}", face.name);
            let j = fonts.glyph_in(key, 'J');
            assert_ne!(j.0, 0, "{family} draws J");
            // Word's private-use form of the same code draws the same.
            assert_eq!(fonts.glyph_in(key, '\u{F04A}'), j, "{family}");
            // The symbol comes from the font itself, not a fallback.
            assert_eq!(fonts.glyph(key, 'J'), (key, j));
        }
        #[cfg(target_os = "macos")]
        if fonts.has_family("Symbol") {
            // Apple's Symbol keeps its Unicode Greek as well.
            let key = fonts.resolve("Symbol", false, false);
            assert_eq!(fonts.glyph_in(key, 'a'), fonts.glyph_in(key, 'α'));
        }
        // Ordinary fonts are unchanged.
        if fonts.has_family("Times") {
            let key = fonts.resolve("Times", false, false);
            assert!(fonts.face(key.face).symbols.is_none());
            assert_eq!(fonts.glyph_in(key, '\u{F04A}').0, 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn f_ligatures_beyond_fi_and_fl_are_found_longest_first() {
        let path = PathBuf::from("/System/Library/Fonts/Supplemental/Seravek.ttc");
        if !path.is_file() {
            return;
        }
        let mut fonts = Fonts::new(Catalog::from_files(&[("Seravek", path, 0, 400, false)]));
        let key = fonts.resolve("Seravek", false, false);
        let face = fonts.face(key.face);
        let have: Vec<&str> = face.standard_ligature_glyphs().map(|(l, _)| l).collect();
        for letters in ["fj", "fb", "fh", "fk", "ffj", "ffb", "ffh", "ffk"] {
            assert!(have.contains(&letters), "{letters} missing from {have:?}");
        }
        // "ffk" is tried before "ff", so one glyph covers all three letters.
        assert_eq!(
            face.standard_ligatures("ffkx").next().map(|(n, _)| n),
            Some(3)
        );
        assert_eq!(
            face.standard_ligatures("fjord").next().map(|(n, _)| n),
            Some(2)
        );
    }

    #[test]
    fn loaded_font_bytes_survive_the_source_file_being_truncated() {
        let path = std::env::temp_dir().join(format!(
            "quill-font-copy-{}-{:?}.bin",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, b"stable font bytes").unwrap();
        let loaded = map_file(&path).unwrap();
        std::fs::write(&path, []).unwrap();
        assert_eq!(loaded, b"stable font bytes");
        std::fs::remove_file(path).unwrap();
    }

    /// The kerning between two letters of a font file, and what the old
    /// `kern` table alone says about them. None if the file is missing.
    #[cfg(target_os = "macos")]
    fn kern_of(file: &str, pair: (char, char)) -> Option<(f32, f32)> {
        let path = PathBuf::from(file);
        if !path.is_file() {
            return None;
        }
        let mut fonts = Fonts::new(Catalog::from_files(&[("K", path, 0, 400, false)]));
        let key = fonts.resolve("K", false, false);
        let face = fonts.face(key.face);
        let (a, b) = (face.glyph_id(pair.0), face.glyph_id(pair.1));
        let old = face.font.kern_unscaled(a, b);
        let units = face.units_per_em;
        Some((fonts.kern(key, a, b, units), old))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_gpos_pair_cache_stays_bounded_and_correct() {
        let path = PathBuf::from("/System/Library/Fonts/NewYork.ttf");
        if !path.is_file() {
            return;
        }
        let mut fonts = Fonts::new(Catalog::from_files(&[("K", path, 0, 400, false)]));
        let key = fonts.resolve("K", false, false);
        let (av, size) = {
            let face = fonts.face(key.face);
            ((face.glyph_id('A'), face.glyph_id('V')), face.units_per_em)
        };
        let first = fonts.kern(key, av.0, av.1, size);
        assert!(first < 0.0);
        let glyphs = fonts
            .face(key.face)
            .font
            .glyph_count()
            .min(u16::MAX as usize) as u16;
        let mut fed = 0;
        'pairs: for a in 0..glyphs {
            for b in 0..glyphs {
                fonts.kern(key, GlyphId(a), GlyphId(b), size);
                fed += 1;
                if fed > 2 * KERN_PAIRS_KEPT {
                    break 'pairs;
                }
            }
        }
        let kept = fonts.faces[key.face as usize]
            .gpos_pairs
            .lock()
            .unwrap()
            .len();
        assert!(kept <= KERN_PAIRS_KEPT, "{kept} pairs kept");
        // A pair looked up again after the cache started over is the same.
        assert_eq!(fonts.kern(key, av.0, av.1, size), first);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_font_with_only_gpos_kerning_is_kerned() {
        // New York keeps its pair kerning in GPOS and has no `kern` table.
        let Some((kern, old)) = kern_of("/System/Library/Fonts/NewYork.ttf", ('A', 'V')) else {
            return;
        };
        assert_eq!(old, 0.0);
        assert!(kern < 0.0, "A V is not kerned: {kern}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn gpos_kerning_agrees_with_the_kern_table_where_a_font_has_both() {
        // Arial carries the same pairs in both; reading GPOS must not change them.
        let Some((kern, old)) = kern_of("/System/Library/Fonts/Supplemental/Arial.ttf", ('A', 'V'))
        else {
            return;
        };
        assert!(old < 0.0);
        assert_eq!(kern, old);
    }

    /// Every stand-in named for the browser version is really in web/fonts.
    #[test]
    fn the_web_fonts_hold_the_stand_ins() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts");
        let web = Catalog::default().with_folders(&[folder], 3);
        for name in [
            "Calibri",
            "Cambria",
            "Arial",
            "Times New Roman",
            "Courier New",
            "Georgia",
        ] {
            let same = same_widths(name).unwrap();
            let family = web.find(same[0]).expect(name);
            assert_eq!(family.faces.len(), 4, "{name}");
        }
        assert_eq!(same_widths("Aptos"), None);
    }
}
