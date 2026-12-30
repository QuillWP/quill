//! Word's formatting settings that Quill has nothing for, kept so that a
//! .docx saved again still has them: the language of text, its East Asian
//! font, a wavy underline's shape and the like.
//!
//! Character formats are small `Copy` values, so a run cannot hold the
//! settings themselves. Each set of them is kept once in a table shared by
//! all open documents, and `CharProps::word` and the like hold its number,
//! as hyperlinks do (`crate::link`). Zero is no settings.
//!
//! This module knows of only a few what they mean (`DETAILS`). Which ones are
//! kept, and how they are written, is quill-formats' business
//! (`docx::word_settings`). Like the rest of a format, a set is complete: a
//! run's holds what its paragraph's style gives it as well as its own.

use crate::character_styles::CharacterFormat;
use crate::shared_table::{Checkpoint, Entries, SharedTable};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The underline's setting, which goes where the underline goes.
pub const UNDERLINE: &str = "u";
/// The size of text in Hebrew, Arabic and the like, which goes where the size
/// goes.
pub const OTHER_SIZE: &str = "szCs";

/// What Word 2010 and later fill letters with in place of their color: another
/// color, a gradient or nothing. It goes when the text gets a color, as it
/// does in Word, which would otherwise still show the fill.
pub const TEXT_FILL: &str = "w14:textFill";

/// The settings that say more of a part of a character format Quill has: an
/// underline's shape or color, a second line through the text, a pattern of
/// shading, what fills the letters. Each with that part's bit in a
/// `CharacterFormat` mask.
pub const DETAILS: [(&str, u16); 4] = [
    (UNDERLINE, CharacterFormat::UNDERLINE),
    ("dstrike", CharacterFormat::STRIKE),
    (TEXT_FILL, CharacterFormat::COLOR),
    ("shd", CharacterFormat::HIGHLIGHT),
];

/// What text in other scripts has beside a part of a character format Quill
/// has: its own size, weight, slant and fonts. Each with that part's bit.
pub const COMPANIONS: [(&str, u16); 5] = [
    ("rFonts@cs", CharacterFormat::FONT),
    ("rFonts@hAnsi", CharacterFormat::FONT),
    (OTHER_SIZE, CharacterFormat::SIZE),
    ("bCs", CharacterFormat::BOLD),
    ("iCs", CharacterFormat::ITALIC),
];

/// Settings by name, each with its value as the file format module writes it.
pub type Settings = BTreeMap<String, String>;

/// The most one set may hold, in bytes. Word's list of the styles it hides,
/// the largest setting there is, takes about 50 KB.
pub const MAX_SET_BYTES: usize = 256 * 1024;
/// The most different sets one process remembers.
pub const MAX_SETS: usize = 500_000;
/// The most memory the table may use in all.
pub const MAX_TABLE_BYTES: usize = 64 << 20;

#[derive(Default)]
struct Table {
    sets: Vec<Arc<Settings>>,
    ids: HashMap<Arc<Settings>, u32>,
    /// Bytes held by the sets so far.
    bytes: usize,
}

/// The bytes of a set's names and values.
pub fn size(settings: &Settings) -> usize {
    settings.iter().map(|(k, v)| k.len() + v.len()).sum()
}

fn cost(settings: &Settings) -> usize {
    size(settings) + (settings.len() + 1) * 2 * std::mem::size_of::<String>()
}

impl Table {
    /// Add `settings` unless a limit would be passed; 0 (none) if so.
    fn add(&mut self, settings: Settings, max_sets: usize, max_bytes: usize) -> u32 {
        let cost = cost(&settings);
        if size(&settings) > MAX_SET_BYTES
            || self.sets.len() >= max_sets
            || self.bytes.saturating_add(cost) > max_bytes
        {
            return 0;
        }
        self.bytes += cost;
        let settings = Arc::new(settings);
        self.sets.push(settings.clone());
        let id = self.sets.len() as u32;
        self.ids.insert(settings, id);
        id
    }
}

impl Entries for Table {
    fn count(&self) -> usize {
        self.sets.len()
    }

    fn truncate(&mut self, len: usize) {
        if len >= self.sets.len() {
            return;
        }
        for set in self.sets.drain(len..) {
            self.ids.remove(&set);
            self.bytes -= cost(&set);
        }
    }
}

static TABLE: SharedTable<Table> = SharedTable::new(&OWN_CALLS);

thread_local! {
    /// Calls to `intern` on this thread.
    static OWN_CALLS: Cell<u64> = const { Cell::new(0) };
    /// Sets this thread was refused, being too large or the table full.
    static DROPPED: Cell<usize> = const { Cell::new(0) };
}

/// The number for `settings`, adding them to the table if they are new. 0
/// comes back for no settings, and for more than the limits allow.
pub fn intern(settings: Settings) -> u32 {
    if settings.is_empty() {
        return 0;
    }
    TABLE.find_or_add(
        settings,
        |t, settings| t.ids.get(settings).copied(),
        |t, settings| {
            let id = t.add(settings, MAX_SETS, MAX_TABLE_BYTES);
            if id == 0 {
                DROPPED.set(DROPPED.get() + 1);
            }
            id
        },
    )
}

/// How many sets this thread has been refused so far. A reader compares the
/// count before and after a file to tell the person settings were lost.
pub fn dropped() -> usize {
    DROPPED.get()
}

/// Where the table stood, so the settings of a file Quill then refuses can
/// be taken out again (`rollback`). It stays on the thread that made it.
#[derive(Debug)]
pub struct Mark(Checkpoint);

pub fn mark() -> Mark {
    Mark(TABLE.checkpoint())
}

/// Take out the settings added since `mark`; see `SharedTable::rollback`.
/// Call it only once nothing holds a number from the failed read. False if
/// another thread used the table since then, and nothing was taken out.
pub fn rollback(mark: Mark) -> bool {
    TABLE.rollback(mark.0)
}

/// The settings numbered `id`: none for 0 and numbers never handed out.
pub fn get(id: u32) -> Arc<Settings> {
    (id as usize)
        .checked_sub(1)
        .and_then(|i| TABLE.read().sets.get(i).cloned())
        .unwrap_or_default()
}

/// The settings `over` laid over those of `under`.
pub fn merge(under: u32, over: u32) -> u32 {
    if under == 0 || over == 0 || under == over {
        return under.max(over);
    }
    let mut all = Settings::clone(&get(under));
    all.extend(get(over).iter().map(|(k, v)| (k.clone(), v.clone())));
    intern(all)
}

/// The settings of text in a character style that has the settings `style`
/// and sets the parts in `mask`, over a paragraph's: what a paragraph has
/// more to say of those parts gives way too.
pub fn in_style(paragraph: u32, style: u32, mask: u16) -> u32 {
    if paragraph == 0 {
        return style;
    }
    let gone: Vec<String> = DETAILS
        .iter()
        .chain(&COMPANIONS)
        .filter(|(_, bit)| mask & bit != 0)
        .map(|(name, _)| name.to_string())
        .collect();
    merge(change(paragraph, &gone, Settings::new()), style)
}

/// The settings `under` with those named in `gone` taken out and `own` laid
/// over the rest.
pub fn change(under: u32, gone: &[String], own: Settings) -> u32 {
    let below = get(under);
    let same = |(name, value): (&String, &String)| below.get(name) == Some(value);
    let leaves = |name: &String| below.contains_key(name) && !own.contains_key(name);
    if own.iter().all(same) && !gone.iter().any(leaves) {
        return under;
    }
    let mut all = Settings::clone(&below);
    all.retain(|name, _| !gone.contains(name));
    all.extend(own);
    intern(all)
}

/// The settings `now` of text whose color changed, which had `before`: the
/// fill that was over the old color goes, and one that came with the new
/// color stays.
pub fn recolored(before: u32, now: u32) -> u32 {
    if now == 0 {
        return 0;
    }
    let fill = |id| get(id).get(TEXT_FILL).cloned();
    match fill(now) {
        Some(own) if fill(before) == Some(own.clone()) => {
            change(now, &[TEXT_FILL.into()], Settings::new())
        }
        _ => now,
    }
}

/// The settings `id` with the one called `name` as `from` has it.
pub fn take(id: u32, from: u32, name: &str) -> u32 {
    if id == from {
        return id;
    }
    let own = get(from)
        .get_key_value(name)
        .map(|(k, v)| (k.clone(), v.clone()));
    change(id, &[name.to_string()], own.into_iter().collect())
}

/// The parts of a character format whose details differ between `a` and `b`,
/// as a `CharacterFormat` mask.
pub fn details_changed(a: u32, b: u32) -> u16 {
    if a == b {
        return 0;
    }
    let (a, b) = (get(a), get(b));
    DETAILS
        .into_iter()
        .filter(|(name, _)| a.get(*name) != b.get(*name))
        .fold(0, |mask, (_, bit)| mask | bit)
}

/// The settings `id` once the style under them changes from `old` to `new`:
/// those that came from the old style follow, and the others stay.
pub fn carry(id: u32, old: u32, new: u32) -> u32 {
    if old == new {
        return id;
    }
    if id == old {
        return new;
    }
    let (own, old, new) = (get(id), get(old), get(new));
    let mut all = Settings::clone(&own);
    for name in old.keys().chain(new.keys()) {
        if own.get(name) != old.get(name) {
            continue;
        }
        match new.get(name) {
            Some(value) => all.insert(name.clone(), value.clone()),
            None => all.remove(name),
        };
    }
    intern(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(pairs: &[(&str, &str)]) -> Settings {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn equal_settings_share_a_number() {
        let a = intern(set(&[("lang", "en-GB"), ("kern", "2")]));
        assert_eq!(a, intern(set(&[("kern", "2"), ("lang", "en-GB")])));
        assert_ne!(a, intern(set(&[("kern", "2")])));
        assert_eq!(get(a)["lang"], "en-GB");
        assert_eq!(intern(Settings::new()), 0);
        assert!(get(0).is_empty() && get(u32::MAX).is_empty());
    }

    #[test]
    fn a_run_keeps_its_own_settings_when_its_style_changes() {
        let old = intern(set(&[("lang", "en-GB"), ("kern", "2")]));
        let new = intern(set(&[("lang", "fr-FR"), ("em", "dot")]));
        let own = merge(old, intern(set(&[("kern", "4")])));
        assert_eq!(*get(own), set(&[("lang", "en-GB"), ("kern", "4")]));
        assert_eq!(
            *get(carry(own, old, new)),
            set(&[("lang", "fr-FR"), ("kern", "4"), ("em", "dot")])
        );
        assert_eq!(carry(old, old, new), new);
        assert_eq!(carry(own, old, 0), intern(set(&[("kern", "4")])));
        assert_eq!(carry(0, 0, new), new);
        let changed = change(old, &["lang".into()], set(&[("em", "dot")]));
        assert_eq!(*get(changed), set(&[("kern", "2"), ("em", "dot")]));
        assert_eq!(change(old, &["em".into()], set(&[("kern", "2")])), old);
    }

    #[test]
    fn details_follow_the_part_they_are_of() {
        let wavy = intern(set(&[("lang", "en-GB"), ("u", "wave")]));
        let plain = intern(set(&[("lang", "fr-FR")]));
        assert_eq!(details_changed(wavy, plain), 1 << 4);
        assert_eq!(details_changed(plain, 0), 0);
        assert_eq!(
            *get(take(plain, wavy, UNDERLINE)),
            set(&[("lang", "fr-FR"), ("u", "wave")])
        );
        assert_eq!(
            *get(take(wavy, plain, UNDERLINE)),
            set(&[("lang", "en-GB")])
        );
        assert_eq!(take(plain, 0, UNDERLINE), plain);
        // A character style with an underline of its own, then one without.
        assert_eq!(*get(in_style(wavy, 0, 1 << 4)), set(&[("lang", "en-GB")]));
        assert_eq!(in_style(wavy, 0, 1 << 2), wavy);
        assert_eq!(get(in_style(wavy, plain, 0))["lang"], "fr-FR");
    }

    #[test]
    fn a_new_color_takes_the_place_of_a_fill() {
        use crate::props::{CharProps, Rgb};
        let gold = intern(set(&[("lang", "en-GB"), (TEXT_FILL, "gold")]));
        let blue = intern(set(&[(TEXT_FILL, "blue")]));
        let plain = intern(set(&[("lang", "en-GB")]));
        let was = CharProps {
            word: gold,
            ..Default::default()
        };
        let settled = |color, word| {
            let mut now = CharProps { color, word, ..was };
            now.settle_fill(&was);
            now.word
        };
        let red = Rgb(0xFF0000);
        assert_eq!(settled(red, gold), plain);
        assert_eq!(settled(was.color, gold), gold);
        // One that came with the color, as Paste Format brings it.
        assert_eq!(settled(red, blue), blue);
        assert_eq!(settled(red, 0), 0);
    }

    #[test]
    fn too_much_is_refused_and_counted() {
        let before = dropped();
        let long = "x".repeat(MAX_SET_BYTES + 1);
        assert_eq!(intern(set(&[("lang", &long)])), 0);
        assert_eq!(dropped(), before + 1);

        let mut t = Table::default();
        assert_eq!(t.add(set(&[("a", "1")]), 2, usize::MAX), 1);
        let bytes = t.bytes;
        assert_eq!(t.add(set(&[("a", "2")]), 2, bytes), 0);
        assert_eq!(t.add(set(&[("a", "2")]), 2, usize::MAX), 2);
        assert_eq!(t.add(set(&[("a", "3")]), 2, usize::MAX), 0);
        t.truncate(1);
        assert_eq!((t.sets.len(), t.ids.len(), t.bytes), (1, 1, bytes));
    }
}
