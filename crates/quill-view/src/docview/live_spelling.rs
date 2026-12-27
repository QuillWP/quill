//! Screen-only proofing. Native dictionary calls run in small idle batches,
//! never from typing or painting; edits invalidate ranges before repainting.

use super::DocView;
use crate::spell_language::{LanguageScan, Languages};
use quill_base::canvas::{Rect, Surface};
use quill_core::para::Paragraph;
use quill_layout::ParaLayout;
use quill_layout::layout::Kind;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const DELAY: Duration = Duration::from_millis(400);
const SLICE: Duration = Duration::from_millis(4);
const INTERVAL: Duration = Duration::from_millis(40);
const MAX_PARAS: usize = 128;
const MAX_WORDS: usize = 4096;
const MAX_BAD: usize = 4096;
const MAX_WORD_BYTES: usize = 256;
const RED: u32 = 0xD93025;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    enabled: bool,
    upper: bool,
    numbers: bool,
    /// Hidden text is on screen, so it is checked like any other text.
    hidden_shown: bool,
    revision: u64,
}

impl Config {
    fn current(hidden_shown: bool) -> Self {
        quill_base::settings::with(|s| Self {
            enabled: s.spelling_as_you_type,
            upper: s.ignore_uppercase,
            numbers: s.ignore_numbers,
            hidden_shown,
            revision: crate::language::spelling_revision(),
        })
    }
}

#[derive(Default)]
struct Scan {
    words: quill_core::spell::WordScan,
    languages: LanguageScan,
    bad: Vec<(usize, usize)>,
    complete: bool,
}

pub(super) struct LiveSpelling {
    config: Option<Config>,
    paragraphs: HashMap<usize, Scan>,
    /// Whether each word met is right, by the languages it was checked in.
    words: HashMap<Languages, HashMap<String, bool>>,
    due: Instant,
}

impl Default for LiveSpelling {
    fn default() -> Self {
        Self {
            config: None,
            paragraphs: HashMap::new(),
            words: HashMap::new(),
            due: Instant::now() + DELAY,
        }
    }
}

impl LiveSpelling {
    pub(super) fn invalidate(&mut self) {
        self.paragraphs.clear();
        self.due = Instant::now() + DELAY;
    }

    fn needs_work(&self, config: Config, visible: &[usize]) -> bool {
        config.enabled
            && (self.config != Some(config)
                || visible
                    .iter()
                    .any(|i| self.paragraphs.get(i).is_none_or(|p| !p.complete)))
    }

    fn tick(
        &mut self,
        paras: &[Paragraph],
        visible_paras: &[usize],
        config: Config,
        now: Instant,
        mut detect: impl FnMut(&str) -> Languages,
        mut check: impl FnMut(&str, &Languages) -> bool,
    ) -> bool {
        let mut changed = false;
        if self.config != Some(config) {
            changed = self.paragraphs.values().any(|p| !p.bad.is_empty());
            self.config = Some(config);
            self.paragraphs.clear();
            self.words.clear();
        }
        if !config.enabled || now < self.due {
            return changed;
        }
        self.due = now + INTERVAL;
        self.paragraphs.retain(|i, _| visible_paras.contains(i));
        let started = Instant::now();
        let (mut chars, mut calls) = (2048, 8);
        for &i in visible_paras.iter().take(MAX_PARAS) {
            let Some(p) = paras.get(i) else { continue };
            let scan = self.paragraphs.entry(i).or_default();
            while !scan.complete && chars > 0 && calls > 0 && started.elapsed() < SLICE {
                let found =
                    scan.words
                        .next_word(p, config.hidden_shown, &mut chars, MAX_WORD_BYTES);
                scan.complete = scan.words.finished(p);
                let Some(quill_core::spell::SeenWord {
                    start: s,
                    end: e,
                    text: word,
                }) = found
                else {
                    break;
                };
                if scan.bad.len() >= MAX_BAD {
                    continue;
                }
                if word.is_empty()
                    || (config.numbers && word.chars().any(char::is_numeric))
                    || (config.upper
                        && word.chars().count() > 1
                        && word.chars().all(|c| !c.is_lowercase()))
                {
                    continue;
                }
                let languages = scan.languages.at(&p.text, s, &mut detect);
                let known = self.words.get(languages).and_then(|w| w.get(&word));
                let correct = if let Some(&ok) = known {
                    ok
                } else {
                    calls -= 1;
                    let ok = check(&word, languages);
                    if self.words.values().map(HashMap::len).sum::<usize>() >= MAX_WORDS {
                        self.words.clear();
                    }
                    let words = self.words.entry(languages.clone()).or_default();
                    words.insert(word, ok);
                    ok
                };
                if !correct {
                    scan.bad.push((s, e));
                    changed = true;
                }
            }
            if chars == 0 || calls == 0 || started.elapsed() >= SLICE {
                break;
            }
        }
        changed
    }
}

impl DocView {
    fn spelling_paragraphs(&self) -> Vec<usize> {
        let mut out = Vec::new();
        // The newest drawn ranges cover the current viewport and split pane.
        for &(a, b) in &self.layout_cache.drawn {
            for i in a..b.min(self.doc.main.paras.len()) {
                if !out.contains(&i) {
                    out.push(i);
                }
                if out.len() == MAX_PARAS {
                    return out;
                }
            }
        }
        if out.is_empty() && self.sel.focus.para < self.doc.main.paras.len() {
            out.push(self.sel.focus.para);
        }
        out
    }

    pub fn live_spelling_deadline(&self) -> Option<Instant> {
        if self.printing || self.is_composing() {
            return None;
        }
        self.spelling
            .needs_work(
                Config::current(self.hidden_text_shown()),
                &self.spelling_paragraphs(),
            )
            .then(|| self.spelling.due.max(Instant::now() + INTERVAL))
    }

    pub fn check_live_spelling(&mut self) -> bool {
        if self.printing || self.is_composing() {
            return false;
        }
        let visible = self.spelling_paragraphs();
        self.spelling.tick(
            &self.doc.main.paras,
            &visible,
            Config::current(self.hidden_text_shown()),
            Instant::now(),
            crate::spellcheck::languages_of,
            crate::language::word_ok,
        )
    }

    pub(super) fn draw_spelling(
        &self,
        c: &mut dyn Surface,
        para: usize,
        l: &ParaLayout,
        ox: f32,
        py: f32,
    ) {
        if !c.screen() || self.printing || !quill_base::settings::with(|s| s.spelling_as_you_type) {
            return;
        }
        let hidden_shown = self.hidden_text_shown();
        if self.spelling.config != Some(Config::current(hidden_shown)) {
            return;
        }
        let Some(scan) = self.spelling.paragraphs.get(&para) else {
            return;
        };
        for line in &l.lines {
            // Page Layout clips at the last line's bottom. Keep the complete
            // wave inside that line, including for fonts with shallow descents.
            let underline_y =
                py + line.top + (line.baseline + 2.0).min((line.height - 2.5).max(0.0));
            let mut segment: Option<(usize, f32, f32)> = None;
            for g in l.line_glyphs(line) {
                let off = g.offset as usize;
                let k = scan.bad.partition_point(|&(_, end)| end <= off);
                let bad = scan
                    .bad
                    .get(k)
                    .filter(|&&(s, e)| s <= off && off < e)
                    .filter(|&&(s, e)| {
                        !(self.sel.is_empty()
                            && self.sel.focus.para == para
                            && (s..=e).contains(&self.sel.focus.offset))
                    })
                    .is_some();
                if bad
                    && matches!(g.kind, Kind::Text)
                    && g.advance > 0.0
                    && quill_core::spell::is_seen(&l.styles[g.style as usize].chp, hidden_shown)
                {
                    if let Some((prev, _, _)) = segment
                        && prev != k
                    {
                        let (_, a, b) = segment.take().unwrap();
                        wave(c, ox + a, ox + b, underline_y);
                    }
                    match &mut segment {
                        Some((_, _, b)) => *b = g.x + g.advance,
                        None => segment = Some((k, g.x, g.x + g.advance)),
                    }
                } else if let Some((_, a, b)) = segment.take() {
                    wave(c, ox + a, ox + b, underline_y);
                }
            }
            if let Some((_, a, b)) = segment {
                wave(c, ox + a, ox + b, underline_y);
            }
        }
    }
}

fn wave(c: &mut dyn Surface, from: f32, to: f32, y: f32) {
    let mut x = from;
    let mut step = 0;
    while x < to {
        let dy = [0.0, 0.75, 1.5, 0.75][step % 4];
        c.fill(
            Rect::new(x, y + dy, (to - x).min(1.0), 0.85_f32.max(c.pixel())),
            RED,
        );
        x += 1.0;
        step += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::{Clipboard, MAIN};
    use quill_base::canvas::Canvas;
    use quill_core::text::from_plain_text;
    use quill_core::{Position, Selection};
    use quill_layout::GlyphCache;

    fn config() -> Config {
        Config {
            enabled: true,
            upper: true,
            numbers: true,
            hidden_shown: false,
            revision: 0,
        }
    }

    fn finish(
        state: &mut LiveSpelling,
        p: &[Paragraph],
        config: Config,
        mut check: impl FnMut(&str) -> bool,
    ) {
        finish_in(state, p, config, |_| Languages::default(), |w, _| check(w));
    }

    fn finish_in(
        state: &mut LiveSpelling,
        p: &[Paragraph],
        config: Config,
        mut detect: impl FnMut(&str) -> Languages,
        mut check: impl FnMut(&str, &Languages) -> bool,
    ) {
        for _ in 0..200 {
            let now = state.due;
            state.tick(p, &[0], config, now, &mut detect, &mut check);
            if !state.needs_work(config, &[0]) {
                return;
            }
        }
        panic!("bounded spelling scan did not finish");
    }

    #[test]
    fn live_spelling_limits_native_calls_reuses_words_and_resumes_long_paragraphs() {
        let doc = from_plain_text(&format!("{} ", "misspelled ".repeat(300)));
        let mut state = LiveSpelling::default();
        let mut calls = 0;
        let now = state.due;
        state.tick(
            &doc.main.paras,
            &[0],
            config(),
            now,
            |_| Languages::default(),
            |_, _| {
                calls += 1;
                false
            },
        );
        assert!(
            !state.paragraphs[&0].complete,
            "character budget must stop this scan"
        );
        finish(&mut state, &doc.main.paras, config(), |_| {
            calls += 1;
            false
        });
        assert_eq!(
            calls, 1,
            "paint and repeated words need no further native calls"
        );
        assert_eq!(state.paragraphs[&0].bad.len(), 300);
        let distinct =
            from_plain_text("one two three four five six seven eight nine ten eleven twelve");
        state.invalidate();
        let mut calls = 0;
        let now = state.due;
        state.tick(
            &distinct.main.paras,
            &[0],
            config(),
            now,
            |_| Languages::default(),
            |_, _| {
                calls += 1;
                false
            },
        );
        assert!(calls <= 8);
        assert!(!state.paragraphs[&0].complete);
        finish(&mut state, &distinct.main.paras, config(), |_| false);
        assert_eq!(state.paragraphs[&0].bad.len(), 12);
    }

    #[test]
    fn live_spelling_handles_unicode_hidden_deleted_and_ignore_preferences() {
        let mut doc = from_plain_text("café don't NASA abc12 secret deleted");
        let hidden = doc.main.paras[0].text.find("secret").unwrap();
        doc.format_chars(
            MAIN,
            Position::new(0, hidden),
            Position::new(0, hidden + 6),
            |c| c.hidden = true,
        );
        let rev = quill_core::revision::intern(quill_core::revision::Revision {
            deleted: Some(quill_core::revision::Stamp::new(
                "Editor",
                "2026-10-26T12:00:00Z",
            )),
            ..Default::default()
        });
        let deleted = doc.main.paras[0].text.find("deleted").unwrap();
        doc.format_chars(
            MAIN,
            Position::new(0, deleted),
            Position::new(0, deleted + 7),
            |c| c.rev = rev,
        );
        let mut state = LiveSpelling::default();
        let mut seen = Vec::new();
        finish(&mut state, &doc.main.paras, config(), |w| {
            seen.push(w.to_string());
            false
        });
        assert_eq!(seen, ["café", "don't"]);
        assert_eq!(state.paragraphs[&0].bad, [(0, 5), (6, 11)]);
        let mut cfg = config();
        cfg.upper = false;
        cfg.numbers = false;
        seen.clear();
        finish(&mut state, &doc.main.paras, cfg, |w| {
            seen.push(w.to_string());
            true
        });
        assert_eq!(seen, ["café", "don't", "NASA", "abc12"]);
        assert!(state.paragraphs[&0].bad.is_empty());
    }

    #[test]
    fn live_spelling_edits_and_dictionary_changes_remove_stale_ranges() {
        let mut doc = from_plain_text("mistkae ");
        let mut state = LiveSpelling::default();
        finish(&mut state, &doc.main.paras, config(), |_| false);
        assert_eq!(state.paragraphs[&0].bad, [(0, 7)]);
        let mut cfg = config();
        cfg.revision += 1;
        finish(&mut state, &doc.main.paras, cfg, |_| true);
        assert!(
            state.paragraphs[&0].bad.is_empty(),
            "Add/Ignore invalidates cached verdicts"
        );
        doc.main.paras[0].text = "correct ".into();
        state.invalidate();
        assert!(
            state.paragraphs.is_empty(),
            "old offsets disappear immediately on edit"
        );
        assert!(state.due > Instant::now(), "typing defers native queries");
        finish(&mut state, &doc.main.paras, cfg, |_| true);
        assert!(state.paragraphs[&0].bad.is_empty());
    }

    #[test]
    fn live_spelling_edit_and_undo_invalidate_view_ranges() {
        let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
        let mut view = DocView::new(from_plain_text("mispelled "), "Edit".into());
        view.update_layout(&mut fonts);
        finish(
            &mut view.spelling,
            &view.doc.main.paras,
            Config::current(false),
            |_| false,
        );
        assert!(!view.spelling.paragraphs[&0].bad.is_empty());
        view.sel = Selection::new(Position::new(0, 0), Position::new(0, 9));
        view.type_text("correct");
        view.update_layout(&mut fonts);
        assert!(view.spelling.paragraphs.is_empty());
        finish(
            &mut view.spelling,
            &view.doc.main.paras,
            Config::current(false),
            |_| true,
        );
        assert!(view.spelling.paragraphs[&0].bad.is_empty());
        view.exec(
            quill_base::commands::Cmd::Undo,
            false,
            &mut Clipboard::new(),
        );
        view.update_layout(&mut fonts);
        assert_eq!(view.doc.main.paras[0].text, "mispelled ");
        assert!(view.spelling.paragraphs.is_empty());
    }

    #[test]
    fn live_spelling_long_tokens_are_bounded_and_do_not_hide_later_words() {
        let doc = from_plain_text(&format!("{} typo ", "a".repeat(12000)));
        let mut state = LiveSpelling::default();
        let mut checked = Vec::new();
        finish(&mut state, &doc.main.paras, config(), |word| {
            checked.push(word.to_owned());
            false
        });
        assert_eq!(checked, ["typo"]);
        assert_eq!(state.paragraphs[&0].bad, [(12001, 12005)]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_spelling_mac_service_marks_a_real_misspelling() {
        if !quill_base::system_reach::unrestricted_host_services() {
            return;
        }
        assert!(
            crate::spellcheck::available(),
            "Mac spelling service must be available for this host check"
        );
        assert_eq!(bad_words("zzqvxqword "), ["zzqvxqword"]);
    }

    /// The words this Mac's own service underlines in `text`.
    #[cfg(target_os = "macos")]
    fn bad_words(text: &str) -> Vec<String> {
        let doc = from_plain_text(text);
        let mut state = LiveSpelling::default();
        finish_in(
            &mut state,
            &doc.main.paras,
            config(),
            crate::spellcheck::languages_of,
            crate::language::word_ok,
        );
        let bad = &state.paragraphs[&0].bad;
        bad.iter().map(|&(s, e)| text[s..e].to_string()).collect()
    }

    /// "teh" and "dont" are words in some language the Mac checks, so they
    /// passed when each word was checked without its sentence.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_checks_words_in_the_language_of_their_sentence() {
        let main = crate::spellcheck::languages_of("The cat sat on the mat today.");
        if !quill_base::system_reach::unrestricted_host_services() || main.names().is_empty() {
            return;
        }
        let english = "I went to teh store and they dont have any milk.";
        assert_eq!(bad_words(english), ["teh", "dont"]);
        let mut view = DocView::new(from_plain_text(english), "English".into());
        view.set_selection(Selection::default());
        let found = view.next_misspelling(Position::default(), &mut Default::default());
        assert_eq!(found.unwrap().2, "teh", "Tools > Spelling agrees");
        let french = "Je ne sais pas o\u{f9} est le chat dont je parle.";
        if !crate::spellcheck::languages_of(french).names().is_empty() {
            assert_eq!(bad_words(french), Vec::<String>::new());
            let both = format!("He said it plainly to me. {french} Then he closed teh door.");
            assert_eq!(bad_words(&both), ["teh"]);
        }
    }

    #[test]
    fn a_word_is_checked_again_in_another_language() {
        let doc = from_plain_text("They dont know that. Le chat dont je parle. ");
        let mut state = LiveSpelling::default();
        finish_in(
            &mut state,
            &doc.main.paras,
            config(),
            |s| {
                let name = if s.starts_with("Le") { "fr" } else { "en" };
                [name.to_string()].into_iter().collect()
            },
            |w, languages| w != "dont" || languages.names().contains(&"fr".to_string()),
        );
        assert_eq!(state.paragraphs[&0].bad, [(5, 9)]);
    }

    #[test]
    fn live_spelling_default_and_opt_out_persist() {
        let mut settings = quill_base::settings::Settings::default();
        assert!(settings.spelling_as_you_type);
        assert!(quill_base::settings::Settings::from_text("name = Ada\n").spelling_as_you_type);
        settings.spelling_as_you_type = false;
        assert!(
            !quill_base::settings::Settings::from_text(&settings.to_text()).spelling_as_you_type
        );
    }

    #[test]
    fn live_spelling_red_squiggles_follow_wrapped_text_and_stay_out_of_pdf() {
        let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
        assert!(!fonts.family_names().is_empty());
        let mut doc = from_plain_text("mispelled sentense mispelled sentense ");
        doc.props.page_width = 3600;
        doc.props.margin_left = 720;
        doc.props.margin_right = 720;
        let mut view = DocView::new(doc, "Spelling".into());
        view.sel = Selection::caret(Position::new(0, view.doc.main.paras[0].len()));
        view.area = Rect::new(0.0, 0.0, 400.0, 300.0);
        view.update_layout(&mut fonts);
        let cfg = Config::current(false);
        finish(&mut view.spelling, &view.doc.main.paras, cfg, |_| false);
        assert!(view.layout(0).lines.len() > 1);
        let original = view.doc.main.paras.clone();
        let modified = view.doc.is_modified();
        let mut pixels = vec![0u32; 400 * 300];
        view.draw(
            &mut Canvas::new(&mut pixels, 400, 300, 1.0),
            &fonts,
            &mut GlyphCache::default(),
            true,
        );
        assert!(
            pixels.contains(&RED),
            "actual screen raster must contain red squiggles"
        );
        view.page_view = true;
        view.update_layout(&mut fonts);
        pixels.fill(0);
        view.draw(
            &mut Canvas::new(&mut pixels, 400, 300, 1.0),
            &fonts,
            &mut GlyphCache::default(),
            true,
        );
        assert!(
            pixels.contains(&RED),
            "Page Layout must not clip away the proofing marks"
        );
        let pages = view.pagination.pages.len();
        let with_spelling =
            crate::pdf::write(&mut view, &mut fonts, &mut GlyphCache::default(), 0..pages);
        view.spelling.paragraphs.clear();
        let without_spelling =
            crate::pdf::write(&mut view, &mut fonts, &mut GlyphCache::default(), 0..pages);
        assert_eq!(
            with_spelling, without_spelling,
            "proofing marks must never reach print/PDF"
        );
        assert_eq!(view.doc.main.paras, original);
        assert_eq!(view.doc.is_modified(), modified);
    }

    #[test]
    fn live_spelling_suppresses_the_word_at_the_caret() {
        let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
        let mut view = DocView::new(from_plain_text("mispelled "), "Caret".into());
        view.area = Rect::new(0.0, 0.0, 300.0, 100.0);
        view.update_layout(&mut fonts);
        finish(
            &mut view.spelling,
            &view.doc.main.paras,
            Config::current(false),
            |_| false,
        );
        let mut pixels = vec![0u32; 300 * 100];
        let l = view.layout(0);
        view.draw_spelling(
            &mut Canvas::new(&mut pixels, 300, 100, 1.0),
            0,
            l,
            10.0,
            10.0,
        );
        assert!(!pixels.contains(&RED));
        view.sel = Selection::caret(Position::new(0, 10));
        view.draw_spelling(
            &mut Canvas::new(&mut pixels, 300, 100, 1.0),
            0,
            view.layout(0),
            10.0,
            10.0,
        );
        assert!(pixels.contains(&RED));
    }

    /// A document of `text` with the byte ranges in `hidden` hidden and
    /// those in `deleted` deleted by a tracked change.
    fn marked(
        text: &str,
        hidden: &[(usize, usize)],
        deleted: &[(usize, usize)],
    ) -> quill_core::Document {
        let mut doc = from_plain_text(text);
        for &(a, b) in hidden {
            doc.format_chars(MAIN, Position::new(0, a), Position::new(0, b), |c| {
                c.hidden = true
            });
        }
        let rev = quill_core::revision::intern(quill_core::revision::Revision {
            deleted: Some(quill_core::revision::Stamp::new(
                "Editor",
                "2026-10-26T12:00:00Z",
            )),
            ..Default::default()
        });
        for &(a, b) in deleted {
            doc.format_chars(MAIN, Position::new(0, a), Position::new(0, b), |c| {
                c.rev = rev
            });
        }
        doc
    }

    /// Live spelling and Tools > Spelling read the same words, with hidden
    /// text shown and not, including words with hidden letters inside and
    /// hidden text that joins two words.
    #[test]
    fn live_spelling_and_tools_spelling_find_the_same_words() {
        type Ranges<'a> = &'a [(usize, usize)];
        let cases: [(&str, Ranges, Ranges); 7] = [
            ("alpha bravo charlie delta", &[(6, 11)], &[]),
            ("alphabravo charlie delta", &[(5, 11)], &[]),
            ("alpha bravo charlie", &[(5, 6)], &[]),
            ("alpha bravo", &[(8, 11)], &[]),
            ("one two three four", &[(4, 7)], &[(8, 13)]),
            ("café naïve résumé", &[(6, 12)], &[]),
            ("alpha bravo charlie", &[], &[]),
        ];
        for (text, hidden, deleted) in cases {
            let doc = marked(text, hidden, deleted);
            for shown in [false, true] {
                let mut cfg = config();
                cfg.upper = false;
                cfg.numbers = false;
                cfg.hidden_shown = shown;
                let mut live = Vec::new();
                finish(&mut LiveSpelling::default(), &doc.main.paras, cfg, |w| {
                    live.push(w.to_string());
                    true
                });
                let tools: Vec<String> = quill_core::spell::seen_words(&doc.main.paras[0], shown)
                    .map(|w| w.text)
                    .collect();
                assert_eq!(live, tools, "{text:?}, hidden text shown: {shown}");
            }
        }
    }

    #[test]
    fn showing_hidden_text_makes_live_spelling_check_it() {
        let doc = marked("good qzxwvk here", &[(5, 11)], &[]);
        let mut state = LiveSpelling::default();
        let mut cfg = config();
        finish(&mut state, &doc.main.paras, cfg, |w| w != "qzxwvk");
        assert!(state.paragraphs[&0].bad.is_empty(), "hidden: not checked");
        cfg.hidden_shown = true;
        finish(&mut state, &doc.main.paras, cfg, |w| w != "qzxwvk");
        assert_eq!(state.paragraphs[&0].bad, [(5, 11)], "shown: checked");
        cfg.hidden_shown = false;
        finish(&mut state, &doc.main.paras, cfg, |w| w != "qzxwvk");
        assert!(state.paragraphs[&0].bad.is_empty(), "hidden again");
    }

    #[test]
    fn tools_spelling_skips_hidden_text_until_it_is_shown() {
        let doc = marked("good qzxwvk here", &[(5, 11)], &[]);
        let mut view = DocView::new(doc, "Hidden".into());
        let from = Position::new(0, 0);
        let wrong = |w: &str| w != "qzxwvk";
        assert_eq!(
            view.next_misspelling_by(from, &mut Default::default(), wrong),
            None
        );
        view.show_marks = true;
        assert_eq!(
            view.next_misspelling_by(from, &mut Default::default(), wrong),
            Some((Position::new(0, 5), Position::new(0, 11), "qzxwvk".into()))
        );
    }

    #[test]
    fn change_all_splices_a_long_paragraph_once() {
        let text = "qzxwv ".repeat(100_000);
        let mut v = DocView::new(from_plain_text(&text), "Test".into());
        v.doc.take_changes();
        assert_eq!(
            v.change_all("qzxwv", "hello", &mut Position::default()),
            100_000
        );
        assert_eq!(v.doc.take_changes().len(), 1);
        assert_eq!(v.doc.main.paras[0].text, "hello ".repeat(100_000));
        v.doc.undo().unwrap();
        assert_eq!(v.doc.main.paras[0].text, text);
    }

    #[test]
    fn change_all_keeps_tracked_deletions_and_moves_the_caret() {
        let mut v = DocView::new(from_plain_text("bad bad!"), "Test".into());
        v.doc.props.track_changes = true;
        v.set_selection(Selection::caret(Position::new(0, 8)));
        assert_eq!(v.change_all("bad", "é", &mut Position::default()), 2);
        assert_eq!(v.doc.main.paras[0].text, "ébad ébad!");
        assert_eq!(v.sel.focus.offset, 12);
        assert!(quill_core::revision::is_deleted(
            v.doc.main.paras[0].chp_of_char(2).rev
        ));
        v.doc.undo().unwrap();
        assert_eq!(v.doc.main.paras[0].text, "bad bad!");
    }

    #[test]
    fn change_all_remaps_selection_and_redo_in_bytes() {
        let mut view = DocView::new(from_plain_text("qzxwv"), "Test".into());
        let original = Selection::new(Position::default(), Position::new(0, 5));
        view.set_selection(original);
        assert_eq!(view.change_all("qzxwv", "ééé", &mut Position::default()), 1);
        let expected = Selection::new(Position::default(), Position::new(0, 6));
        assert_eq!(view.sel, expected);
        assert_eq!(view.doc.undo(), Some(original));
        let redo = view.doc.redo().unwrap();
        assert_eq!(redo, expected);
        assert_eq!(quill_core::text::selected_words(&view.doc, redo), 1);
        view.set_selection(original);
        assert_eq!(view.sel.focus.offset, 4);
    }

    #[test]
    fn change_all_shifts_the_current_match_past_earlier_edits() {
        let mut v = DocView::new(from_plain_text("qzxwv qzxwv zzzz"), "Test".into());
        v.set_selection(Selection::new(Position::new(0, 6), Position::new(0, 11)));
        assert_eq!(v.change_all("qzxwv", "a", &mut Position::default()), 2);
        assert_eq!(v.sel.range(), (Position::new(0, 2), Position::new(0, 3)));
        let next = v
            .next_misspelling_by(v.sel.focus, &mut Default::default(), |_| false)
            .unwrap();
        assert_eq!(next.2, "zzzz");
    }

    #[test]
    fn change_keeps_invisible_runs_and_their_properties() {
        let mut v = DocView::new(marked("qzXxYwv", &[(2, 3)], &[(4, 5)]), "Test".into());
        let (s, e, w) = v
            .next_misspelling_by(Position::default(), &mut Default::default(), |_| false)
            .unwrap();
        assert_eq!(w, "qzxwv");
        v.replace_word(s, e, "cat");
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "catXY");
        assert!(p.chp_of_char(3).hidden);
        assert!(quill_core::revision::is_deleted(p.chp_of_char(4).rev));
        v.doc.undo().unwrap();
        assert_eq!(v.doc.main.paras[0].text, "qzXxYwv");
    }

    #[test]
    fn change_all_matches_the_visible_spelling_only() {
        let mut v = DocView::new(marked("qzXxwv qzXxwv", &[(2, 3)], &[]), "Test".into());
        let (s, e, w) = v
            .next_misspelling_by(Position::default(), &mut Default::default(), |_| false)
            .unwrap();
        v.set_selection(Selection::new(s, e));
        assert_eq!(v.change_all(&w, "cat", &mut Position::default()), 1);
        assert_eq!(v.doc.main.paras[0].text, "catX qzXxwv");
        assert!(v.doc.main.paras[0].chp_of_char(3).hidden);
    }

    #[test]
    fn change_includes_the_last_combining_accent() {
        let mut v = DocView::new(from_plain_text("qzxwv\u{301}"), "Test".into());
        let (s, e, _) = v
            .next_misspelling_by(Position::default(), &mut Default::default(), |_| false)
            .unwrap();
        v.replace_word(s, e, "cat");
        assert_eq!(v.doc.main.paras[0].text, "cat");
    }

    #[test]
    fn ignore_resumes_through_one_long_paragraph() {
        let v = DocView::new(from_plain_text(&"qzxwv ".repeat(2000)), "Test".into());
        let mut scan = Default::default();
        let mut pos = Position::default();
        for i in 0..2000 {
            let (s, e, _) = v.next_misspelling_by(pos, &mut scan, |_| false).unwrap();
            assert_eq!(s.offset, i * 6);
            pos = e;
        }
        assert!(scan.finished(&v.doc.main.paras[0]));
    }
}
