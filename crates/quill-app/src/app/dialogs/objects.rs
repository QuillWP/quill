//! Pictures, hyperlinks, frames and drop caps.

use crate::app::WinState;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_base::commands::Cmd;
use quill_widgets::dialog::Outcome;

impl WinState {
    /// The picture's size and crop.
    pub(super) fn picture_outcome(&mut self, o: &Outcome) {
        let Some((Which::Picture(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::picture_dialog::changed(d, st, id),
            Outcome::Ok => {
                if let Some(new) = crate::picture_dialog::read(d, st) {
                    let (at, old) = (st.at, st.picture.clone());
                    self.dialogs.pop();
                    if new != old {
                        self.view.apply_picture(at, new);
                    }
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Picture Metadata: the description, caption and link.
    pub(super) fn picture_text_outcome(&mut self, o: &Outcome) {
        let Some((Which::PictureText((at, old)), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::picture_dialog::text_changed(d, id),
            Outcome::Ok => {
                let (at, old) = (*at, old.clone());
                let drops = crate::picture_dialog::drops_description(d, &old);
                match crate::picture_dialog::read_text(d, &old) {
                    // Ask first; Cancel goes back to the dialog.
                    Ok(new) if drops => self.alert(
                        crate::picture_dialog::DROP_DESCRIPTION,
                        format_dialogs::Alert::DropDescription(at, Box::new(new)),
                    ),
                    Ok(new) => {
                        self.dialogs.pop();
                        if new != old {
                            self.view.apply_picture(at, new);
                        }
                    }
                    Err(m) => self.alert(&m, format_dialogs::Alert::Info),
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Insert or edit a hyperlink, with color boxes for its three states.
    pub(super) fn hyperlink_outcome(&mut self, o: &Outcome) {
        if self.color_popout_outcome(o) {
            return;
        }
        let Some((Which::Hyperlink(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Button(id @ ("color" | "hover" | "visited")) => self.toggle_color_popout(id),
            Outcome::Changed(_) => crate::link_dialog::changed(d, st),
            Outcome::Ok => {
                // Insert stays dimmed until both fields are filled, but
                // Return still reaches here.
                let read = crate::link_dialog::read(d, st);
                // Ask first; Cancel goes back to the dialog.
                if read.is_some_and(|(_, link, _)| crate::link_dialog::asks_first(&link, st)) {
                    self.alert(
                        crate::link_dialog::NOT_SECURE,
                        format_dialogs::Alert::NotSecure,
                    );
                } else {
                    self.apply_hyperlink();
                }
            }
            Outcome::Button("remove") => {
                let (start, end) = (st.target.start, st.target.end);
                self.close_color_dialog();
                self.view.remove_link_from(start, end);
            }
            Outcome::Cancel => self.close_color_dialog(),
            _ => {}
        }
    }

    /// Make the link that the Hyperlink dialog in front describes, and close it.
    pub(super) fn apply_hyperlink(&mut self) {
        let Some((Which::Hyperlink(st), d)) = self.dialogs.last() else {
            return;
        };
        if let Some((text, link, color)) = crate::link_dialog::read(d, st) {
            let target = st.target.clone();
            self.close_color_dialog();
            self.view.apply_link(&target, &text, link, color);
        }
    }

    pub(super) fn frame_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::frame_dialog::changed(d, id),
            Outcome::Ok | Outcome::Button("position") => {
                let base = self.view.current_pap().frame.unwrap_or_default();
                let f = match crate::frame_dialog::read(d, &base) {
                    Ok(frame) => frame,
                    Err(message) => {
                        self.alert(&message, crate::format_dialogs::Alert::Info);
                        return;
                    }
                };
                let position = *o == Outcome::Button("position");
                self.dialogs.pop();
                self.view.format_paras(Cmd::FrameDialog.title(), |p| {
                    if !p.in_table {
                        p.frame = Some(quill_core::Frame {
                            drop_lines: p.frame.map_or(0, |x| x.drop_lines),
                            in_margin: p.frame.is_some_and(|x| x.in_margin),
                            ..f
                        });
                    }
                });
                // Position… shows the page, where the frame can be dragged.
                if position {
                    self.focus_main();
                    self.view.page_view = true;
                    self.view.show_page(self.view.caret_page());
                    self.position_frames = true;
                    self.view.status = Some("Drag the frame to position it on the page.".into());
                }
            }
            Outcome::Button("unframe") => {
                self.dialogs.pop();
                self.view.format_paras("Unframe", |p| p.frame = None);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn drop_cap_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::frame_dialog::drop_cap_changed(d, id),
            Outcome::Ok => {
                let Some(dc) = crate::frame_dialog::read_drop_cap(d) else {
                    return;
                };
                self.dialogs.pop();
                if let Err(m) = self.view.drop_cap(&dc) {
                    self.alert(m, format_dialogs::Alert::Info);
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }
}
