# Working on Quill

Quill is a word processor written in Rust. See README.md for what it is,
docs/user-guide.md for how it behaves and docs/release.md for releases.

## Layout

- `crates/quill-core`: document model, undo, limits.
- `crates/quill-formats`: readers and writers (.qwp, .docx, RTF, ODT, HTML,
  Markdown, plain text).
- `crates/quill-layout`: fonts and text layout.
- `crates/quill-app`: window, menus, dialogs and drawing.
- `tools/`: packaging and helper scripts.
- `docs/`: guides and notes.

## Build and check

```sh
python3 tools/package.py --debug   # builds target/debug/Quill Debug.app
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

## Rules

- `vendor/winit` is a patched copy. Read `vendor/README.md` before touching
  it or upgrading winit.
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
  The canvas controls exist only for Windows and Linux fallbacks. New or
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
