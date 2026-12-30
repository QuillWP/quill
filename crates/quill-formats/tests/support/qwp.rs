//! The fields in a .qwp, to write files that Quill itself would not.

use quill_formats::zip;

pub type Fields = Vec<(u64, Vec<u8>)>;

fn leb(out: &mut Vec<u8>, mut v: u64) {
    while v > 0x7F {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn number(v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    leb(&mut out, v);
    out
}

pub fn fields(mut b: &[u8]) -> Fields {
    let unleb = |b: &mut &[u8]| {
        let mut v = 0;
        for shift in (0..).step_by(7) {
            let byte = b[0];
            *b = &b[1..];
            v |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                break;
            }
        }
        v
    };
    let mut out = Vec::new();
    while !b.is_empty() {
        let tag = unleb(&mut b);
        let len = unleb(&mut b) as usize;
        out.push((tag, b[..len].to_vec()));
        b = &b[len..];
    }
    out
}

pub fn joined(fields: &Fields) -> Vec<u8> {
    let mut out = Vec::new();
    for (tag, body) in fields {
        leb(&mut out, *tag);
        leb(&mut out, body.len() as u64);
        out.extend(body);
    }
    out
}

/// The file `bytes` with what `change` makes of the fields in its document.
pub fn with_body(bytes: &[u8], change: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let archive = zip::Archive::open(bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for name in archive.names() {
        let mut data = archive.read(name).unwrap().unwrap();
        if name == "document.bin" {
            let body = change(&data[12..]);
            data.truncate(12);
            data.extend(body);
        }
        out.add(name, &data);
    }
    out.finish()
}

/// The file `bytes` with its fields as `change` leaves them.
pub fn changed(bytes: &[u8], change: impl Fn(&mut Fields)) -> Vec<u8> {
    with_body(bytes, |body| {
        let mut body = fields(body);
        change(&mut body);
        joined(&body)
    })
}

/// Change what is in the first field `tag` of `all`.
pub fn within(all: &mut Fields, tag: u64, change: impl FnOnce(&mut Fields)) {
    let (_, body) = all.iter_mut().find(|(t, _)| *t == tag).unwrap();
    let mut inner = fields(body);
    change(&mut inner);
    *body = joined(&inner);
}

pub fn set(all: &mut Fields, tag: u64, body: Vec<u8>) {
    all.iter_mut().find(|(t, _)| *t == tag).unwrap().1 = body;
}
