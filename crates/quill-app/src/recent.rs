//! Configurable recent documents, persisted by Quill on every platform.
//! macOS also updates NSDocumentController for system recent-document support.

use std::path::{Path, PathBuf};

/// Quill remembers up to 100 documents however many the menu shows, so
/// removing one from the menu brings the next in line into view.
const REMEMBERED: usize = quill_base::settings::MAX_RECENT_DOCUMENTS;

fn move_to_front(paths: &mut Vec<PathBuf>, path: &Path) {
    paths.retain(|old| old != path);
    paths.insert(0, path.to_path_buf());
    paths.truncate(REMEMBERED);
}

#[cfg(target_os = "macos")]
fn controller() -> Option<objc2_06::rc::Retained<objc2_app_kit_03::NSDocumentController>> {
    let mtm = objc2_foundation_03::MainThreadMarker::new()?;
    Some(objc2_app_kit_03::NSDocumentController::sharedDocumentController(mtm))
}

pub fn load() -> Vec<PathBuf> {
    let mut paths = quill_base::settings::with(|s| s.recent_documents.clone());
    #[cfg(target_os = "macos")]
    if paths.is_empty()
        && let Some(controller) = controller()
    {
        let urls = controller.recentDocumentURLs();
        paths = (0..urls.count().min(REMEMBERED))
            .filter_map(|i| urls.objectAtIndex(i).path())
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
    }
    paths.truncate(REMEMBERED);
    paths
}

pub fn note(paths: &mut Vec<PathBuf>, path: &Path) {
    move_to_front(paths, path);
    #[cfg(target_os = "macos")]
    if let Some(controller) = controller() {
        use objc2_foundation_03::{NSString, NSURL};
        let path = NSString::from_str(&path.to_string_lossy());
        controller.noteNewRecentDocumentURL(&NSURL::fileURLWithPath(&path));
    }
    quill_base::settings::update(|settings| settings.recent_documents = paths.clone());
    crate::bookmarks::remember(path);
}

/// Take entry `index` out of the list. The system's own recent list has no
/// way to drop one document, so Quill's list is the one that counts.
pub fn remove(paths: &mut Vec<PathBuf>, index: usize) {
    if index < paths.len() {
        paths.remove(index);
        quill_base::settings::update(|settings| settings.recent_documents = paths.clone());
    }
}

pub fn clear(paths: &mut Vec<PathBuf>) {
    paths.clear();
    #[cfg(target_os = "macos")]
    if let Some(controller) = controller() {
        // SAFETY: nil is the documented sender for a programmatic clear.
        unsafe { controller.clearRecentDocuments(None) };
    }
    quill_base::settings::update(|settings| settings.recent_documents.clear());
}

/// The documents the Open Recent menu and the start window list: the
/// newest, as many as Settings > Advanced asks for, or none when Open
/// Recent is turned off. Quill remembers more than it shows.
pub fn shown(paths: &[PathBuf]) -> &[PathBuf] {
    let (on, count) = quill_base::settings::with(|s| (s.recent_files, s.recent_count.clamp(1, 50)));
    if on {
        &paths[..paths.len().min(count)]
    } else {
        &[]
    }
}

/// What the Open Recent menu and the start window call each document: its
/// file name, with the folder it is in after it when two shown documents
/// share a name, so they can be told apart. The folder is written from the
/// home folder (`~/Documents/Work`), or in full when it is not inside it.
pub fn names(paths: &[PathBuf]) -> Vec<String> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    names_from(paths, home.as_deref())
}

fn names_from(paths: &[PathBuf], home: Option<&Path>) -> Vec<String> {
    let name = |path: &Path| {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    let plain: Vec<String> = paths.iter().map(|p| name(p)).collect();
    paths
        .iter()
        .zip(&plain)
        .map(|(path, shown)| {
            let shared = plain.iter().filter(|other| *other == shown).count() > 1;
            match path.parent() {
                Some(folder) if shared => format!("{shown} - {}", from_home(folder, home)),
                _ => shown.clone(),
            }
        })
        .collect()
}

/// A folder written from the home folder as `~`, or in full when it is not
/// inside it.
fn from_home(folder: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_add_the_folder_from_home_only_when_two_share_a_name() {
        let paths = [
            PathBuf::from("/Users/pat/Documents/Work/Letter.qwp"),
            PathBuf::from("/Users/pat/Documents/Home/Letter.qwp"),
            PathBuf::from("/Users/pat/Letter.qwp"),
            PathBuf::from("/Volumes/Backup/Letter.qwp"),
            PathBuf::from("/Users/pat/Notes.txt"),
        ];
        assert_eq!(
            names_from(&paths, Some(Path::new("/Users/pat"))),
            [
                "Letter.qwp - ~/Documents/Work",
                "Letter.qwp - ~/Documents/Home",
                "Letter.qwp - ~",
                "Letter.qwp - /Volumes/Backup",
                "Notes.txt",
            ]
        );
    }

    #[test]
    fn recent_paths_are_unique_newest_first_and_remember_a_hundred() {
        let mut paths = Vec::new();
        for n in 0..120 {
            move_to_front(&mut paths, Path::new(&format!("file-{n}")));
        }
        move_to_front(&mut paths, Path::new("file-50"));
        assert_eq!(paths.len(), REMEMBERED);
        assert_eq!(paths[0], Path::new("file-50"));
        assert_eq!(
            paths
                .iter()
                .filter(|path| *path == Path::new("file-50"))
                .count(),
            1
        );
        assert!(!paths.contains(&PathBuf::from("file-0")));
        assert!(!paths.contains(&PathBuf::from("file-19")));
        assert!(paths.contains(&PathBuf::from("file-20")));
    }

    #[test]
    fn removing_one_entry_lets_the_next_in_line_move_up() {
        let mut paths: Vec<PathBuf> = (0..30).map(|n| PathBuf::from(format!("f{n}"))).collect();
        remove(&mut paths, 1);
        assert_eq!(paths.len(), 29);
        assert_eq!(paths[1], Path::new("f2"));
        remove(&mut paths, 99);
        assert_eq!(paths.len(), 29);
        quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
    }
}
