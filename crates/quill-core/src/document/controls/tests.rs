use super::*;
use crate::control::Lock;
use crate::document::{Fragment, TYPING};
use crate::para::Paragraph;
use crate::props::ParaProps;
use crate::tools::{Case, change_case};

const MAIN: StoryId = StoryId::Main;

fn p(para: usize, offset: usize) -> Position {
    Position::new(para, offset)
}

fn plain() -> CharProps {
    CharProps::default()
}

/// The document that `shown` says: a paragraph for each line, with a field for
/// what is in each pair of brackets. `[!` begins one whose text is locked.
fn doc(shown: &str) -> (Document, Vec<ControlId>) {
    let mut doc = Document::new();
    let mut ids = Vec::new();
    let line = |line: &str| {
        let mut para = Paragraph::new(ParaProps::default(), plain());
        let mut start = 0;
        for c in line.chars() {
            match c {
                '[' => {
                    start = para.len();
                    ids.push(doc.add_control(Control::default()).unwrap());
                }
                '!' => {
                    let lock = Lock {
                        is_fixed: true,
                        ..Lock::default()
                    };
                    let control = Control {
                        lock,
                        ..Control::default()
                    };
                    doc.controls.insert(*ids.last().unwrap(), Arc::new(control));
                }
                ']' => assert!(para.controls.push(*ids.last().unwrap(), start, para.len())),
                c => para.push(c.encode_utf8(&mut [0; 4]), plain()),
            }
        }
        para
    };
    doc.main.paras = shown.split('\n').map(line).collect();
    (doc, ids)
}

fn show(doc: &Document) -> String {
    let line = |para: &Paragraph| {
        assert!(para.controls.fits(&para.text));
        let mut out = String::new();
        let mut at = 0;
        for field in para.controls.fields() {
            let is_fixed = doc.control(field.id).unwrap().lock.is_fixed;
            out += &para.text[at..field.start];
            out += if is_fixed { "[!" } else { "[" };
            out += &para.text[field.start..field.end];
            out.push(']');
            at = field.end;
        }
        out + &para.text[at..]
    };
    let lines: Vec<String> = doc.main.paras.iter().map(line).collect();
    lines.join("\n")
}

/// Do `edit` as a step with the insertion point `sel`. Returns the text and why
/// it was refused. Undo and Redo of it give what was there and what is.
fn step(doc: &mut Document, sel: Selection, edit: impl Fn(&mut Document)) -> Option<Refusal> {
    let before = (show(doc), doc.controls_in_text(), doc.undo_depth());
    let text = doc.main.clone();
    doc.begin("Test", sel);
    edit(doc);
    doc.commit(sel);
    let refused = doc.take_refusal();
    if refused.is_some() {
        assert_eq!(doc.main, text);
        assert_eq!(
            (show(doc), doc.controls_in_text(), doc.undo_depth()),
            before
        );
    } else if doc.undo_depth() > before.2 {
        let after = (show(doc), doc.controls_in_text());
        doc.undo();
        assert_eq!(
            (show(doc), doc.controls_in_text(), doc.undo_depth()),
            before
        );
        doc.redo();
        assert_eq!((show(doc), doc.controls_in_text()), after);
    }
    refused.map(|(why, at)| {
        assert_eq!(at, sel);
        why
    })
}

/// Replace `start..end` of the first paragraph as typing over a selection does.
fn replace(doc: &mut Document, start: usize, end: usize, with: &str) -> Option<Refusal> {
    let sel = Selection::new(p(0, start), p(0, end));
    step(doc, sel, |doc| {
        let at = doc.delete(MAIN, p(0, start), p(0, end));
        doc.insert_text(MAIN, at, with, plain());
    })
}

fn type_at(doc: &mut Document, at: usize, inside: Option<ControlId>, text: &str) {
    let sel = Selection::caret(p(0, at)).within(inside);
    let refused = step(doc, sel, |doc| {
        doc.insert_text(MAIN, p(0, at), text, plain());
    });
    assert_eq!(refused, None);
}

#[test]
fn a_value_is_replaced_in_its_field() {
    for (shown, start, end, with, now) in [
        ("Before[Ada]After", 6, 9, "Grace", "Before[Grace]After"),
        ("Before[Ada]After", 6, 9, "Ada", "Before[Ada]After"),
        ("Before[Ada]After", 7, 8, "nn", "Before[Anna]After"),
        ("Before[Ada]After", 6, 9, "", "Before[]After"),
        ("Before[Ada]After", 0, 6, "", "[Ada]After"),
        ("Before[Ada]After", 9, 10, "x", "Before[Ada]xfter"),
        ("Ada[Ada]Ada", 3, 6, "Ada", "Ada[Ada]Ada"),
        ("[Ada][Ada]", 3, 6, "Bob", "[Ada][Bob]"),
        ("[Ada][Ada]", 0, 3, "Bob", "[Bob][Ada]"),
        ("[Ada][][Ada]", 0, 3, "Bob", "[Bob][][Ada]"),
        ("[Ada][][Ada]", 3, 6, "Bob", "[Ada][][Bob]"),
        ("é[e\u{301}漢]é", 2, 5, "漢", "é[漢漢]é"),
        ("é[e\u{301}漢]é", 2, 8, "🦀", "é[🦀]é"),
        ("a[<&\">]b", 1, 5, "&amp;", "a[&amp;]b"),
    ] {
        let (mut doc, ids) = doc(shown);
        assert_eq!(replace(&mut doc, start, end, with), None, "{shown}");
        assert_eq!(show(&doc), now);
        assert_eq!(doc.controls_in_text(), ids);
    }
}

#[test]
fn text_at_an_edge_goes_to_its_side() {
    for (at, inside, now) in [
        (3, true, "[Adam]z"),
        (3, false, "[Ada]mz"),
        (0, true, "[mAda]z"),
        (0, false, "m[Ada]z"),
        (1, false, "[Amda]z"),
        // The insertion point is not in it any more.
        (4, true, "[Ada]zm"),
    ] {
        let (mut doc, ids) = doc("[Ada]z");
        type_at(&mut doc, at, inside.then_some(ids[0]), "m");
        assert_eq!(show(&doc), now);
    }
    let (mut doc, ids) = doc("[a][b]");
    type_at(&mut doc, 1, None, "|");
    assert_eq!(show(&doc), "[a]|[b]");
    doc.undo();
    type_at(&mut doc, 1, Some(ids[0]), "|");
    assert_eq!(show(&doc), "[a|][b]");
    doc.undo();
    type_at(&mut doc, 1, Some(ids[1]), "|");
    assert_eq!(show(&doc), "[a][|b]");
}

/// A field with nothing in it stays the place that is typed in, a letter at a
/// time, until the person goes elsewhere.
#[test]
fn a_cleared_field_takes_the_next_letters() {
    let (mut doc, ids) = doc("Before[Ada]After");
    doc.begin("Clear", Selection::new(p(0, 6), p(0, 9)));
    let at = doc.delete(MAIN, p(0, 6), p(0, 9));
    let mut sel = doc.placed(Selection::caret(at));
    doc.commit(sel);
    assert_eq!(
        (show(&doc), sel.inside),
        ("Before[]After".into(), Some(ids[0]))
    );
    for letter in ["G", "r", "a"] {
        doc.begin_typing(sel);
        let at = doc.insert_text(MAIN, sel.focus, letter, plain());
        sel = doc.placed(Selection::caret(at));
        doc.commit(sel);
    }
    assert_eq!(show(&doc), "Before[Gra]After");
    assert_eq!(doc.undo_depth(), 2);
    // A click after it, and another in an empty one.
    let out = doc.moved_to(p(0, 9), Selection::caret(p(0, 0)));
    assert_eq!(out.inside, None);
    assert_eq!(doc.moved_to(p(0, 9), sel).inside, Some(ids[0]));
    let within = Selection::caret(p(0, 8));
    assert_eq!(doc.moved_to(p(0, 9), within).inside, Some(ids[0]));
    let was = doc.undo().unwrap();
    assert_eq!((was.inside, was.focus), (Some(ids[0]), p(0, 6)));
    assert_eq!(doc.moved_to(p(0, 6), out).inside, Some(ids[0]));
    assert_eq!(doc.undo().unwrap().range(), (p(0, 6), p(0, 9)));
    assert_eq!(show(&doc), "Before[Ada]After");
}

#[test]
fn a_refused_edit_changes_nothing() {
    use Refusal::*;
    for (shown, start, end, why) in [
        ("Before[Ada]After", 5, 7, Boundary),
        ("Before[Ada]After", 5, 9, Boundary),
        ("Before[Ada]After", 6, 10, Boundary),
        ("Before[Ada]After", 0, 14, Boundary),
        ("[Ada][Bob]", 2, 4, Boundary),
        ("[Ada][Bob]", 0, 6, Boundary),
        ("a[]b", 0, 2, Boundary),
        ("[!Ada]", 0, 3, Locked),
        ("[!Ada]", 1, 2, Locked),
    ] {
        for with in ["", "x"] {
            let (mut doc, _) = doc(shown);
            assert_eq!(replace(&mut doc, start, end, with), Some(why), "{shown}");
        }
    }
    let (mut doc, _) = doc("One\nTwo[Ada]\nThree");
    let gone = |doc: &mut Document, from: Position, to: Position| {
        step(doc, Selection::new(from, to), |doc| {
            doc.delete(MAIN, from, to);
        })
    };
    assert_eq!(gone(&mut doc, p(0, 1), p(2, 1)), Some(Boundary));
    assert_eq!(gone(&mut doc, p(1, 6), p(2, 1)), None);
    assert_eq!(show(&doc), "One\nTwo[Ada]hree");
    assert_eq!(gone(&mut doc, p(0, 1), p(1, 3)), None);
    assert_eq!(show(&doc), "O[Ada]hree");
}

/// More typing in the step of the last is taken back alone.
#[test]
fn a_refusal_keeps_the_typing_before_it() {
    let (mut doc, _) = doc("ab[!Ada]");
    let sel = Selection::caret(p(0, 1));
    doc.begin_typing(sel);
    let at = doc.insert_text(MAIN, p(0, 1), "x", plain());
    doc.commit(Selection::caret(at));
    doc.begin_typing(Selection::caret(at));
    doc.insert_text(MAIN, at, "y", plain());
    doc.delete(MAIN, p(0, 3), p(0, 5));
    doc.commit(Selection::caret(at));
    let refused = doc.take_refusal();
    assert_eq!(refused, Some((Refusal::Boundary, Selection::caret(at))));
    assert_eq!(show(&doc), "axb[!Ada]");
    assert_eq!((doc.undo_depth(), doc.undo_label()), (1, Some(TYPING)));
    doc.undo();
    assert_eq!(show(&doc), "ab[!Ada]");
}

#[test]
fn a_line_is_pasted_and_more_is_not() {
    let paste = |shown: &str, at: usize, frag: &Fragment| {
        let (mut doc, ids) = doc(shown);
        let sel = Selection::caret(p(0, at)).within(Some(ids[0]));
        let why = step(&mut doc, sel, |doc| {
            doc.insert_fragment(MAIN, p(0, at), frag);
        });
        (show(&doc), why)
    };
    let (from, _) = doc("x[Ada]\ny");
    let line = from.copy(MAIN, p(0, 0), p(0, 4));
    let two = from.copy(MAIN, p(0, 0), p(1, 0));
    // The text of a field is copied and not the field.
    assert_eq!(paste("a[bc]", 2, &line), ("a[bxAdac]".into(), None));
    assert_eq!(paste("a[bc]", 3, &line), ("a[bcxAda]".into(), None));
    assert_eq!(paste("[]a[]", 0, &line), ("[xAda]a[]".into(), None));
    // Text of a cell is a line too, and the row that has it is not.
    let mut cells = Document::new();
    cells.insert_table(MAIN, p(0, 0), 1, 2, 2000);
    cells.insert_text(MAIN, p(0, 0), "Bo", plain());
    let part = cells.copy(MAIN, p(0, 0), p(0, 2));
    assert!(part.paras[0].pap.in_table);
    assert_eq!(paste("a[bc]", 2, &part), ("a[bBoc]".into(), None));
    let row = cells.copy(MAIN, p(0, 0), p(3, 0));
    let refused = ("a[bc]".to_string(), Some(Refusal::PlainText));
    assert_eq!(paste("a[bc]", 2, &row), refused);
    let refused = |shown: &str| (shown.to_string(), Some(Refusal::PlainText));
    assert_eq!(paste("a[bc]", 2, &two), refused("a[bc]"));
    let mut doc = doc("a[b]c").0;
    doc.insert_fragment(MAIN, p(0, 1), &line);
    assert_eq!(show(&doc), "axAda[b]c");
    doc.insert_fragment(MAIN, p(0, 6), &two);
    assert_eq!(show(&doc), "axAda[b]xAda\nc");
    doc.commit(Selection::default());
    for text in ["a\nb", "a\n", "a\u{b}b", "\u{fffc}"] {
        let refused = step(&mut doc, Selection::default(), |doc| {
            let at = doc.delete(MAIN, p(0, 5), p(0, 6));
            doc.insert_plain(MAIN, at, text, plain());
        });
        assert_eq!(refused, Some(Refusal::PlainText), "{text:?}");
    }
}

#[test]
fn a_paragraph_is_split_and_joined_around_fields() {
    for (at, now) in [
        (0, "\nab[Ada][]cd"),
        (2, "ab\n[Ada][]cd"),
        (5, "ab[Ada][]\ncd"),
        (6, "ab[Ada][]c\nd"),
    ] {
        let (mut doc, ids) = doc("ab[Ada][]cd");
        let refused = step(&mut doc, Selection::caret(p(0, at)), |doc| {
            doc.split_paragraph(MAIN, p(0, at));
        });
        assert_eq!((show(&doc).as_str(), refused), (now, None));
        let joined = step(&mut doc, Selection::default(), |doc| {
            doc.delete(MAIN, p(0, at), p(1, 0));
        });
        assert_eq!((show(&doc).as_str(), joined), ("ab[Ada][]cd", None));
        assert_eq!(doc.controls_in_text(), ids);
    }
    let (mut doc, ids) = doc("ab[Ada][]cd");
    for (at, inside) in [(3, None), (4, None), (2, Some(ids[0])), (5, Some(ids[1]))] {
        let sel = Selection::caret(p(0, at)).within(inside);
        let refused = step(&mut doc, sel, |doc| {
            assert_eq!(doc.split_paragraph(MAIN, p(0, at)), p(0, at));
        });
        assert_eq!(refused, Some(Refusal::PlainText));
    }
}

/// A change that does not come through the functions for text.
#[test]
fn every_change_to_paragraphs_is_looked_at() {
    type Change = fn(&mut Vec<Paragraph>);
    let changes: [(Change, Option<Refusal>); 7] = [
        // The control is gone, there twice, in another place or cut.
        (
            |paras| paras[0] = Paragraph::new(ParaProps::default(), CharProps::default()),
            Some(Refusal::Boundary),
        ),
        (
            |paras| paras.push(paras[0].clone()),
            Some(Refusal::Boundary),
        ),
        (|paras| paras[0].text.truncate(4), Some(Refusal::Boundary)),
        // What is locked is another.
        (
            |paras| paras[1].format_range(0, 1, &mut |c: &mut CharProps| c.character_style = 7),
            Some(Refusal::Locked),
        ),
        (
            |paras| paras[1].format_range(0, 9, &mut |c: &mut CharProps| c.bold = true),
            None,
        ),
        (|paras| paras.swap(0, 1), None),
        (|paras| paras[0].insert(0, "x", CharProps::default()), None),
    ];
    for (k, (change, why)) in changes.into_iter().enumerate() {
        let (mut doc, _) = doc("Before[Ada]After\n[!Ada]zzzzzz");
        let refused = step(&mut doc, Selection::default(), |doc| {
            let mut paras = doc.main.paras.clone();
            change(&mut paras);
            doc.splice(MAIN, 0, 2, paras);
        });
        assert_eq!(refused, why, "{k}");
    }
    // To another place in two changes.
    let (mut doc, _) = doc("[!Ada]a\nb");
    let refused = step(&mut doc, Selection::default(), |doc| {
        let moved = doc.main.paras[0].clone();
        doc.splice(MAIN, 0, 1, Vec::new());
        doc.splice(MAIN, 1, 0, vec![moved]);
    });
    assert_eq!((show(&doc).as_str(), refused), ("b\n[!Ada]a", None));
}

#[test]
fn case_and_change_all_keep_the_fields() {
    let (mut one, _) = doc("ß[straße][]x[ada]ß");
    let (start, end) = (one.main.start(), one.main.end());
    let refused = step(&mut one, Selection::default(), |doc| {
        change_case(doc, MAIN, start, end, Case::Upper);
    });
    assert_eq!(refused, None);
    assert_eq!(show(&one), "SS[STRASSE][]X[ADA]SS");

    let change = |shown: &str| {
        let mut doc = doc(shown).0;
        doc.begin("Change All", Selection::default());
        let done = doc.change_spelling("teh", "their", true, &mut []);
        let is_done = done.is_ok();
        if is_done {
            doc.commit(Selection::default());
        } else {
            doc.abandon();
        }
        assert_eq!(doc.take_refusal(), None);
        (is_done, show(&doc))
    };
    let now = "their [their] x []their [a their]\n[]their";
    assert_eq!(
        change("teh [teh] x []teh [a teh]\n[]teh"),
        (true, now.into())
    );
    for shown in ["teh [!teh] teh", "teh te[h]", "teh t[]eh"] {
        assert_eq!(change(shown), (false, shown.into()));
    }
}

#[test]
fn tracked_edits_stay_in_the_field() {
    let (mut doc, ids) = doc("x[Ada]y");
    doc.props.track_changes = true;
    let refused = step(&mut doc, Selection::default(), |doc| {
        let at = doc.delete_and_end(MAIN, p(0, 1), p(0, 4));
        doc.insert_text(MAIN, at, "Grace", plain());
    });
    assert_eq!((show(&doc).as_str(), refused), ("x[AdaGrace]y", None));
    for (accept, now) in [(false, "x[Ada]y"), (true, "x[Grace]y")] {
        let mut doc = doc.clone();
        let refused = step(&mut doc, Selection::default(), |doc| {
            doc.resolve_all_changes(accept)
        });
        assert_eq!((show(&doc).as_str(), refused), (now, None));
        assert_eq!(doc.controls_in_text(), ids);
    }
}

/// Two readings of a file have other numbers for the same fields.
#[test]
fn what_controls_are_is_compared() {
    let (one, _) = doc("a[b]c[d]");
    let (mut two, ids) = doc("a[b]c[d]");
    assert!(one.main == two.main && one.has_same_controls(&two));
    assert_eq!(one.saved_difference(&two), None);
    // One that no text has does not count.
    two.add_control(Control::default()).unwrap();
    assert!(one.has_same_controls(&two));
    assert_eq!(two.snapshot_for_save().controls.len(), 2);
    let other = Control {
        tag: "other".into(),
        ..Control::default()
    };
    two.controls.insert(ids[1], Arc::new(other));
    assert!(!one.has_same_controls(&two));
    assert_eq!(one.saved_difference(&two), Some("form fields"));
    // The text is the same, and what is in the field is not.
    let moved = doc("a[bc][d]").0;
    assert_eq!(moved.main.paras[0].text, one.main.paras[0].text);
    assert!(moved.main != one.main);
    two.forget_controls();
    assert!(two.main == doc("abcd").0.main && two.controls.is_empty());
}

/// The text as letters and brackets, with the number of a field in each. An
/// edit finds its place by walking it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Letter(char),
    Open(usize),
    Close(usize),
    Return,
}

#[derive(Clone)]
struct Model {
    tokens: Vec<Token>,
    is_fixed: Vec<bool>,
}

impl Model {
    fn new(shown: &str) -> Model {
        let mut fields = 0;
        let token = |c| match c {
            '[' => {
                fields += 1;
                Token::Open(fields - 1)
            }
            ']' => Token::Close(fields - 1),
            '\n' => Token::Return,
            c => Token::Letter(c),
        };
        let plain = shown.replace('!', "");
        Model {
            tokens: plain.chars().map(token).collect(),
            is_fixed: shown
                .match_indices('[')
                .map(|(at, _)| shown[at..].starts_with("[!"))
                .collect(),
        }
    }

    fn show(&self) -> String {
        let of = |token: &Token| match token {
            Token::Letter(c) => c.to_string(),
            Token::Open(k) if self.is_fixed[*k] => "[!".into(),
            Token::Open(_) => "[".into(),
            Token::Close(_) => "]".into(),
            Token::Return => "\n".into(),
        };
        self.tokens.iter().map(of).collect()
    }

    /// Every place between tokens that is before letter `at`, and the field each
    /// is in.
    fn gaps(&self, at: usize) -> Vec<(usize, Option<usize>)> {
        let (mut letters, mut inside) = (0, None);
        let mut out = Vec::new();
        for (k, token) in self.tokens.iter().enumerate() {
            if letters == at {
                out.push((k, inside));
            }
            match token {
                Token::Open(field) => inside = Some(*field),
                Token::Close(_) => inside = None,
                _ => letters += 1,
            }
        }
        if letters == at {
            out.push((self.tokens.len(), inside));
        }
        out
    }

    fn field_of(&self, k: usize) -> Option<usize> {
        let before = self.tokens[..k].iter().rev();
        let mut edges = before.filter(|t| matches!(t, Token::Open(_) | Token::Close(_)));
        match edges.next() {
            Some(Token::Open(field)) => Some(*field),
            _ => None,
        }
    }

    /// The field that `start..end` is in, or None if that is in none. An error
    /// if it is of two places or locked.
    fn delete(&mut self, start: usize, end: usize) -> Result<Option<usize>, ()> {
        let mut letters = 0..;
        let is_letter = |t: &Token| matches!(t, Token::Letter(_) | Token::Return);
        let gone: Vec<usize> = (0..self.tokens.len())
            .filter(|&k| is_letter(&self.tokens[k]))
            .filter(|_| (start..end).contains(&letters.next().unwrap()))
            .collect();
        let (Some(first), Some(last)) = (gone.first(), gone.last()) else {
            return Ok(None);
        };
        if last - first + 1 != gone.len() {
            return Err(());
        }
        let field = self.field_of(*first);
        if field.is_some_and(|field| self.is_fixed[field]) {
            return Err(());
        }
        self.tokens.drain(first..=last);
        Ok(field)
    }

    fn insert(&mut self, at: usize, text: &str, inside: Option<usize>) -> Result<(), ()> {
        let gaps = self.gaps(at);
        let own = gaps.iter().rfind(|(_, field)| *field == inside);
        let (k, field) = own
            .or(gaps.iter().rfind(|(_, field)| field.is_none()))
            .or(gaps.last())
            .copied()
            .unwrap();
        if field.is_some_and(|field| self.is_fixed[field] || text.contains('\n')) {
            return Err(());
        }
        let token = |c| match c {
            '\n' => Token::Return,
            c => Token::Letter(c),
        };
        self.tokens.splice(k..k, text.chars().map(token));
        Ok(())
    }
}

/// The place of letter `at` of the text, where a paragraph's end is one.
fn place(doc: &Document, mut at: usize) -> Position {
    for (para, p) in doc.main.paras.iter().enumerate() {
        let letters = p.text.chars().count();
        if at <= letters {
            let offset = p.text.char_indices().nth(at).map_or(p.len(), |(k, _)| k);
            return Position::new(para, offset);
        }
        at -= letters + 1;
    }
    panic!("past the end");
}

/// Edits that a list of numbers says, in the document and in the model.
#[test]
fn many_edits_do_as_the_model_says() {
    let (mut made, mut refused, mut replaced) = (0, 0, 0);
    for seed in 0..400u64 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut pick = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % n
        };
        let shown = [
            "Before[Ada]After",
            "[Ada][Ada]",
            "é[漢e\u{301}][]x\n[!no]y[a]",
            "[][a][]",
            "a\n[bb]\nc",
        ][pick(5)];
        let (mut doc, ids) = doc(shown);
        let mut states = vec![Model::new(shown)];
        let mut now = 0;
        for _ in 0..40 {
            let before = doc.main.clone();
            let letters = states[now].tokens.iter();
            let letters = letters
                .filter(|t| matches!(t, Token::Letter(_) | Token::Return))
                .count();
            let (a, b) = (pick(letters + 1), pick(letters + 1));
            let (start, end) = (a.min(b), a.max(b).min(a.min(b) + 4));
            let mut model = states[now].clone();
            let text = ["", "x", "漢", "Ada", "\n", "a\nb"][pick(6)];
            let inside = pick(ids.len() + 1);
            let sel = match pick(6) {
                0 if now > 0 => {
                    now -= 1;
                    assert!(doc.undo().is_some());
                    assert_eq!(show(&doc), states[now].show());
                    continue;
                }
                1 if now + 1 < states.len() => {
                    now += 1;
                    assert!(doc.redo().is_some());
                    assert_eq!(show(&doc), states[now].show());
                    continue;
                }
                0..=2 => Selection::caret(place(&doc, start)).within(ids.get(inside).copied()),
                _ => Selection::new(place(&doc, start), place(&doc, end)),
            };
            let owner = ids.iter().position(|id| Some(*id) == sel.inside);
            let wanted = if sel.is_empty() {
                model.insert(start, text, owner)
            } else {
                let field = model.delete(start, end);
                field.and_then(|field| {
                    replaced += usize::from(field.is_some() && !text.is_empty());
                    model.insert(start, text, field)
                })
            };
            let depth = doc.undo_depth();
            doc.begin("Test", sel);
            let at = doc.delete(MAIN, sel.range().0, sel.range().1);
            match text {
                "\n" => drop(doc.split_paragraph(MAIN, at)),
                "" => {}
                text => drop(doc.insert_plain(MAIN, at, text, plain())),
            }
            doc.commit(sel);
            // To put nothing in is no edit, whatever is there.
            let is_nothing = sel.is_empty() && text.is_empty();
            if wanted.is_err() && !is_nothing {
                refused += 1;
                assert!(doc.take_refusal().is_some(), "{}", states[now].show());
                assert_eq!((&doc.main, doc.undo_depth()), (&before, depth));
            } else if !is_nothing {
                made += 1;
                assert_eq!(doc.take_refusal(), None, "{}", states[now].show());
                states.truncate(now + 1);
                states.push(model);
                now += 1;
            }
            assert_eq!(show(&doc), states[now].show());
            let mut there = doc.controls_in_text();
            there.sort_by_key(|id| ids.iter().position(|other| other == id));
            assert_eq!(there, ids);
        }
        assert_eq!(doc.controls.len(), ids.len());
    }
    assert!(
        made > 3000 && refused > 1000 && replaced > 300,
        "{made} {refused} {replaced}"
    );
}

/// History that is dropped takes its places with it, and none are left behind.
#[test]
fn old_steps_go_and_the_fields_stay() {
    let (mut doc, ids) = doc("a[b]c");
    for k in 0..300 {
        let text = if k % 2 == 0 { "Grace" } else { "Ada" };
        let end = doc.main.paras[0].len() - 1;
        doc.begin("Test", Selection::default());
        let at = doc.delete(MAIN, p(0, 1), p(0, end));
        doc.insert_text(MAIN, at, text, plain());
        doc.commit(Selection::default());
    }
    assert_eq!(doc.undo_depth(), 100);
    assert_eq!(doc.controls.len(), 1);
    while doc.undo().is_some() {}
    assert_eq!(show(&doc), "a[Ada]c");
    while doc.redo().is_some() {}
    assert_eq!(
        (show(&doc).as_str(), doc.controls_in_text()),
        ("a[Ada]c", ids)
    );
}
