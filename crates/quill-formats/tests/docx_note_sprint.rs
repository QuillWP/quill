#[path = "support/note_sprint.rs"]
mod cases;
#[path = "support/pane_history.rs"]
mod panes;
#[test]
fn body_keeps_both_note_parts() {
    cases::exercise(0, &[1, 0, 12, 1], true)
}
#[test]
fn edit_second_footnote() {
    cases::exercise(1, &[0, 1, 12, 1, 2, 0, 2], true)
}
#[test]
fn equal_id_footnote() {
    cases::exercise(1, &[1, 0, 1, 1, 1, 0, 3], true)
}
#[test]
fn equal_id_endnote() {
    cases::exercise(2, &[1, 0, 1, 1, 1, 0, 3], true)
}
#[test]
fn twice_with_body() {
    cases::exercise(3, &[3, 1, 5, 1, 2, 3, 2, 4], true)
}
#[test]
fn edit_after_a_paragraph_with_a_bookmark() {
    for (mode, data) in [(1, [0, 1, 12, 2]), (2, [1, 0, 1, 3]), (3, [3, 1, 5, 2])] {
        cases::exercise(mode, &data, true)
    }
}
#[test]
fn replay_fuzz_seeds() {
    for mode in 1..=3 {
        for seed in [0, 1, 2, 3, 127, 255] {
            cases::exercise(mode, &[seed; 8], true)
        }
    }
}

/// What the fuzz target for programs of edits runs, from numbers that are the
/// same each time.
#[test]
fn replay_programs() {
    let mut state = 0x9e37_79b9_u32;
    for _ in 0..40 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let program: Vec<u8> = (0..41).map(|_| byte()).collect();
        println!("{program:?}");
        cases::program(&program);
    }
}

/// What the fuzz target for panes and Undo runs, the same way.
#[test]
fn replay_panes() {
    let mut state = 0x2545_f491_u32;
    for _ in 0..120 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let program: Vec<u8> = (0..92).map(|_| byte()).collect();
        println!("{program:?}");
        panes::program(&program);
    }
}

/// A citation is pasted in a note and taken out in one visit to the pane, and
/// then the notes are replaced outside the history. The step of the visit has
/// only the source to take back, so it stays.
#[test]
fn a_visit_that_only_brought_a_source_stays() {
    panes::program(&[237, 255, 152, 205, 201, 186, 205, 191]);
}
