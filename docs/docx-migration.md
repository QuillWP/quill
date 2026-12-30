# Moving from QWP to DOCX

## Convert a document

1. Keep the original. Open the `.qwp` in Quill and review any import warnings.
2. Choose **File > Save As**. Quill suggests the same base name with
   `.docx`. Choose an unused name, especially if you already have a Word copy.
3. Read the warnings before accepting. Close and reopen the DOCX to check
   the saved result. Features absent from the file can still appear in the
   editing window until you close it.
4. Check layout, update fields and compare the result with the original
   before distributing it. Keep the QWP for anything you need to restore.
   Renaming a file does not convert it.

The first **Save** on a freshly opened QWP also opens Save As. After you
choose a destination, Save writes to that file. Choosing the original QWP
explicitly can still replace it. A QWT opens as an untitled document.
To keep a reusable template, keep the QWT.

New documents default to Word unless you already chose another format in
**Settings > Open and Save**.

## Save a document that came from Word

Before first saving edits over a DOCX from another app or one whose app
is unknown, Quill offers **Save a Copy…** by default. Choose a different
name to work on the copy. **Save Anyway** continues with the usual safety
checks. **Cancel** keeps your edits in the window.

Quill records its name and version in the standard application properties
when it can do so safely. It leaves the author and last editor alone on
in-place saves. An unchanged copy keeps the original metadata. An app name
can be missing or out of date, so it only controls this reminder.

Quill never replaces a DOCX with one that holds less. What Save does to a
DOCX you opened depends on the file and on what you changed.

- **Quill can write the whole file again.** Save writes back to the file,
  whatever you changed. This is so for nearly every DOCX that this version of
  Quill saved.
- **You only changed the text or formatting of simple paragraphs.** Save puts
  the changes into the file, updates the application properties and keeps what
  Quill does not show. You can add, split, join and delete paragraphs too, go
  on typing and saving, and undo past a save. This works for files from Word
  and other programs.
- **You changed something else.** Save leaves the file alone and offers
  **Save Converted Copy**, which writes a new file with your changes. Quill
  refuses the original as the place for the copy, also under another name or
  as another format.
- **Nothing was changed.** Save As to DOCX copies the file exactly, unless
  Quill wrote the file and you now have it in another view, which it keeps. A
  template or a document with macros is converted instead.

A simple paragraph is one in the main text, a header, a footer, a footnote, an
endnote or a table that is empty or holds text, tabs, breaks, links and bookmarks. It can have pictures, notes, fields,
equations and content controls too: they stay as they are while you edit the
text around them. Some of its words can be bold or have other formatting, and new text has the look of the text around it. A link keeps its
address and a bookmark its name, whatever you type in them. A new paragraph
has the format of the one it came from, or of the style that follows it. A
bookmark in a paragraph you delete stays in the file, around no text. When two
paragraphs or words are the same and one is in a bookmark, Quill goes by the
one you edited. Undo puts deleted text back in its bookmark, also after a
save, and in the main text also when you then edit the same paragraph before you
save again. Typing the same words again does not.

A header or footer you add becomes a part of the file, and page numbers, the
number of pages, the date and the time you put in text become Word fields.

The text of a footnote or endnote is saved where the file has it. A note keeps
its number, its place and its kind.

With Track Changes on, what you type, delete and format is marked in the file
with your name and the time, as Word marks it, and Word can accept or reject
it. The changes of others stay as they are. Accepting or rejecting changes in
Quill saves too.

A citation can be deleted, in the text, a footnote or an endnote. Its field goes
from the file with the control Word put round it. The other citations, also ones
just like it, and the list of sources stay as they are. Undo past a save puts it
back in the file as it was. After that save took one citation out of a footnote
and did nothing else, you can also type in the main text before you save again.

One link in the main text can be given another address. Only that link goes
there: others that had the same address in the file keep it. Both addresses must
begin with https:// or http://, and it must be the only change since the last save,
but for typing in one other paragraph of the main text.
Undo past the save puts the file back as it was. Undo of the link alone keeps the
typing, and you can type more in the main text before you save again: nothing is
left of the new address. This is only so for the last save, and not once the
document was closed or saved again. The address a link had stays in the file, in a list
that Word does not show, even when no link uses it any more. Do not count on such
a change to take a private address out of a file.

Text beside a comment can be changed. The words the comment is on stay as they
are, and so does what is right beside them, where new text could be meant for the
comment or not.

A plain text field of a form (a content control that Word calls Plain Text) can
be typed in, between its first and last letter. The field, its name and its
look stay as they are. New text right at its edge is saved beside it, not in it:
"Ada" made "Adam" has the "m" after the field. This is only so for a field that
is in a line of text, not locked, not showing its placeholder and not tied to
other data, and whose text all looks the same.

Typing over all the text of a field, of any kind, needs a converted copy. The
file cannot have the new text in the field, and Save does not take the field out
for it. Deleting a field and typing nothing there takes it out, and once that is
saved, new text there is ordinary text. A converted copy has the text of
the form, but not its fields. The original keeps them.

A field or other content control that is locked against deletion stays: Save
does not write a file without it. The text and the look of one whose contents are
locked stay too. The text around either can be changed.

These need a converted copy:

- Typing over all the text of a field of a form or another content control, but
  for a citation's.
- Text in text boxes and in content controls other than those above, and text
  that a field shows. The page numbers from Word's own gallery are often in a
  content control. A field or a content control can be deleted whole, if it
  begins and ends in one paragraph and is not locked against that.
- Adding, changing or moving a citation. Quill shows a citation that is
  written as a simple field (`w:fldSimple`) as text, which cannot be edited there.
- Deleting a citation that is locked, or whose control is locked or holds
  something else too, or deleting any citation in a document with tracked
  changes. The same goes for one that Undo brings back after a save, if you
  edit something before you save again, other than as said above.
- Adding a picture or note, or a field other than those above, or deleting a
  picture or note.
- Text in a note that has a mark of its own, such as an asterisk, in place of a
  number, if the mark is not in a run by itself at the start of the note. The
  same goes for the paragraph of the main text with such a note's mark.
- Section settings, such as a different first page, and going back to the
  header or footer of the section before.
- Changing a header or footer that the file uses for two sections in only one
  of them.
- The words that a comment is on, text typed right beside those or beside the
  comment's mark, and any text in a paragraph where a comment goes over several
  paragraphs, overlaps another or has replies, is on more than plain text, or
  is next to tracked changes. Adding or deleting a comment does too. The same
  goes for a paragraph with a comment whose own text is not where Word looks for it.
- A paragraph in a table of contents or another field that goes over several
  paragraphs.
- Formatting text together with an equation in it.
- Splitting or joining a paragraph that a text box or a floating picture is
  attached to, where that would come to stand somewhere else in Quill.
- Deleting a paragraph with something in it that Quill does not show.
- Adding or removing a link, or changing one other than as said above. That goes
  for its words together with its address, its color, the window it opens in, a
  link in a note, header or field, one to a place in a page, one with a bookmark
  in it, and any link in a document with tracked changes.
- Defining a style, or changing one. See below for giving text a style. Another
  look for a list that a style is in changes that style.
- A character style or a paragraph style given to some text for which the file
  sets the font, size or language of other scripts apart. This is rare.
- Adding, removing or merging the rows, columns and cells of a table, or
  changing their size, borders or shading.
- Splitting, joining or deleting the last paragraph of a section, joining
  text across a table, or deleting the only paragraph between two tables.
- Moving a paragraph that has a bookmark, as Sort does.
- An edit Quill cannot tell from another that would change the file in some
  other way. This is rare: it takes text that is there twice, a bookmark, and
  a command that rewrites whole paragraphs. It is also so when Undo brings text back
  after a save in a paragraph with a bookmark, and you edit that paragraph
  before you save again, if it is in a header, footer or note, or if you typed the
  text and deleted it again before any save.
- Deleting or formatting a content control or an equation while Track Changes is
  on, or a part of what a field shows.
- A paragraph with text that Word marked as moved.
- Any change to a signed document.

If one change in the window needs a copy, Save offers it for all of them.

All other formatting of the simple paragraphs is saved. That is the formatting
of words, of whole paragraphs and of what you type, in links and bookmarks too,
and the styles that you give to paragraphs and words. Some of it has more to it:

- A file need not have all of the styles that Quill comes with, such as the
  headings. The first time you use one, it is added to the styles of the file.
  Undo takes it out again.
- A new list comes after those of the file, and so does one that starts again.
  A list that gets another look is a new one in the file, and its paragraphs
  move to it. The lists that were there stay as they are, for what other
  programs know of them, also when nothing is in them any more.
- Word can measure an indent in characters and spacing in lines. Quill shows
  them as lengths, and one you change is a length from then on.
- Word can fill letters with another color or a gradient in place of their
  color. Quill does not show such a fill, and a new color takes its place, as
  it does in Word.

**Save As** to a new DOCX after typing keeps everything as well, and Save goes
on with the new file. That window will not write over the first file again.

If something else has changed the file since you opened or saved it, Save
leaves it alone and says so, or asks first if it is a file Quill can write
again. Quill compares what is in the file, not only its size and time. To keep
both, use Save As with another name. In a browser,
Quill compares with its own copy, so it does not notice a change made to the
file on the device.

A document reopened after a crash does not know which file it came from, so
Quill will not save it over any existing DOCX that would lose something.
Choose a new name. The document that comes back is Quill's own copy, so it
lacks what Quill did not keep of the DOCX when it opened it. A notice says so if
bookmarks may be missing. Nothing says it again of the fields of a form, which
are ordinary text in it. The original DOCX is as you last saved it and has them all.

Compare a converted copy with the original: read-back
validation checks that a DOCX opens, not that it looks the same.

## What to check after conversion

| Feature | Result in a plain DOCX |
| --- | --- |
| Margin page numbers | The section switch and its two offsets disappear. Use a PAGE field in a header or footer instead. Existing PAGE fields survive. |
| Tables | Extra space above and below a table disappears. Padding inside cells stays. Word can discard an unused indent on a centered or right-aligned row. |
| Floating frames | Overlays use standard frame wrapping set to none. A header drawing's separate instruction to leave extra room for the body disappears. Word may change vertical margin anchors. |
| Tab stops | Custom leader characters become dots. Quill reads decimal tabs back with a period. Check columns aligned on commas or other characters. |
| Index and contents entries | Complete entries use Word XE and TC fields. Entries that cannot be represented as a single field, such as a missing hidden closing semicolon, retain their text without a duplicate field. Word cannot update these entries. Finish the marker in Quill before exporting. |
| Contents and bibliography | A table of contents needs generated content to carry its options. The bibliography's cited-only preference is lost. Check the list after refreshing it. |
| Linked paragraph and character styles | The formatting remains, but the link can be lost. |
| Bookmarks | A converted copy of a DOCX has none, so links and fields in other places that go to one lead nowhere. |
| Cross-references and other fields | REF, PAGEREF and other fields than page numbers, dates and times become the text they showed. Word cannot update them. |
| Fields of a form | Content controls become ordinary text, also locked ones, which can then be changed. |
| Footnotes with endnotes | In a DOCX with both, all notes become endnotes, numbered in one row. |
| Templates and windows | A DOCX is an ordinary document. Quill's template flag, window frame and saved window zoom do not transfer. |

A Save that goes into the DOCX you opened keeps the original's bookmarks, fields, controls and
both kinds of note, as said above. The table is about files Quill writes whole.
These are known differences, not an exhaustive list. Font substitution
and differences in pagination can also change the printed result.

## Being tried

Two things are off unless Quill is started with a switch for tests. They are not
ready for documents that matter.

- `QUILL_BOOKMARKS=1` keeps the bookmarks of a DOCX that Quill can place for certain,
  so a converted copy and a document reopened after a crash have them too.
- `QUILL_FORM_FIELDS=1` keeps plain text fields of a form as fields.

## Reader and test coverage

The editable model is still `quill_core::Document`. The DOCX writer produces
WordprocessingML directly. It writes neither a QWP payload nor the old
`urn:quill:docx:1` extensions. The DOCX reader still accepts the older
marginPageNumbers, overlay, avoidBody, spaceBefore, spaceAfter and inText
markup. A subsequent DOCX save drops the private markup.

Bibliographic source kinds use Word's `b:SourceType` names for DOCX.
The QWP codec owns the old source type numbers, citation style numbers and
source field tags 10–23. They no longer depend on the order of controls
in the source editor. Word's bibliography uses a standard `customXml`
part, so keep that part and its relationships when processing the DOCX.

The QWP and QWT wire format is unchanged. Keep the ZIP and tagged binary
reader in `crates/quill-formats/src/native.rs` for import and recovery.
[QWP compatibility](qwp-compatibility.md) lists versions from 1.14 onward.
The [binary format specification](qwp-format-spec.md) describes the tags.
Earlier files remain best effort. A newer minor version may contain unknown
fields. Use the originating version to export when Quill warns about that.
A higher major version requires a reader that supports it.

For a future standalone converter, reuse `quill_formats::load_reported`,
the DOCX loss checks in `save_warning.rs` and `save_checked` with
`Format::Docx`. Report warnings before writing a separate destination.
Recovery still uses QWP so an interrupted session can retain unsaved state.

`docx/source.rs` keeps the opened file and decides whether a rewrite is safe
by writing the unedited document and comparing every part. The app's
`docx_guard.rs` makes the save decision from it, and `docx_preservation.rs`
tests it. `docx/patch.rs` puts an edit into the file without converting it and
reads the result back, and refuses what it cannot. `docx/cited.rs` compares the
citations for that: by what they cite, as their numbers are not in the file.
`docx/restored.rs` sees to a citation that Undo brought back past a save: it makes
the file before that save again in memory, from `docx/history.rs`, and takes the
typing since as an edit of that. For text that comes back in a paragraph with a
bookmark, `docx/patch.rs` takes only that paragraph from there (`over_earlier`).

Run `cargo test -p quill-formats --test qwp_baseline --test round_trip`.
The released fixtures exercise both the original QWP round trip and DOCX
conversion. The comparison accounts for the known changes above, including
the empty comment story inheriting Normal's tabs in the tab-stop fixture.
Keep the original fixtures and their text descriptions unchanged.
