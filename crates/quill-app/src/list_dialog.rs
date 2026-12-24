//! Format > Bullets and Numbering: a gallery of list looks, as Word's
//! Bullets and Numbering offers, for the paragraphs selected. Bulleted and
//! Numbered looks change a list's first level; Outline looks set all nine.
//! Each look is a list definition (ECMA-376 Part 1, 17.9), so it saves to
//! .docx as Word would write it.

use crate::canvas::{Canvas, Label, LabelFont, Rect, color};
use crate::commands::Cmd;
use crate::dialog::Dialog;
use crate::docview::DocView;
use quill_core::numbering::{LEVELS, ListDefinition, ListKind, ListLevel};

/// Which gallery shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Bulleted,
    Numbered,
    Outline,
}

/// The gallery showing and the look chosen in it (0 is None).
#[derive(Clone, Debug)]
pub struct ListDialogState {
    pub tab: Tab,
    pub chosen: usize,
}

/// What OK does.
pub struct ListChoice {
    /// The look, or None to take the paragraphs out of their list.
    pub def: Option<ListDefinition>,
    /// Whether the look sets every level (Outline) or the first.
    pub whole: bool,
    /// Restart Numbering rather than continue the list above.
    pub restart: bool,
}

const COLS: usize = 4;
const TILE_W: f32 = 116.0;
const TILE_H: f32 = 92.0;
const GAP: f32 = 10.0;
const GALLERY_X: f32 = 14.0;
const GALLERY_Y: f32 = 34.0;

/// A look: the three lines its tile shows (label, nesting) and the
/// definition it makes.
struct Look {
    lines: [(String, usize); 3],
    def: ListDefinition,
}

fn one_level(format: &str, text: &str, bullets: bool) -> ListDefinition {
    let mut def = ListDefinition::standard(bullets);
    def.levels[0].format = format.into();
    def.levels[0].text = text.into();
    def
}

fn flat(label: &dyn Fn(i32) -> String) -> [(String, usize); 3] {
    [(label(1), 0), (label(2), 0), (label(3), 0)]
}

/// An outline with these formats and texts by level (repeating), each
/// level half an inch further in and hanging wide enough for its label.
fn outline(levels: &[(&str, &str)], legal: bool) -> ListDefinition {
    let mut def = ListDefinition::standard(false);
    def.kind = ListKind::Multilevel;
    for (k, level) in def.levels.iter_mut().enumerate().take(LEVELS) {
        let (format, text) = levels[k % levels.len()];
        let text = text.replace("{n}", &(k + 1).to_string());
        *level = ListLevel {
            format: format.into(),
            text: text.clone(),
            legal: legal && k > 0,
            left: 720 * (k as i32 + 1),
            hanging: 360 + 72 * (text.matches('%').count() as i32 - 1).max(0),
            ..ListLevel::numbered(k)
        };
    }
    def
}

/// `%1.%2.` ... up to level `k`, with `after` at the end.
fn joined(k: usize, after: &str) -> String {
    let mut s: String = (1..=k).map(|n| format!("%{n}.")).collect();
    if after != "." {
        s.pop();
        s.push_str(after);
    }
    s
}

fn looks(tab: Tab) -> Vec<Look> {
    match tab {
        Tab::Numbered => [
            ("decimal", "%1.", ["1.", "2.", "3."]),
            ("decimal", "%1)", ["1)", "2)", "3)"]),
            ("upperRoman", "%1.", ["I.", "II.", "III."]),
            ("upperLetter", "%1.", ["A.", "B.", "C."]),
            ("lowerLetter", "%1)", ["a)", "b)", "c)"]),
            ("lowerRoman", "%1.", ["i.", "ii.", "iii."]),
            ("decimalZero", "%1.", ["01.", "02.", "03."]),
        ]
        .into_iter()
        .map(|(format, text, shown)| Look {
            lines: flat(&|n| shown[n as usize - 1].to_string()),
            def: one_level(format, text, false),
        })
        .collect(),
        Tab::Bulleted => [
            "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{2013}", "\u{2713}", "\u{27A2}", "\u{2756}",
        ]
        .into_iter()
        .map(|b| Look {
            lines: flat(&|_| b.to_string()),
            def: one_level("bullet", b, true),
        })
        .collect(),
        Tab::Outline => {
            let mut out = Vec::new();
            let mut dotted = ListDefinition::standard(false);
            dotted.kind = ListKind::Multilevel;
            for (k, level) in dotted.levels.iter_mut().enumerate() {
                level.format = "decimal".into();
                level.align = quill_core::numbering::LevelAlign::Start;
                level.text = joined(k + 1, ".");
                level.hanging = 360 + 216 * k as i32;
                level.left = 360 + 216 * k as i32 + 360 * k as i32;
            }
            out.push(Look {
                lines: [("1.".into(), 0), ("1.1.".into(), 1), ("1.1.1.".into(), 2)],
                def: dotted,
            });
            out.push(Look {
                lines: [("1)".into(), 0), ("a)".into(), 1), ("i)".into(), 2)],
                def: outline(
                    &[
                        ("decimal", "%{n})"),
                        ("lowerLetter", "%{n})"),
                        ("lowerRoman", "%{n})"),
                    ],
                    false,
                ),
            });
            out.push(Look {
                lines: [("I.".into(), 0), ("A.".into(), 1), ("1.".into(), 2)],
                def: outline(
                    &[
                        ("upperRoman", "%{n}."),
                        ("upperLetter", "%{n}."),
                        ("decimal", "%{n}."),
                        ("lowerLetter", "%{n})"),
                        ("lowerRoman", "(%{n})"),
                    ],
                    false,
                ),
            });
            let mut bullets = ListDefinition::standard(true);
            bullets.kind = ListKind::Multilevel;
            out.push(Look {
                lines: [
                    ("\u{2022}".into(), 0),
                    ("\u{25E6}".into(), 1),
                    ("\u{25AA}".into(), 2),
                ],
                def: bullets,
            });
            let mut legal = outline(&[("decimal", "%{n}")], true);
            legal.levels[0].format = "upperRoman".into();
            legal.levels[0].text = "Article %1.".into();
            legal.levels[0].hanging = 1080;
            legal.levels[1].format = "decimalZero".into();
            legal.levels[1].text = "Section %1.%2".into();
            legal.levels[1].hanging = 1080;
            legal.levels[2].format = "lowerLetter".into();
            legal.levels[2].text = "(%3)".into();
            legal.levels[2].legal = false;
            out.push(Look {
                lines: [
                    ("Article I.".into(), 0),
                    ("Section 1.01".into(), 1),
                    ("(a)".into(), 2),
                ],
                def: legal,
            });
            let mut numbers = ListDefinition::standard(false);
            numbers.kind = ListKind::Multilevel;
            for (k, level) in numbers.levels.iter_mut().enumerate() {
                level.format = "decimal".into();
                level.align = quill_core::numbering::LevelAlign::Start;
                level.text = joined(k + 1, "");
                level.legal = true;
                level.hanging = 360 + 216 * k as i32;
                level.left = 360 + 216 * k as i32 + 360 * k as i32;
            }
            out.push(Look {
                lines: [("1".into(), 0), ("1.1".into(), 1), ("1.1.1".into(), 2)],
                def: numbers,
            });
            out
        }
    }
}

/// The look of the list at the caret in this gallery, or 0.
fn current(view: &DocView, tab: Tab) -> usize {
    let Some(r) = view.doc.main.paras[view.sel.focus.para].pap.list else {
        return 0;
    };
    let Some(level) = view
        .doc
        .list_level(quill_core::numbering::ListRef { level: 0, ..r })
    else {
        return 0;
    };
    looks(tab)
        .iter()
        .position(|l| l.def.levels[0].format == level.format && l.def.levels[0].text == level.text)
        .map_or(0, |i| i + 1)
}

pub fn dialog(view: &DocView) -> (Dialog, ListDialogState) {
    let here = view.doc.main.paras[view.sel.focus.para].pap.list;
    let tab = match here {
        Some(r) if view.doc.is_bulleted(r) => Tab::Bulleted,
        _ => Tab::Numbered,
    };
    let st = ListDialogState {
        tab,
        chosen: current(view, tab),
    };
    let width = GALLERY_X * 2.0 + COLS as f32 * TILE_W + (COLS - 1) as f32 * GAP;
    let mut d = Dialog::new(Cmd::BulletsAndNumbering.title(), width, 312.0);
    d.radio("bulleted", "Bulleted", 120.0, 8.0, 1, tab == Tab::Bulleted);
    d.radio("numbered", "Numbered", 210.0, 8.0, 1, tab == Tab::Numbered);
    d.radio("outline", "Outline", 310.0, 8.0, 1, tab == Tab::Outline);
    let gallery = Rect::new(
        GALLERY_X,
        GALLERY_Y,
        width - 2.0 * GALLERY_X,
        2.0 * TILE_H + GAP,
    );
    if cfg!(target_os = "macos") {
        d.list("gallery", gallery_rows(tab), st.chosen, gallery, Some("ok"));
    } else {
        d.custom("gallery", gallery.x, gallery.y, gallery.w, gallery.h);
    }
    d.radio(
        "restart",
        Cmd::RestartNumbering.title(),
        14.0,
        240.0,
        2,
        false,
    );
    d.radio("continue", "Continue Previous List", 170.0, 240.0, 2, true);
    d.button("customize", "Customize…", 14.0, 272.0, 100.0, false);
    d.action_buttons(&[("cancel", "Cancel", 70.0, false), ("ok", "OK", 70.0, true)]);
    // Customize changes the list the caret is in.
    d.enable("customize", here.is_some());
    changed(&mut d, &st);
    (d, st)
}

/// Each native table row shows the labels the preset produces.
fn gallery_rows(tab: Tab) -> Vec<String> {
    std::iter::once("None".into())
        .chain(looks(tab).iter().map(|look| {
            look.lines
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>()
                .join("     ")
        }))
        .collect()
}

/// Restart and Continue are for numbers only.
pub fn changed(d: &mut Dialog, st: &ListDialogState) {
    let numbered = st.tab == Tab::Numbered;
    d.enable("restart", numbered);
    d.enable("continue", numbered);
}

/// A radio button changed: a new gallery shows.
pub fn tab_changed(d: &mut Dialog, st: &mut ListDialogState, id: &str) {
    if id == "gallery" {
        if let Some(row) = d.list_selected("gallery") {
            st.chosen = row;
        }
        return;
    }
    st.tab = match id {
        "bulleted" => Tab::Bulleted,
        "outline" => Tab::Outline,
        "numbered" => Tab::Numbered,
        _ => return,
    };
    st.chosen = st.chosen.min(looks(st.tab).len());
    d.set_rows("gallery", gallery_rows(st.tab), st.chosen);
    changed(d, st);
}

/// The tile at (`x`, `y`) in the gallery, from its top left.
fn tile_at(x: f32, y: f32) -> Option<usize> {
    let col = (x / (TILE_W + GAP)) as usize;
    let row = (y / (TILE_H + GAP)) as usize;
    let inside =
        x - col as f32 * (TILE_W + GAP) <= TILE_W && y - row as f32 * (TILE_H + GAP) <= TILE_H;
    (col < COLS && row < 2 && inside).then_some(row * COLS + col)
}

/// A click in the gallery chooses a look.
pub fn clicked(st: &mut ListDialogState, x: f32, y: f32) {
    if let Some(i) = tile_at(x, y)
        && i <= looks(st.tab).len()
    {
        st.chosen = i;
    }
}

/// Draw the gallery: None, then each look as three lines of a list.
pub fn draw(st: &ListDialogState, id: &str, r: Rect, c: &mut Canvas, label: &mut Label) {
    if id != "gallery" {
        return;
    }
    let font = quill_layout::fonts::UI_FONT;
    let all = looks(st.tab);
    for i in 0..=all.len().min(2 * COLS - 1) {
        let (row, col) = (i / COLS, i % COLS);
        let t = Rect::new(
            r.x + col as f32 * (TILE_W + GAP),
            r.y + row as f32 * (TILE_H + GAP),
            TILE_W,
            TILE_H,
        );
        let chosen = i == st.chosen;
        crate::canvas::round_rect(
            c,
            t.inset(-if chosen { 3.0 } else { 0.5 }),
            7.0,
            if chosen { 0x007AFF } else { 0xC8C8C8 },
        );
        crate::canvas::round_rect(c, t, 6.0, color::WHITE);
        if i == 0 {
            let w = label.width(font, 14.0, false, "None");
            label.draw(
                c,
                LabelFont::new(font, 14.0, false),
                t.x + (t.w - w) / 2.0,
                t.y + t.h / 2.0 + 5.0,
                "None",
                0x6E6E73,
            );
            continue;
        }
        let look = &all[i - 1];
        for (k, (text, nest)) in look.lines.iter().enumerate() {
            let y = t.y + 26.0 + k as f32 * 24.0;
            let x = t.x + 10.0 + *nest as f32 * 10.0;
            let w = label.draw(
                c,
                LabelFont::new(font, 11.0, false),
                x,
                y,
                text,
                color::BLACK,
            );
            let bar = Rect::new(
                x + w.max(16.0) + 6.0,
                y - 5.0,
                (t.right() - 10.0 - (x + w.max(16.0) + 6.0)).max(8.0),
                4.0,
            );
            crate::canvas::round_rect(c, bar, 2.0, 0xD0D0D0);
        }
    }
}

/// Numbering the paragraph style editor can stage before saving the style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleList {
    Clear,
    Existing(quill_core::numbering::ListRef),
    Preset(Tab, usize, u8),
}

impl StyleList {
    pub fn definition(self) -> Option<ListDefinition> {
        match self {
            Self::Preset(tab, index, _) => looks(tab).into_iter().nth(index).map(|look| look.def),
            _ => None,
        }
    }
}

pub fn style_picker(
    view: &DocView,
    current: Option<quill_core::numbering::ListRef>,
    pending: Option<StyleList>,
) -> (Dialog, Vec<Option<StyleList>>) {
    let mut choices = vec![None, Some(StyleList::Clear)];
    let mut names = vec!["Keep Current Numbering".into(), "None".into()];
    for style in &view.doc.styles.styles {
        if let Some(list) = style.pap.list.filter(|r| view.doc.list_level(*r).is_some()) {
            names.push(format!("Use {} numbering", style.display_name()));
            choices.push(Some(StyleList::Existing(list)));
        }
    }
    for (tab, name) in [
        (Tab::Bulleted, "Bullets"),
        (Tab::Numbered, "Numbers"),
        (Tab::Outline, "Outline"),
    ] {
        for (index, row) in gallery_rows(tab).into_iter().skip(1).enumerate() {
            names.push(format!("{name}   {row}"));
            choices.push(Some(StyleList::Preset(tab, index, 0)));
        }
    }
    let level = match pending {
        Some(StyleList::Existing(list)) => list.level,
        Some(StyleList::Preset(_, _, level)) => level,
        _ => current.map_or(0, |list| list.level),
    };
    let selected = choices
        .iter()
        .position(|choice| match (*choice, pending) {
            (Some(StyleList::Preset(a, i, _)), Some(StyleList::Preset(b, j, _))) => {
                a == b && i == j
            }
            (Some(StyleList::Existing(a)), Some(StyleList::Existing(b))) => a.list == b.list,
            (a, b) => a == b,
        })
        .unwrap_or(0);

    let mut d = Dialog::new("Paragraph Style Numbering", 425.0, 136.0);
    d.text("List:", 14.0, 17.0);
    d.popup_owned("list_style", names, selected, 74.0, 14.0, 337.0);
    d.text("Level:", 14.0, 48.0);
    let levels = (1..=LEVELS).map(|level| level.to_string()).collect();
    d.popup_owned("level", levels, level as usize, 74.0, 45.0, 88.0);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    style_picker_changed(&mut d, &choices, "");
    (d, choices)
}

pub fn style_picker_changed(d: &mut Dialog, choices: &[Option<StyleList>], id: &str) {
    let choice = choices.get(d.selected("list_style")).copied().flatten();
    let level = match choice {
        Some(StyleList::Existing(list)) => Some(list.level),
        Some(StyleList::Preset(Tab::Outline, _, _)) => Some(0),
        _ => None,
    };
    d.enable("level", level.is_some());
    if id == "list_style"
        && let Some(level) = level
    {
        d.set_selected("level", level as usize);
    }
}

pub fn read_style_picker(d: &Dialog, choices: &[Option<StyleList>]) -> Option<StyleList> {
    let level = d.selected("level").min(LEVELS - 1) as u8;
    match choices.get(d.selected("list_style")).copied().flatten()? {
        StyleList::Existing(list) => Some(StyleList::Existing(quill_core::numbering::ListRef {
            level,
            ..list
        })),
        StyleList::Preset(tab, index, _) => Some(StyleList::Preset(
            tab,
            index,
            if tab == Tab::Outline { level } else { 0 },
        )),
        StyleList::Clear => Some(StyleList::Clear),
    }
}

/// What OK does with the dialog as it stands.
pub fn read(d: &Dialog, st: &ListDialogState) -> ListChoice {
    let def = d
        .list_selected("gallery")
        .unwrap_or(st.chosen)
        .checked_sub(1)
        .and_then(|i| looks(st.tab).into_iter().nth(i))
        .map(|l| l.def);
    ListChoice {
        def,
        whole: st.tab == Tab::Outline,
        restart: st.tab == Tab::Numbered && d.is_on("restart"),
    }
}

// ----- Customize -----

/// The number styles Customize offers, as Word names them (17.18.59).
const STYLES: [(&str, &str); 11] = [
    ("1, 2, 3, …", "decimal"),
    ("01, 02, 03, …", "decimalZero"),
    ("I, II, III, …", "upperRoman"),
    ("i, ii, iii, …", "lowerRoman"),
    ("A, B, C, …", "upperLetter"),
    ("a, b, c, …", "lowerLetter"),
    ("1st, 2nd, 3rd, …", "ordinal"),
    ("One, Two, Three, …", "cardinalText"),
    ("First, Second, Third, …", "ordinalText"),
    ("Bullet", "bullet"),
    ("(none)", "none"),
];

/// Customize: the list being changed, a working copy of its definition,
/// and the level showing.
#[derive(Clone, Debug)]
pub struct CustomizeState {
    pub list: u32,
    /// The paragraph it was opened from, where This Point Forward starts.
    pub para: usize,
    pub def: ListDefinition,
    pub level: usize,
    pub fonts: Vec<String>,
    /// The number style popup's formats: Word's, then the level's own when
    /// it is none of those, so it saves back unchanged.
    formats: Vec<String>,
    /// The paragraph styles Link to Style offers, after (none).
    styles: Vec<quill_core::props::StyleId>,
}

/// Customize for the list at the caret, or None when the caret is in none.
pub fn customize(view: &DocView) -> Option<(Dialog, CustomizeState)> {
    let para = view.sel.focus.para;
    let r = view.doc.main.paras[para].pap.list?;
    let (_, def) = view.doc.styles.numbering.list(r.list)?;
    let styles: Vec<quill_core::props::StyleId> =
        (0..view.doc.styles.styles.len() as quill_core::props::StyleId).collect();
    let mut st = CustomizeState {
        list: r.list,
        para,
        def: def.clone(),
        level: r.level as usize,
        fonts: view.doc.fonts.clone(),
        formats: Vec::new(),
        styles,
    };
    let title = if def.kind == ListKind::SingleLevel {
        "Customize List"
    } else {
        "Customize Outline Numbered List"
    };
    let mut d = Dialog::new(title, 600.0, 470.0);
    d.text("Level", 18.0, 8.0);
    d.list(
        "levels",
        (1..=LEVELS).map(|n| n.to_string()).collect(),
        st.level,
        Rect::new(14.0, 26.0, 48.0, 200.0),
        None,
    );
    let x = 76.0;
    d.text("Number format:", x, 11.0);
    d.field("text", "", 200.0, 8.0, 150.0);
    let mut insert = vec!["Insert Level Number".to_string()];
    insert.extend((1..=LEVELS).map(|n| format!("Level {n}")));
    d.popup_owned("include", insert, 0, 360.0, 8.0, 160.0);
    d.note(
        "text_note",
        "%1 to %9 stand for each level's number.",
        200.0,
        32.0,
        320.0,
    );
    d.text("Number style:", x, 55.0);
    d.popup("style", &[""], 0, 200.0, 52.0, 190.0);
    d.button("label_font", "Font\u{2026}", 400.0, 52.0, 76.0, false);
    d.text("Start at:", x, 85.0);
    d.field("start", "", 200.0, 82.0, 60.0);
    d.text("Restart after:", 280.0, 85.0);
    let mut restart = vec!["Any Higher Level".to_string()];
    restart.extend((1..LEVELS).map(|n| format!("Level {n}")));
    restart.push("Never".into());
    d.popup_owned("restart", restart, 0, 370.0, 82.0, 150.0);
    d.check("legal", "Legal Style Numbering", 200.0, 110.0, false);
    d.group("Position", x, 136.0, 510.0, 96.0);
    d.text("Number:", x + 12.0, 157.0);
    d.popup(
        "align",
        &["Left", "Centered", "Right"],
        0,
        200.0,
        154.0,
        100.0,
    );
    d.text("Aligned at:", 312.0, 157.0);
    d.field("at", "", 390.0, 154.0, 80.0);
    d.text("Text indent at:", x + 12.0, 183.0);
    d.field("indent", "", 200.0, 180.0, 80.0);
    d.text("Follow with:", x + 12.0, 209.0);
    d.popup(
        "suffix",
        &["Tab", "Space", "Nothing"],
        0,
        200.0,
        206.0,
        100.0,
    );
    d.check("tab_on", "Tab stop at:", 312.0, 209.0, false);
    d.field("tab", "", 410.0, 206.0, 80.0);
    d.text("Link to style:", x, 249.0);
    let mut names = vec!["(none)".to_string()];
    names.extend(
        st.styles
            .iter()
            .map(|&id| view.doc.styles.get(id).name.clone()),
    );
    d.popup_owned("style_link", names, 0, 200.0, 246.0, 200.0);
    d.text("Apply to:", x, 275.0);
    d.popup(
        "apply",
        &["Whole List", "This Point Forward"],
        0,
        200.0,
        272.0,
        200.0,
    );
    if cfg!(target_os = "macos") {
        d.group("Preview", x, 300.0, 510.0, 120.0);
        for (row, id) in PREVIEW_ROWS.into_iter().enumerate() {
            d.note(id, "", x + 14.0, 320.0 + row as f32 * 16.0, 480.0);
        }
    } else {
        d.custom("preview", x, 300.0, 510.0, 120.0);
    }
    d.action_buttons(&[("cancel", "Cancel", 70.0, false), ("ok", "OK", 70.0, true)]);
    load(&mut d, &mut st);
    refresh_customize_preview(&mut d, &st);
    Some((d, st))
}

/// Show level `st.level` of the working definition.
fn load(d: &mut Dialog, st: &mut CustomizeState) {
    use quill_core::numbering::{LevelAlign, LevelSuffix};
    let l = st.def.levels[st.level].clone();
    d.set_field("text", &l.text);
    st.formats = STYLES.iter().map(|(_, f)| f.to_string()).collect();
    let mut names: Vec<String> = STYLES.iter().map(|(n, _)| n.to_string()).collect();
    let at = match st.formats.iter().position(|f| *f == l.format) {
        Some(i) => i,
        None => {
            st.formats.push(l.format.clone());
            names.push(l.format.clone());
            st.formats.len() - 1
        }
    };
    d.set_options("style", names, at);
    d.set_field("start", &l.start.to_string());
    d.set_selected(
        "restart",
        match l.restart {
            None => 0,
            Some(0) => LEVELS,
            Some(n) => (n as usize).min(LEVELS - 1),
        },
    );
    d.set_on("legal", l.legal);
    d.set_selected(
        "align",
        match l.align {
            LevelAlign::Start => 0,
            LevelAlign::Center => 1,
            LevelAlign::End => 2,
        },
    );
    d.set_field("at", &crate::dialog::units::length(l.left - l.hanging));
    d.set_field("indent", &crate::dialog::units::length(l.left));
    d.set_selected(
        "suffix",
        match l.suffix {
            LevelSuffix::Tab => 0,
            LevelSuffix::Space => 1,
            LevelSuffix::Nothing => 2,
        },
    );
    d.set_on("tab_on", l.tab.is_some());
    d.set_field(
        "tab",
        &crate::dialog::units::length(l.tab.unwrap_or(l.left)),
    );
    let link = l
        .style
        .and_then(|s| st.styles.iter().position(|&id| id == s))
        .map_or(0, |i| i + 1);
    d.set_selected("style_link", link);
    // A level can only restart after a level above it.
    d.enable("restart", st.level > 0);
    d.enable("tab", l.tab.is_some() && l.suffix == LevelSuffix::Tab);
    d.enable("tab_on", l.suffix == LevelSuffix::Tab);
}

/// Take what the controls say into level `st.level`, each value only when
/// it differs from what was shown, as every Quill dialog reads them.
fn store(d: &Dialog, st: &mut CustomizeState) {
    use crate::dialog::units::parse_length_from;
    use quill_core::numbering::{LevelAlign, LevelSuffix, MAX_LEVEL_TEXT};
    let l = &mut st.def.levels[st.level];
    l.text = d.field_text("text").chars().take(MAX_LEVEL_TEXT).collect();
    if let Some(f) = st.formats.get(d.selected("style")) {
        l.format = f.clone();
    }
    if let Ok(n) = d.field_text("start").trim().parse::<i32>() {
        l.start = n.clamp(0, 32_767);
    }
    if st.level > 0 {
        l.restart = match d.selected("restart") {
            0 => None,
            n if n >= LEVELS => Some(0),
            n => Some(n as u8),
        };
    }
    l.legal = d.is_on("legal");
    l.align = match d.selected("align") {
        1 => LevelAlign::Center,
        2 => LevelAlign::End,
        _ => LevelAlign::Start,
    };
    let left = parse_length_from(&d.field_text("indent"), l.left).unwrap_or(l.left);
    let at =
        parse_length_from(&d.field_text("at"), l.left - l.hanging).unwrap_or(l.left - l.hanging);
    l.left = left;
    l.hanging = left - at;
    l.suffix = match d.selected("suffix") {
        1 => LevelSuffix::Space,
        2 => LevelSuffix::Nothing,
        _ => LevelSuffix::Tab,
    };
    l.tab = if d.is_on("tab_on") && l.suffix == LevelSuffix::Tab {
        let old = l.tab.unwrap_or(l.left);
        parse_length_from(&d.field_text("tab"), old).or(Some(old))
    } else {
        None
    };
    l.style = d
        .selected("style_link")
        .checked_sub(1)
        .and_then(|i| st.styles.get(i).copied());
}

/// A control changed: another level shows, a level number goes into the
/// text, or the working definition takes the change.
pub fn customize_changed(d: &mut Dialog, st: &mut CustomizeState, id: &str) {
    match id {
        "levels" => {
            store(d, st);
            st.level = d.list_selected("levels").unwrap_or(0).min(LEVELS - 1);
            load(d, st);
        }
        "include" => {
            let n = d.selected("include");
            if n > 0 {
                d.insert_in_field("text", &format!("%{n}"));
                d.set_selected("include", 0);
            }
            store(d, st);
        }
        _ => {
            store(d, st);
            // Choosing a bullet style shows a bullet, and a number style
            // after a bullet shows a number.
            let l = &mut st.def.levels[st.level];
            if id == "style" {
                if l.format == "bullet" && l.text.contains('%') {
                    l.text = "\u{2022}".into();
                    d.set_field("text", &l.text);
                } else if l.format != "bullet" && !l.text.contains('%') {
                    l.text = format!("%{}.", st.level + 1);
                    d.set_field("text", &l.text);
                }
            }
            let tab = l.suffix == quill_core::numbering::LevelSuffix::Tab;
            d.enable("tab_on", tab);
            d.enable("tab", tab && d.is_on("tab_on"));
        }
    }
    refresh_customize_preview(d, st);
}

/// Show the label's direct formatting over the paragraph's character defaults.
pub fn label_font_view(st: &CustomizeState, mut base: quill_core::CharProps) -> DocView {
    use quill_core::character_styles::CharacterFormat;

    let format = st.def.levels[st.level].chp;
    CharacterFormat::copy_fields(&mut base, format.props, format.mask);
    let mut doc = quill_core::Document::new();
    doc.fonts = st.fonts.clone();
    doc.styles.styles[0].chp = base;
    doc.main.paras[0].mark_chp = base;
    DocView::new(doc, "List label font".into())
}

/// OK: the definition, and the paragraph This Point Forward starts at.
pub fn read_customize(d: &Dialog, st: &mut CustomizeState) -> (ListDefinition, Option<usize>) {
    store(d, st);
    let from = (d.selected("apply") == 1).then_some(st.para);
    (st.def.clone(), from)
}

const PREVIEW_ROWS: [&str; 6] = [
    "preview_1",
    "preview_2",
    "preview_3",
    "preview_4",
    "preview_5",
    "preview_6",
];

fn preview_labels(
    st: &CustomizeState,
) -> impl Iterator<Item = (usize, Option<quill_core::numbering::ListLabel>)> {
    use quill_core::numbering::{ListRef, Numbering, labels};
    let mut numbering = Numbering::default();
    let list = numbering
        .add_with_definition(st.def.clone())
        .expect("an empty numbering has room");
    let mut sample: Vec<usize> = (0..=st.level).collect();
    sample.push(st.level);
    sample.push(0);
    if st.level > 0 {
        sample.push(st.level);
    }
    let paras: Vec<quill_core::Paragraph> = sample
        .iter()
        .map(|&level| {
            let mut p = quill_core::Paragraph::new(Default::default(), Default::default());
            p.pap.list = Some(ListRef {
                list,
                level: level as u8,
            });
            p
        })
        .collect();
    let labels = labels(&numbering, &paras);
    sample.into_iter().zip(labels)
}

pub fn refresh_customize_preview(d: &mut Dialog, st: &CustomizeState) {
    if d.item(PREVIEW_ROWS[0]).is_none() {
        return;
    }
    let mut labels = preview_labels(st);
    for id in PREVIEW_ROWS {
        if let Some((level, label)) = labels.next() {
            let prefix = label.map_or(String::new(), |l| l.text);
            d.set_label(id, &format!("{}{prefix}  List item", "    ".repeat(level)));
        } else {
            d.set_label(id, "");
        }
    }
}

/// The preview: a few items of the list as it now numbers, the level
/// being changed in blue, each at its level's indent.
pub fn draw_customize(st: &CustomizeState, id: &str, r: Rect, c: &mut Canvas, label: &mut Label) {
    if id != "preview" {
        return;
    }
    c.fill(r, color::WHITE);
    crate::canvas::round_rect(c, r.inset(-0.5), 6.0, 0xC8C8C8);
    crate::canvas::round_rect(c, r, 6.0, color::WHITE);
    let font = quill_layout::fonts::UI_FONT;
    // About 0.6 of the page's width across the preview.
    let scale = r.w / (6.5 * 1440.0);
    let clip = c.set_clip(r);
    for (k, (level, l)) in preview_labels(st).enumerate() {
        let y = r.y + 20.0 + k as f32 * 18.0;
        if y > r.bottom() - 4.0 {
            break;
        }
        let def = &st.def.levels[level];
        let x = r.x + 10.0 + (def.left - def.hanging).max(0) as f32 * scale;
        let ink = if level == st.level {
            0x007AFF
        } else {
            color::BLACK
        };
        let mut label_font = LabelFont::new(font, 11.0, false);
        let mut ink = ink;
        if let Some(l) = &l {
            let mask = def.chp.mask;
            if mask & 1 != 0 {
                label_font.family = st
                    .fonts
                    .get(l.chp.font as usize)
                    .map_or(font, String::as_str);
            }
            if mask & (1 << 1) != 0 {
                label_font.size = (f32::from(l.chp.size) / 2.0).clamp(6.0, 16.0);
            }
            if mask & (1 << 11) != 0 {
                ink = l.chp.color.0;
            }
            label_font.bold = l.chp.bold;
            label_font.italic = l.chp.italic;
        }
        let text = l.as_ref().map_or("", |l| l.text.as_str());
        let w = label.draw(c, label_font, x, y, text, ink);
        let text_x = (r.x + 10.0 + def.left as f32 * scale).max(x + w + 6.0);
        let bar = Rect::new(text_x, y - 5.0, (r.right() - 10.0 - text_x).max(8.0), 4.0);
        crate::canvas::round_rect(c, bar, 2.0, 0xD0D0D0);
    }
    c.restore_clip(clip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn list_window_and_customize_use_native_controls() {
        use crate::commands::Cmd;
        use crate::docview::Clipboard;

        let mut view = DocView::new(quill_core::text::from_plain_text("Item"), "L".into());
        view.exec(Cmd::NumberedList, false, &mut Clipboard::without_system());
        let (mut gallery, mut state) = dialog(&view);
        assert!(crate::mac_dialog::supported(&gallery));
        gallery.select_row("gallery", 2);
        tab_changed(&mut gallery, &mut state, "gallery");
        assert_eq!(state.chosen, 2);
        assert_eq!(
            read(&gallery, &state).def,
            Some(looks(Tab::Numbered).remove(1).def)
        );
        tab_changed(&mut gallery, &mut state, "outline");
        assert_eq!(state.tab, Tab::Outline);
        assert!(read(&gallery, &state).whole);

        let (mut editor, mut state) = customize(&view).unwrap();
        assert!(crate::mac_dialog::supported(&editor));
        editor.set_field("start", "8");
        customize_changed(&mut editor, &mut state, "start");
        assert!(editor.item("preview_1").unwrap().label.starts_with("8."));
    }

    #[test]
    fn every_look_numbers_as_its_tile_shows() {
        use quill_core::numbering::{ListRef, labels};
        for tab in [Tab::Bulleted, Tab::Numbered, Tab::Outline] {
            for look in looks(tab) {
                let mut doc = quill_core::text::from_plain_text("a\nb\nc");
                let list = doc
                    .styles
                    .numbering
                    .add_with_definition(look.def.clone())
                    .unwrap();
                for (p, (_, nest)) in doc.main.paras.iter_mut().zip(&look.lines) {
                    p.pap.list = Some(ListRef {
                        list,
                        level: *nest as u8,
                    });
                }
                let got: Vec<String> = labels(&doc.styles.numbering, &doc.main.paras)
                    .into_iter()
                    .map(|l| l.map(|l| l.text).unwrap_or_default())
                    .collect();
                let want: Vec<String> = look.lines.iter().map(|(t, _)| t.clone()).collect();
                // A flat look's tile counts 1, 2, 3; an outline's goes a level
                // deeper each line.
                assert_eq!(got, want, "{tab:?}");
            }
        }
    }

    #[test]
    fn clicks_choose_tiles_and_none() {
        let mut st = ListDialogState {
            tab: Tab::Numbered,
            chosen: 0,
        };
        clicked(&mut st, TILE_W + GAP + 5.0, 5.0);
        assert_eq!(st.chosen, 1);
        clicked(&mut st, 5.0, TILE_H + GAP + 5.0);
        assert_eq!(st.chosen, COLS);
        clicked(&mut st, 5.0, 5.0);
        assert_eq!(st.chosen, 0);
    }

    #[test]
    fn customize_changes_only_what_was_changed() {
        use crate::commands::Cmd;
        use crate::docview::Clipboard;
        use quill_core::{Position, Selection};
        let mut clip = Clipboard::without_system();
        let mut v = DocView::new(
            quill_core::text::from_plain_text("One\nTwo\nThree"),
            "L".into(),
        );
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        v.set_selection(Selection::caret(Position::new(1, 0)));
        v.exec(Cmd::Tab, false, &mut clip);
        let before = v.doc.styles.numbering.definitions[0].clone();
        let (mut d, mut st) = customize(&v).unwrap();
        assert_eq!(st.level, 1);
        assert_eq!(d.field_text("text"), "%2.");
        d.set_field("text", "(%1.%2)");
        customize_changed(&mut d, &mut st, "text");
        d.set_selected("style", 0);
        customize_changed(&mut d, &mut st, "style");
        d.set_field("start", "3");
        customize_changed(&mut d, &mut st, "start");
        // Another level and back keeps the change.
        d.select_row("levels", 0);
        customize_changed(&mut d, &mut st, "levels");
        d.select_row("levels", 1);
        customize_changed(&mut d, &mut st, "levels");
        assert_eq!(d.field_text("text"), "(%1.%2)");
        let (def, from) = read_customize(&d, &mut st);
        assert_eq!(from, None);
        // Only level 2's text, style and start changed; the indents read
        // back from rounded text did not move.
        let mut want = before.clone();
        want.levels[1].text = "(%1.%2)".into();
        want.levels[1].format = "decimal".into();
        want.levels[1].start = 3;
        assert_eq!(def, want);
        let list = st.list;
        v.set_list_definition_here(list, def, from);
        let shown: Vec<String> =
            quill_core::numbering::labels(&v.doc.styles.numbering, &v.doc.main.paras)
                .into_iter()
                .map(|l| l.map(|l| l.text).unwrap_or_default())
                .collect();
        assert_eq!(shown, ["1.", "(1.3)", "2."]);
    }
}
