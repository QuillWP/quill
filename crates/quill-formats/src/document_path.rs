use std::path::{Path, PathBuf};

/// Resolve the spelling of a document-supplied filename. Check network
/// syntax before joining it to a folder or touching the filesystem.
pub fn local_document_reference(base: Option<&Path>, name: &Path) -> Option<PathBuf> {
    let name_text = name.as_os_str().to_string_lossy();
    if name_text.contains("://") || network_prefix(&name_text) {
        return None;
    }
    let path = base.map_or_else(|| name.to_path_buf(), |base| base.join(name));
    if network_prefix(&path.as_os_str().to_string_lossy()) {
        return None;
    }
    #[cfg(windows)]
    {
        windows_local_path(&path)
    }
    #[cfg(not(windows))]
    {
        Some(path)
    }
}

fn network_prefix(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| matches!(c, '/' | '\\'))
        && chars.next().is_some_and(|c| matches!(c, '/' | '\\'))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_local_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const LOCAL_DRIVE_TYPES: [u32; 4] = [2, 3, 5, 6]; // Removable, fixed, CD-ROM, RAM disk.
    const REPARSE_POINT: u32 = 0x400;

    let path = std::path::absolute(path).ok()?;
    let mut parts = path.components();
    let Some(Component::Prefix(drive)) = parts.next() else {
        return None;
    };
    let Prefix::Disk(letter) = drive.kind() else {
        return None;
    };
    if parts.next() != Some(Component::RootDir) {
        return None;
    }
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a null-terminated UTF-16 drive root.
    if !LOCAL_DRIVE_TYPES.contains(&unsafe { GetDriveTypeW(root.as_ptr()) }) {
        return None;
    }

    // Inspect each component before descending through it. A reparse point
    // can redirect a path on a local drive to a network share.
    let mut current = PathBuf::from(format!("{}:\\", char::from(letter)));
    for part in parts {
        let Component::Normal(name) = part else {
            return None;
        };
        if name.to_string_lossy().contains(':') {
            return None;
        }
        current.push(name);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_attributes() & REPARSE_POINT == 0 => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            _ => return None,
        }
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_paths_are_rejected_before_resolving_a_base() {
        for name in [
            "smb://server.invalid/share/file",
            "//server.invalid/share/file",
            r"\\server.invalid\share\file",
            r"\\?\UNC\server.invalid\share\file",
            r"/\server.invalid\share\file",
        ] {
            assert!(local_document_reference(None, Path::new(name)).is_none());
            assert!(local_document_reference(Some(Path::new("local")), Path::new(name)).is_none());
        }
        assert!(
            local_document_reference(Some(Path::new("//server.invalid/share")), Path::new("file"))
                .is_none()
        );
    }
}
