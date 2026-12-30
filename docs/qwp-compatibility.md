# .qwp compatibility

A `.qwp` file is Quill's own document, so it must keep opening in every
later Quill. This page is the promise and the rules that keep it. The
format itself is specified in `qwp-format-spec.md`, beside this page, and
outlined at the top of `crates/quill-formats/src/native.rs`.

For conversion to Word and settings that change, see
[Moving from QWP to DOCX](docx-migration.md).

## The baseline

Format 1.14, which Quill 0.35.0 writes, is the first supported format.
Every later Quill opens any file in format 1.14 or later with nothing
lost, and saving it again keeps everything it held. Files written before
0.35.0 carry no promise: they open if they can.

The format has its own version number, a major and a minor, kept apart
from Quill's own version. `meta.txt` in each file also records which
Quill wrote it.

## Format versions

| Format | First Quill to write it | Adds |
| --- | --- | --- |
| 1.14 | 0.35.0 | The baseline |
| 1.15 | 0.37.0 | The template flag, the window a document was saved from (where it was, its size and zoom), Word's thin-thick border lines (border styles 7 to 15), Word's cell spacing with the table outline round spaced cells (row tags 15 and 16), and Word's hidden cell end mark (cell tag 13) |
| 1.16 | 0.38.0 | A tab stop's own fill character, repeated as its leader (leader 4, TabStop tag 5), and the character a Decimal tab lines up on (TabStop tag 4) |
| 1.17 | 0.40.0 | CharProps tag 22 identifies imported DOCX field boundaries |
| 1.18 | 0.42.0 | Zotero's citations and bibliographies: a table of their codes (Document tag 19), the text each shows (CharProps tag 23) and Zotero's settings for the document (DocumentProps tag 26). An earlier Quill keeps the text and drops the link to Zotero |
| 1.19 | 0.43.0 | The version of Word whose layout Word uses for a document that came from a .docx (DocumentProps tag 27), charts, SmartArt, shapes and pictures from a .docx that Quill cannot show, kept as Word wrote them (Picture tag 20), highlighted text (CharProps tag 24), and formatting settings of Word's that Quill has nothing for (Document tag 20 and the tags that name one of its sets), the fields of a form (Document tag 21 and Paragraph tag 9), and the bookmarks of a .docx (Document tag 22 and Paragraph tag 10). An earlier Quill shows the document the same, but without the highlights and with a plain gray picture for each kept object, and a .docx it saves asks Word for its newest layout, holds the gray pictures and has none of the settings. The fields of a form are ordinary text there, and a locked one can be changed. Bookmarks, which nothing shows, are skipped and not saved again |

A Quill template (`.qwt`) is a `.qwp` file in every byte, marked with the
template flag. Quill reads either by its contents, so a template opens
under either name; the flag, or the name `.qwt`, makes Quill open a new
Untitled copy of it. Saving as `.qwt` sets the flag and saving as `.qwp`
clears it.

Every file carries the minor version of the Quill that wrote it, whether
or not it uses the newer fields. So Quill 0.36.0, which knows 1.14, opens
every file from a 1.15 Quill with the newer-version warning below. It
skips the template flag and the window, so a template opens there as an
ordinary document under its own name, and every document opens in
0.36.0's own default window. It reads a thin-thick border line, a style
it does not know, as no line, and it skips a table's cell spacing and
outline, so spaced cells share their edges there and the outline is not
drawn. It also skips a cell's hidden end mark, so such a row is a line
taller there.

## Changing the format

- A minor version may only add fields. A file without the new field must
  mean what it meant before: the feature is off, or as it was.
- What an existing field means, and its default when missing, never
  changes. Neither does a value an existing field could already hold.
- Changing what a field means, changing a default or removing a field
  needs a new major version. Avoid it.
- Each change to what a file holds (a field, tag, flag or enum value)
  raises the minor version, at most once per release: a second change
  before the release adds to the same version. The same change notes what
  it adds beside `MINOR` in `native.rs` and in the Format versions table
  above, with the first Quill to write it, and updates the format
  specification to match the code.
- Each new minor version adds its permanent test files (below), written
  by the first release that writes it.

Minor versions may still be added on the way to Quill 1.0, by these
rules.

## A file from a newer Quill

- **Newer minor version:** Quill opens it and shows everything it
  recognizes, then warns that the file was created by a newer version of
  Quill, that opening it here could lose features, and that saving changes
  is at the person's own risk, or better, that they upgrade Quill.
  Fields it does not know are skipped, and saving the file here leaves
  them out.

  Quill 0.35.0 itself has no such warning: it opens a newer minor version
  silently and drops what it does not know when saving. The warning
  starts with the release after it. The release notes of the first Quill
  to write a newer minor version should tell people still on 0.35.0 to
  upgrade before opening its files.
- **Newer major version:** Quill refuses the file and says to open it in
  the newer Quill, because the fields it knows may no longer mean what it
  thinks, so what it showed could be wrong rather than incomplete.

## Permanent test files

`crates/quill-formats/tests/qwp-baseline/` holds files written by
Quill, with no real documents in them:

| File | Format | Written by |
| --- | --- | --- |
| `comments.qwp`, `kitchen-sink.qwp`, `later-features.qwp`, `tracked-changes.qwp` | 1.14 | Quill 0.35.0, from code at its tag |
| `template.qwt` | 1.15 | The release build of the code that became 0.37.0, on 2026-12-13, by Save As > Quill Template from a copy of `later-features.qwp`. Its `meta.txt` says 0.36.0, the version number between releases |
| `tab-stops.qwp` | 1.16 | The 0.38.0 release build, on 2026-12-18, saving a copy of a test document of tab stops with their own fill characters, decimal tabs on a comma and a colon, and optional hyphens |
| `field-markers.qwp` | 1.17 | The release build of the code that became 0.40.0, on 2026-12-21 (the `convert` example of `quill-formats`, built in release, which uses the same writer as Save), converting a small .docx with a locked caption number, an unlocked one, ordinary hidden text and hidden text that only looks like a field end. Its `meta.txt` says Quill 0.40.0 |
| `zotero.qwp`, `zotero-notes.qwp` | 1.18 | The release build of the code that became 0.42.0, on 2026-12-26 (the `convert` example again), converting two small .docx files with made-up works: citations in the text with a bibliography, and citations in footnotes. Their `meta.txt` says Quill 0.42.0 |
| `word-features.qwp` | 1.19 | The release build of the code that became 0.43.0, on 2026-12-30 (the `convert` example again, started with `QUILL_BOOKMARKS=1` and `QUILL_FORM_FIELDS=1`), converting `tests/qwp-pending/word-features.docx`, a small made-up file: bookmarks over two paragraphs, crossing, empty and in a footnote, a form field with each kind of lock, highlights, a kept shape and settings kept for Word. Its `meta.txt` says Quill 0.43.0 |

Beside each is a `.txt` file describing what it must read as.
`tests/qwp_baseline.rs` opens each file, compares it with its
description, saves it and checks that it reopens the same.

- The `.qwp` files are never regenerated or edited. A change that makes
  one fail is a broken promise, not a test to update.
- A `.txt` description is regenerated only when the description itself
  changes: the document model gains a field, or `tests/common` describes
  documents differently. Read the diff to be sure that is all that
  changed, and that a new field reads from the old files as its default.
  Run the test with `QUILL_BLESS_BASELINE=1` to rewrite them.
- New files are added for each new minor version, written by the first
  release that writes it, or by its release build before tagging.

`crates/quill-formats/tests/qwp-future/` holds files as a future Quill
would write them: a newer minor version, which must open with the warning
above and read as the file it was made from, and two newer major versions
(2.0 and 65535.65535), which must be refused. `tests/qwp_future.rs`
checks them, and checks that the format specification's decoder,
`tools/qwp_decode.py`, names the version Quill writes and reads what
Quill writes with no unknown tags.
