//! A number for this run of Quill, to name files no other run will.

#[cfg(not(target_os = "wasi"))]
pub fn id() -> u32 {
    std::process::id()
}

/// A browser page has no process number, so this is the time it was first
/// asked for, which no page loaded earlier or later shares.
#[cfg(target_os = "wasi")]
pub fn id() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_millis() as u32)
    })
}
