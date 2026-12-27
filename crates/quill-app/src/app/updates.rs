//! The explicit menu check for a newer public release.

use super::{App, UserEvent, message_box};
use crate::build_info::APP_NAME;
use quill_base::background;
use std::io::ErrorKind;
use std::process::Command;

const RELEASES: &str = "https://github.com/quillwp/quill/releases";
const LATEST: &str = "https://github.com/quillwp/quill/releases/latest";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

impl App {
    pub(super) fn check_for_updates(&mut self) {
        if self.checking_for_updates {
            return;
        }
        // The page is always the version its site has.
        if cfg!(target_os = "wasi") {
            message_box(
                rfd::MessageLevel::Info,
                APP_NAME,
                format!(
                    "You are running version {CURRENT}.\n\n\
                     Reload the page to get the newest version this site has."
                ),
                rfd::MessageButtons::Ok,
            );
            return;
        }
        let proxy = self.proxy.clone();
        let started = background::spawn("quill-update-check", move || {
            let _ = proxy.send_event(UserEvent::UpdateChecked(check_latest()));
        });
        match started {
            Ok(_) => self.checking_for_updates = true,
            Err(_) => update_error(format!("{APP_NAME} could not start the update check.")),
        }
    }

    pub(super) fn finish_update_check(&mut self, result: Result<Option<String>, String>) {
        self.checking_for_updates = false;
        match result {
            Ok(Some(version)) => {
                if !quill_view::docview::follow_link(RELEASES) {
                    update_error(format!(
                        "Could not open the Releases page. Version {version} is available at {RELEASES}."
                    ));
                }
            }
            Ok(None) => {
                message_box(
                    rfd::MessageLevel::Info,
                    APP_NAME,
                    format!("{APP_NAME} is up to date.\n\nYou are running version {CURRENT}."),
                    rfd::MessageButtons::Ok,
                );
            }
            Err(message) => update_error(format!(
                "{APP_NAME} could not check for updates.\n\n{message}"
            )),
        }
    }
}

fn update_error(message: String) {
    message_box(
        rfd::MessageLevel::Error,
        APP_NAME,
        message,
        rfd::MessageButtons::Ok,
    );
}

fn check_latest() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/curl");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = Command::new("curl");
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot")
            .ok_or("Windows could not locate its system directory.")?;
        let mut command = Command::new(std::path::PathBuf::from(root).join("System32/curl.exe"));
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    // Read the release redirect without following it or fetching the release page.
    let output = command
        .args([
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--head",
            "--max-time",
            "8",
            "--proto",
            "=https",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{redirect_url}",
            LATEST,
        ])
        .output()
        .map_err(|error| curl_start_error(error.kind()).to_string())?;
    if !output.status.success() {
        return Err(format!(
            "{APP_NAME} could not reach GitHub or GitHub did not return a release."
        ));
    }
    newer_version(CURRENT, String::from_utf8_lossy(&output.stdout).trim())
        .ok_or_else(|| "GitHub did not return a recognized release version.".into())
}

fn curl_start_error(kind: ErrorKind) -> &'static str {
    if kind == ErrorKind::NotFound {
        "curl is required to check for updates. Install or restore curl, then try again."
    } else {
        "The system's curl command could not be started."
    }
}

fn version_numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.');
    let numbers = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(numbers)
}

fn newer_version(current: &str, redirect: &str) -> Option<Option<String>> {
    let tag = redirect.strip_prefix(RELEASES)?.strip_prefix("/tag/v")?;
    Some((version_numbers(tag)? > version_numbers(current)?).then(|| tag.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_curl_gets_install_guidance() {
        assert!(curl_start_error(ErrorKind::NotFound).contains("Install or restore curl"));
        assert!(!curl_start_error(ErrorKind::PermissionDenied).contains("Install"));
    }

    #[test]
    fn compares_public_release_versions_numerically() {
        let release = |tag| format!("{RELEASES}/tag/{tag}");
        assert_eq!(
            newer_version("0.9.9", &release("v0.10.0")),
            Some(Some("0.10.0".into()))
        );
        assert_eq!(newer_version("0.10.0", &release("v0.10.0")), Some(None));
        assert_eq!(newer_version("0.11.0", &release("v0.10.0")), Some(None));
        assert_eq!(newer_version("0.9.9", &release("v0.10.0-beta")), None);
        assert_eq!(
            newer_version("0.9.9", "https://github.com/elsewhere/releases/tag/v9.0.0"),
            None
        );
    }
}
