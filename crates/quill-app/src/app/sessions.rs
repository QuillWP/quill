//! Sessions and recovery: the autosaved copies, the documents and window
//! frames to reopen, and what the last session left open.

use super::{App, message_box};
use crate::build_info::APP_NAME;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Where window `w` is and how big, in points from its outer corner, to
/// save with its document. None for a full-screen window, whose size is
/// the screen's, not one to reopen at.
pub(super) fn window_frame(w: &super::Window) -> Option<[i32; 4]> {
    if w.fullscreen().is_some() {
        return None;
    }
    let k = w.scale_factor();
    let at = w.outer_position().ok()?.to_logical::<f64>(k);
    #[cfg(target_os = "linux")]
    let size = w.frame_size().to_logical::<f64>(k);
    #[cfg(not(target_os = "linux"))]
    let size = w.inner_size().to_logical::<f64>(k);
    Some([at.x, at.y, size.width, size.height].map(|v| v.round() as i32))
}

/// Where to open a window at the saved `frame` (left, top, width, height
/// in points), given the screens connected now (the same, the main screen
/// first) and the top-left corners of windows already open. A frame whose
/// title bar is on no screen now, as after unplugging a display, opens at
/// the main screen's top left corner. None only with no screen at all. A
/// window already there pushes the new one down and right, as macOS does.
pub(super) fn restore_frame(
    frame: [i32; 4],
    screens: &[[f64; 4]],
    taken: &[(f64, f64)],
) -> Option<[f64; 4]> {
    let [x, y, w, h] = frame.map(f64::from);
    // Enough of the title bar to grab: 100 points across, 20 down.
    let on = screens.iter().find(|[sx, sy, sw, sh]| {
        let across = (x + w).min(sx + sw) - x.max(*sx);
        let down = (y + 20.0).min(sy + sh) - y.max(*sy);
        across >= 100.0 && down >= 20.0
    });
    // Saved on a screen that is not there now: the main screen's top left
    // corner, at the saved size if it fits.
    let (screen, x, y) = match on {
        Some(screen) => (screen, x, y),
        None => {
            let main = screens.first()?;
            (main, main[0], main[1])
        }
    };
    let (w, h) = (w.min(screen[2]), h.min(screen[3]));
    let (mut x, mut y) = (x, y);
    while taken
        .iter()
        .any(|&(tx, ty)| (tx - x).abs() < 4.0 && (ty - y).abs() < 4.0)
    {
        x += 24.0;
        y += 24.0;
    }
    Some([x, y, w, h])
}

/// The documents open when Quill last ended that are still there, if
/// Preferences says to open them again. Set to "After a crash" (Prompt), it
/// asks only when Quill did not end through Quit: after a Quit the person
/// closed them on purpose and has them in Open Recent. Unsaved changes come
/// back separately, as Recovered windows.
pub(super) fn reopen_last_session(quit_cleanly: bool) -> Vec<PathBuf> {
    use quill_base::settings::Reopen;
    let (reopen, paths) = quill_base::settings::with(|s| (s.reopen, s.last_session.clone()));
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
    if paths.is_empty() {
        return paths;
    }
    let yes = match reopen {
        Reopen::Always => true,
        Reopen::Never => false,
        Reopen::Prompt if quit_cleanly => false,
        // Closing or reloading its tab is how a page usually ends, so there
        // is nothing to ask about.
        Reopen::Prompt if cfg!(target_os = "wasi") => true,
        Reopen::Prompt => {
            let names: Vec<String> = paths
                .iter()
                .take(10)
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .collect();
            let more = paths.len().saturating_sub(names.len());
            let mut list = names.join("\n");
            if more > 0 {
                list.push_str(&format!("\nand {more} more"));
            }
            let answer = message_box(
                rfd::MessageLevel::Info,
                APP_NAME,
                format!(
                    "{APP_NAME} did not quit normally last time. Reopen the documents that \
                     were open?\n\n{list}"
                ),
                rfd::MessageButtons::OkCancelCustom("Reopen".into(), "Don't Reopen".into()),
            );
            matches!(answer, rfd::MessageDialogResult::Custom(ref b) if b == "Reopen")
                || matches!(answer, rfd::MessageDialogResult::Ok)
        }
    };
    if yes { paths } else { Vec::new() }
}

impl App {
    /// Take the finished autosave batch, telling the person about a failure.
    pub(super) fn collect_autosaves(&mut self) {
        let Some(outcome) = crate::recovery::finished() else {
            return;
        };
        self.apply_autosaves(outcome);
    }

    pub(super) fn clear_recovery(&mut self, i: usize) {
        let w = &mut self.windows[i].1;
        w.st.autosaving = false;
        w.st.autosaved = None;
        crate::recovery::discard(w.recovery_opening.take());
        if let Some(path) = w.recovery.take()
            && let Some(outcome) = crate::recovery::remove(&path)
        {
            self.apply_autosaves(outcome);
        }
    }

    fn apply_autosaves(&mut self, outcome: crate::recovery::Outcome) {
        for (path, done) in outcome {
            let Some((_, w)) = self
                .windows
                .iter_mut()
                .find(|(_, w)| w.recovery.as_deref() == Some(path.as_path()))
            else {
                continue;
            };
            match done {
                Ok(()) => {
                    w.st.autosaving = false;
                    w.autosave_warned = false;
                    w.st.autosaved = Some(Instant::now());
                    w.window.request_redraw();
                }
                Err(e) => {
                    w.st.autosaving = false;
                    w.autosave_failed(&e);
                }
            }
        }
    }

    /// When the next recovery save is due. With autosave off it still looks
    /// again every 30 seconds, to notice the setting being turned back on.
    pub(super) fn next_recovery(&self) -> Instant {
        let secs = quill_base::settings::with(|s| s.autosave_secs);
        self.last_recovery + Duration::from_secs(if secs == 0 { 30 } else { secs.into() })
    }

    /// The saved documents open now, once each, in window order.
    pub(super) fn open_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for (_, w) in &self.windows {
            if let Some(p) = &w.st.main_view().path
                && w.recovery.is_none()
                && w.recovery_opening.is_none()
                && !paths.contains(p)
            {
                paths.push(p.clone());
            }
        }
        paths
    }

    /// Keeps the settings file's list of open documents current, so that
    /// after a crash Quill knows what was open. Not before startup has read
    /// the old list, and not after Quit has written the final one (its
    /// windows are gone by then).
    pub(super) fn note_session(&self) {
        if !self.reopened || quill_base::settings::with(|s| s.quit_cleanly) {
            return;
        }
        let session = self.open_paths();
        if quill_base::settings::with(|s| s.last_session != session) {
            quill_base::settings::update(|s| s.last_session = session);
        }
    }
}
