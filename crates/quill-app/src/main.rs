//! Quill: a small word processor written in Rust.
// A Windows release build is a GUI program, so starting it opens no console
// window. Debug builds keep the console for their diagnostic output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use crate::build_info::{APP_NAME, app_text};

mod advanced;
mod advanced_dialog;
mod alerts;
mod app;
mod bars;
mod bookmarks;
mod border_dialog;
mod build_info;
mod canvas;
mod character_style_dialog;
mod chrome;
mod clock;
mod color_glyph;
mod command_names;
mod commands;
mod contents_dialogs;
mod crash_log;
mod dialog;
#[cfg(any(test, target_os = "linux"))]
mod dialog_fit;
mod document_styles;
mod docview;
mod events;
mod file_dialog;
mod find_dialog;
mod folder_access;
mod font_names;
mod frame_dialog;
mod icon;
mod icon_path;
mod image;
mod lang_dialogs;
mod language;
mod licenses;
mod link_dialog;
#[cfg(target_os = "linux")]
mod linux_dialog;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_install;
#[cfg(target_os = "linux")]
mod linux_menu;
#[cfg(target_os = "linux")]
mod linux_window;
mod list_dialog;
mod listbox;
mod local_dictionary;
#[cfg(target_os = "macos")]
mod mac_alert;
#[cfg(target_os = "macos")]
mod mac_text_mirror;
mod ribbon;
mod ribbon_icons;
mod ribbon_tabs;
mod source_dialogs;
// Its only callers are left out of tests, which keep Quill's own editor.
#[cfg(all(target_os = "macos", not(test)))]
mod mac_color_panel;
#[cfg(target_os = "macos")]
mod mac_dialog;
#[cfg(target_os = "macos")]
mod mac_file_icon;
#[cfg(target_os = "macos")]
mod mac_hyphen;
#[cfg(target_os = "macos")]
mod mac_licenses;
#[cfg(target_os = "macos")]
mod mac_lookup;
#[cfg(target_os = "macos")]
mod mac_open;
#[cfg(target_os = "macos")]
mod mac_open_panel;
#[cfg(target_os = "macos")]
mod mac_palette;
#[cfg(target_os = "macos")]
mod mac_print;
#[cfg(target_os = "macos")]
mod mac_save;
#[cfg(target_os = "macos")]
mod mac_speech;
#[cfg(target_os = "macos")]
mod mac_start_access;
#[cfg(target_os = "macos")]
mod mac_string;
#[cfg(target_os = "macos")]
mod mac_text_input;
#[cfg(target_os = "macos")]
mod mac_widgets;
#[cfg(target_os = "macos")]
mod mac_window_geometry;
mod menu;
mod merge_dialogs;
#[cfg(target_os = "macos")]
mod native_menu;
mod outline_bar;
mod page_border_dialog;
mod page_dialogs;
mod palette;
mod pane;
mod paste_special;
mod pdf;
mod pdf_font;
mod picture_dialog;
mod system_paper;
mod table_properties;
use quill_formats::png;
mod app_menus;
mod format_dialogs;
mod prefs_dialog;
mod print_job;
mod recent;
mod recovery;
mod regional;
mod replace_fonts;
mod review_dialog;
mod settings;
mod spell_language;
mod spellcheck;
mod style_dialog;
mod styles_palette;
mod system_clipboard;
mod system_reach;
mod table_dialogs;
mod tool_dialogs;
// win_dialog and win_print take the Win32 API modules they use
// whole (`windows::Win32::...::*`), dozens of constants and functions each.
// They are the system's names, not Quill's modules, so the wildcard lint
// does not apply.
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
mod win_dialog;
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
mod win_list;
#[cfg(windows)]
mod win_menu;
#[cfg(windows)]
mod win_modal;
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
mod win_print;

use winit::event_loop::EventLoop;

/// Native host services are unavailable in CI and in the coding agent's
/// restricted process sandbox. Integration tests for them still run from an
/// ordinary developer shell and in the release checks that exercise the app.
#[cfg(all(test, target_os = "macos"))]
fn unrestricted_host_services() -> bool {
    std::env::var_os("CI").is_none() && std::env::var_os("CODEX_CI").is_none()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match check_options(&args[1..]) {
        Options::Run => {}
        Options::Version => {
            println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Options::Help => {
            print!("{USAGE}");
            return;
        }
        Options::Unknown(option) => {
            eprint!("quill: unknown option {option}\n{USAGE}");
            std::process::exit(2);
        }
    }
    if let Some(detailed) = args.iter().find_map(|a| match a.as_str() {
        "--with-events" => Some(false),
        "--with-events=all" => Some(true),
        _ => None,
    }) {
        let file = events::start(detailed, &args[1..]);
        eprintln!("quill: logging steps to {}", file.display());
    }
    // Tracked changes are signed with Preferences' Your Name and dated in
    // local time, as Word does.
    quill_core::revision::set_author_source(|| settings::with(|s| s.name.clone()));
    quill_core::revision::set_clock(|| clock::now().change_date());
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        snapshot(&args[i + 1..]);
        return;
    }
    // Saves make their temporary copy where the system says, which is what
    // lets them work in the App Sandbox.
    #[cfg(target_os = "macos")]
    quill_formats::set_save_folder(mac_save::replacement_folder);
    crate::ev!("loading settings");
    settings::load();
    crate::ev!("settings loaded");
    // Before the fonts, dictionary and documents the settings name are read.
    bookmarks::restore();
    crate::ev!("bookmarks restored");
    crash_log::install();
    // Finding the installed fonts can take a moment on a cold start, so do
    // it while the window system starts up.
    let fonts = app::start_font_load();
    crate::ev!("font loading started in the background");
    let mut builder = EventLoop::<app::UserEvent>::with_user_event();
    // Quill puts up its own menu bar; skip winit's placeholder one.
    #[cfg(target_os = "macos")]
    winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut builder, false);
    #[cfg(windows)]
    winit::platform::windows::EventLoopBuilderExtWindows::with_msg_hook(
        &mut builder,
        win_dialog::message_hook,
    );
    // Prefer X11 (XWayland on a Wayland desktop) when it is there. Under X11
    // GTK hosts the window, so the window manager draws the title bar in the
    // desktop's theme and the menu bar is GTK's. GNOME on Wayland leaves the
    // title bar to the program, and winit's own is a plain gray one.
    // QUILL_BACKEND=wayland keeps the native Wayland window.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
        && std::env::var("QUILL_BACKEND").as_deref() != Ok("wayland")
    {
        winit::platform::x11::EventLoopBuilderExtX11::with_x11(&mut builder);
    }
    crate::ev!("building the event loop");
    let event_loop = match builder.build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("quill: cannot start the window system: {e}");
            #[cfg(target_os = "linux")]
            eprintln!("quill: on Wayland, QUILL_BACKEND=wayland skips X11");
            std::process::exit(1);
        }
    };
    let files = documents(&args[1..])
        .map(std::path::PathBuf::from)
        .collect();
    let proxy = event_loop.create_proxy();
    #[cfg(target_os = "macos")]
    mac_open::install(event_loop.create_proxy());
    #[cfg(target_os = "macos")]
    mac_dialog::install(event_loop.create_proxy());
    #[cfg(target_os = "macos")]
    mac_widgets::install(event_loop.create_proxy());
    #[cfg(target_os = "macos")]
    mac_start_access::install(event_loop.create_proxy());
    let mut app = app::App::new(fonts, files, proxy);
    crate::ev!("running the event loop");
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("quill: {e}");
        std::process::exit(1);
    }
    // Logged so a hang while quitting shows whether the loop ended.
    crate::ev!("event loop finished");
    drop(app);
    #[cfg(windows)]
    {
        spellcheck::release();
        crate::ev!("quitting: spell checker released");
    }
    crate::ev!("quitting: everything released, the process ends now");
}

const USAGE: &str = app_text!("\
usage: quill [FILE...] [--with-events[=all]] [--events-file=PATH]
       quill --snapshot out.png [--size WxH] [--scale N] [--open FILE] [--script STEPS] [--settings FILE]

  -h, --help         show this message
  --version          show the version
  --with-events      log every step to a file as it happens, to find where ", "
                     hangs or misbehaves when it raises no panic. Each line is
                     flushed at once, so after a freeze the end of the file is the
                     last thing done, and a watchdog adds a \"STUCK\" line naming
                     the last step. The file is quill-events.log in the folder
                     ", " was started from, started afresh each run, and lines
                     are echoed to the console. Off unless asked for.
  --with-events=all  the same with mouse moves, redraws and every wake of the
                     event loop too: very detailed.
  --events-file=PATH write the log there instead (QUILL_EVENTS_FILE does too).
");

/// What the command line asks for, before anything starts up.
#[derive(Debug, PartialEq)]
enum Options {
    Run,
    Version,
    Help,
    Unknown(String),
}

/// A macOS user default given for this run only, such as `-AppleLocale
/// de_DE`, which Cocoa reads itself. A test copy uses these to start in
/// another region without changing the account's settings.
fn is_default_option(arg: &str) -> bool {
    arg.starts_with("-Apple") || arg.starts_with("-NS")
}

/// The documents named on the command line: everything that is not an
/// option, or the value of a user default.
fn documents(args: &[String]) -> impl Iterator<Item = &String> {
    let mut value = false;
    args.iter().filter(move |a| {
        let take = !value && !a.starts_with('-');
        value = !value && is_default_option(a);
        take
    })
}

/// Read the options. `--snapshot` takes the rest of the line as its own,
/// older Macs pass `-psn_...` to an app started from the Finder, and
/// `-Apple...` and `-NS...` options set user defaults for this run.
fn check_options(args: &[String]) -> Options {
    let mut value = false;
    for arg in args {
        if std::mem::take(&mut value) {
            continue;
        }
        if is_default_option(arg) {
            value = true;
            continue;
        }
        match arg.as_str() {
            "--snapshot" => break,
            "--version" => return Options::Version,
            "-h" | "--help" => return Options::Help,
            "--with-events" | "--with-events=all" => {}
            a if a.starts_with("--events-file=") => {}
            a if a.starts_with('-') && !a.starts_with("-psn_") => {
                return Options::Unknown(arg.clone());
            }
            _ => {}
        }
    }
    Options::Run
}

/// `quill --snapshot out.png [--size 720x820] [--scale 2] [--open file]
/// [--script steps] [--settings file]`: draw a window offscreen. See
/// `app::snapshot`. `--settings` draws with a settings file's values
/// without writing to it.
fn snapshot(args: &[String]) {
    let Some(out) = args.first() else {
        eprintln!(
            "usage: quill --snapshot out.png [--size WxH] [--scale N] [--open FILE] [--script STEPS] [--settings FILE]"
        );
        std::process::exit(2);
    };
    let opt = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
    };
    let (w, h) = opt("--size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((720, 820));
    let scale = opt("--scale").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    // Refused before anything is loaded: a bad size or scale would
    // otherwise reach the pixel buffer.
    if let Err(why) = app::snapshot_pixels(w, h, scale) {
        eprintln!("quill: cannot draw a snapshot: {why}");
        std::process::exit(2);
    }
    let doc = opt("--open").map(|p| {
        quill_formats::load(std::path::Path::new(p)).unwrap_or_else(|e| {
            eprintln!("quill: cannot open {p}: {e}");
            std::process::exit(1);
        })
    });
    if let Some(p) = opt("--settings") {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("quill: cannot read {p}: {e}");
            std::process::exit(1);
        });
        // Snapshots never save settings, so this only changes the drawing.
        settings::update(|s| *s = settings::Settings::from_text(&text));
    }
    let script = opt("--script").cloned().unwrap_or_default();
    app::snapshot(std::path::Path::new(out), w, h, scale, doc, &script);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(args: &[&str]) -> Options {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        check_options(&args)
    }

    #[test]
    fn options() {
        assert_eq!(check(&[]), Options::Run);
        assert_eq!(check(&["a.qwp", "b.docx"]), Options::Run);
        assert_eq!(check(&["-psn_0_12345"]), Options::Run);
        assert_eq!(check(&["--version"]), Options::Version);
        assert_eq!(check(&["--help"]), Options::Help);
        assert_eq!(check(&["a.qwp", "-h"]), Options::Help);
        assert_eq!(check(&["--nope"]), Options::Unknown("--nope".into()));
        assert_eq!(check(&["-AppleLocale", "de_DE", "a.qwp"]), Options::Run);
        // A default's value is not read as an option.
        assert_eq!(check(&["-NSFoo", "-h"]), Options::Run);
        // The snapshot's own options are its business.
        assert_eq!(
            check(&["--snapshot", "o.png", "--size", "9x9"]),
            Options::Run
        );
    }

    #[test]
    fn user_defaults_and_their_values_are_not_documents() {
        let args: Vec<String> = [
            "-AppleLocale",
            "de_DE",
            "a.qwp",
            "-AppleMetricUnits",
            "1",
            "b.rtf",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let names: Vec<&String> = documents(&args).collect();
        assert_eq!(names, ["a.qwp", "b.rtf"]);
    }
}
