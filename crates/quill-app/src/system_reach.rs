//! The places where Quill steps outside itself: the system's file panels
//! and message boxes, the web browser and the person's dictionary.

#[cfg(test)]
thread_local! {
    static REACHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Ask before stepping outside Quill, and go no further when this is true.
/// It is never true in the program. In a test it always is, and counts the
/// call, so a test can press any button without opening a panel that waits
/// for a person or changing their dictionary.
pub fn held_back() -> bool {
    #[cfg(test)]
    REACHED.with(|n| n.set(n.get() + 1));
    cfg!(test)
}

/// How many times this thread's test was held back.
#[cfg(test)]
pub fn count() -> usize {
    REACHED.with(std::cell::Cell::get)
}
