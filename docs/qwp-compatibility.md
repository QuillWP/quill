# .qwp compatibility

A `.qwp` file is Quill's own document, so it must keep opening in every
later Quill. This page is the promise and the rules that keep it. The
format itself is described at the top of
`crates/quill-formats/src/native.rs`.

## The baseline

Format 1.14, which Quill 0.35.0 writes, is the first supported format.
Every later Quill opens any file in format 1.14 or later with nothing
lost, and saving it again keeps everything it held. Files written before
0.35.0 carry no promise: they open if they can.

The format has its own version number, a major and a minor, kept apart
from Quill's own version. `meta.txt` in each file also records which
Quill wrote it.

## Changing the format

- A minor version may only add fields. A file without the new field must
  mean what it meant before: the feature is off, or as it was.
- What an existing field means, and its default when missing, never
  changes. Neither does a value an existing field could already hold.
- Changing what a field means, changing a default or removing a field
  needs a new major version. Avoid it.
- Each new minor version adds its permanent test files (below) in the
  same change, and notes what it adds beside `MINOR` in `native.rs`.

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

`crates/quill-formats/tests/qwp-baseline/` holds `.qwp` files written by
released versions of Quill, built from code at that version's tag, with
no real documents in them. Beside each is a `.txt` file describing what
it must read as. `tests/qwp_baseline.rs` opens each file, compares it
with its description, saves it and checks that it reopens the same.

- The `.qwp` files are never regenerated or edited. A change that makes
  one fail is a broken promise, not a test to update.
- A `.txt` description is regenerated only when the description itself
  changes: the document model gains a field, or `tests/common` describes
  documents differently. Read the diff to be sure that is all that
  changed, and that a new field reads from the old files as its default.
  Run the test with `QUILL_BLESS_BASELINE=1` to rewrite them.
- New files are added for each new minor version, written by the first
  release that writes it.
