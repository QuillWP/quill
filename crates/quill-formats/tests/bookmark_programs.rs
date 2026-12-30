//! What libFuzzer tries of bookmarks, with bytes that are the same each time.

#[path = "support/bookmark_programs.rs"]
mod bookmark_programs;

use bookmark_programs::{aliases, document, spread};

/// The sum of what `run` returns for `count` rows of bytes, some at a time.
fn total(count: u32, len: usize, run: fn(&[u8]) -> usize) -> usize {
    std::thread::scope(|scope| {
        let parts = (0..4).map(|part| {
            scope.spawn(move || {
                let numbers = (part..count).step_by(4);
                let rows = numbers.map(|number| {
                    let mut state = number.wrapping_mul(0x9e37_79b1) | 1;
                    let mut next = || {
                        state ^= state << 13;
                        state ^= state >> 17;
                        state ^= state << 5;
                        (state >> 9) as u8
                    };
                    (0..len).map(|_| next()).collect::<Vec<u8>>()
                });
                rows.map(|row| run(&row)).sum::<usize>()
            })
        });
        let parts: Vec<_> = parts.collect();
        parts.into_iter().map(|part| part.join().unwrap()).sum()
    })
}

#[test]
fn edited_documents_keep_their_bookmarks() {
    assert_eq!(document(&[]), 3);
    let marks = total(400, 100, document);
    assert!(marks > 400 * 4, "{marks}");
}

#[test]
fn only_clear_bookmarks_are_followed() {
    // Each is the number, that of the end and whether that counts, and the name.
    let row = |first: [u8; 4], second: [u8; 4]| [&first[..], &second[..], &[13, 0]].concat();
    let usual = [0, 0, 1, 0];
    assert_eq!(aliases(&row(usual, [6, 0, 1, 3])), 2);
    // A name that says the same, another number that does, and no number.
    assert_eq!(aliases(&row(usual, [6, 0, 1, 2])), 0);
    assert_eq!(aliases(&row(usual, [1, 0, 1, 3])), 0);
    assert_eq!(aliases(&row(usual, [2, 0, 1, 3])), 0);
    assert_eq!(aliases(&row(usual, [13, 0, 1, 3])), 1);
    // The end of the first is in the next paragraph, and that of the other before it.
    assert_eq!(aliases(&row([6, 0, 0, 3], [0, 6, 0, 0])), 1);
    let followed = total(800, 14, aliases);
    assert!((40..800).contains(&followed), "{followed}");
}

/// Of the saves in place that would do without bookmarks, few are refused for those.
#[test]
fn saves_in_place_keep_bookmarks_over_paragraphs() {
    let both = total(160, 90, |data| {
        let saves = spread(data);
        saves.made * 10_000 + saves.refused_alone
    });
    let (made, refused) = (both / 10_000, both % 10_000);
    assert!(made > 300 && refused * 15 < made, "{made} {refused}");
}
