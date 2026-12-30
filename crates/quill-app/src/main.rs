//! Quill: a small word processor written in Rust.
// A Windows release build is a GUI program, so starting it opens no console
// window. Debug builds keep the console for their diagnostic output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// In a browser page these stand in for the desktop crates (docs/web.md).
#[cfg(target_os = "wasi")]
extern crate quill_web_rfd as rfd;
#[cfg(target_os = "wasi")]
extern crate quill_web_softbuffer as softbuffer;
#[cfg(target_os = "wasi")]
extern crate quill_web_winit as winit;

use crate::build_info::{APP_NAME, app_text};
use quill_base::{clock, events, settings, system_reach};
use quill_view::questions;
use quill_widgets::alerts;
#[cfg(windows)]
use quill_widgets::win_dialog;
#[cfg(target_os = "macos")]
use quill_widgets::{mac_dialog, mac_save, mac_widgets};

mod advanced_dialog;
mod app;
mod bars;
mod bookmarks;
mod border_dialog;
mod build_info;
mod character_style_dialog;
mod contents_dialogs;
mod crash_log;
mod document_styles;
mod find_dialog;
mod folder_access;
mod frame_dialog;
mod lang_dialogs;
mod licenses;
mod link_dialog;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_install;
#[cfg(target_os = "linux")]
mod linux_window;
mod list_dialog;
#[cfg(target_os = "macos")]
mod mac_file_icon;
#[cfg(target_os = "macos")]
mod mac_licenses;
#[cfg(target_os = "macos")]
mod mac_lookup;
#[cfg(target_os = "macos")]
mod mac_open;
#[cfg(target_os = "macos")]
mod mac_print;
#[cfg(target_os = "macos")]
mod mac_speech;
#[cfg(target_os = "macos")]
mod mac_start_access;
#[cfg(target_os = "macos")]
mod mac_text_mirror;
mod merge_dialogs;
mod outline_bar;
mod page_border_dialog;
mod page_dialogs;
mod pane;
mod paste_special;
mod picture_dialog;
mod ribbon;
mod ribbon_icons;
mod ribbon_tabs;
mod source_dialogs;
mod system_paper;
mod table_properties;
use quill_formats::png;
mod app_menus;
mod format_dialogs;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../quill-formats/tests/support/letters.rs"]
mod letters;
mod prefs_dialog;
mod print_job;
mod recent;
mod recovery;
mod replace_fonts;
mod review_dialog;
mod style_dialog;
mod styles_palette;
mod table_dialogs;
mod tool_dialogs;
// win_print takes the Win32 API modules it uses whole
// (`windows::Win32::...::*`), dozens of constants and functions each. They
// are the system's names, not Quill's modules, so the wildcard lint does
// not apply.
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
mod win_print;
#[cfg(not(target_os = "wasi"))]
mod zotero_launch;

use winit::event_loop::EventLoop;

fn main() {
    system_reach::allow();
    questions::set_asker(questions::Questions {
        ask: alerts::ask,
        ask_include: alerts::ask_include,
        confirm_once: alerts::confirm_once,
        missing_fonts: replace_fonts::confirm_paste,
    });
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
        let file = events::start(detailed, &args[1..], &build_info::commit_line());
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
    quill_base::ev!("loading settings");
    settings::on_save_failure(|why| {
        alerts::alert(
            app_text!("", " could not save your settings."),
            &format!("{why}\n\nThe change will apply until {APP_NAME} closes."),
        );
    });
    settings::load();
    quill_base::ev!("settings loaded");
    // Before the fonts, dictionary and documents the settings name are read.
    bookmarks::restore();
    quill_base::ev!("bookmarks restored");
    crash_log::install();
    // Finding the installed fonts can take a moment on a cold start, so do
    // it while the window system starts up.
    let fonts = app::start_font_load();
    quill_base::ev!("font loading started in the background");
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
    quill_base::ev!("building the event loop");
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
    mac_dialog::install(app::widget_events(&proxy));
    #[cfg(target_os = "macos")]
    mac_widgets::install(app::widget_events(&proxy));
    #[cfg(target_os = "macos")]
    mac_start_access::install(event_loop.create_proxy());
    let app = app::App::new(fonts, files, proxy);
    // The page calls the app from here on, so `main` is done.
    #[cfg(target_os = "wasi")]
    winit::platform::web::EventLoopExtWebSys::spawn_app(event_loop, app);
    #[cfg(not(target_os = "wasi"))]
    run(event_loop, app);
}

/// Run the app until it quits, then let go of everything in order.
#[cfg(not(target_os = "wasi"))]
fn run(event_loop: EventLoop<app::UserEvent>, mut app: app::App) {
    quill_base::ev!("running the event loop");
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("quill: {e}");
        std::process::exit(1);
    }
    // Logged so a hang while quitting shows whether the loop ended.
    quill_base::ev!("event loop finished");
    drop(app);
    #[cfg(windows)]
    {
        quill_view::spellcheck::release();
        quill_base::ev!("quitting: spell checker released");
    }
    quill_base::ev!("quitting: everything released, the process ends now");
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
        let opening = quill_formats::Opening {
            reads_fields: app::reads_fields(),
            reads_bookmarks: app::reads_bookmarks(),
            ..quill_formats::Opening::default()
        };
        let read = quill_formats::load_as(std::path::Path::new(p), opening);
        let (doc, _) = read.unwrap_or_else(|e| {
            eprintln!("quill: cannot open {p}: {e}");
            std::process::exit(1);
        });
        doc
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
