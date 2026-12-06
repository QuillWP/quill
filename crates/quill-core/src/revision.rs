//! Tracked changes. A run's `CharProps::rev` names an entry here.
//!
//! This is the same scheme as hyperlinks (`crate::link`): character
//! formats are small `Copy` values, so a run can't hold the change itself.
//! Every change Quill sees is kept once in a table shared by all open
//! documents and runs hold its number. Equal changes get the same number,
//! so neighboring runs of one change still merge, and undo, copy and the
//! layout cache need nothing new. Entries from successful reads stay for
//! the process lifetime, so the table has a budget (see `MAX_REVISIONS`).

use crate::APP_NAME;
use crate::props::CharProps;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

/// Longest author name kept, in bytes. Word's own limit is 255 characters.
pub const MAX_AUTHOR: usize = 255;
/// The most distinct changes one process remembers. Changes are dated to
/// the minute, so a heavily reviewed book needs a few tens of thousands.
pub const MAX_REVISIONS: usize = 100_000;
/// The most memory the table may use in all, counted roughly: each entry's
/// size, its names and dates, and its place in the two maps.
pub const MAX_TABLE_BYTES: usize = 32 << 20;
/// Entries and bytes a file being read may not use, so changes made by
/// typing always have room of their own. Without it, files opened in a long
/// session could fill the table and leave a new kind of change with no
/// entry at all, which would put it in untracked.
pub const TYPING_RESERVE: usize = 10_000;
pub const TYPING_RESERVE_BYTES: usize = 4 << 20;

/// Who made a change and when. The date is ISO 8601 as Word writes it,
/// "2026-10-23T14:05:00Z".
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub author: String,
    pub date: String,
}

impl Stamp {
    pub fn new(author: &str, date: &str) -> Stamp {
        Stamp {
            author: clip(author, MAX_AUTHOR).to_string(),
            date: clip(date, 32).to_string(),
        }
    }
}

fn clip(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// What happened to a run of text. Text can be inserted by one person and
/// deleted by another, and its format can have changed as well.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Revision {
    pub inserted: Option<Stamp>,
    pub deleted: Option<Stamp>,
    /// The character format changed: who changed it, and the format it
    /// had before (with no revision, object or link of its own).
    pub formatted: Option<(Stamp, CharProps)>,
}

impl Revision {
    pub fn is_empty(&self) -> bool {
        self.inserted.is_none() && self.deleted.is_none() && self.formatted.is_none()
    }
}

struct Entry {
    revision: Arc<Revision>,
    /// Previous entry of this shape, or 0. Restored when this one is rolled back.
    previous: u32,
}

#[derive(Default)]
struct Table {
    revisions: Vec<Entry>,
    ids: HashMap<Arc<Revision>, u32>,
    /// The newest entry of each shape: a change with its dates left blank.
    /// Once the table is full, a change made while typing reuses the entry
    /// of its shape, so it keeps its author and kind and only its date is
    /// out of date.
    latest: HashMap<Revision, u32>,
    /// Bytes counted for the entries so far.
    bytes: usize,
}

/// The change with its dates left out.
fn shape(rev: &Revision) -> Revision {
    let blank = |s: &Stamp| Stamp {
        author: s.author.clone(),
        date: String::new(),
    };
    Revision {
        inserted: rev.inserted.as_ref().map(blank),
        deleted: rev.deleted.as_ref().map(blank),
        formatted: rev.formatted.as_ref().map(|(s, old)| (blank(s), *old)),
    }
}

/// What an entry costs against `MAX_TABLE_BYTES`.
fn cost(rev: &Revision) -> usize {
    let stamp = |s: &Stamp| s.author.len() + s.date.len();
    // Two map slots and the vector entry, counted roughly.
    const SLOTS: usize = 88 + std::mem::size_of::<Entry>();
    std::mem::size_of::<Revision>()
        + rev.inserted.as_ref().map_or(0, stamp)
        + rev.deleted.as_ref().map_or(0, stamp)
        + rev.formatted.as_ref().map_or(0, |(s, _)| stamp(s))
        + SLOTS
}

impl Table {
    /// Add `rev` unless a limit would be passed. The second value is true
    /// when it was left out because the table is full. Typing (`strict`
    /// false) then gets the entry of the same shape, or 0 if there is
    /// none; reading a file (`strict` true) gets 0 and is told to refuse
    /// the file, so no date in it is changed.
    fn add(
        &mut self,
        rev: Revision,
        max_count: usize,
        max_bytes: usize,
        strict: bool,
    ) -> (u32, bool) {
        let c = cost(&rev);
        if self.revisions.len() >= max_count || self.bytes.saturating_add(c) > max_bytes {
            if strict {
                return (0, true);
            }
            return (self.latest.get(&shape(&rev)).copied().unwrap_or(0), false);
        }
        self.bytes += c;
        let key = shape(&rev);
        let rev = Arc::new(rev);
        let id = self.revisions.len() as u32 + 1;
        let previous = self.latest.insert(key, id).unwrap_or(0);
        self.revisions.push(Entry {
            revision: rev.clone(),
            previous,
        });
        self.ids.insert(rev, id);
        (id, false)
    }

    /// Forget every entry after the first `len`.
    fn truncate(&mut self, len: usize) {
        if len >= self.revisions.len() {
            return;
        }
        for entry in self.revisions.drain(len..).rev() {
            let key = shape(&entry.revision);
            if entry.previous == 0 {
                self.latest.remove(&key);
            } else {
                self.latest.insert(key, entry.previous);
            }
            self.ids.remove(&entry.revision);
            self.bytes -= cost(&entry.revision);
        }
    }
}

/// Calls to `intern` on every thread; see `rollback`.
static CALLS: AtomicU64 = AtomicU64::new(0);

fn table() -> &'static RwLock<Table> {
    static TABLE: OnceLock<RwLock<Table>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

thread_local! {
    /// Set while a file is being read: a change the table has no room for
    /// is refused instead of reusing another's date.
    static STRICT: Cell<bool> = const { Cell::new(false) };
    /// How many changes were refused on this thread.
    static REFUSED: Cell<usize> = const { Cell::new(0) };
    /// Calls to `intern` on this thread.
    static OWN_CALLS: Cell<u64> = const { Cell::new(0) };
}

#[derive(Debug, PartialEq, Eq)]
pub struct RevisionLimit;

impl std::fmt::Display for RevisionLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The file has more tracked changes than {APP_NAME} can keep ({}). Accept or reject some of them where it was made, then open it again.",
            MAX_REVISIONS - TYPING_RESERVE
        )
    }
}

impl std::error::Error for RevisionLimit {}

/// Run `read`, which makes the changes of a file being opened. If the table
/// had no room for one of them, the file is refused: a change would
/// otherwise take a stranger's date, or come in untracked.
pub fn strict<T>(read: impl FnOnce() -> T) -> Result<T, RevisionLimit> {
    let was = STRICT.replace(true);
    let before = REFUSED.get();
    let result = read();
    STRICT.set(was);
    if REFUSED.get() != before {
        return Err(RevisionLimit);
    }
    Ok(result)
}

/// The number for `rev`, adding it to the table if it is new. An empty
/// revision is 0, which means "no change". Changes already in the table
/// keep their numbers. When the table is full, see `Table::add`.
pub fn intern(mut rev: Revision) -> u32 {
    if rev.is_empty() {
        return 0;
    }
    // A format change keeps formatting only: what the text is (a picture,
    // a note's mark) and its link are not part of it, and Reject leaves
    // them as they are.
    if let Some((_, old)) = &mut rev.formatted {
        old.rev = 0;
        old.object = 0;
        old.link = 0;
        old.comment = 0;
    }
    {
        let t = table().read().unwrap_or_else(|e| e.into_inner());
        if let Some(&id) = t.ids.get(&rev) {
            count_call();
            return id;
        }
    }
    let mut t = table().write().unwrap_or_else(|e| e.into_inner());
    count_call();
    if let Some(&id) = t.ids.get(&rev) {
        return id;
    }
    let strict = STRICT.get();
    let (max_count, max_bytes) = if strict {
        (
            MAX_REVISIONS - TYPING_RESERVE,
            MAX_TABLE_BYTES - TYPING_RESERVE_BYTES,
        )
    } else {
        (MAX_REVISIONS, MAX_TABLE_BYTES)
    };
    let (id, refused) = t.add(rev, max_count, max_bytes, strict);
    if refused {
        REFUSED.set(REFUSED.get() + 1);
    }
    id
}

/// Count only while holding the table lock, so a lookup waiting for the
/// lock cannot be counted in a checkpoint taken before it sees the table.
fn count_call() {
    CALLS.fetch_add(1, Ordering::SeqCst);
    OWN_CALLS.set(OWN_CALLS.get().wrapping_add(1));
}

/// Where the table stood, so the changes of a file Quill then refuses can
/// be taken out again (`rollback`).
///
/// Keep the checkpoint on the reader thread. Roll it back only after
/// discarding all IDs acquired by the failed read on that thread.
#[derive(Debug)]
pub struct Mark {
    len: usize,
    calls: u64,
    own: u64,
    same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

pub fn mark() -> Mark {
    let t = table().read().unwrap_or_else(|e| e.into_inner());
    Mark {
        len: t.revisions.len(),
        calls: CALLS.load(Ordering::SeqCst),
        own: OWN_CALLS.get(),
        same_thread: std::marker::PhantomData,
    }
}

/// Take out the changes added since `mark`, for a file that was read and
/// then refused, so it does not use up the table for the rest of the
/// session. Nothing is taken out if another thread interned a change since
/// then, since it could hold one of the numbers. True if it was done.
pub fn rollback(mark: Mark) -> bool {
    let mut t = table().write().unwrap_or_else(|e| e.into_inner());
    let calls = CALLS.load(Ordering::SeqCst).wrapping_sub(mark.calls);
    let own = OWN_CALLS.get().wrapping_sub(mark.own);
    if calls != own {
        return false;
    }
    t.truncate(mark.len);
    true
}

/// The revision numbered `id`, or None for 0 and numbers never handed out.
pub fn get(id: u32) -> Option<Arc<Revision>> {
    let i = (id as usize).checked_sub(1)?;
    table()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .revisions
        .get(i)
        .map(|entry| entry.revision.clone())
}

/// Revision `id` changed by `f`, as a number.
pub fn update(id: u32, f: impl FnOnce(&mut Revision)) -> u32 {
    let mut rev = get(id).map(|r| (*r).clone()).unwrap_or_default();
    f(&mut rev);
    intern(rev)
}

pub fn is_inserted(id: u32) -> bool {
    get(id).is_some_and(|r| r.inserted.is_some())
}

pub fn is_deleted(id: u32) -> bool {
    get(id).is_some_and(|r| r.deleted.is_some())
}

/// The color an author's changes are shown in: one of eight dark,
/// readable colors, always the same for the same name.
pub fn author_color(author: &str) -> crate::props::Rgb {
    const COLORS: [u32; 8] = [
        0xC00000, 0x0050C0, 0x007A00, 0x8000A0, 0xB05000, 0x007070, 0xA00060, 0x606000,
    ];
    // FNV-1a: small, and stable from one run of Quill to the next.
    let mut h: u32 = 0x811C_9DC5;
    for b in author.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    crate::props::Rgb(COLORS[h as usize % COLORS.len()])
}

/// The clock that dates changes. Quill's app sets one that gives local
/// time, as Word writes it; the default is UTC.
static CLOCK: OnceLock<fn() -> String> = OnceLock::new();

pub fn set_clock(clock: fn() -> String) {
    let _ = CLOCK.set(clock);
}

/// Where the editing author's name comes from when a document doesn't
/// name one: Quill's app sets Preferences' Your Name.
static AUTHOR: OnceLock<fn() -> String> = OnceLock::new();

pub fn set_author_source(author: fn() -> String) {
    let _ = AUTHOR.set(author);
}

/// The name new changes are signed with, if the app gave one.
pub fn default_author() -> String {
    AUTHOR.get().map(|f| f()).unwrap_or_default()
}

/// Now, to the minute, as a change's date.
pub fn now() -> String {
    match CLOCK.get() {
        Some(clock) => clock(),
        None => utc_now(),
    }
}

fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:00Z",
        s / 3600,
        s % 3600 / 60
    )
}

/// A calendar date to days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_revisions_share_a_number_and_empty_ones_are_none() {
        let ada = Stamp::new("Ada", "2026-10-23T10:00:00Z");
        let a = intern(Revision {
            inserted: Some(ada.clone()),
            ..Revision::default()
        });
        let b = intern(Revision {
            inserted: Some(ada.clone()),
            ..Revision::default()
        });
        assert_eq!(a, b);
        assert_ne!(a, 0);
        assert!(is_inserted(a) && !is_deleted(a));
        let c = update(a, |r| {
            r.deleted = Some(Stamp::new("Bo", "2026-10-23T11:00:00Z"))
        });
        assert!(is_inserted(c) && is_deleted(c));
        assert_eq!(intern(Revision::default()), 0);
        assert_eq!(update(a, |r| r.inserted = None), 0);
        assert!(get(0).is_none() && get(u32::MAX).is_none());
    }

    #[test]
    fn long_names_are_cut_at_a_character_boundary() {
        let s = Stamp::new(&"é".repeat(200), "2026");
        assert!(s.author.len() <= MAX_AUTHOR && s.author.chars().all(|c| c == 'é'));
    }

    #[test]
    fn dates_look_like_words() {
        let d = utc_now();
        assert_eq!(d.len(), 20, "{d}");
        assert!(d.ends_with(":00Z") && d.as_bytes()[10] == b'T');
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_749), (2026, 10, 23));
        assert_eq!(days_from_civil(2026, 10, 23), 20_749);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    fn by(author: &str, date: &str) -> Revision {
        Revision {
            inserted: Some(Stamp::new(author, date)),
            ..Revision::default()
        }
    }

    #[test]
    fn a_full_table_gives_typing_the_entry_of_the_same_shape() {
        let mut t = Table::default();
        let (first, _) = t.add(by("Ada", "2026-10-23T10:00:00Z"), 2, usize::MAX, false);
        let (_, _) = t.add(by("Bo", "2026-10-23T10:00:00Z"), 2, usize::MAX, false);
        assert_eq!(t.revisions.len(), 2);
        // Full: Ada's later change takes her entry, so it is still hers and
        // still an insertion.
        let (id, refused) = t.add(by("Ada", "2026-10-23T11:30:00Z"), 2, usize::MAX, false);
        assert_eq!((id, refused), (first, false));
        assert_eq!(t.revisions.len(), 2);
        // A name the table has not seen has nothing to reuse.
        assert_eq!(
            t.add(by("Cy", "2026-10-23T11:30:00Z"), 2, usize::MAX, false),
            (0, false)
        );
    }

    #[test]
    fn a_full_table_refuses_a_file_instead_of_changing_its_dates() {
        let mut t = Table::default();
        t.add(by("Ada", "2026-10-23T10:00:00Z"), 1, usize::MAX, true);
        assert_eq!(
            t.add(by("Ada", "2026-10-23T11:00:00Z"), 1, usize::MAX, true),
            (0, true)
        );
        assert_eq!(t.revisions.len(), 1);
    }

    #[test]
    fn the_table_stops_growing_at_its_byte_limit_too() {
        let mut t = Table::default();
        let one = cost(&by("Ada", "2026-10-23T10:00:00Z"));
        t.add(by("Ada", "2026-10-23T10:00:00Z"), 10, one + one / 2, true);
        let (_, refused) = t.add(by("Bo", "2026-10-23T10:00:00Z"), 10, one + one / 2, true);
        assert!(refused);
    }

    #[test]
    fn truncating_forgets_newer_entries_and_their_shapes() {
        let mut t = Table::default();
        t.add(by("Ada", "2026-10-23T10:00:00Z"), 10, usize::MAX, false);
        let bytes = t.bytes;
        t.add(by("Bo", "2026-10-23T10:00:00Z"), 10, usize::MAX, false);
        t.truncate(1);
        assert_eq!((t.revisions.len(), t.ids.len(), t.bytes), (1, 1, bytes));
        assert_eq!(t.latest.len(), 1);
        // Full again at one entry: Bo's shape is gone with his entry.
        assert_eq!(
            t.add(by("Bo", "2026-10-23T11:00:00Z"), 1, usize::MAX, false),
            (0, false)
        );
    }

    #[test]
    fn rollback_restores_the_latest_retained_date_for_each_shape() {
        let mut t = Table::default();
        for date in ["earliest", "kept", "discarded", "also discarded"] {
            t.add(by("Ada", date), 4, usize::MAX, true);
        }
        t.truncate(2);
        assert_eq!(t.add(by("Ada", "new"), 2, usize::MAX, false), (2, false));
        t.truncate(1);
        assert_eq!(t.add(by("Ada", "new"), 1, usize::MAX, false), (1, false));
    }

    #[test]
    fn a_file_cannot_use_the_room_kept_for_typing() {
        let mut t = Table::default();
        let limit = 3;
        let reserve = 1;
        for author in ["Ada", "Bo"] {
            t.add(
                by(author, "2026-10-23T10:00:00Z"),
                limit - reserve,
                usize::MAX,
                true,
            );
        }
        // A file is refused at the reduced limit...
        assert_eq!(
            t.add(
                by("Cy", "2026-10-23T10:00:00Z"),
                limit - reserve,
                usize::MAX,
                true
            ),
            (0, true)
        );
        // ...and typing still gets an entry of its own.
        assert_eq!(
            t.add(by("Cy", "2026-10-23T10:00:00Z"), limit, usize::MAX, false),
            (3, false)
        );
    }

    #[test]
    fn reading_a_file_that_was_refused_a_change_fails() {
        assert_eq!(strict(|| 5), Ok(5));
        let refused = strict(|| {
            REFUSED.set(REFUSED.get() + 1);
            5
        });
        assert_eq!(refused, Err(RevisionLimit));
        assert!(RevisionLimit.to_string().contains("tracked changes"));
        // The next read starts clean, and typing is not strict.
        assert!(!STRICT.get());
        assert_eq!(strict(|| 1), Ok(1));
    }
}
