//! Generated .docx round trips, from fixed seeds. The generators are shared
//! with the fuzz targets of the same names (see fuzz/README.md).

#[path = "support/docx_markup.rs"]
mod docx_markup;
#[path = "support/docx_model.rs"]
mod docx_model;
#[path = "support/round_trip.rs"]
mod round_trip;

/// `len` bytes from a small generator, so a failure can be repeated.
fn program(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Seeds to run: QUILL_SEEDS, or `normal`. QUILL_SEED runs just one.
fn seeds(normal: u64) -> std::ops::RangeInclusive<u64> {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    match number("QUILL_SEED") {
        Some(seed) => seed..=seed,
        None => 1..=number("QUILL_SEEDS").unwrap_or(normal),
    }
}

/// Runs `exercise` on every seed and lists the ones that failed.
fn each_seed(normal: u64, exercise: fn(&[u8])) {
    let mut failed = Vec::new();
    for seed in seeds(normal) {
        // Longer programs for later seeds: a short one leaves most of the
        // document plain, which makes a failure easy to read.
        let bytes = program(seed, 32 + (seed as usize * 7) % 1500);
        if std::panic::catch_unwind(|| exercise(&bytes)).is_err() {
            failed.push(seed);
        }
    }
    assert!(
        failed.is_empty(),
        "{} seeds failed: {failed:?}",
        failed.len()
    );
}

#[test]
fn generated_documents_survive_docx() {
    each_seed(400, docx_model::exercise);
}

#[test]
fn generated_markup_survives_docx() {
    each_seed(400, docx_markup::exercise);
}
