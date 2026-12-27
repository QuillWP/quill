//! Tools > Renumber, Format > Change Case, and Window > Show Clipboard. Layouts from the original.

use quill_base::commands::Cmd;
use quill_core::tools::{Case, Numbers, Renumber};
use quill_widgets::dialog::{Dialog, wrap};

// ----- Change Case -----

const CASES: [(&str, &str, Case); 5] = [
    ("upper", "UPPERCASE", Case::Upper),
    ("lower", "lowercase", Case::Lower),
    ("title", "Title Case", Case::Title),
    ("sentence", "Sentence case.", Case::Sentence),
    ("toggle", "tOGGLE cASE", Case::Toggle),
];

pub fn change_case() -> Dialog {
    let mut d = Dialog::new(Cmd::ChangeCase.title(), 217.0, 138.0);
    for (k, (id, label, _)) in CASES.iter().enumerate() {
        d.radio(id, label, 11.0, 9.0 + 17.0 * k as f32, 1, k == 0);
    }
    d.action_buttons(&[("cancel", "Cancel", 60.0, false), ("ok", "OK", 60.0, true)]);
    d
}

pub fn chosen_case(d: &Dialog) -> Case {
    let on = d.radio_on(1);
    CASES
        .iter()
        .find(|(id, _, _)| *id == on)
        .map_or(Case::Upper, |c| c.2)
}

// ----- Footnote -----

/// Insert > Footnote (from memory of the original: a mark of your own or an
/// automatic number). The original's separator buttons are left out: Quill
/// draws one standard separator line and has nothing for them to edit.
pub fn footnote() -> Dialog {
    let mut d = Dialog::new(Cmd::InsertFootnote.title(), 384.0, 108.0);
    d.text("Footnote Reference Mark:", 12.0, 12.0);
    d.field("mark", "", 180.0, 9.0, 70.0);
    d.check("auto", "Auto-numbered Reference", 12.0, 38.0, true);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    d.focus("mark");
    d
}

/// Typing a mark turns automatic numbering off, as in the original.
pub fn footnote_changed(d: &mut Dialog, id: &str) {
    if id == "mark" && !d.field_text("mark").is_empty() {
        d.set_on("auto", false);
    }
}

/// The mark the Footnote dialog asks for: None for a number.
pub fn footnote_mark(d: &Dialog) -> Option<String> {
    let m: String = d.field_text("mark").trim().chars().take(10).collect();
    (!d.is_on("auto") && !m.is_empty()).then_some(m)
}

// ----- Renumber -----

pub fn renumber() -> Dialog {
    let mut d = Dialog::new(Cmd::Renumber.title(), 352.0, 112.0);
    d.text("Paragraphs:", 14.0, 8.0);
    d.radio("all", "All", 104.0, 8.0, 1, true);
    d.radio("numbered", "Only If Already Numbered", 142.0, 8.0, 1, false);
    d.text("Start at:", 14.0, 31.0);
    d.field("start", "1", 72.0, 28.0, 86.0);
    d.text("Format:", 170.0, 31.0);
    d.field("format", "", 224.0, 28.0, 86.0);
    d.text("Numbers:", 14.0, 54.0);
    d.radio("n1", "1", 84.0, 54.0, 2, true);
    d.radio("n11", "1.1…", 116.0, 54.0, 2, false);
    d.radio("example", "By Example", 174.0, 54.0, 2, false);
    d.radio("remove", "Remove", 273.0, 54.0, 2, false);
    d.action_buttons(&[("cancel", "Cancel", 60.0, false), ("ok", "OK", 60.0, true)]);
    d.focus("start");
    d
}

/// Set Numbering Value: start a new list at a value, or continue the list
/// above, for the item at the caret. Opens on the item's own number.
pub fn numbering_value(view: &quill_view::docview::DocView) -> Dialog {
    let now = view.list_number_here().unwrap_or(1);
    let mut d = Dialog::new(Cmd::SetNumberingValue.title(), 300.0, 104.0);
    d.radio("new", "Start New List", 14.0, 8.0, 1, true);
    d.radio(
        "continue",
        "Continue from Previous List",
        14.0,
        28.0,
        1,
        false,
    );
    d.text("Set Value To:", 14.0, 56.0);
    d.field("value", &now.to_string(), 110.0, 53.0, 70.0);
    d.action_buttons(&[("cancel", "Cancel", 60.0, false), ("ok", "OK", 60.0, true)]);
    d.focus("value");
    d
}

/// What Set Numbering Value asks: Some(value) to start a new list there,
/// None to continue the list above. Err when the value is not a number.
pub fn read_numbering_value(d: &Dialog) -> Result<Option<i32>, ()> {
    if d.radio_on(1) == "continue" {
        return Ok(None);
    }
    d.field_text("value")
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|v| (0..=99_999).contains(v))
        .map(Some)
        .ok_or(())
}

/// The dialog's settings, or None if Start At is not a number.
pub fn read_renumber(d: &Dialog) -> Option<Renumber> {
    let start: u32 = d
        .field_text("start")
        .trim()
        .parse()
        .ok()
        .filter(|n| (1..=quill_core::tools::MAX_RENUMBER_START).contains(n))?;
    Some(Renumber {
        only_numbered: d.radio_on(1) == "numbered",
        start,
        format: d.field_text("format"),
        numbers: match d.radio_on(2) {
            "n11" => Numbers::Outline,
            "example" => Numbers::ByExample,
            "remove" => Numbers::Remove,
            _ => Numbers::Plain,
        },
    })
}

// ----- Show Clipboard -----

pub fn clipboard() -> Dialog {
    let mut d = Dialog::new("Clipboard", 320.0, 180.0);
    d.modeless = true;
    d.close_box = true;
    for index in 0..12 {
        d.note(
            match index {
                0 => "clip0",
                1 => "clip1",
                2 => "clip2",
                3 => "clip3",
                4 => "clip4",
                5 => "clip5",
                6 => "clip6",
                7 => "clip7",
                8 => "clip8",
                9 => "clip9",
                10 => "clip10",
                _ => "clip11",
            },
            "",
            8.0,
            8.0 + index as f32 * 14.0,
            304.0,
        );
    }
    d
}

pub fn update_clipboard(d: &mut Dialog, text: &str) {
    let lines: Vec<String> = text.lines().flat_map(|line| wrap(line, 58)).collect();
    for index in 0..12 {
        d.set_label(
            match index {
                0 => "clip0",
                1 => "clip1",
                2 => "clip2",
                3 => "clip3",
                4 => "clip4",
                5 => "clip5",
                6 => "clip6",
                7 => "clip7",
                8 => "clip8",
                9 => "clip9",
                10 => "clip10",
                _ => "clip11",
            },
            lines.get(index).map_or("", String::as_str),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_widgets::dialog::Kind;

    #[test]
    fn renumber_refuses_an_unbounded_start() {
        let mut d = renumber();
        d.set_field(
            "start",
            &(quill_core::tools::MAX_RENUMBER_START + 1).to_string(),
        );
        assert!(read_renumber(&d).is_none());
    }

    #[test]
    fn clipboard_is_native_and_updates_its_read_only_lines() {
        let mut dialog = clipboard();
        update_clipboard(
            &mut dialog,
            "A clipboard paragraph long enough to demonstrate native wrapping.",
        );
        assert!(dialog.modeless);
        assert!(
            !dialog
                .items
                .iter()
                .any(|item| matches!(item.kind, Kind::Custom))
        );
        assert!(
            dialog
                .items
                .iter()
                .find(|item| item.id == "clip0")
                .is_some_and(|item| !item.label.is_empty())
        );
    }
}
