//! Exercise merge control flow with generated records and in-memory includes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quill_core::Document;
use quill_core::merge::{Data, merge_interactive, merge_with_includes};
use quill_core::text::from_plain_text;
use std::collections::HashMap;

fn include(name: &str) -> Result<Document, String> {
    match name {
        "intro" => Ok(from_plain_text("«INCLUDE salutation»\n")),
        "salutation" => Ok(from_plain_text("Dear «Name»,")),
        _ => Err(format!("No fixture named {name}")),
    }
}

fuzz_target!(|input: &[u8]| {
    let Some((&flags, values)) = input.split_first() else {
        return;
    };
    let data = Data {
        fields: vec!["Name".into(), "Status".into()],
        records: values
            .iter()
            .take(12)
            .enumerate()
            .map(|(index, &byte)| {
                let status = if byte & 1 == 0 { "Ready" } else { "Hold" };
                vec![format!("Person {index}"), status.into()]
            })
            .collect(),
    };
    let range = (flags & 16 != 0).then(|| {
        let first = (flags as usize >> 5).min(data.records.len());
        (first, first + 2)
    });

    // A simple case with an independent oracle for filtering and order.
    let filter = from_plain_text("«SKIPIF Status=\"Hold\"»«Name»");
    let (filtered, errors) = merge_with_includes(&filter, &data, range, &mut include);
    assert!(errors.is_empty());
    let (first, last) = range.unwrap_or((0, data.records.len().saturating_sub(1)));
    let expected: Vec<_> = data
        .records
        .iter()
        .enumerate()
        .filter(|(index, row)| (first..=last).contains(index) && row[1] == "Ready")
        .map(|(_, row)| row[0].as_str())
        .collect();
    if !expected.is_empty() {
        let actual: Vec<_> = filtered.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(actual, expected);
    }

    let mut template = String::from("«DATA sample»\n");
    if flags & 1 != 0 {
        template.push_str("«SKIPIF Status=\"Hold\"»");
    }
    if flags & 2 != 0 {
        template.push_str("«INCLUDE intro»\n");
    }
    template.push_str("«IF Status=\"Ready\"»Ready«ELSE»On hold«ENDIF» «Name»");
    if flags & 4 != 0 {
        template.push_str("\n«NEXTIF Status=\"Ready\"»Next: «Name»");
    }
    if flags & 8 != 0 {
        template.push_str("\n«ASK Greeting=?Greeting?»«Greeting» «Name»");
    }
    let template = from_plain_text(&template);
    let mut answers = HashMap::new();
    let result = loop {
        match merge_interactive(&template, &data, range, &mut include, &answers) {
            Ok(result) => break result,
            Err(request) => {
                assert!((first..=last).contains(&request.key.record));
                assert!(request.key.record < data.records.len());
                assert!(answers.len() < data.records.len());
                let response = format!("Hello {}", request.key.record);
                assert!(answers.insert(request.key, response).is_none());
            }
        }
    };
    let (merged, errors) = result;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(merged.size().too_large().is_none());
    let (again, again_errors) =
        merge_interactive(&template, &data, range, &mut include, &answers).unwrap();
    assert_eq!(merged.main.paras, again.main.paras);
    assert_eq!(errors, again_errors);
});
