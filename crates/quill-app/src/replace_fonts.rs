//! Edit > Missing Fonts > Replace Missing Fonts…: one row for each font the document uses
//! that is not installed, with an installed font to use from now on.

use crate::build_info::{APP_NAME, app_text};
use crate::commands::Cmd;
use crate::dialog::Dialog;
use crate::docview::DocView;
use quill_layout::FontFamilyInfo;

/// What the person chose in the missing fonts warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontChoice {
    /// Choose replacements for the missing fonts.
    Replace,
    /// Keep the missing font names and show stand-ins.
    Keep,
    /// The third button: OK when opening a file, Cancel when pasting.
    Other,
}

/// The one warning about missing fonts, for opening a file and for pasting,
/// so the two always look and behave alike. `other` labels the third button.
pub fn ask_missing_fonts(text: String, other: &str) -> FontChoice {
    let answer = crate::app::message_box(
        rfd::MessageLevel::Warning,
        APP_NAME,
        text,
        rfd::MessageButtons::YesNoCancelCustom(
            "Replace Fonts…".into(),
            "Keep Fonts".into(),
            other.into(),
        ),
    );
    match answer {
        rfd::MessageDialogResult::Custom(label) if label == "Replace Fonts…" => {
            FontChoice::Replace
        }
        rfd::MessageDialogResult::Custom(label) if label == "Keep Fonts" => FontChoice::Keep,
        _ => FontChoice::Other,
    }
}

/// Pasting text set in the Mac's private system fonts keeps them, so the
/// paste is faithful, but other systems do not have them. False cancels.
pub fn confirm_private_paste(names: &[String]) -> bool {
    let shown = names
        .iter()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    crate::app::ask(
        "The pasted text uses private system fonts.",
        &format!(
            "{shown}\n\nThese fonts belong to this Mac. They will not be available on other platforms, where the text will show in another font."
        ),
        "Paste",
    )
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_PASTE_CHOICE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Some(false) keeps the missing names, Some(true) pastes with them and then
/// opens Replace Missing Fonts so each can be replaced, None cancels. The
/// document has not changed when this is shown.
pub fn confirm_paste(missing: &[String], replacement: &str) -> Option<bool> {
    #[cfg(test)]
    if let Some(choice) = TEST_PASTE_CHOICE.take() {
        return Some(choice);
    }
    let mut names = missing
        .iter()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if missing.len() > 10 {
        names.push_str(&format!("\n{} more missing fonts.", missing.len() - 10));
    }
    let text = format!(
        "Some fonts in the pasted text are unavailable.\n\n{names}\n\nKeep Fonts preserves their names and displays substitute fonts. Replace Fonts... pastes the text, then lets you choose a replacement for each missing font (the font at the insertion point is {replacement})."
    );
    match ask_missing_fonts(text, "Cancel") {
        FontChoice::Replace => Some(true),
        FontChoice::Keep => Some(false),
        FontChoice::Other => None,
    }
}

const ROW_IDS: [&str; 10] = [
    "font0", "font1", "font2", "font3", "font4", "font5", "font6", "font7", "font8", "font9",
];
/// The Get button beside a row whose free stand-in is not installed.
const LINK_IDS: [&str; 10] = [
    "get0", "get1", "get2", "get3", "get4", "get5", "get6", "get7", "get8", "get9",
];
const ROW: f32 = 26.0;

/// Free fonts made with the same widths as fonts documents often name, so
/// lines break where they did. Each is on Google Fonts. The layout already
/// prefers them when they are installed (see `aliases` in quill-layout).
const FREE_STAND_INS: [(&str, &str); 6] = [
    ("calibri", "Carlito"),
    ("cambria", "Caladea"),
    ("arial", "Arimo"),
    ("times new roman", "Tinos"),
    ("courier new", "Cousine"),
    ("georgia", "Gelasio"),
];

/// The only website font links go to.
const FONT_SITE: &str = "fonts.google.com";

/// The free stand-in with the same widths as `font`, if there is one.
pub fn free_stand_in(font: &str) -> Option<&'static str> {
    FREE_STAND_INS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(font))
        .map(|&(_, free)| free)
}

fn font_page(free: &str) -> String {
    format!("https://{FONT_SITE}/specimen/{free}")
}

/// The fonts a page of the dialog is for, and what comes after it.
#[derive(Clone, Debug)]
pub struct ReplaceState {
    names: Vec<String>,
    /// The free stand-in each row's Get button is for.
    links: Vec<Option<&'static str>>,
    /// Each font still to come and the one shown in its place.
    rest: Vec<(String, String)>,
    families: Vec<FontFamilyInfo>,
}

impl ReplaceState {
    /// The next page, once this one is done.
    pub fn next_page(&self) -> Option<(Dialog, ReplaceState)> {
        (!self.rest.is_empty()).then(|| dialog(&self.rest, &self.families))
    }
}

fn more_line(more: usize) -> String {
    match more {
        1 => "1 more missing font after these.".to_string(),
        n => format!("{n} more missing fonts after these."),
    }
}

/// The dialog's first page for `missing`, each a font and the one shown in
/// its place. A page holds ten; the rest follow it, one page at a time.
pub fn dialog(missing: &[(String, String)], families: &[FontFamilyInfo]) -> (Dialog, ReplaceState) {
    let rows = missing.len().min(ROW_IDS.len());
    let more = missing.len() - rows;
    // A row gets a Get button when a free font with the same widths exists
    // and is not installed.
    let installed = |name: &str| families.iter().any(|f| f.name.eq_ignore_ascii_case(name));
    let links: Vec<Option<&'static str>> = missing
        .iter()
        .take(rows)
        .map(|(font, _)| free_stand_in(font).filter(|free| !installed(free)))
        .collect();
    let any_link = links.iter().any(Option::is_some);
    let width = if any_link { 560.0 } else { 440.0 };
    let height = 92.0 + rows as f32 * ROW + if more > 0 { 20.0 } else { 0.0 };
    let mut d = Dialog::new(Cmd::ReplaceFonts.title(), width, height);
    d.text_in(
        "Use these installed fonts in place of the missing ones:",
        12.0,
        12.0,
        width - 24.0,
    );
    let mut names = Vec::new();
    for (row, (font, shown)) in missing.iter().take(rows).enumerate() {
        let y = 38.0 + row as f32 * ROW;
        let sel = families
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(shown))
            .unwrap_or(0);
        d.text(font, 12.0, y + 3.0);
        d.font_popup(ROW_IDS[row], families, sel, 210.0, y, 218.0);
        if let Some(free) = links[row] {
            d.button(
                LINK_IDS[row],
                &format!("Get {free}"),
                436.0,
                y,
                112.0,
                false,
            );
        }
        names.push(font.clone());
    }
    if more > 0 {
        d.text(&more_line(more), 12.0, 44.0 + rows as f32 * ROW);
    }
    d.button("locate", "Locate Font…", 12.0, height - 32.0, 120.0, false);
    let label = if more > 0 {
        "Replace and Next"
    } else {
        "Replace"
    };
    d.action_buttons(&[
        ("cancel", "Cancel", 68.0, false),
        ("ok", label, 118.0, true),
    ]);
    let st = ReplaceState {
        names,
        links,
        rest: missing[rows..].to_vec(),
        families: families.to_vec(),
    };
    (d, st)
}

/// Whether `id` is a row's Get button.
pub fn is_link(id: &str) -> bool {
    LINK_IDS.contains(&id)
}

/// The Get button `id` was pressed: say that the link leaves Quill for
/// another website, unless the person said not to, and open the font's page.
pub fn follow_link(st: &ReplaceState, id: &str) {
    let Some(free) = LINK_IDS
        .iter()
        .position(|l| *l == id)
        .and_then(|row| st.links.get(row).copied().flatten())
    else {
        return;
    };
    use crate::settings::Warning;
    if crate::settings::shows(Warning::FontLink) {
        let (go, ticked) = crate::alerts::confirm_once(
            &format!("This will take you to a third-party website ({FONT_SITE})."),
            &format!(
                "{free} is a free font with the same widths. Install it, then choose it \
                 here. {APP_NAME} does not download fonts itself."
            ),
            "OK",
        );
        if ticked {
            crate::settings::suppress(Warning::FontLink);
        }
        if !go {
            return;
        }
    }
    if !crate::docview::follow(&font_page(free)) {
        crate::app::warn(
            app_text!("", " couldn't open the link."),
            &format!("The page is {}.", font_page(free)),
        );
    }
}

/// Replace each font on this page with the one chosen for it.
pub fn apply(st: &ReplaceState, d: &Dialog, view: &mut DocView) -> bool {
    let pairs: Vec<(String, String)> = st
        .names
        .iter()
        .zip(ROW_IDS)
        .map(|(font, id)| (font.clone(), d.selected_text(id)))
        .collect();
    view.replace_fonts(&pairs);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::{CharProps, Document};

    #[test]
    fn missing_fonts_come_ten_to_a_page() {
        let missing: Vec<(String, String)> = (0..23)
            .map(|i| (format!("Gone {i}"), "Times".to_string()))
            .collect();
        let (d, st) = dialog(&missing, &[]);
        assert_eq!(st.names.len(), 10);
        assert!(d.item_rect("font9").is_some());
        let (d, st) = st.next_page().unwrap();
        assert_eq!(st.names[0], "Gone 10");
        assert_eq!(st.rest.len(), 3);
        assert!(d.item_rect("font9").is_some());
        let (_, st) = st.next_page().unwrap();
        assert_eq!(st.names.len(), 3);
        assert!(st.next_page().is_none());
        assert_eq!(more_line(1), "1 more missing font after these.");
        assert_eq!(more_line(13), "13 more missing fonts after these.");
    }

    #[test]
    fn a_free_stand_in_gets_a_link_only_when_it_is_not_installed() {
        let family = |name: &str| FontFamilyInfo {
            name: name.into(),
            draws_name: true,
            faces: Vec::new(),
        };
        let missing = [
            ("Calibri".to_string(), "Helvetica".to_string()),
            ("Cambria".to_string(), "Caladea".to_string()),
            ("Nosuch Sans".to_string(), "Helvetica".to_string()),
        ];
        let (d, st) = dialog(&missing, &[family("Helvetica"), family("Caladea")]);
        assert_eq!(st.links, [Some("Carlito"), None, None]);
        assert_eq!(d.item_label("get0"), "Get Carlito");
        assert!(d.item_rect("get1").is_none() && d.item_rect("get2").is_none());
        assert!(d.item_rect("locate").is_some());
        assert_eq!(d.selected_text("font1"), "Caladea");
        for item in &d.items {
            assert!(item.rect.right() <= d.width, "{} is too wide", item.id);
        }
        assert_eq!(
            font_page("Carlito"),
            "https://fonts.google.com/specimen/Carlito"
        );
        let (d, _) = dialog(&missing[2..], &[family("Helvetica")]);
        assert_eq!(d.width, 440.0, "no link, no extra width");
    }

    #[test]
    fn a_replaced_font_changes_the_text_and_undoes() {
        let mut doc = Document::new();
        let gone = doc.font_id("Nosuch Sans");
        let chp = CharProps {
            font: gone,
            ..doc.styles.get(0).chp
        };
        doc.main.paras[0].insert(0, "Hello", chp);
        let mut view = crate::docview::DocView::new(doc, String::new());
        let name = |v: &crate::docview::DocView| {
            let font = v.doc.main.paras[0].runs[0].chp.font;
            v.doc.font_name(font).to_string()
        };
        view.replace_fonts(&[("nosuch sans".into(), "Georgia".into())]);
        assert_eq!(name(&view), "Georgia");
        assert!(view.doc.is_modified());
        let mut clip = crate::docview::Clipboard::new();
        view.exec(crate::commands::Cmd::Undo, false, &mut clip);
        assert_eq!(name(&view), "Nosuch Sans");
    }
}
