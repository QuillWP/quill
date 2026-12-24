//! Settings > Advanced on Linux: put Quill in the application menu. A Linux
//! program cannot hold its own icon, and a desktop finds the one for a window
//! through a menu entry. tools/install-linux.sh does the same for a terminal.

use std::path::{Path, PathBuf};

/// The entry that packages carry, which names the plain `quill` command.
const ENTRY: &str = include_str!("../../../tools/quill.desktop");

/// Write the menu entry and the icon for the program that is running, for
/// this user only. Gives the file that the entry opens.
#[cfg(target_os = "linux")]
pub fn install() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe.parent().unwrap_or(Path::new("/"));
    let from_env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let program = program_file(&exe, from_env("APPIMAGE"), from_env("APPDIR"));
    let data = from_env("XDG_DATA_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| from_env("HOME").map(|home| home.join(".local/share")))
        .ok_or("There is no home folder.")?;

    // Beside the program in a package, or in the source tree.
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let icon = [folder, &source].map(|f| f.join("quill.png"));
    let icon = icon.iter().find(|p| p.is_file());
    let icon = icon.ok_or("The icon file quill.png is missing beside the program.")?;

    let name = crate::linux_window::PROGRAM;
    let text = entry(name, &program).ok_or("The program's folder has an unusual name.")?;
    let icons = data.join("icons/hicolor");
    let write = || {
        let (apps, sized) = (data.join("applications"), icons.join("512x512/apps"));
        std::fs::create_dir_all(&apps)?;
        std::fs::create_dir_all(&sized)?;
        std::fs::copy(icon, sized.join(format!("{name}.png")))?;
        std::fs::write(apps.join(format!("{name}.desktop")), text)
    };
    write().map_err(|e: std::io::Error| e.to_string())?;

    // Desktops also notice by themselves, only later, so a failure is fine.
    let _ = std::process::Command::new("update-desktop-database")
        .arg(data.join("applications"))
        .output();
    let _ = std::process::Command::new("gtk-update-icon-cache")
        .args(["-q", "-t"])
        .arg(&icons)
        .output();
    Ok(program)
}

/// The file to open for the program `exe`. An AppImage runs from a folder
/// that is gone once it quits, so for one it is the AppImage itself. A program
/// started by some other AppImage inherits its variables, so they count only
/// when `exe` is in that AppImage's folder.
fn program_file(exe: &Path, appimage: Option<PathBuf>, folder: Option<PathBuf>) -> PathBuf {
    match (appimage, folder) {
        (Some(image), Some(folder)) if exe.starts_with(&folder) => image,
        _ => exe.to_owned(),
    }
}

/// The menu entry for `program`, with `name` for its icon and windows. The
/// debug build is a program of its own that does not offer to open documents.
/// None for a path that an entry cannot hold.
fn entry(name: &str, program: &Path) -> Option<String> {
    let path = program.to_str().filter(|p| !p.contains(['\n', '\r']))?;
    // Inside the quotes a backslash goes before these, the file format wants
    // each backslash twice, and a plain percent sign is written as two.
    let mut quoted = String::new();
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", c.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    let debug = name != "quill";
    let mut text = String::new();
    for line in ENTRY.lines() {
        let line = match line.split_once('=').map_or(line, |(key, _)| key) {
            "Name" if debug => "Name=Quill Debug".into(),
            "Exec" => format!("Exec=\"{quoted}\" %f"),
            "Icon" => format!("Icon={name}"),
            "StartupWMClass" => format!("StartupWMClass={name}"),
            "MimeType" if debug => continue,
            _ => line.to_owned(),
        };
        text.push_str(&line);
        text.push('\n');
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_quotes_the_program_and_keeps_the_rest() {
        let text = entry(
            "quill",
            Path::new("/home/a/My Apps/100% $b\\c/Quill.AppImage"),
        )
        .unwrap();
        let exec = r#"Exec="/home/a/My Apps/100%% \\$b\\\\c/Quill.AppImage" %f"#;
        assert!(text.lines().any(|l| l == exec), "{text}");
        for (new, old) in text.lines().zip(ENTRY.lines()) {
            assert!(new == old || new == exec, "{new}");
        }
        assert_eq!(text.lines().count(), ENTRY.lines().count());
        assert_eq!(entry("quill", Path::new("/a\nExec=b")), None);
    }

    #[test]
    fn a_debug_build_gets_an_entry_of_its_own() {
        let text = entry("quill-debug", Path::new("/q/quill-debug")).unwrap();
        let lines = [
            "Name=Quill Debug",
            "Icon=quill-debug",
            "StartupWMClass=quill-debug",
        ];
        for line in lines {
            assert!(text.lines().any(|l| l == line), "{text}");
        }
        assert!(!text.contains("MimeType"));
    }

    #[test]
    fn an_appimage_is_opened_by_its_own_file() {
        let image = || Some(PathBuf::from("/home/a/Quill.AppImage"));
        let folder = || Some(PathBuf::from("/tmp/.mount_Quill"));
        let inside = Path::new("/tmp/.mount_Quill/quill");
        assert_eq!(program_file(inside, image(), folder()), image().unwrap());
        // Started from another program's AppImage, such as a terminal.
        let other = Path::new("/opt/quill/quill");
        assert_eq!(program_file(other, image(), folder()), other);
        assert_eq!(program_file(other, None, None), other);
    }
}
