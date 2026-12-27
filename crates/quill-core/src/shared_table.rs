//! A table shared by all open documents, where equal values get the same
//! number. Hyperlinks (`crate::link`), tracked changes (`crate::revision`)
//! and Zotero's codes (`crate::zotero`) each have one.
//!
//! This holds the part that has to be right about threads: looking a value
//! up and adding it under the lock, and taking back what a refused file
//! added. What a table holds, and its limits, are the table's own.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock, RwLockReadGuard};
use std::thread::LocalKey;

/// What a shared table must be able to do to take entries back.
pub(crate) trait Entries: Default {
    fn count(&self) -> usize;
    /// Forget every entry after the first `len`.
    fn truncate(&mut self, len: usize);
}

/// A table, and how often it was asked for a number: by every thread, and
/// by this one. `rollback` compares the two to know that no other thread
/// can hold a number it would take back.
pub(crate) struct SharedTable<T> {
    table: OnceLock<RwLock<T>>,
    calls: AtomicU64,
    own_calls: &'static LocalKey<Cell<u64>>,
}

/// Where a table stood.
///
/// Keep the checkpoint on the reader thread. Roll it back only after
/// discarding all IDs acquired by the failed read on that thread.
#[derive(Debug)]
pub(crate) struct Checkpoint {
    len: usize,
    calls: u64,
    own: u64,
    same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl<T: Entries> SharedTable<T> {
    /// An empty table. `own_calls` is this table's alone.
    pub(crate) const fn new(own_calls: &'static LocalKey<Cell<u64>>) -> SharedTable<T> {
        SharedTable {
            table: OnceLock::new(),
            calls: AtomicU64::new(0),
            own_calls,
        }
    }

    fn lock(&self) -> &RwLock<T> {
        self.table.get_or_init(Default::default)
    }

    pub(crate) fn read(&self) -> RwLockReadGuard<'_, T> {
        self.lock().read().unwrap_or_else(|e| e.into_inner())
    }

    /// The number `find` gives `value`, or the one `add` does when it has
    /// none yet. Looking comes first and lets other threads look too.
    pub(crate) fn find_or_add<V>(
        &self,
        value: V,
        find: impl Fn(&T, &V) -> Option<u32>,
        add: impl FnOnce(&mut T, V) -> u32,
    ) -> u32 {
        {
            let t = self.read();
            if let Some(id) = find(&t, &value) {
                self.count_call();
                return id;
            }
        }
        let mut t = self.lock().write().unwrap_or_else(|e| e.into_inner());
        self.count_call();
        // Another thread may have added it since.
        match find(&t, &value) {
            Some(id) => id,
            None => add(&mut t, value),
        }
    }

    /// Count only while holding the table lock, so a lookup waiting for the
    /// lock cannot be counted in a checkpoint taken before it sees the table.
    fn count_call(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.own_calls.set(self.own_calls.get().wrapping_add(1));
    }

    pub(crate) fn checkpoint(&self) -> Checkpoint {
        let t = self.read();
        Checkpoint {
            len: t.count(),
            calls: self.calls.load(Ordering::SeqCst),
            own: self.own_calls.get(),
            same_thread: std::marker::PhantomData,
        }
    }

    /// Take out the entries added since `checkpoint`, for a file that was
    /// read and then refused, so it does not use up the table for the rest
    /// of the session. Nothing is taken out if another thread asked for a
    /// number since then, since it could hold one of them. True if it was
    /// done.
    pub(crate) fn rollback(&self, checkpoint: Checkpoint) -> bool {
        let mut t = self.lock().write().unwrap_or_else(|e| e.into_inner());
        let calls = self
            .calls
            .load(Ordering::SeqCst)
            .wrapping_sub(checkpoint.calls);
        let own = self.own_calls.get().wrapping_sub(checkpoint.own);
        if calls != own {
            return false;
        }
        t.truncate(checkpoint.len);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Names(Vec<&'static str>);

    impl Entries for Names {
        fn count(&self) -> usize {
            self.0.len()
        }
        fn truncate(&mut self, len: usize) {
            self.0.truncate(len);
        }
    }

    fn intern(table: &SharedTable<Names>, name: &'static str) -> u32 {
        table.find_or_add(
            name,
            |t, name| t.0.iter().position(|n| n == name).map(|i| i as u32 + 1),
            |t, name| {
                t.0.push(name);
                t.0.len() as u32
            },
        )
    }

    #[test]
    fn a_rollback_takes_back_only_what_this_thread_added_alone() {
        thread_local! {
            static OWN: Cell<u64> = const { Cell::new(0) };
        }
        static TABLE: SharedTable<Names> = SharedTable::new(&OWN);
        assert_eq!(intern(&TABLE, "kept"), 1);
        assert_eq!(intern(&TABLE, "kept"), 1);

        let checkpoint = TABLE.checkpoint();
        assert_eq!(intern(&TABLE, "refused"), 2);
        assert!(TABLE.rollback(checkpoint));
        assert_eq!(TABLE.read().0, ["kept"]);

        // Another thread that only looks a number up may hold it too.
        let checkpoint = TABLE.checkpoint();
        assert_eq!(intern(&TABLE, "shared"), 2);
        std::thread::spawn(|| assert_eq!(intern(&TABLE, "shared"), 2))
            .join()
            .unwrap();
        assert!(!TABLE.rollback(checkpoint));
        assert_eq!(TABLE.read().0, ["kept", "shared"]);
    }
}
