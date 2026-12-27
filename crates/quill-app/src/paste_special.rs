//! Edit > Paste Special…: paste the Clipboard in a form of your choosing.
//! Formatted Text accepts system HTML/RTF and Quill's own copy; Unformatted Text
//! takes the format of the insertion point; Picture is an image another
//! application copied (PNG, JPEG, TIFF, GIF, WebP or BMP; on the Mac for now).

use quill_base::commands::Cmd;
use quill_view::docview::Form;
use quill_widgets::dialog::Dialog;

/// Radio button ids, one for each form offered.
const IDS: [&str; 3] = ["form0", "form1", "form2"];

/// The dialog, offering `forms` with the first chosen. With none, it says
/// the Clipboard is empty and Paste is dimmed.
pub fn dialog(forms: &[Form]) -> Dialog {
    let h = 100.0 + 22.0 * forms.len() as f32;
    let mut d = Dialog::new(Cmd::PasteSpecial.title(), 300.0, h.max(96.0));
    d.text("Paste the Clipboard as:", 12.0, 12.0);
    for (k, f) in forms.iter().enumerate().take(IDS.len()) {
        d.radio(IDS[k], f.name(), 20.0, 36.0 + 22.0 * k as f32, 0, k == 0);
    }
    d.action_buttons(&[
        ("cancel", "Cancel", 78.0, false),
        ("ok", "Paste", 78.0, true),
    ]);
    if forms.is_empty() {
        d.text("The Clipboard is empty.", 20.0, 36.0);
        d.disable("ok");
    }
    d
}

/// The form chosen in the dialog.
pub fn chosen(d: &Dialog, forms: &[Form]) -> Option<Form> {
    let id = d.radio_on(0);
    IDS.iter()
        .position(|&i| i == id)
        .and_then(|k| forms.get(k).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_the_forms_given() {
        let forms = [Form::Unformatted, Form::Picture];
        let mut d = dialog(&forms);
        assert_eq!(chosen(&d, &forms), Some(Form::Unformatted));
        d.set_on("form0", false);
        d.set_on("form1", true);
        assert_eq!(chosen(&d, &forms), Some(Form::Picture));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn opens_as_a_mac_dialog() {
        let all = [Form::Formatted, Form::Unformatted, Form::Picture];
        for forms in [&all[..], &all[1..2], &[]] {
            let d = dialog(forms);
            assert!(quill_widgets::mac_dialog::supported(&d), "{forms:?}");
        }
    }
}
