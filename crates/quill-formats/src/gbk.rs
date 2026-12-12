//! Plain text in GBK or GB2312 (Simplified Chinese) with no byte-order mark.
//!
//! A file that is not UTF-8 is read as Windows-1252 unless it is clearly
//! Chinese. The test is deliberately strict, because a wrong guess turns a
//! readable Western file into Chinese characters: at least `MIN_PAIRS`
//! two-byte characters, every byte from 0x80 up part of a valid pair, and
//! nearly all of the pairs in the GB2312 area (both bytes 0xA1 or above,
//! where the everyday characters and punctuation are). Western text with
//! accents puts a letter or a space after the accent, so it fails at once.
//! Only the two-byte characters are known: a file with four-byte GB18030
//! sequences is not recognised and is read as before. Other East Asian
//! encodings (Big5, Shift-JIS, EUC-KR) are not guessed either.

use crate::gbk_table::GBK;

const MIN_PAIRS: usize = 4;
/// Out of this many pairs, one may lie outside the GB2312 area.
const OUTSIDE_ONE_IN: usize = 20;

/// The text of `bytes` if it is clearly GBK, else None.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(bytes.len());
    let (mut pairs, mut outside) = (0usize, 0usize);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            out.push(b as char);
            i += 1;
            continue;
        }
        let trail = *bytes.get(i + 1)?;
        if !(0x81..=0xFE).contains(&b) || !(0x40..=0xFE).contains(&trail) || trail == 0x7F {
            return None;
        }
        let c = GBK[(b as usize - 0x81) * 191 + (trail as usize - 0x40)];
        if c == 0 {
            return None;
        }
        pairs += 1;
        if b < 0xA1 || trail < 0xA1 {
            outside += 1;
        }
        out.push(char::from_u32(c as u32)?);
        i += 2;
    }
    (pairs >= MIN_PAIRS && outside * OUTSIDE_ONE_IN <= pairs).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn chinese_text_is_recognised() {
        // "盖闻天地之数，有十二万九千六百岁为一元。" in GB18030, with a newline.
        let bytes = b"\xb8\xc7\xce\xc5\xcc\xec\xb5\xd8\xd6\xae\xca\xfd\xa3\xac\xd3\xd0\xca\xae\xb6\xfe\xcd\xf2\xbe\xc5\xc7\xa7\xc1\xf9\xb0\xd9\xcb\xea\xce\xaa\xd2\xbb\xd4\xaa\xa1\xa3\n";
        assert_eq!(
            decode(bytes).as_deref(),
            Some("盖闻天地之数，有十二万九千六百岁为一元。\n")
        );
    }

    #[test]
    fn western_text_is_never_taken_for_chinese() {
        for text in [
            "caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e, se\u{f1}or ni\u{f1}o, \u{fc}ber gr\u{f6}\u{df}er",
            "\u{201c}quoted\u{201d} \u{2013} dash \u{20ac}5 \u{a9} 2026",
            "Z\u{fc}rich M\u{fc}nchen K\u{f6}ln D\u{fc}sseldorf",
        ] {
            let bytes: Vec<u8> = text
                .chars()
                .map(|c| match c {
                    '\u{201c}' => 0x93,
                    '\u{201d}' => 0x94,
                    '\u{2013}' => 0x96,
                    '\u{20ac}' => 0x80,
                    c => c as u8,
                })
                .collect();
            assert_eq!(decode(&bytes), None, "{text}");
        }
    }

    #[test]
    fn a_broken_or_short_file_is_not_guessed() {
        assert_eq!(decode(b"\xb8\xc7\xce"), None); // ends inside a pair
        assert_eq!(decode(b"\xb8\xc7 ascii \xce\xc5"), None); // too few pairs
        assert_eq!(decode(b"\xb8\x20\xce\xc5\xcc\xec\xb5\xd8"), None); // bad trail byte
    }
}
