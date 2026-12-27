# Working on Quill

Quill is a word processor written in Rust. See README.md for what it is,
docs/user-guide.md for how it behaves and docs/release.md for releases.

## Layout

- `crates/quill-core`: document model, undo, limits.
- `crates/quill-formats`: readers and writers (.qwp, .docx, RTF, ODT, HTML,
  Markdown, plain text).
- `crates/quill-layout`: fonts and text layout.
- `crates/quill-base`: drawing surface, icons, commands, settings, event log.
- `crates/quill-widgets`: dialog and menu models, palettes, message boxes and
  file panels, and the native controls that show them on each platform.
- `crates/quill-view`: the document view: layout of a whole document, drawing,
  editing, searching, PDF, the clipboard and spelling.
- `crates/quill-app`: window, ribbon, and what each dialog and menu is for.

  `quill-widgets` and `quill-view` both build on `quill-base` and not on each
  other; the app joins them. A control posts a `WidgetEvent` and the app
  decides what it means. A command in the view that needs a dialog or the
  window returns an `Effect`, and a question part-way through a change goes
  through `quill_view::questions`.
- `web/`: the browser version: stand-ins for the desktop's window libraries,
  the page and its fonts. See "The desktop and web versions" below.
- `tools/`: packaging and helper scripts.
- `docs/`: guides and notes.

## Build and check

```sh
python3 tools/package.py --debug   # builds target/debug/Quill Debug.app
python3 tools/package.py --web     # builds the browser version, target/release/web
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 -m unittest discover -s tools -p "test_*.py"
```

Quit any running Quill before running `package.py`. Do not run `cargo clean`
without asking. macOS is the primary target; Windows and Linux come second.

## The ribbon

- The ribbon (`ribbon.rs`, `ribbon_tabs.rs`, `app/ribbon_ui.rs`) is Quill's
  only toolbar, on every platform. Add a button to its tab in
  `ribbon_tabs.rs` with a `Cmd`; its fields and toggles are `bars::Hit`.
  There is no classic or customizable toolbar to keep in step.
- From macOS, check the Windows code with
  `cargo check --target x86_64-pc-windows-msvc -p quill-app`. Verify layout,
  display scaling and interaction in a Windows build.

## The desktop and web versions

Quill runs on macOS, Windows, Linux and in a web browser from one set of
crates on one branch. The browser version is a build target (`wasm32-wasip1`,
which Rust calls `target_os = "wasi"`), not a copy, so a change to shared code
reaches it with no porting. The two drift apart where code is written for one
platform only, so a UI change is finished when it works in both, in the same
change. `docs/web.md` says how the browser version works.

### Every UI change

1. **Write it in shared code.** The ribbon, menus, commands, what a dialog
   does and how the document draws are shared. Do not make a second version of
   any of them for the browser.
2. **Ask what the browser shows instead** of each piece that is for one system:

   | You add or change | The browser needs |
   | --- | --- |
   | A dialog, or a control in one | The same `Dialog` model drawn on the canvas (`dialog.rs`). A new `Kind` of control needs its drawing, mouse and keys there, not only in `mac_dialog.rs`, `win_dialog.rs` or `linux_dialog.rs` |
   | A window or panel in a `mac_*`, `win_*` or `linux_*` file | A canvas dialog, or the command left out (next row) |
   | A command that needs a system service | `"wasi"` in its list in `Cmd::is_it_available_for_this_os()` if a page cannot do it, and a line under "What is missing" in `docs/web.md` |
   | A question, alert or file panel | `quill_widgets::file_dialog` or `alerts`. Never call `rfd` directly |
   | Something to drag, such as a handle or divider | A pointer shape of its own in `cursor_icon`, or a place in `touch_role` (`app/touch.rs`). Otherwise a finger scrolls there |
   | Something that scrolls | To work through `wheel`, which a dragged finger calls |
   | A place to type | The text pointer in `cursor_icon`, or a dialog `Kind::Field`. Otherwise the on-screen keyboard stays away (`types_at`) |
   | Something shown only on hover, by right-click or with a key held | Another way to reach it, since fingers have none of these. A long press opens the right-click menu |
   | A data file, font or license read at run time | To be added in `web_site` in `tools/package.py`, and its folder in `data_dirs` or `dirs` |
   | A default font, or a font named in code | One that is in `web/fonts` |

3. **Think about each `cfg`.** `not(target_os = "macos")` and `not(windows)`
   include the browser. For Windows and Linux only, write
   `not(any(target_os = "macos", target_os = "wasi"))`. Never use
   `not(target_os = "wasi")` just to make the build pass: that hides the feature
   from the browser without a word.
4. **Use the shared helper** for what a page cannot do. These compile for the
   browser and then fail when they run, so no compiler will tell you:

   | Instead of | Use |
   | --- | --- |
   | `std::thread::spawn` or `thread::Builder` | `quill_base::background::spawn`. In the browser the work is done before it returns, so never wait for a message from later in the same function |
   | `std::process::id()` | `quill_core::process::id()` |
   | `Path::canonicalize` | `quill_core::real_path` |
   | `std::env::consts::OS`, which is empty in the browser | `cfg!(target_os = "wasi")` |
   | `std::process::Command`, `current_exe`, a network call | A path for `wasi` that does without |

   Tests may use the standard ones.
5. **Do not wait for an answer** in shared code except through `file_dialog`.
   The browser cannot draw while Quill is inside a call.

### Changing how Quill and the page talk

- `web/crates/{winit,softbuffer,rfd,arboard}` copy only the parts of those
  libraries that Quill uses. When shared code uses something new from one, or
  one is upgraded, add it to the stand-in with the same name and shape. Do not
  put a `cfg` around the call.
- A new call to the page goes in `web/crates/host/src/lib.rs` and in `imports()`
  in `web/shell/quill.js`. A new event goes in `kind` in
  `web/crates/winit/src/runner.rs` and in `KIND` in `web/shell/input.js`.
  `tools/test_web.py` fails if the two sides differ.
- The desktop builds never compile `web/crates`, but Cargo reads their
  manifests on every system. No desktop version builds if `web/` is left out of
  the source ZIP or of the copy made for a release.
- A library only the desktop needs goes under `cfg(not(target_os = "wasi"))` in
  `Cargo.toml`. Check that a change made for the browser leaves the desktop's
  libraries alone: `cargo tree -p quill-app -e normal,build,features --target T`
  gives the same list before and after for each desktop target `T`.

### Checks

Run these as well as the ones in "Build and check":

```sh
rustup target add wasm32-wasip1 x86_64-pc-windows-msvc   # once
cargo clippy --target wasm32-wasip1 -p quill-app -- -D warnings
cargo clippy --target x86_64-pc-windows-msvc -p quill-app -- -D warnings
python3 tools/package.py --web       # builds target/release/web
python3 tools/serve_web.py           # then open http://localhost:8017
```

Build the browser version only with `tools/package.py --web`, which takes
`--debug`, `--dist` and `--check` as the desktop builds do. `serve_web.py` only
serves what it made.

A clean compile does not show that a UI change works in the browser. Open the
page, use what you changed with the mouse, then by touch: a tablet with
`--lan`, or Safari in Xcode's iPad simulator. Try it with the on-screen
keyboard up and in both orientations. For a change made for the browser, try
the desktop the same way. Linux cannot be built on a Mac, so say so when it was
not checked.

If a feature is on one side only and that is right, write it under "What is
missing" in `docs/web.md`. If it is not written there, it is a bug.

## Rules

- `vendor/winit` is a patched copy. Read `vendor/README.md` before touching
  it or upgrading winit.
- On Linux, GTK owns the window and winit draws inside it, so waking, focus
  and dialogs there break in ways no Mac test shows. Read
  `docs/linux-windows.md` before changing `about_to_wait`, window opening or
  focus in shared code, the `linux_*.rs` files, winit or GTK, and go through
  its checks on Ubuntu.
- Match the code around you. Comments say what the code does and why, plainly.
- Use `quill_core::APP_NAME` for the running app's name in user-facing
  text, including menus, window titles, dialogs, warnings, and command-line
  output. The shared name is Quill Debug in debug builds and Quill in
  release builds. Use `quill_core::app_text!` when the text must be a
  compile-time string. Keep document format names, filenames, URLs, and
  identifiers stable.
- The release app stays under 10 MB (decimal MB, the whole `Quill.app`). Check
  the size of any change that adds a dependency or data file.
- Every format shares the size limits in `quill_core::limits`. What Quill
  opens it must be able to save and reopen.
- A dialog must change only what the person changed. Read length fields with
  `units::parse_length_from(text, old)`, since the shown text is rounded.
- .qwp files from Quill 0.35.0 on must keep opening in every later Quill:
  follow `docs/qwp-compatibility.md` before changing the format. Every
  change to what a .qwp or .qwt file holds (a field, tag, flag or enum
  value) raises `MINOR` in `crates/quill-formats/src/native.rs`, at most
  once per release, and is recorded in the same change beside `MINOR`, in
  the "Format versions" table of `docs/qwp-compatibility.md` and in the
  format specification, `docs/qwp-format-spec.md`, with
  `tools/qwp_decode.py` taught any new tag (`cargo test` fails while the
  decoder or the spec's title names an older version). If the spec is not
  up to date and accurate, it is not a spec. No migration or compatibility code for files from
  earlier builds.
- Mac VoiceOver support (`mac_text_mirror.rs`) is experimental and stays as
  it is. Keep it working and fix what breaks, but do not extend it until
  someone who uses VoiceOver regularly has tested Quill and reported bugs.
  Without that testing nobody can tell whether a change helps. The mirror
  holds a copy of the text only while VoiceOver is running, so it adds no
  cost per edit for anyone else; keep it that way.
- Dialogs use the operating system's own controls. On macOS that means
  AppKit controls (buttons, checkboxes, radio buttons, popups, fields, color
  wells, tables) in a real window, through `mac_dialog.rs` and the shared
  `dialog.rs` model. Do not add `Dialog::custom`, a non-button `swatch` or a
  `slider` to a dialog that opens on the Mac: `mac_dialog::supported` returns
  false for them and the whole dialog falls back to Quill's canvas, which
  looks out of place. Replace a clickable preview with checkboxes, a popup or
  a table row, and use the system Colors panel or a color button for colors.
  The canvas controls are for the web version, which shows every dialog with
  them, and for Windows and Linux fallbacks. New or
  changed dialogs need a test that `mac_dialog::supported` is true for them.
- `app/dialog_tests.rs` opens every dialog, presses every button and fails if
  one does nothing, or if Cancel leaves a change behind. Keep it reaching new
  dialogs. Its lists of exceptions are for behavior that is right, each with
  its reason, never for a button that does not work yet. Anything that opens
  a system panel or changes something outside Quill asks
  `system_reach::held_back` first, so the tests can press it safely.
- A dialog's title bar is the name of the menu command that opens it,
  without the "...". Format > Borders and Shading... opens "Borders and
  Shading", Check Grammar... opens "Check Grammar". Change the menu label,
  `Cmd::name` and the dialog title together, and keep the menu's own
  wording when the command's differs. A dialog opened from a button inside
  another dialog is titled for that action. When a menu command has two forms
  (Hyperlink... and Edit Hyperlink...), each dialog title follows the form
  its menu item showed. The exception is a "Show X" command that shows a
  window of the thing it names: Show Clipboard opens a dialog titled
  "Clipboard", since it just shows the clipboard. Find and Replace share
  one window (`Dialog::find_window`), titled "Find", or "Find and Replace"
  while its Replace part shows; Replace... opens it that way. Do not key
  behavior off a dialog's title: give the dialog a flag instead.
- A feature that one platform has first (Check Grammar on the Mac) keeps its
  `Cmd` and its name in `command_names.rs` on every platform. Do not put a
  `cfg` on the `Cmd` variant or its name, and do not type its label into a
  menu. A command appears everywhere by default: list the platforms it is
  missing on in `Cmd::is_it_available_for_this_os()` (`commands.rs`). Its
  exec arm does nothing where it is missing; a `cfg` there is fine only
  around the platform's own dialog or API, which may not exist elsewhere.
  Menus build it with `Builder::cmd_if_available`, so it is left out, not
  greyed out, and any command list or search must skip a command that is not
  `is_it_available_for_this_os()`. When another platform gets the feature,
  remove it from that list. Where a command lives in the menus (Settings is
  in the application menu on the Mac and in File elsewhere) is the menu
  builder's choice, not availability.
- The Windows ZIPs (release and debug) hold only `quill.exe`, `data/` (the
  hyphenation and thesaurus files the program reads at run time, which the
  Mac gets from the system), `LICENSE-MIT`, `LICENSE-APACHE`,
  `THIRD-PARTY-NOTICES.txt` and `README.md`. The program embeds its icons and
  About artwork, so do not add loose `.ico`, `.png`, `.jpg` or `.xml` files to
  that package. Those loose files are for the Linux install only
  (`portable_package` in `tools/package.py`, `tools/test_package.py`).
- Test with copies of documents, and run test copies of Quill with their own
  `HOME` so they do not touch anyone's settings or recovery files.
- When committing to quill-review, an AI agent may use its own author name
  (for example with `git -c user.name=... -c user.email=... commit`), rather
  than Lucas's configured identity. Do not change the repository's configured
  identity. quill-review commits may also carry a `Co-Authored-By` trailer.
  Production (quill) commits are still Lucas's or the release process's.
