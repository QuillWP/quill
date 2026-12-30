//! Objects from Word that Quill cannot show or edit (charts, SmartArt,
//! shapes, pictures such as EMF): cut out of the part they are in with the
//! files they need, and put back when the document is saved as .docx.

use super::namespaces::RELATIONSHIPS;
use crate::export::{escape, escape_attr};
use crate::xml::{self, Element};
use crate::zip::{self, Archive};
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};
use quill_core::{Document, Kept, KeptFile, KeptLink, KeptTarget};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const VML_OFFICE: &str = "urn:schemas-microsoft-com:office:office";
/// What a kept object's relationship ids start with, before their number.
const LINK: &str = "quill-rel-";
/// Files one object may bring along, and how deep they may refer to others.
const MAX_FILES: usize = 64;
const MAX_FILE_DEPTH: usize = 6;
/// The largest part objects are cut out of: its text is held a second time.
const MAX_PART_BYTES: usize = 64 << 20;

/// The plain gray picture that stands in for an object with no likeness.
pub(crate) fn stand_in() -> Arc<[u8]> {
    static GRAY: OnceLock<Arc<[u8]>> = OnceLock::new();
    GRAY.get_or_init(|| {
        let gray = [0xE6, 0xE6, 0xE6, 0xFF].repeat(64);
        crate::png::encode_rgba(8, 8, &gray)
            .expect("the pixels fill the picture")
            .into()
    })
    .clone()
}

/// The namespaces an element is in, by prefix ("" is the default one).
type Scope = HashMap<String, String>;

/// The relationships of a part: their type, target and whether that is
/// outside the package.
type Links = HashMap<String, (String, String, bool)>;

/// Relationships an object uses, by the id it has for each, in order.
type UsedLinks = Vec<(String, (String, String, bool))>;

/// A part being read, for cutting objects out of its text.
struct Source {
    path: String,
    text: String,
    scope: Scope,
    /// Prefixes a program may ignore when it does not know them.
    ignorable: Vec<String>,
    links: Links,
    /// The VML shape types defined anywhere in the part. A shape can use
    /// one that another shape's object holds.
    shape_types: HashMap<String, (usize, usize)>,
}

/// Cuts objects out of the part being read.
#[derive(Default)]
pub(super) struct Keeper {
    /// The path of the part being read.
    pub(super) part: String,
    source: Option<Source>,
    /// The package's content types: by extension, then by part.
    types: Option<(HashMap<String, String>, HashMap<String, String>)>,
    files: HashMap<String, Arc<[u8]>>,
}

/// `target`, as a relationship of the part at `path` names it, from the
/// package root and in lower case, as the archive's names compare.
pub(super) fn resolve(path: &str, target: &str) -> String {
    let joined = match target.strip_prefix('/') {
        Some(whole) => whole.to_string(),
        None => match path.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{target}"),
            None => target.to_string(),
        },
    };
    let mut out: Vec<&str> = Vec::new();
    for piece in joined.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(piece),
        }
    }
    out.join("/").to_ascii_lowercase()
}

/// The relationships of the part at `path`. None when they do not parse.
fn links_of(zip: &Archive, path: &str) -> Option<Links> {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let Some(bytes) = zip.read(&format!("{dir}/_rels/{file}.rels")).ok()? else {
        return Some(Links::new());
    };
    let root = xml::parse(&bytes).ok()?;
    Some(
        root.children_named("Relationship")
            .filter_map(|r| {
                let get = |name| r.attr(name).map(str::to_string);
                let outside = r.attr("TargetMode") == Some("External");
                Some((get("Id")?, (get("Type")?, get("Target")?, outside)))
            })
            .collect(),
    )
}

/// The prefix of a qualified name, "" when it has none.
fn prefix(name: &str) -> &str {
    name.split_once(':').map_or("", |(p, _)| p)
}

/// The prefix an attribute declares, if it declares a namespace.
fn declares(key: &str) -> Option<&str> {
    match key {
        "xmlns" => Some(""),
        _ => key.strip_prefix("xmlns:"),
    }
}

impl Source {
    fn load(zip: &Archive, path: &str) -> Option<Source> {
        if zip.entry_size(path)? > MAX_PART_BYTES {
            return None;
        }
        let bytes = zip.read(path).ok()??;
        let text = std::str::from_utf8(xml::without_mark(&bytes))
            .ok()?
            .to_string();
        let mut source = Source {
            path: path.to_string(),
            links: links_of(zip, path)?,
            text,
            scope: Scope::new(),
            ignorable: Vec::new(),
            shape_types: HashMap::new(),
        };
        let mut reader = quick_xml::Reader::from_reader(source.text.as_bytes());
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf).ok()? {
                Event::Start(e) | Event::Empty(e) => {
                    for a in e.attributes() {
                        let a = a.ok()?;
                        let key: &str = a.key.as_ref();
                        if let Some(p) = declares(key) {
                            let uri = unescape(&a.value).ok()?.into_owned();
                            source.scope.insert(p.to_string(), uri);
                        } else if key.ends_with(":Ignorable") {
                            source.ignorable =
                                a.value.split_whitespace().map(str::to_string).collect();
                        }
                    }
                    break;
                }
                Event::Eof => return None,
                _ => {}
            }
            buf.clear();
        }
        // The strict form of the format names everything otherwise, and
        // Quill writes the common one.
        if source
            .scope
            .values()
            .any(|uri| uri.contains("purl.oclc.org"))
        {
            return None;
        }
        source.find_shape_types();
        Some(source)
    }

    fn find_shape_types(&mut self) {
        const END: &str = "</v:shapetype>";
        let mut from = 0;
        while let Some(at) = self.text[from..].find("<v:shapetype ") {
            let start = from + at;
            let Some(tag) = self.text[start..].find('>') else {
                break;
            };
            let Some(end) = self.text[start..].find(END) else {
                break;
            };
            let head = &self.text[start..start + tag];
            if let Some(id) = head
                .split(" id=\"")
                .nth(1)
                .and_then(|r| r.split('"').next())
            {
                self.shape_types
                    .entry(id.to_string())
                    .or_insert((start, start + end + END.len()));
            }
            from = start + end + END.len();
        }
    }

    /// The text of `e`, with the definition of a VML shape type it uses
    /// but does not hold.
    fn text_of(&self, e: &Element) -> Option<String> {
        let whole = self.text.get(e.at.0 as usize..e.at.1 as usize)?;
        if !whole.starts_with('<') || !whole.ends_with('>') {
            return None;
        }
        let mut text = whole.to_string();
        if e.name == "pict" {
            let mut used = BTreeSet::new();
            for piece in whole.split(" type=\"#").skip(1) {
                used.extend(piece.split('"').next());
            }
            let head = whole.find('>')? + 1;
            for id in used {
                if !whole.contains(&format!(" id=\"{id}\""))
                    && let Some(&(from, to)) = self.shape_types.get(id)
                {
                    text.insert_str(head, &self.text[from..to]);
                }
            }
        }
        Some(text)
    }
}

/// An object's text being made to stand on its own.
#[derive(Default)]
struct Portable {
    out: String,
    /// The namespaces declared inside the text.
    inner: Scope,
    /// Those declared by the first element itself.
    own: BTreeSet<String>,
    used: BTreeSet<String>,
    /// Those used where nothing in the text declares them. The rest need no
    /// declaration from outside, and giving one would add to the object
    /// each time its file is opened and saved.
    outer: BTreeSet<String>,
    /// What each open element of the text declares.
    open: Vec<Vec<String>>,
    ignorable_given: bool,
    /// The relationship ids used, in the order they get their new names.
    ids: Vec<String>,
}

impl Portable {
    /// `text` with every namespace it uses declared on its first element and
    /// its relationships renumbered. None if something in it is not defined.
    fn of(text: &str, scope: &Scope, ignorable: &[String]) -> Option<Portable> {
        let mut p = Portable::default();
        let mut reader = quick_xml::Reader::from_reader(text.as_bytes());
        let mut buf = Vec::new();
        let mut first = None;
        loop {
            let from = usize::try_from(reader.buffer_position()).ok()?;
            let event = reader.read_event_into(&mut buf).ok()?;
            let to = usize::try_from(reader.buffer_position()).ok()?;
            let raw = text.get(from..to)?;
            match event {
                Event::Eof => break,
                Event::Start(e) | Event::Empty(e) => {
                    let name = e.name();
                    let name: &str = name.as_ref();
                    if first.is_none() {
                        first = Some(1 + name.len());
                    }
                    let is_first = p.out.is_empty();
                    p.tag(raw, &e, is_first, scope)?;
                    if raw.ends_with("/>") {
                        p.open.pop();
                    }
                }
                Event::End(_) => {
                    p.open.pop();
                    p.out.push_str(raw);
                }
                _ => p.out.push_str(raw),
            }
            buf.clear();
        }
        p.declare(first?, scope, ignorable)?;
        Some(p)
    }

    /// Adds one opening tag, its relationship ids renumbered.
    fn tag(&mut self, raw: &str, e: &BytesStart, is_first: bool, scope: &Scope) -> Option<()> {
        let name = e.name();
        let name: &str = name.as_ref();
        let mut attrs = Vec::new();
        let mut declared = Vec::new();
        for a in e.attributes() {
            let a = a.ok()?;
            let key: &str = a.key.as_ref();
            if let Some(p) = declares(key) {
                let uri = unescape(&a.value).ok()?.into_owned();
                self.inner.insert(p.to_string(), uri);
                if is_first {
                    self.own.insert(p.to_string());
                }
                declared.push(p.to_string());
            }
            attrs.push((key.to_string(), a.value.to_string()));
        }
        self.open.push(declared);
        self.uses(prefix(name));
        // After each attribute, so that the next is the next text.
        let mut at = 1 + name.len();
        self.out.push_str(raw.get(..at)?);
        for (key, value) in attrs {
            let start = at + raw.get(at..)?.find(&key)? + key.len();
            let open = start + raw.get(start..)?.find(['"', '\''])? + 1;
            let end = open + value.len();
            self.out.push_str(raw.get(at..open)?);
            at = end;
            let (p, local) = key.split_once(':').unwrap_or(("", key.as_str()));
            if declares(&key).is_none() && !p.is_empty() {
                self.uses(p);
            }
            if matches!(local, "Requires" | "Ignorable" | "MustUnderstand") {
                value.split_whitespace().for_each(|p| self.uses(p));
            }
            self.ignorable_given |= is_first && local == "Ignorable";
            let uri = self.inner.get(p).or_else(|| scope.get(p));
            let refers = match uri.map(String::as_str) {
                Some(RELATIONSHIPS) => true,
                Some(VML_OFFICE) => local == "relid",
                _ => false,
            };
            if refers && !p.is_empty() && !value.is_empty() {
                let n = self.ids.iter().position(|id| *id == value);
                let n = n.unwrap_or_else(|| {
                    self.ids.push(value.clone());
                    self.ids.len() - 1
                });
                let _ = write!(self.out, "{LINK}{n}");
            } else {
                self.out.push_str(raw.get(open..end)?);
            }
        }
        self.out.push_str(raw.get(at..)?);
        Some(())
    }

    /// Notes that the element just opened uses `prefix`.
    fn uses(&mut self, prefix: &str) {
        self.used.insert(prefix.to_string());
        if !self.open.iter().flatten().any(|p| p == prefix) {
            self.outer.insert(prefix.to_string());
        }
    }

    /// Declares on the first element what it takes from around it.
    fn declare(&mut self, at: usize, scope: &Scope, ignorable: &[String]) -> Option<()> {
        let mut given = String::new();
        let ignored: Vec<&str> = ignorable
            .iter()
            .map(String::as_str)
            .filter(|p| self.used.contains(*p))
            .collect();
        if !ignored.is_empty() && !self.ignorable_given {
            let mc = scope
                .iter()
                .filter(|(p, uri)| *uri == COMPATIBILITY && !p.is_empty())
                .map(|(p, _)| p.clone())
                .min()?;
            let _ = write!(given, r#" {mc}:Ignorable="{}""#, ignored.join(" "));
            // The list names prefixes, so the element needs them too.
            self.outer.extend(ignored.into_iter().map(str::to_string));
            self.outer.insert(mc);
        }
        for p in &self.outer {
            if self.own.contains(p) || p == "xml" {
                continue;
            }
            match scope.get(p) {
                Some(uri) if p.is_empty() => {
                    let _ = write!(given, r#" xmlns="{}""#, escape_attr(uri));
                }
                Some(uri) => {
                    let _ = write!(given, r#" xmlns:{p}="{}""#, escape_attr(uri));
                }
                // Declared further in, or an element in no namespace.
                None if p.is_empty() || self.inner.contains_key(p) => {}
                None => return None,
            }
        }
        self.out.insert_str(at, &given);
        Some(())
    }
}

/// The files of one object being gathered.
#[derive(Default)]
struct Gathered {
    files: Vec<KeptFile>,
    places: HashMap<String, u32>,
}

impl Keeper {
    /// `e`, an element of the part being read, as an object to keep: its
    /// text, links and files. None if any of it is missing or too large.
    pub(super) fn cut(
        &mut self,
        zip: &Archive,
        budget: &mut crate::ReadBudget,
        e: &Element,
    ) -> Option<Kept> {
        if self.source.as_ref().is_none_or(|s| s.path != self.part) {
            self.source = Source::load(zip, &self.part);
        }
        let source = self.source.as_ref()?;
        let text = Portable::of(&source.text_of(e)?, &source.scope, &source.ignorable)?;
        let mut links = Vec::new();
        for (n, id) in text.ids.iter().enumerate() {
            links.push((format!("{LINK}{n}"), source.links.get(id)?.clone()));
        }
        let part = source.path.to_ascii_lowercase();
        let mut got = Gathered::default();
        let links = self.links(zip, budget, (&part, links), &mut got, 0)?;
        let key = format!("{part}#{}", e.at.0);
        if !budget.keep_file(&key, text.out.len()) {
            return None;
        }
        Some(Kept {
            xml: text.out,
            links,
            files: got.files,
            ..Kept::default()
        })
    }

    /// The links the part at `path` has, with the files they lead to.
    fn links(
        &mut self,
        zip: &Archive,
        budget: &mut crate::ReadBudget,
        (path, links): (&str, UsedLinks),
        got: &mut Gathered,
        depth: usize,
    ) -> Option<Vec<KeptLink>> {
        let mut out = Vec::new();
        for (id, (kind, target, outside)) in links {
            let target = if outside || target.starts_with('#') {
                KeptTarget::Outside(target)
            } else {
                let to = resolve(path, &target);
                KeptTarget::File(self.file(zip, budget, &to, got, depth)?)
            };
            out.push(KeptLink { id, kind, target });
        }
        Some(out)
    }

    /// The place in `got` of the file at `path`, reading it and what it
    /// refers to the first time.
    fn file(
        &mut self,
        zip: &Archive,
        budget: &mut crate::ReadBudget,
        path: &str,
        got: &mut Gathered,
        depth: usize,
    ) -> Option<u32> {
        if let Some(&n) = got.places.get(path) {
            return Some(n);
        }
        if got.files.len() >= MAX_FILES || depth >= MAX_FILE_DEPTH {
            return None;
        }
        // An object never holds the text it is in.
        if self.part.eq_ignore_ascii_case(path) {
            return None;
        }
        let data = match self.files.get(path) {
            Some(data) => data.clone(),
            None => {
                if !budget.keep_file(path, zip.entry_size(path)?) {
                    return None;
                }
                let data: Arc<[u8]> = zip.read(path).ok()??.into();
                self.files.insert(path.to_string(), data.clone());
                data
            }
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
        let n = got.files.len() as u32;
        got.places.insert(path.to_string(), n);
        got.files.push(KeptFile {
            extension: plain_extension(extension),
            content_type: self.content_type(zip, path, extension)?,
            data,
            links: Vec::new(),
        });
        let mut links: Vec<_> = links_of(zip, path)?.into_iter().collect();
        links.sort_unstable();
        got.files[n as usize].links = self.links(zip, budget, (path, links), got, depth + 1)?;
        Some(n)
    }

    fn content_type(&mut self, zip: &Archive, path: &str, extension: &str) -> Option<String> {
        if self.types.is_none() {
            let root = xml::parse(&zip.read("[Content_Types].xml").ok()??).ok()?;
            let list = |element: &str, key: &str| {
                root.children_named(element)
                    .filter_map(|e| {
                        let name = e.attr(key)?.trim_start_matches('/');
                        Some((
                            name.to_ascii_lowercase(),
                            e.attr("ContentType")?.to_string(),
                        ))
                    })
                    .collect()
            };
            self.types = Some((list("Default", "Extension"), list("Override", "PartName")));
        }
        let (by_extension, by_part) = self.types.as_ref()?;
        by_part
            .get(path)
            .or_else(|| by_extension.get(extension))
            .cloned()
    }
}

/// `extension` if it is safe in a file name, else "bin".
pub(crate) fn plain_extension(extension: &str) -> String {
    let safe = !extension.is_empty()
        && extension.len() <= 8
        && extension.bytes().all(|b| b.is_ascii_alphanumeric());
    if safe { extension } else { "bin" }.to_ascii_lowercase()
}

/// Whether an object from a .qwp file can go into a .docx without breaking
/// it: a whole element of the right kind, with all it refers to.
pub(crate) fn is_sound(kept: &Kept) -> bool {
    let text = &kept.xml;
    let named = |name: &str| {
        text.strip_prefix(name)
            .is_some_and(|rest| rest.starts_with([' ', '>', '/']))
    };
    let right_kind = ["<w:drawing", "<w:pict", "<mc:AlternateContent"]
        .into_iter()
        .any(named);
    let extensions = kept
        .files
        .iter()
        .all(|f| f.extension == plain_extension(&f.extension));
    right_kind
        && extensions
        && kept.links_hold()
        && xml::parse(text.as_bytes()).is_ok()
        && Portable::of(text, &Scope::new(), &[]).is_some_and(|p| {
            p.ids
                .iter()
                .all(|id| kept.links.iter().any(|link| link.id == *id))
        })
}

/// The kept objects of a document being written, and the names their files
/// have in the package.
pub(super) struct Packed<'d> {
    /// Each use of an object, as `use_name` names it, with its files' names.
    objects: Vec<(String, &'d Kept, Vec<String>)>,
    /// Each file to write, once.
    files: Vec<(String, &'d KeptFile, Vec<String>)>,
}

impl<'d> Packed<'d> {
    /// The kept objects among the objects `ids`, which name one as often as
    /// the document shows it, together. Each use has files of its own.
    pub(super) fn of(doc: &'d Document, ids: &[u32]) -> Packed<'d> {
        let mut packed = Packed {
            objects: Vec::new(),
            files: Vec::new(),
        };
        USED.set(HashMap::new());
        let mut last = (0, 0);
        for &id in ids {
            last = (id, if last.0 == id { last.1 + 1 } else { 0 });
            let Some(kept) = doc.picture(id).and_then(|p| p.kept.as_deref()) else {
                continue;
            };
            USED.with_borrow_mut(|used| used.entry(id).or_default().1 += 1);
            let name = use_name(id, last.1);
            let first_new = packed.files.len();
            let mut names = Vec::new();
            for (n, file) in kept.files.iter().enumerate() {
                // The same picture in many objects is one file.
                let same = packed.files[..first_new].iter().find(|(_, f, _)| {
                    f.is_shared()
                        && file.is_shared()
                        && Arc::ptr_eq(&f.data, &file.data)
                        && f.content_type == file.content_type
                });
                names.push(match same {
                    Some((name, _, _)) => name.clone(),
                    None => format!("object{name}-{}.{}", n + 1, file.extension),
                });
            }
            for (name, file) in names.iter().zip(&kept.files) {
                if !packed.files.iter().any(|(n, _, _)| n == name) {
                    packed.files.push((name.clone(), file, names.clone()));
                }
            }
            packed.objects.push((name, kept, names));
        }
        packed
    }

    /// The relationships of every kept object, for each part that may hold
    /// one.
    pub(super) fn rels(&self) -> String {
        let mut out = String::new();
        for (id, kept, names) in &self.objects {
            for link in &kept.links {
                let name = story_id(id, &link.id);
                relationship(&mut out, link, &name, "kept/", names);
            }
        }
        out
    }

    pub(super) fn content_types(&self) -> String {
        let mut out = String::new();
        for (name, file, _) in &self.files {
            let _ = write!(
                out,
                r#"<Override PartName="/word/kept/{name}" ContentType="{}"/>"#,
                escape_attr(&file.content_type)
            );
        }
        out
    }

    pub(super) fn write(&self, z: &mut zip::Writer) {
        for (name, file, names) in &self.files {
            z.add(&format!("word/kept/{name}"), &file.data);
            if !file.links.is_empty() {
                let mut rels = String::new();
                for link in &file.links {
                    relationship(&mut rels, link, &link.id, "", names);
                }
                let part = super::write::story_rels(&rels);
                z.add(&format!("word/kept/_rels/{name}.rels"), part.as_bytes());
            }
        }
    }
}

thread_local! {
    /// How often the file being written has shown each object so far, and how
    /// often `Packed::of` was told it would.
    static USED: RefCell<HashMap<u32, (usize, usize)>> = RefCell::new(HashMap::new());
}

/// A name for the use of object `id` that comes after `before` others.
fn use_name(id: u32, before: usize) -> String {
    match before {
        0 => id.to_string(),
        n => format!("{id}c{n}"),
    }
}

/// The id, in the parts that hold the text, of the relationship `link` of the
/// object use `id`.
fn story_id(id: &str, link: &str) -> String {
    let n = link.strip_prefix(LINK).unwrap_or(link);
    format!("rIdKept{id}x{n}")
}

fn relationship(out: &mut String, link: &KeptLink, id: &str, dir: &str, names: &[String]) {
    let (target, mode) = match &link.target {
        KeptTarget::Outside(to) => (escape_attr(to), r#" TargetMode="External""#),
        KeptTarget::File(n) => match names.get(*n as usize) {
            Some(name) => (format!("{dir}{name}"), ""),
            None => return,
        },
    };
    let _ = write!(
        out,
        r#"<Relationship Id="{}" Type="{}" Target="{target}"{mode}/>"#,
        escape_attr(id),
        escape(&link.kind)
    );
}

/// Object `id` as Word wrote it, for a run of the text. Each call in one file
/// is the object's next use.
pub(super) fn object_xml(id: u32, kept: &Kept, out: &mut String) {
    let before = USED.with_borrow_mut(|used| {
        let (shown, all) = used.entry(id).or_default();
        *shown += 1;
        // Never name files that are not there.
        (*shown).min(*all).saturating_sub(1)
    });
    let name = use_name(id, before);
    let mut text = kept.xml.as_str();
    while let Some(at) = text.find(LINK) {
        let digits = at + LINK.len();
        let end = text[digits..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(text.len(), |n| digits + n);
        out.push_str(&text[..at]);
        out.push_str(&story_id(&name, &text[at..end]));
        text = &text[end..];
    }
    out.push_str(text);
}
