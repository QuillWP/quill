//! A path with its links and `..` worked out, to compare with another or
//! to tell whether it is inside a folder.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(target_os = "wasi"))]
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// A browser page's files have no links, and its system cannot answer this,
/// so the path itself says where it leads.
#[cfg(target_os = "wasi")]
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    path.metadata()?;
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
            _ => {}
        }
    }
    Ok(out)
}
