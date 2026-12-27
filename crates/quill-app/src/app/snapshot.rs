//! Offscreen rendering for tests and command-line snapshots.

use super::{Env, WinState, ui_scale};
use crate::format_dialogs::Which;
use quill_base::action::Action;
use quill_base::canvas::{Canvas, Label};
use quill_base::commands as command_map;
use quill_base::commands::Mods;
use quill_core::Document;
use quill_layout::{Catalog, Fonts, GlyphCache};
use quill_view::docview::{Clipboard, DialogId, DocView, Effect};
use quill_widgets::dialog::{DKey, Outcome};
use std::time::{Duration, Instant};

/// Render a window offscreen to a PNG, optionally after a script of steps
/// separated by `|`: `type:some text` types, `scroll:300` scrolls to that many points down, `cmd:Bold` runs a command
/// (names as in `Cmd`), `shift:Left` runs a movement command extending the
/// selection, `click:x,y`, `down:x,y`, `move:x,y` and `up:x,y` work the
/// mouse, `pdf:path` writes every
/// page as PDF and `save:path` saves the document. For tests and for checking the look without a screen.
/// The most pixels a snapshot draws: 100 million, a 400 MB picture.
const MAX_SNAPSHOT_PIXELS: u64 = 100_000_000;

/// The size in pixels of a snapshot `width` x `height` points at `scale`,
/// or why it cannot be drawn: a size of nothing, a scale that is not a
/// positive number, or more than `MAX_SNAPSHOT_PIXELS`.
pub fn snapshot_pixels(width: u32, height: u32, scale: f32) -> Result<(u32, u32), String> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(format!("the scale must be a positive number, not {scale}"));
    }
    let (pw, ph) = (
        f64::from(width) * f64::from(scale),
        f64::from(height) * f64::from(scale),
    );
    if pw < 1.0 || ph < 1.0 {
        return Err(format!("{width}x{height} at {scale} is less than a pixel"));
    }
    if pw * ph > MAX_SNAPSHOT_PIXELS as f64 {
        return Err(format!(
            "{width}x{height} at {scale} is more than {MAX_SNAPSHOT_PIXELS} pixels"
        ));
    }
    Ok((pw as u32, ph as u32))
}

pub fn snapshot(
    out: &std::path::Path,
    width: u32,
    height: u32,
    scale: f32,
    doc: Option<Document>,
    script: &str,
) {
    let catalog = Catalog::scan_system();
    quill_view::font_names::set(&catalog);
    let mut fonts = Fonts::new(catalog);
    let font_names: Vec<String> = fonts.family_names().iter().map(|s| s.to_string()).collect();
    let font_families = fonts.family_info();
    let windows = vec![("Untitled1".to_string(), true)];
    let env = Env {
        font_names: &font_names,
        font_families: &font_families,
        recent: &[],
        windows: &windows,
    };
    let mut cache = GlyphCache::new();
    if script == "startup" {
        super::startup::snapshot(out, width, height, scale, &mut fonts, &mut cache);
        return;
    }
    let doc = doc.unwrap_or_else(|| quill_base::settings::get().new_document());
    let mut st = WinState::new(DocView::new(doc, "Untitled1".into()));
    st.ui = ui_scale(scale);
    // There is no system to follow offscreen: Auto draws light.
    st.dark = quill_base::settings::with(|s| s.appearance).is_dark(false);
    let mut clip = Clipboard::new();
    let (pw, ph) = match snapshot_pixels(width, height, scale) {
        Ok(size) => size,
        Err(why) => {
            eprintln!("quill: cannot draw a snapshot: {why}");
            return;
        }
    };
    let mut buf = vec![0u32; pw as usize * ph as usize];
    st.paint(
        &mut Canvas::new(&mut buf, pw, ph, scale),
        &mut fonts,
        &mut cache,
        &env,
        true,
    );
    for step in script.split('|').filter(|s| !s.is_empty()) {
        // The window lays out what it shows between two events.
        st.view.prepare(&mut fonts);
        let mut scene = Scene {
            fonts: &mut fonts,
            cache: &mut cache,
            clip: &mut clip,
            env: &env,
        };
        run_step(&mut st, &mut scene, step);
        st.view.update_layout(&mut fonts);
        st.paint(
            &mut Canvas::new(&mut buf, pw, ph, scale),
            &mut fonts,
            &mut cache,
            &env,
            true,
        );
    }
    if st.menu.is_none() {
        st.view.scroll_to_caret();
    }
    st.paint(
        &mut Canvas::new(&mut buf, pw, ph, scale),
        &mut fonts,
        &mut cache,
        &env,
        true,
    );
    if let Err(e) = crate::png::write(out, pw, ph, &buf) {
        eprintln!("quill: cannot write {}: {e}", out.display());
    }
}

/// What a script step works with besides the window.
struct Scene<'a> {
    fonts: &'a mut Fonts,
    cache: &'a mut GlyphCache,
    clip: &'a mut Clipboard,
    env: &'a Env<'a>,
}

/// Carries out a script step that only changes the window's state, not the
/// text or the mouse: `relayout`, `setting`, `zoom`, `caret`, `tip`,
/// `scroll`, `goto` and `pane`. Returns whether it took the step.
fn state_step(
    st: &mut WinState,
    sc: &mut Scene,
    kind: &str,
    arg: &str,
    (x, y): (f32, f32),
) -> bool {
    match kind {
        // Lay out again now and say how long it took: for measuring.
        "relayout" => {
            let t = std::time::Instant::now();
            st.view.update_layout(sc.fonts);
            eprintln!(
                "layout {:.2} ms, {} paragraphs, {} pages",
                t.elapsed().as_secs_f64() * 1000.0,
                st.view.doc.main.paras.len(),
                st.view.page_count()
            );
        }
        // A settings line, as the settings file has it: setting:key = value.
        "setting" => {
            let text = format!("{}{arg}\n", quill_base::settings::get().to_text());
            quill_base::settings::update(|s| *s = quill_base::settings::Settings::from_text(&text));
            st.dark = quill_base::settings::with(|s| s.appearance).is_dark(st.dark);
        }
        // Set only the screen magnification, leaving document measurements alone.
        "zoom" => {
            if let Ok(percent) = arg.parse::<f32>() {
                st.zoom.scale = (percent / 100.0).clamp(0.25, 5.0);
            }
        }
        // Put the insertion point in paragraph x, y bytes in:
        // caret:120,0.
        "caret" => caret(st, x as usize, y as usize),
        "tip" => {
            if let Some(tip) = &mut st.toolbar.tip {
                tip.shown = true;
            }
        }
        // Scroll the window's text to a distance down: scroll:2000.
        "scroll" => st.view.scroll_y = arg.parse().unwrap_or(0.0),
        // Put the insertion point at a paragraph and offset and show it:
        // goto:92,771.
        "goto" => {
            st.view
                .set_selection(quill_core::Selection::caret(quill_core::Position::new(
                    x as usize, y as usize,
                )));
            st.view.scroll_to_caret();
        }
        // Open a header or footer pane: pane:header, pane:footer, or
        // pane:main to put the focus back on the main text.
        "pane" => match arg {
            "header" => st.open_pane(quill_core::StoryId::Header),
            "footer" => st.open_pane(quill_core::StoryId::Footer),
            "close" => st.close_pane(),
            _ => st.focus_main(),
        },
        _ => return false,
    }
    true
}

/// Carries out one script step, `kind:argument`.
fn run_step(st: &mut WinState, sc: &mut Scene, step: &str) {
    let (kind, arg) = step.split_once(':').unwrap_or((step, ""));
    let (x, y) = arg
        .split_once(',')
        .map(|(x, y)| (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0)))
        .unwrap_or((0.0, 0.0));
    if state_step(st, sc, kind, arg, (x, y)) {
        return;
    }
    let mut label = Label {
        fonts: &mut *sc.fonts,
        cache: &mut *sc.cache,
    };
    match kind {
        // Draw as macOS dark mode does.
        "dark" => st.dark = true,
        // Let idle jobs run, as they do between native window events.
        "idle" => idle(st, arg),
        "type" => {
            if st.zoom.edit.is_some() {
                st.zoom_text(arg);
            } else {
                st.view.type_text(&arg.replace("\\n", "\n"));
            }
        }
        "zoomchoice" => {
            if let Ok(choice) = arg.parse() {
                st.choose_zoom(choice);
            }
        }
        "zoomkey" => st.zoom_key(
            match arg {
                "Escape" => DKey::Escape,
                "Backspace" => DKey::Backspace,
                _ => DKey::Return,
            },
            None,
        ),
        "cmd" | "shift" => command(st, sc, kind == "shift", arg),
        "click" => {
            st.mouse_down(x, y, Mods::default(), &mut label, sc.env, sc.clip);
            st.mouse_up(x, y, sc.clip);
        }
        "context" => {
            st.open_context(x, y, &mut label, sc.clip);
        }
        "down" => {
            st.mouse_down(x, y, Mods::default(), &mut label, sc.env, sc.clip);
        }
        "move" => {
            st.mouse_move(x, y, &mut label, sc.env);
        }
        // Click a control in the front dialog by its id.
        "item" => {
            let at = st.dialogs.last().and_then(|(_, d)| d.item_center(arg));
            match at {
                Some((cx, cy)) => {
                    let (x, y) = (cx * st.ui, cy * st.ui);
                    st.mouse_down(x, y, Mods::default(), &mut label, sc.env, sc.clip);
                    st.mouse_up(x, y, sc.clip);
                }
                None => eprintln!("quill: no dialog item {arg}"),
            }
        }
        // Insert a table at the insertion point: table:rows,cols.
        "table" => insert_table(st, x as usize, y as usize),
        // Open the color editor, starting on a color as an HTML code
        // (editcolor:#336699).
        "editcolor" => {
            let start =
                quill_widgets::palette::parse_hex(arg).unwrap_or(quill_core::props::Rgb::BLACK);
            let (d, es) =
                quill_widgets::palette::editor(start, quill_widgets::palette::Target::Add);
            st.dialogs.push((Which::EditColor(es), d));
        }
        "save" => save(st, arg),
        "pdf" => write_pdf(st, &mut label, arg),
        // Insert a picture file: picture:/path/to/file.png.
        "picture" => {
            match std::fs::read(arg)
                .ok()
                .and_then(quill_formats::images::picture)
            {
                Some(pic) => st.view.insert_picture(pic),
                None => eprintln!("quill: cannot read picture {arg}"),
            }
        }
        "pick" => pick(st, sc.clip, arg),
        "key" => {
            let k = match arg {
                "return" => DKey::Return,
                "escape" => DKey::Escape,
                "tab" => DKey::Tab { back: false },
                "backspace" => DKey::Backspace,
                "all" => DKey::SelectAll,
                _ => DKey::Char,
            };
            let text = if k == DKey::Char { Some(arg) } else { None };
            st.dialog_key(k, text, sc.clip);
        }
        "up" => {
            st.mouse_up(x, y, sc.clip);
        }
        _ => eprintln!("quill: unknown step {step}"),
    }
}

/// Let idle jobs run for `arg` milliseconds (800 if it is not a number).
fn idle(st: &mut WinState, arg: &str) {
    let duration = Duration::from_millis(arg.parse::<u64>().unwrap_or(800).min(5000));
    let until = Instant::now() + duration;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        st.tick();
    }
}

/// Runs the command called `name`; `extend` runs a movement as `shift:`
/// does. A command that asks the window to do something is carried out.
fn command(st: &mut WinState, sc: &mut Scene, extend: bool, name: &str) {
    let found = command_map::ALL
        .iter()
        .find(|c| format!("{c:?}") == name)
        .copied();
    let Some(c) = found else {
        eprintln!("quill: unknown command {name}");
        return;
    };
    let effect = if extend {
        st.view.exec(c, true, sc.clip)
    } else {
        st.act(Action::Cmd(c), sc.clip)
    };
    match effect {
        Effect::Dialog(d) => st.open_dialog_with_clipboard(d, sc.env, sc.clip),
        // With no data document the window asks for a file, which a
        // snapshot can't answer.
        Effect::MergeHelper if !crate::merge_dialogs::data_needs_picker(&st.view) => {
            st.open_dialog_with_clipboard(DialogId::MergeHelper, sc.env, sc.clip);
        }
        Effect::FindAgain => st.find_again(false),
        Effect::FindPrevious => st.find_again(true),
        Effect::Split => st.toggle_split(),
        Effect::Pane(story) => st.open_pane(story),
        Effect::InsertField(ch) => st.insert_field(ch),
        Effect::OpenNote(story, note) => st.open_note_in(story, note),
        Effect::ReplyToAnnotation => st.annotation_command(true),
        Effect::ResolveAnnotation => st.annotation_command(false),
        Effect::DeleteAnnotation => st.delete_annotation(),
        Effect::Zoom(step) => st.zoom_step(step),
        #[cfg(not(target_os = "wasi"))]
        Effect::Zotero(command) => st.run_zotero_offscreen(command),
        _ => {}
    }
}

/// Puts the insertion point in paragraph `para`, `offset` bytes in.
fn caret(st: &mut WinState, para: usize, offset: usize) {
    let paras = &st.view.doc.main.paras;
    let para = para.min(paras.len() - 1);
    let text = &paras[para].text;
    let mut at = offset.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    st.view.sel = quill_core::Selection::caret(quill_core::Position::new(para, at));
}

/// Inserts a table of `r` rows and `c` columns at the insertion point.
fn insert_table(st: &mut WinState, r: usize, c: usize) {
    let v = &mut st.view;
    let w = v.doc.props.text_width() / c.max(1) as i32;
    v.doc.begin("Insert Table", v.sel);
    let at = v
        .doc
        .insert_table(quill_core::StoryId::Main, v.sel.focus, r, c, w);
    quill_view::docview::table_edit::border_new_table(v, at);
    v.sel = quill_core::Selection::caret(at);
    let sel = v.sel;
    v.doc.commit(sel);
}

/// Saves the document in the format its extension names: save:/path/out.qwp.
/// For building documents with Quill's own commands, and for tests that
/// check what a save keeps.
fn save(st: &WinState, arg: &str) {
    let path = std::path::Path::new(arg);
    let format = quill_formats::Format::from_path(path).unwrap_or(quill_formats::Format::Quill);
    if let Err(e) = quill_formats::save(&st.main_view().doc, path, format) {
        eprintln!("quill: cannot save {arg}: {e}");
    }
}

/// Writes every page to a PDF file: pdf:/path/out.pdf.
fn write_pdf(st: &mut WinState, label: &mut Label, arg: &str) {
    let main = st.main_view();
    let mut view = DocView::for_print(
        main.doc.compact_for_save(),
        main.title.clone(),
        main.print_look(),
    );
    view.update_layout(label.fonts);
    let n = view.page_count();
    let bytes = quill_view::pdf::write(&mut view, label.fonts, label.cache, 0..n);
    if let Err(e) = std::fs::write(arg, bytes) {
        eprintln!("quill: cannot write {arg}: {e}");
    }
}

/// Chooses a popup item in the front dialog: pick:shading=3.
fn pick(st: &mut WinState, clip: &mut Clipboard, arg: &str) {
    let (id, n) = arg.split_once('=').unwrap_or((arg, "0"));
    let n: usize = n.parse().unwrap_or(0);
    let found = st.dialogs.last_mut().and_then(|(_, d)| {
        let id = d.items.iter().find(|i| i.id == id).map(|i| i.id)?;
        d.set_selected(id, n);
        Some(id)
    });
    match found {
        Some(id) => st.dialog_outcome(Outcome::Changed(id), clip),
        None => eprintln!("quill: no dialog item {id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_sizes_are_checked_before_any_pixel_is_allocated() {
        assert_eq!(snapshot_pixels(720, 820, 2.0), Ok((1440, 1640)));
        assert!(snapshot_pixels(720, 820, 0.0).is_err());
        assert!(snapshot_pixels(720, 820, -1.0).is_err());
        assert!(snapshot_pixels(720, 820, f32::NAN).is_err());
        assert!(snapshot_pixels(720, 820, f32::INFINITY).is_err());
        assert!(snapshot_pixels(0, 820, 2.0).is_err());
        assert!(snapshot_pixels(u32::MAX, u32::MAX, 1.0).is_err());
        assert!(snapshot_pixels(100_000, 100_000, 2.0).is_err());
        assert!(snapshot_pixels(5000, 5000, 2.0).is_ok());
    }
}
