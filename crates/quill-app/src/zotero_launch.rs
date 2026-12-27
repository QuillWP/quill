//! Finding Zotero on this computer and opening it, for when a command is
//! chosen while it is closed.

use std::path::PathBuf;

/// Zotero as it is installed here: the app, the program or, on Linux, the
/// desktop's entry for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed(pub PathBuf);

/// Zotero, if this computer says where it is. None is not proof that it is
/// missing: on Linux it is often unpacked by hand and never registered.
pub fn find() -> Option<Installed> {
    if quill_base::system_reach::held_back() {
        return None;
    }
    system::find().map(Installed)
}

/// Open Zotero. False if the system would not.
pub fn open(app: &Installed) -> bool {
    quill_base::system_reach::held_back() || system::open(&app.0)
}

/// What the Mac knows by Zotero's bundle id. This works in the App Sandbox,
/// where looking through folders would not.
#[cfg(target_os = "macos")]
mod system {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send, msg_send_id};
    use objc2_foundation::NSString;
    use std::path::{Path, PathBuf};

    const BUNDLE_ID: &str = "org.zotero.zotero";

    pub fn find() -> Option<PathBuf> {
        let id = NSString::from_str(BUNDLE_ID);
        // SAFETY: AppKit and Foundation methods with the argument and return
        // types they declare; each result may be nil, which Option holds.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let url: Option<Retained<AnyObject>> =
                msg_send_id![workspace, URLForApplicationWithBundleIdentifier: &*id];
            let path: Option<Retained<NSString>> = msg_send_id![&*url?, path];
            path.map(|p| PathBuf::from(p.to_string()))
        }
    }

    pub fn open(app: &Path) -> bool {
        let path = NSString::from_str(&app.to_string_lossy());
        // SAFETY: as above; `path` is not empty, so the URL is not nil.
        unsafe {
            let url: Retained<AnyObject> = msg_send_id![class!(NSURL), fileURLWithPath: &*path];
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let done: Bool = msg_send![workspace, openURL: &*url];
            done.as_bool()
        }
    }
}

/// Where Zotero's installer registered its program: for everyone when it
/// was allowed to, else for this person.
#[cfg(target_os = "windows")]
mod system {
    use std::path::{Path, PathBuf};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::{PCWSTR, w};

    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\zotero.exe");

    pub fn find() -> Option<PathBuf> {
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .filter_map(program)
            .find(|p| p.is_file())
    }

    fn program(root: HKEY) -> Option<PathBuf> {
        let mut text = [0u16; 1024];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: `bytes` is the size of `text`, which outlives the call.
        let result = unsafe {
            RegGetValueW(
                root,
                KEY,
                PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&raw mut bytes),
            )
        };
        result.ok().ok()?;
        let end = text.iter().position(|c| *c == 0)?;
        let path = String::from_utf16(&text[..end]).ok()?;
        Some(PathBuf::from(path.trim_matches('"')))
    }

    pub fn open(app: &Path) -> bool {
        std::process::Command::new(app).spawn().is_ok()
    }
}

/// The desktop's entry for Zotero (its own, or Flathub's), or a `zotero`
/// program on the PATH.
#[cfg(any(test, not(any(target_os = "macos", target_os = "windows"))))]
#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
mod desktop {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const ENTRIES: [&str; 2] = ["zotero.desktop", "org.zotero.Zotero.desktop"];

    pub fn find() -> Option<PathBuf> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let home = var("HOME").map(PathBuf::from).unwrap_or_default();
        let mut data = vec![
            var("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from),
            home.join(".local/share/flatpak/exports/share"),
            PathBuf::from("/var/lib/flatpak/exports/share"),
        ];
        let system = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        data.extend(std::env::split_paths(&system));
        let path = var("PATH").unwrap_or_default();
        find_in(&data, &std::env::split_paths(&path).collect::<Vec<_>>())
    }

    /// The first entry in the `data` folders, else the program in `bin`.
    pub fn find_in(data: &[PathBuf], bin: &[PathBuf]) -> Option<PathBuf> {
        let entries = data
            .iter()
            .flat_map(|d| ENTRIES.map(|e| d.join("applications").join(e)));
        let programs = bin.iter().map(|d| d.join("zotero"));
        entries.chain(programs).find(|p| p.is_file())
    }

    pub fn open(app: &Path) -> bool {
        if app.extension().is_none() {
            return Command::new(app).spawn().is_ok();
        }
        // An entry is not a program: GLib's own launcher runs it, or GTK's
        // where that is too old to.
        let started = |mut c: Command| c.status().is_ok_and(|s| s.success());
        let mut gio = Command::new("gio");
        gio.arg("launch").arg(app);
        let mut gtk = Command::new("gtk-launch");
        gtk.args(app.file_stem());
        started(gio) || started(gtk)
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use desktop as system;

#[cfg(test)]
mod tests {
    use super::desktop::find_in;

    #[test]
    fn a_desktop_entry_is_found_before_a_program() {
        let dir = std::env::temp_dir().join(format!("quill-zotero-{}", std::process::id()));
        let (own, flatpak, bin) = (dir.join("own"), dir.join("flatpak"), dir.join("bin"));
        for d in [&own, &flatpak] {
            std::fs::create_dir_all(d.join("applications")).unwrap();
        }
        std::fs::create_dir_all(&bin).unwrap();
        let data = [own, flatpak.clone()];
        let find = || find_in(&data, std::slice::from_ref(&bin));
        assert_eq!(find(), None);
        std::fs::write(bin.join("zotero"), "").unwrap();
        assert_eq!(find(), Some(bin.join("zotero")));
        let entry = flatpak.join("applications/org.zotero.Zotero.desktop");
        std::fs::write(&entry, "").unwrap();
        assert_eq!(find(), Some(entry));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
