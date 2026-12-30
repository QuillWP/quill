# Quill

Quill is a word processor built in Rust for the Mac.
The website is [quillwp.com](https://quillwp.com).
New documents default to Word (.docx).
Beta builds do not import earlier versions' settings, dictionary or
document recovery files.

The regular Mac app runs in the App Sandbox, Apple's way of limiting an app to
what you give it. Apps you build from source do not (see Building below).

The sandboxed app opens and saves only the documents you choose. It keeps its
settings, recovery files and crash log in its own folder,
`~/Library/Containers/com.quillwp.Quill/Data/Library/Preferences/`.

Quill remembers the documents and folders you chose, so Open Recent and
reopening work after a restart. A Markdown file's pictures and a Mail Merge
data file sit in a folder you did not choose, so the first time Quill needs
one it asks you to allow that folder, once.

The original offered styles, tables, frames, pictures, footnotes, headers and
footers, outlines, tables of contents and indexes in a 914 KB program that
asked for 2 MB of memory. Quill aims for the same features in a footprint
measured in single-digit megabytes.

Open a .qwp file and choose Save As to make a .docx copy.
Keep the original if you need Quill-specific settings. Word templates and macro files (.dotx, .docm, .dotm, without their
macros), OpenDocument Text (.odt, .ott and flat .fodt, as LibreOffice writes
them) and HTML pages also open.

Every format in **Save As**, including **Text Only (.txt)**, **OpenDocument Text
(.odt)** and **HTML (.html/.htm)**, becomes the active document after saving.
The title changes to the new filename, and subsequent Save commands write to that
file. The previous file keeps its last saved contents. Closing without further
edits does not ask to save the previous file.

Text Only, ODT and HTML show a warning before Save As: they cannot keep every
feature of a `.qwp` document. You can cancel before the file is written.
Richer features stay on screen for the current session, but reopening restores
only what the chosen format saved. Save a `.qwp` copy first when those
features matter.

HTML is one self-contained UTF-8 file with embedded images and CSS. Named
document styles become numbered CSS classes, with their original names
recorded on the paragraphs. Direct font, size, color, bold, italic, underline
and other character formatting becomes inline CSS. Paragraph alignment,
indentation, spacing, basic tables and footnotes are included.

ODT exports the same things as OpenDocument styles, tables, images and notes,
with the document's page size and margins.

These are basic exports. Headers and footers, section columns, positioned
frames, image cropping, print-merge behavior and other advanced layout are not
reproduced. HTML page, date and time fields are placeholders, and browser
printing can paginate differently from Quill.

Markdown (.md, .markdown) opens and saves. A Markdown file opens as an
ordinary document, in the standard font at 12 pt with headings in bold, and
Save As offers Markdown like any other format. Markdown carries headings 1 to
6, bold, italic, strikethrough, links, bulleted and numbered lists, block
quotes, code, rules, tables (with column alignment) and pictures; underline,
superscript and subscript are written as the HTML tags <u>, <sup> and <sub>.
Markdown's lists open as lists and save as bullets and 1, 2, 3 numbering, with
a period or a parenthesis after the number (see Lists below). Web addresses in the text become links when a file is opened.

Saving copies the pictures into a folder beside the file (for Trip.md, a
folder called Trip_images) and names them where they stand, so keep the
folder with the file. Changed pictures get new file names; existing picture
files are never overwritten. Quill writes and syncs each new picture before
giving it its final name. This requires a folder that supports hard links.
If a picture file conflicts, saving stops and
leaves the old Markdown file alone. A picture the Markdown links to on the
web stays a link to it. When a file is opened, pictures beside it or in a
folder under it load on their own. If the file names pictures anywhere else,
Quill leaves them out and asks once whether to load them; Don't Load is the
default, and Show Paths lists the files. Loading copies the pictures into the
document, so load them only from files you trust.

Saving as Markdown first lists what the file cannot carry (fonts, colors,
page layout, headers and footers, footnotes, comments, tracked changes, tab
stops, frames and the like) and lets you cancel. The document you are
editing keeps them, but they are gone the next time the file is opened, so
save a .qwp copy to keep them. In a Markdown file, Return on an empty
paragraph in a quote takes it out of the quote, one level each time.

Quill writes standard Word documents. Margin page numbers, custom tab
leaders and extra space around tables can change or disappear. For details
see [Moving from QWP to DOCX](docx-migration.md).

## Grep, Regex Search and Sed

Edit > Advanced has three pattern tools for people who know `grep` and `sed`.
They are built into Quill and need no other program. All three treat each paragraph as a line.

Patterns use the extended regular expression syntax of Rust's `regex` crate:
`.`, `[a-z]`, `[^0-9]`, `*`, `+`, `?`, `{2,5}`, `|`, `^`, `$`, `\d`, `\w`,
`\s`, `\b`, `(...)` for groups and `(?i)` for ignoring case. Write groups as
`(...)`, not `\(...\)`. `\w`, `\d` and `\b` understand accented and
non-Latin letters. Not supported: look-ahead and look-behind, back-references
inside a pattern (`(a)\1`) and `\p{L}`-style classes. Quill says so when a
pattern uses one.

**Grep** lists the paragraphs that match, with their paragraph numbers.
Click a row, or choose Go To, to select the first match in that paragraph
and scroll to it. Ignore Case, Whole Word (`grep -w`) and Invert Match
(`grep -v`) are check boxes. Only the main text is searched, not footnotes,
headers or comments. Text that tracked changes show as deleted is searched
too.

**Regex Search** is Find and Replace with regular expressions. Find Next
selects the next match after the selection and wraps to the top at the end.
Replace Next changes the selected match, if it is one, and moves to the next.
Replace All changes every match in the document as one step that Undo takes
back. The replacement reads `&` (the whole match), `\1`
to `\9`, `\n` and `\t` as in Sed. A match is within one paragraph, and an
empty match is skipped. Ignore Case and Whole Word are check boxes.

**Sed** runs a script of `s` (substitute) commands on the document. Replace
All runs the whole script as one step that Undo takes back. Replace Next
(or Return) selects the next change the script would make; choosing it again
makes that change and moves to the next one, and at the end it continues from
the top. With several commands it goes through the document with one before
starting the next.

- `s/old/new/` changes the first match in each paragraph, and `s/old/new/g`
  every match. A number flag changes only that match (`s/a/b/2`), and `2g`
  that one and all after it. `i` ignores case.
- Any character can be the delimiter: `s|/usr|/opt|`.
- In the replacement, `&` is the whole match, `\1` to `\9` are groups, `\n` is
  a new paragraph, `\t` is a tab and `\&` and `\\` are the characters
  themselves.
- Put `;` or a new line between commands. Each command works on the text the
  one before it left.
- An address limits a command to some paragraphs: `3s/a/b/`, `3,7s/a/b/`,
  `3,$s/a/b/`, `$s/a/b/` (the last paragraph) and `/word/s/a/b/` (paragraphs
  that match). Paragraph numbers count from 1 and are read when the command
  runs.
- Other sed commands (`d`, `y`, `p` and so on) and `\U`, `\L` in a
  replacement are not supported, and the script is not run if it uses one.

New text takes the character format of the text it replaces.

## Read Aloud on the Mac

**Tools > Read Aloud** speaks the selected text. With only an insertion point it reads the
whole main document. Choosing Read Aloud again replaces what is currently being spoken;
**Tools > Stop Reading** stops it immediately. Quill uses the voices installed in macOS and
does not include voice data of its own.

## Dictation on the Mac

Choose **Edit > Start Dictation** and speak where the insertion point is. Dictation uses the
language, shortcut, microphone and privacy choices configured for Dictation in macOS; Quill does
not record audio or send speech to a recognition service of its own. The dictated passage is one
undoable edit. macOS may ask to enable Dictation the first time it is used.

## Tracked changes

Tools > Track Changes (Command-Shift-E) records insertions, deletions and
character format changes, signed with Your Name from Settings, and dated.

Changed text is shaded in a light tint of its author's color and keeps its own
color and underline, so a change never looks like a link. Format changes have a
lighter tint, deletions are also struck through in the author's color, and a
bar in the margin marks each changed line.

View > Show Changes switches to the text as it would be with every change
accepted. Tools > Review Changes steps through the changes to accept or reject
each one, or all at once. When changes are hidden, Left/Right and
Shift+Left/Right skip deleted text; showing the markup makes those original
characters navigable again. Printing and Save as PDF show changes, or leave them
out, as the window does.

The Review sidebar on the right lists comments and tracked changes together,
in the order they come in the text. Each row says what it is (Comment, Reply,
Insertion, Deletion or Formatting), who made it and when, and a line of its
text. All is the default; Comments and Changes show one kind. The list scrolls
on its own, apart from the document.

Click a row, or the marked text, to select it. The text is shown and marked a
little more strongly, a dotted line joins the row to it, and the row opens. An
open change shows all of its text, everyone who inserted, deleted or formatted
it, and Accept and Reject. An open comment shows its text in a field to edit.
The other rows stay one line. The arrows beside Review's title move to the
previous and next row.

Drag the divider between the document and Review to adjust their widths. The
pane keeps its width when you switch filters or reopen it in the same window,
and the document scrollbar stays at the window's right edge as the divider
moves. While you drag, the pane keeps its current text wrapping; an open
comment rewraps to the new width when you release the mouse.

Initials badges beside changed lines identify their editors. Hover for full
names and change types; click to select a change and reveal it in Review.
Changes sharing a line are grouped in one badge; click again to cycle them. A
plus sign means the group includes multiple authors. Closing Review keeps the
badges available, and View > Comments, or Comments Pane on the Review tab, opens
the pane again or closes it.

Panes at the side or bottom show their text in Normal view. View > Normal,
Outline and Page Layout, chosen while the comments, footnote, header or
footer pane has the keyboard, change the main text's view, and the pane
keeps the keyboard.

Tracked changes are kept in .qwp, .docx and RTF, and Word reads and writes
them the same way. Word's tracked changes to paragraph, table and section
formatting and to table structure are accepted when the file opens, with a
note saying so. Tracked moves open as a deletion and an insertion. Plain
text, the ODT and HTML exports and copies to other programs get the text with
every change accepted.

## Comments

Insert > Comments > Add Comment adds a comment in the Comments pane, signed with your
initials from Settings. With text selected, the comment is about that text, which is shaded.
Insert > Comments > Reply to Comment answers one, and Resolve Comment marks the
thread resolved. You can format text while editing a comment. Edits to
comments are never tracked changes, even with Track Changes on.

View > Show Comments, also on the Review tab, hides the comments' marks and
shading in the text, and shows them again. The comments stay in the document and
in the Review sidebar. Printing and Save as PDF leave the marks out too while they
are hidden. The arrow keys, Backspace and Delete pass over a hidden mark, so they
do not remove a comment you cannot see; deleting a selection removes the comments
in it. Adding a comment shows them all again. The choice is for the window
and is not saved.

Comments travel with the document. In .docx, RTF and ODT each one keeps the
text it is about, its author, initials, date and time, its own paragraphs and
their formatting, and its replies. .docx and ODT keep the resolved state too;
Word's RTF has no resolved state, so it is kept only when Quill reads the file
back.

Tracked changes inside comments, which other programs can write, are accepted
when the file opens, with a note saying so.

## Citations and bibliographies

Quill keeps a list of the sources a document cites. Insert > Manage Sources…
adds, edits and deletes them. Import… reads a BibTeX (.bib) or RIS file from
Zotero, Mendeley, EndNote or a LaTeX project, and skips a source already
listed. Export… writes the list as a .bib file.

A source's tag is the one word citations use to name it. It can't contain
spaces, quotation marks or backslashes, and an imported tag has them changed
to underscores.

Copied text takes its citations with it. Pasted into another document, a
citation brings its source, which is added to that document's list unless the
same work is already there. If another source has its tag, it gets a new one.
Pasted into a header, footer or comment, a citation becomes the text it showed.
In a footnote it stays a citation, in .qwp and in .docx.

Insert > Citation… (Command-Option-C) puts a citation at the insertion point.
Type in Search to narrow the list. On a Mac, Up and Down select a match while
Search keeps focus. Press Enter to cite the selected match, or fill in pages,
a prefix or a suffix first.

Add Another cites a further source in the same citation, and the list moves
on to a source not yet in it. Double-click a citation to change it, or
right-click it for Edit Source… and Convert Citation to Text. On a citation
of several sources, Edit Source lists each of them.

Insert > Bibliography… adds the generated list at the end of the document. Type your own
heading in the paragraph above it. Quill shades the entries on screen. Update Bibliography
refreshes the entries without replacing the heading or the text around them. The
Style menu in Manage Sources sets APA 7, MLA 9, Chicago author-date or IEEE for the whole
document; changing it is one Undo step. Chicago and MLA shorten page ranges as their
manuals do (167-95, 1496-500). A report's Number field, where BibTeX's number goes, is
printed as its report number in APA and IEEE.

Citations, sources and the bibliography are kept in .qwp and .docx, where Word
sees them as its own, and in ODT, where LibreOffice sees citations as
bibliography marks. Quill keeps uncited ODT sources in the document metadata.

RTF, HTML, Markdown and text keep the text each citation shows. Insert >
Convert Citations to Text does that in the document itself.

### Citing with Zotero

If you keep your library in Zotero, Quill can cite straight from it. Click Use
Zotero on the References tab, or turn it on in Settings > View. The ribbon gets
a Zotero tab and the Insert menu a Zotero item, in every document. Click it
again to put them away. A document that already has Zotero's citations shows
them either way.

Zotero must be running on the same computer; nothing is sent anywhere else. If
it is closed when you choose a command, Quill offers to open it. Choose the
command again when Zotero's window shows.

- Add/Edit Citation… opens Zotero's own citation box. The first time, Zotero
  asks for a citation style. With the insertion point in a citation, or beside
  one, it changes that citation.
- Add/Edit Bibliography puts the list of cited works at the insertion point.
- Refresh brings citations up to date with changes in Zotero.
- Document Preferences… changes the citation style. A style that uses notes
  puts each citation in a footnote, and changing back moves them into the text.
- Unlink Citations… turns them into ordinary text, for good.

While Zotero's window is open, Quill waits for it. Cancel puts the document
back as it was before the command. Each command is one Undo step.

These citations are separate from Quill's own, above: Zotero numbers and
formats them, and Quill's Bibliography does not list them. They are kept in
.qwp, and in .docx in the form Zotero uses in Word. Other formats keep only
their text. Put the insertion point in the main text to add one: Zotero
commands do not work inside headers, footnotes or comments.

Quill in a web browser cannot reach Zotero, so it has none of these commands. It
keeps the citations a document already has.

## Document size and damaged files

A document can hold up to 250,000 paragraphs (about 10,000 pages), 32 million
characters of text, a million changes of character formatting and 250,000
table cells, counting its notes, comments, headers and footers. The limit is
the same whatever the format, so anything Quill opens can be saved as .qwp,
.docx or RTF and opened again. A larger file is refused with the reason, and
so is a paste that would take a document past the limit. A document this large
is too big for the ODT and HTML exports, which say so.

Before Save replaces a file, Quill reads the result back. If it couldn't open
it again, the save is refused and the file on disk is left as it was.

A .qwp file must also come back exactly as it was saved, since Quill's own
format keeps everything. If it doesn't, the message says which part changed,
and for the main text Quill selects the first paragraph that came back
different. Retyping it or removing its formatting may let the document save.

Save Anyway saves the document as Quill reads it back, so the file still opens,
and the window then shows what it holds. Undo takes that change back, except
when fonts or pictures changed, which the message says first. The file as it
was is kept beside it with "-backup" after its extension (Report.qwp-backup),
even when backups are turned off.

.qwp files saved by Quill 0.35 or later open in every later version.

A .qwp file saved by a newer version of Quill opens with a warning: this
version shows what it recognizes but could lose features it doesn't know, so
save changes at your own risk, or better, upgrade Quill. Quill 0.35.0 itself
gives no such warning. A file from a much newer version, whose format has
changed in ways this version can't read correctly, is refused instead.

Measurements a file can't sensibly mean, such as margins wider than the page,
are brought within range when it opens: margins shrink to leave room for text.

Old Word 97-2003 `.doc` files, zip archives that aren't documents, and other
files that aren't text are refused with an explanation rather than opened as
gibberish. A file named as a document (.docx, .odt, .qwp) that holds plain text
can be opened as text.

## Clipboard

Copy puts HTML, RTF and plain text on the clipboard. The plain text has list
numbers and bullets written into it. Include Formatted Text in Clipboard
controls outgoing formatted copies.

Paste accepts RTF or HTML formatting, preserving fonts, sizes, colors,
bold/italic/underline, paragraph breaks, common paragraph alignment and
spacing, lists and tables. White or light gray text from another app comes
in as ordinary text color: apps in dark mode copy their text that way, and it
would not show on a white page. Light text on a background of its own keeps
its color. Use **Edit > Paste as Text** (Option-Shift-Command-V
on Mac) to use plain text instead.

**Edit > Paste Special…** (Control-Command-V on Mac, Ctrl+Alt+V elsewhere)
asks which form of the clipboard to paste: Formatted Text, Unformatted Text
(plain text in the insertion point's format, as Paste as Text gives) or, on
the Mac, Picture when another application copied an image. Only the forms
the clipboard holds are offered.

HTML import reads inline formatting and the page's own style sheet. Scripts
never run, and linked style sheets and pictures are never fetched (pictures
carried in the page are kept). RTF supports the richer document structures
handled by Quill's RTF reader.

Cross-document paste remaps fonts and imports conflicting styles under a
Pasted name without changing existing document styles.

## Pictures

Click a picture to select it. Drag any of its eight handles to scale it at its
own proportions, or hold Command to stretch it in the direction pulled. Hold
Control and drag a handle to crop: the frame moves in and the picture stays
where it is.

Right-click a picture for Properties..., Crop in Place and Resize in Place.
Crop in Place makes the handles crop without Control until you choose Resize
in Place or click elsewhere. Properties... (also Format > Picture...) sets the
width, height and scale, with Keep Proportions, and how much to crop from each
edge, and shows the final size as you type.

Charts, SmartArt, shapes without text, and pictures in formats such as EMF
that came in a Word document show as boxes with what they are written inside.
Quill cannot edit, crop or resize them, but you can select, move, copy and
delete one like a picture, and saving as Word or Quill keeps it as Word made
it. One that floats over the text in Word shows as a small gray square where
it is anchored, on screen only. In other formats they become gray boxes or are
left out, and Quill says so first.

A Word document can also have formatting that Quill has nothing for, such as the
language of its text, right to left paragraphs, a wavy underline, text effects,
columns of unequal width or editing restrictions. Quill shows the nearest it has,
a plain underline for a wavy one, or nothing, and keeps the rest when you save as
Word or Quill. When you change what stands for it, the underline say, yours takes
its place. Other formats do not hold it.

Right-click a picture and choose Edit Metadata... for its description (the alt
text a screen reader reads), a caption, a link and a Decorative switch for a
picture a screen reader should skip. Turning Decorative on removes the
description, so OK asks before it does.

The description field shows four lines and scrolls for more. Return presses
OK, and on the Mac Option-Return starts a new line, which the description keeps.

The caption is drawn under the picture, centered and wrapped to the picture's
width, in the Caption style, which you can edit like any style. The link
belongs to the picture, so copying the picture keeps it.

The description and caption are each limited to 1,000 characters, and the link
to 16 KB like any other link. OK says so when one is longer, and leaves the
dialog open with your text to shorten. A picture's description, caption and
link are saved in Quill, Word, OpenDocument, RTF and HTML files (Decorative in
Quill, Word and HTML).

On the Mac, Quill decodes JPEG pictures with the system's Image I/O, which also makes the
screen previews of large photos. Saving a document or exporting PDF keeps the picture's
original JPEG bytes when they are RGB.

## Settings

Changes remain in a draft while you switch panels. **Save** applies all edited settings and
keeps Settings open; **Save and Close** applies them and closes it. **Cancel** or the close
button discards changes since the last save.

Smart Quotes starts enabled and can be turned off in Settings. Advanced lets
you choose 1-50 recent documents (default 10).

On Linux, Advanced also has **Add Icon to App Menu**. It puts Quill in your
desktop's applications, with its icon there and in the dock, at once and for you
only. The entry opens Quill where it is now, so press it again if you move the
program or the AppImage. To take Quill out again, delete
`~/.local/share/applications/quill.desktop` and
`~/.local/share/icons/hicolor/512x512/apps/quill.png`.

Under **Settings > Open and Save > Default Save Format**, choose Word
(.docx), Quill (.qwp) or OpenDocument (.odt) for new documents. Quill uses
Word until you choose another format. It respects an existing choice.
Reset Warnings leaves this setting alone.

Save writes an opened DOCX back to its file when nothing in it would be
lost. For files from Word that covers most changes to text, formatting,
styles, lists, table cells, headers, footers and notes, also with Track
Changes on.
For other changes it offers a converted copy and leaves the original alone:
see [Moving from QWP to DOCX](docx-migration.md). Typing over all of what a
form's field holds is one of them, as the field would be lost. For a QWP, the first Save
suggests a DOCX copy. **Suggest a DOCX Copy for Other Imports** does the
same for RTF, ODT, HTML, Markdown and text. Turn it off to save those
files in place. A format explicitly chosen in Save As remains in effect
for subsequent saves in that window.

Always Make Backup, also in Open and Save, keeps the version a save replaces
beside the document, with "-backup" after its extension: Report.qwp-backup,
Report.docx-backup. Each save replaces the backup with the version before it.
A save that would replace a backup you have open stops and says so.
A backup opens in Quill like the document it copies; Save As offers its
original name.

Lists work the way Word's do. A list's numbers and bullets are not text: Quill
works them out from the list and draws them in front of each item, so they
cannot be selected or typed over. They count again by themselves when items
are added, moved, deleted or change level.

A list has nine levels, each with its own numbers or bullet, indent and text
around the number (1. a. i., or 1.1, 1.1.1 in an outline), as Word defines them.

As in Word, a Normal paragraph that joins a list takes the List Paragraph style, and goes back
to Normal when it leaves the list. Paragraphs in other styles, such as headings, keep theirs.
List Paragraph is a built-in style that shows in the style list once a document uses it. It is
Word's own List Paragraph, so a .docx from Word and a list pasted from Word use the same style.

The Bullets and Numbering buttons on the ribbon put the selected
paragraphs in a list. Paragraphs right after a list of the same kind join it;
paragraphs already all in a list of that kind come out of it. To change a list
to the other kind, right-click it and choose Change to Numbered List or Change
to Bulleted List.

- Return starts the next item. Return on an empty item moves it out a level,
  and at the top level ends the list.
- Backspace at the start of an item takes off its number or bullet and leaves
  the text where it was.
- Tab at the start of an item, or with items selected, moves them in a level,
  and Shift-Tab moves them out.

Format > Bullets and Numbering… shows galleries of bulleted, numbered and
outline lists. A bulleted or numbered look changes the first level of the
selection's list (or starts a list). An outline look sets all nine levels, such
as 1. 1.1. 1.1.1. or "Article I. / Section 1.01". None takes the paragraphs out
of their list.

Customize… changes the list the insertion point is in, one level at a time:
its number format (where %1 to %9 stand for each level's number, which Insert
Level Number puts in), number style, start, when it restarts, legal numbering,
where the number and the text sit, what follows the number, and the style
linked to the level. Font… formats the number or bullet for the selected level.
A preview shows the list as it will number. Apply To This Point Forward makes
the change a new list from the insertion point on.

Right-click an item of a numbered list for Restart Numbering, Continue Numbering
(from the list above) and Set Numbering Value…, which starts a new list at a
number.

General > Start Lists from Typed Markers is on by default. With it, typing `* `, `- ` or `> ` at
the start of a paragraph starts a bulleted list, and `1. `, `1) `, `a. `, `A) `, `i. ` and the
like a numbered one in that style, as Word's AutoFormat does. Tab after the marker starts the
list too; Option-Tab types a plain tab. Undo gives back what was typed.

General > Capitalize First Letter of Sentences is on by default. With it, the
first letter you type in a paragraph, or after a period, exclamation mark or
question mark and a space, is capitalized. English only.

A line break (Shift-Return) does not start a sentence. A period after an
initial, an abbreviation such as e.g. or Mr., or another period (an ellipsis)
does not start one either. Pasted and dictated text is left as it is. Undo
brings back the lowercase letter, so a lowercase letter after a period is still
possible.

On the Mac, General > Correct Spelling Mistakes as You Type is on by default.
When a space, punctuation mark, Tab or Return ends a word, Quill makes the
correction the Mac's spelling service offers, such as "the" for "teh" or
"don't" for "dont", and capitalizes a lone "i" in English. Undo puts back what
you typed, and Quill then leaves that word alone in that window. Words you
added to Quill's dictionary or passed with Ignore All are never changed, nor
are addresses, words with numbers, acronyms, or pasted and dictated text.

Word's lists open as lists and save back to .docx, RTF and ODT as the same
lists, with their levels, restarts, legal and outline numbering and numbering
styles. RTF and ODT files from LibreOffice and other programs keep their lists
too.

HTML's ol and ul lists and Markdown's lists open as lists and save as them.
Numbers HTML cannot show itself, such as 1.1., are written into the page for
browsers, and Markdown keeps bullets and 1, 2, 3 numbering only. Plain text
gets the numbers and bullets written into the text.

Plain text also gets footnote references as their numbers or marks, and
citations as the text they show; page number, page count, date and time
fields in the main text are written as `[Page]`, `[Pages]`, `[Date]` and
`[Time]`, and comment marks are left out.

Lists typed as text in documents from earlier versions of Quill stay text;
select them and use the Numbers button to make them lists. Tools > Renumber
still numbers paragraphs as text, as the original did.

Some Word documents, often text pasted from a web page, use Word's automatic spacing before
and after paragraphs. Quill lays it out as Word does: 14 pt, none between items of one list,
and one 14 pt space, not two, between two such paragraphs. Format > Paragraph shows it as
14 pt. It stays automatic, and saves back to .docx, .qwp and RTF as automatic, until you type
a value for it; after that it is that value. Other formats save it as 14 pt.

A line spacing of Multiple applies to the text of a line, not to a picture in it: a line that
holds text and an inline picture is as tall as the picture needs, plus the extra room the
multiple gives the text.

The Font menu, the ribbon's font list and the font pop-ups in dialogs list each
family once, with a submenu of its faces by their own names, each drawn in that
face: Avenir's Book, Book Oblique, Light, Heavy and so on, not a made-up Bold
and Italic.

A face is kept in the document the way Word names it, so the file opens the
same in Word: Avenir's Light Oblique is the font "Avenir Light" in italic, and
Avenir Book is "Avenir Book". Bold or Italic on a face that has no bold or
italic of its own (Avenir Book has no bold) thickens or slants it, as Word
does. A document from Word that names a face this way ("Avenir Book", "Calibri
Light", "Arial Black") finds that face when it is installed.

The Fonts panel sets the font, style (the faces the chosen font has, by their
own names) and size of new documents. Until you choose one, new documents use
Helvetica on the Mac and Arial on Windows. If that font is not installed, the system font is used instead.

Fonts the system keeps private (the ones whose names start with a dot, such as
the Mac's system font) are left out of the font menus unless Settings > Fonts >
Show Private System Fonts is on. Text copied from a Mac app in one of them
pastes in that font, after a warning that the font will not be available on
other computers.

A font that is not installed shows in the default font, is marked by Edit >
Missing Fonts > Highlight Missing Fonts and stays in the document, so Replace
Missing Fonts can still replace it.

## Two views of a document

Choose **Window → Split Window** to show two independently scrolling panes of
the same document. Drag the divider to resize the panes. Choose **Split Window**
again to rejoin them. On the Mac, **⌘⌥S** also toggles the split.

Choose **Window → New Window** to open another window on the same document.

## Templates

A template is a document you start new documents from, such as a letterhead.
To make one, choose **File → Save As…** and pick **Quill Template (.qwt)** as
the format. Opening a template opens a new Untitled copy of it, and the
template itself is left as it was: saving the copy asks for a name, as for a
new document, and saves it as an ordinary `.qwp` unless you pick another
format.

**File → Open as Template…** opens any document Quill can read the same way,
as a new Untitled copy. On the Mac, the Open dialog's **Open as Copy**
checkbox, at its bottom left, does the same from File → Open.

To change a template, open it, change the copy and save it as **Quill
Template** over the old one.

On the Mac, the Finder shows a template as a pad of pages, where an
ordinary Quill document is a single page.

## Facing pages

Facing pages is a setting of the document. Choose **File → Document Setup** and
enable **Facing Pages** to set **Inside** and **Outside** margins in place of
Left and Right. The gutter adds space to the inside edge on every page. The
margins apply in Page Layout and print output. New documents start with facing
pages off.

Leading table rows marked as repeating headers appear again when the table
continues on another page, including in print and PDF output.

While the document uses facing pages, **View → Page Layout** shows the first
page on the right and the later pages in pairs. **View → Fill Horizontally**
fits the pair to the document pane. With facing pages off, Page Layout is a
single column of pages. Quill documents remember the view when saved.

Turning facing pages off makes the two margins equal, with the gutter added to
them, so the text keeps its width and does not reflow.

## Columns

**Format > Columns** sets the number of columns and the space between them.
Choose One, Two or Three, or type a number of columns, up to 45. Apply To
sets it for the Whole Document or This Section Forward, from the section the
insertion point is in to the end; This Section Forward is available only
when the document has a section break. The same dialog opens from
More Columns on the Layout tab of the ribbon. Columns are always equal in
width. Quill does not yet have a line between columns or columns of
different widths.

## Page borders

**Format > Page Borders** draws a line round each page, outside the text.

- Choose the sides (Top, Bottom, Left, Right, or None and Box) and the line:
  the same shapes, widths and colors as Borders and Shading, with an optional
  shadow.
- Measure From says whether the distance counts from the text or the edge of
  the page. The distance is 0 to 31 points.
- Show On picks all pages, the first page only, or all except the first.
  Behind Text draws the border under the text.
- Apply To sets the Whole Document, This Section Forward or This Section.
  The last two are available when the document has a section break.

A double or thin-thick page border is as thick as the same line around a
paragraph, so a 3 point double border is 9 points in all, as in Word.

Page borders are saved in QWP and DOCX files and opened from DOCX. A
decorative art border from Word keeps its name and saves again, but Quill
draws it as a plain line and says so when the file opens.

## Section margins

Choose **Format → Section** and turn on **Use section margins** to set
margins and a gutter for the selected section. Turn it off to return to
the document settings in **File → Document Setup**. Section margins
are used in Page Layout, print and PDF and are saved in QWP and DOCX.

## Column breaks

In a section with more than one column, **Insert > Break > Column Break**
(Command-Shift-Return, the Insert
tab's Column break button, or the right-click Insert menu) ends the current
column: the text after it starts at the top of the next column. After the last
column it starts the next page, and in a one-column section it acts as a page
break.

Column breaks are saved in QWP, DOCX, RTF and HTML. ODT keeps one as a
paragraph that starts a new column, so the text splits into two paragraphs
there. Markdown and plain text leave it out.

## Headers and footers

In Page Layout view, double-click the space above or below a page's text to
edit its header or footer in place, or to make one. View > Header and Footer
open the one for the page with the insertion point. The rest of the page is
faded while you work. Click in the page's text, press Escape or click Close
to go back, or choose the same command again. One click goes from a header to a
footer or to another page's.

The page decides which one opens: the first page's, the even pages' or the
ordinary one. In a later section the tag also has Same as Previous, which
shares the section before's headers and footers.

In Normal and Outline view, headers and footers open in a pane at the bottom
of the window. So do ones holding a table or a positioned frame in Page
Layout view.

## Page number and page count

**Page Number** shows the number of the page it is on and **Page Count** shows
how many pages the document has, both kept current as the document changes.
The header and footer pane has a button for each, next to Date and Time.

**Insert > Page Number** and **Page Count**, and the Insert tab's Auto text
buttons, put the field at the insertion point: in the text, or in the header
or footer pane when that has the insertion point. Footnotes and comments take
neither.

Page Count shows the pages in the whole document, not the last page number, so
a section that restarts numbering does not change it. It is saved as DOCX
`NUMPAGES`, ODT `page-count` and an RTF `NUMPAGES` field. HTML writes `[Pages]`,
as plain text does for one in the main text, and Markdown leaves it out.

## Frames

**Insert > Frame** (or the Insert tab's Frame button) turns the selected
paragraphs into a frame. In Normal view a frame is outlined with a dotted box;
Page Layout places it on the page. Return inside a frame continues the frame;
Return on an empty framed paragraph takes it out, so you can type after the
frame.

**Format > Frame** sets where the frame sits (left, center or right, and in
line or at the top, center or bottom, relative to the margin, page or column),
its width and its distance from the text, which is how text wraps around it.
Position places it by dragging, and Unframe turns it back into ordinary
paragraphs.

## Hidden text

**View → Hidden Text** shows text formatted as hidden. While it is on, hidden
text also prints and saves into a PDF. Turn it off to hide the text again and
leave it out of the printout. The choice belongs to the program, not to a
document.

Spelling checks the text on screen. While hidden text is shown, it is checked
like any other text, in Tools > Spelling and in the red underlines. While it is
hidden, it is skipped. A word with hidden letters inside it is checked as the
letters that show, and hidden text between two words with no visible space
joins them, as they look. Text deleted by a tracked change is never checked.

## Ligatures

When a font has them, Quill joins ff, fi, fl, ffi and ffl, and also fj, fb, fh,
fk, ft and their ff forms, into single ligature glyphs on screen, in print and
in a saved PDF. Only the drawing changes. The document still holds the separate
letters, so the insertion point, Backspace, selection, copy and paste, spelling
and Find all work letter by letter, and copying or searching a PDF finds the
letters too.

Ligatures are left out when character spacing is not 0, in all caps and small
caps, and where the letters differ in font or formatting.

To draw every letter on its own, turn off **Ligatures** in **Settings →
Fonts**. The choice belongs to the program, not to a document, and applies to
the screen, printing and PDF.

## Platform interface

Document windows open with the ribbon: tabs for Home,
Insert, Layout, View, Review and References. A Table tab
appears while the insertion point is in a table, as it is after you insert one.
Use Zotero, on References, adds a Zotero tab (see Citing with Zotero).
Right-click a picture to crop or resize it or to change its properties and
metadata. The arrow beside Paste, on Home, offers Paste Special and
Paste as Text. Layout holds the document, page and section setup, headers and
footers, columns and borders. References holds the table of contents, footnotes,
citations, the index and mail merge. Each tab holds groups of buttons. Click a tab to
change what the ribbon shows, and click the arrow at the right of the tab bar
to fold the panel away until you click a tab again.

In a narrower window the groups give up the captions of their smaller
buttons one group at a time, starting from the right, and keep the
pictures; hold the pointer over one to see its name. If the groups still do
not fit, arrows at the ends scroll them. The tabs' names shrink when there is
no room for all of them. View > Ribbon shows or hides the
ribbon. Settings > View > Ribbon Size chooses Default (smaller text and icons,
for more buttons in a narrow window) or Large (12-point captions and
large icons, near Word's ribbon); Interface Size scales the whole
window, the ribbon included.

View > Ribbon, or Settings > View > Show Ribbon, hides the ribbon for every
window; the zoom then shows only in the status bar.

A button is dimmed when its command cannot run, exactly when the same
command is dimmed in the menus.

The Help menu opens this guide for your version of Quill and the page for
reporting a problem. On the Mac, its Search field finds any menu command
by name: type part of a name and choose the result, or point at it to see
where it lives in the menus. The Mac's Window menu has Minimize, Zoom
(which makes the window as large as it needs) and Bring All to Front.

On the ribbon's Home tab, click the text portion of Font or Size to type a value. Font names
complete from installed families and individual faces as you type. Press Enter or Tab to apply
the completed font or a size from 1 to 1638 points; Escape cancels. The arrow at the right of
either field opens the visual dropdown of installed fonts or common sizes.

The percentage field at the right of the ribbon's tab bar changes document zoom.
Click the number, type a percentage and press Enter or Tab; Escape cancels an
edit. The dropdown offers 50%, 75%, 100%, 125%, 150%, Custom, Fill Horizontally
and Fill Vertically. Custom focuses the same editable field.

Fit uses the visible page's paper dimensions and the available document
viewport, opens Page Layout if needed, and shows the percentage it applied to
two decimal places. Zoom accepts 10-800%. It does not change saved document
measurements or formatting, and it does not mark the document changed.

A Quill document (.qwp or .qwt) keeps its window: the next time it opens, it
opens where its window was when it was last saved, at the same size and zoom.
If that place is on a display that is no longer connected, the window opens
at the top left of the main screen instead. New documents, and documents in
other formats, open at the default size and at the zoom chosen in
Preferences > View.

The ruler is one band, with the text area shaded between the indent markers. Its upper
left arrow adjusts the first line relative to the other lines. Drag it to the left of the
lower arrow for a hanging indent. The lower left arrow moves both left indents together and
keeps the offset between them. The right arrow adjusts the right indent. An arrow fills in
while you drag it, and a left indent stops at zero.

Click the ruler to set a left tab stop there, drag a stop to move it, and
drag it off the ruler to remove it.
Double-click a stop to open Tabs (Format > Tabs works too). Under
Position is a list of the paragraph's tab stops; choose one to see and
change it, or type a new position and press New to add a stop there.
Delete removes the chosen stop and Delete All removes them all. Type is
Left, Right, Center, Bar or Decimal: a Decimal tab lines up the first of
the character in the Character box under it, a period unless you change
it, so decimals in a column align (a comma or a colon works too). The box
is open only while Decimal is chosen. Fill Character is what fills the
space before the stop: None, dots, dashes, a line, or Character with any
one character of your own in its box, such as `>` or `*`. Dots, dashes
and a line are Word's own leaders and are kept in .docx, RTF and ODT; a
character of your own is kept in .qwp and ODT and becomes dots in .docx
and RTF, and a Decimal tab's other character becomes a plain decimal tab
there. Copying tabbed paragraphs to Word keeps their tab stops and
leaders.

Insert > Optional Hyphen marks where a long word may break. It takes no
room and does not print unless the word breaks there at the end of a line,
where it prints as a hyphen; a typed hyphen always shows, even after the
text reflows. While View > Show/Hide ¶ is on it shows as "¬" with room of
its own, as in Word, so the text may move a little. Its shortcut is
Control-hyphen on the Mac (Option-hyphen still types an en dash) and
Ctrl+Alt+hyphen on Windows and Linux, where Ctrl+hyphen is Zoom Out.

**File > Print Preview…** (Command-Option-I) opens the macOS print panel,
which shows its own preview.

Right-click in a document for editing actions, page and section breaks,
Character, and Paragraph. On macOS, Control-click works too, except on a link
(or a picture with a link), where it asks whether to open the link.
Command-click follows a link on text or on a picture. Clicking inside selected
text preserves the selection; clicking elsewhere positions the insertion point.

Quill opens web (http and https) and mail (mailto) links. A link to a file on
this computer (file:) is never opened: Quill says where it goes and, on OK,
shows the file selected in the Finder, so a link in someone else's document
cannot start a program. That question has "Don't show this again", and
Settings > Advanced > Reset Warnings brings it back.

On a link, the menu has Edit Hyperlink and Remove Link; on other selected text,
it has Hyperlink. In a table it adds Delete (Row, Column, Cell), Insert Cell
Before and After, Split Cell, and Merge Cells when more than one cell is
selected.

The ribbon's font name previews its face. Beside the font size, the Color
pop-up shows the selection's color and offers the original's eight colors, the
colors named in Settings > Colors, and More Colors…, which opens the Character
dialog.

Format > Table Properties, also on a table's right-click menu, gathers the table's settings
under five tabs. OK applies every tab at once, as one Undo step, and changes only what you
changed. The Format button in Insert > Table opens it for the new table, and Cancel then
inserts no table.

- Table: Preferred width sets the width of the whole table, scaling its columns; Alignment and
  Indent from left place it. Options sets the margins inside every cell (Top, Bottom, and Left
  and right); cells with margins of their own keep them. It also has Allow spacing between
  cells, which sets the cells apart, each in a box of its own inside the table's outline.
  Borders and Shading opens that dialog.
  Under Text Wrapping, Around floats the table so that text flows beside it, and Positioning
  sets where it sits. Space Around Table adds room above and below it.
- Row: Specify height sets a height, At least or Exactly. As in Word, the height is the room
  for the text: a row of at least that height also has its cells' padding above and below,
  and a row of exactly that height its padding below. Allow row to break across pages,
  when off, moves a row that does not fit to the next page or column; a row too tall for any
  page still breaks. Repeat as header row repeats the first rows of a table on each page.
- Column and Cell: Preferred width sets the width of the columns or the selected cells. The
  Cell tab also has Vertical Alignment, Text Alignment, and Options, for the selected cells'
  own margins.
- Alt Text: a title and description of the table for people who cannot see it.

Cell margins, the room between a cell's border and its text, are kept in QWP, DOCX, RTF, ODT
and HTML. Space above and below a table is kept in QWP, RTF, ODT, and Quill's DOCX settings.
Other editors may ignore it, though LibreOffice reads it from ODT.

A width can be typed as a length or, with Measure in set to Percent, as a part of the room the
table has. Quill's columns always have a width of their own, so a percentage is turned into
one when you click OK, and unchecking Preferred width leaves the widths as they are.

Spacing between cells is drawn as Word draws it: the cells are twice the spacing apart and
from the outline, each with its own lines, and the table keeps its width. Checking the box
starts with Word's usual 0.02 in and takes the outline from the table's edge; unchecking it
puts the outline back on the edge cells. It is kept in QWP, DOCX, RTF and Word's HTML. ODT has
no cell spacing, so there the cells share their edges and the outline is on the edge cells.

Some tables from Word, often ones pasted into Word from a web page, leave each cell's last line
out of the row's height when that line is empty: the line after a closing line break, or the
last of a cell's empty paragraphs. Quill draws those rows as Word does and keeps the setting in
QWP, DOCX and RTF. It cannot be changed in Quill.

Rows that may not break are kept in QWP, DOCX, RTF, ODT and HTML. A table's title and
description are kept in QWP, DOCX, HTML, ODT and Quill's RTF settings; LibreOffice does not
keep them.

On the Mac and Linux, the length fields in Table Properties and its Options and Positioning dialogs have
up and down arrows (minus and plus on Linux). Widths, heights, indent and the space around a table move in steps of
0.1 in, cell margins and distances from text in steps of 0.01 in, and percentages by 1%; other
units have steps of a similar size. Only Indent from left goes below zero.

A floating table is placed in Page Layout view, Print Preview and printing, as a
frame is; Normal view shows it in the text, where it comes.

Table Positioning takes a place across (Left, Center, Right, Inside, Outside or
a distance) from the margin, page or column, and down (In line, Top, Center,
Bottom or a distance) from the margin, page or the paragraph the table comes
before, with the room to keep between the table and the text on each side. In
Page Layout, dragging the table's move handle puts it elsewhere on its page.
Text flows down one side of a table, even one in the middle of the column. The rows of
another table do not go beside it: those above it stay, and the rest carry on below it.

A floating table does not break across pages: one too tall for a page, or one
holding footnotes, stays in the text. A table near the end of the document, or
nearly as tall as a page, can end up hanging into the bottom margin.

The place of a floating table is kept in QWP, DOCX and RTF, and when it is copied and pasted
into Word and back. ODT and HTML files keep it for Quill; other programs show those tables in
the text.

Drag a vertical cell border to change the widths of the cells on either side, or a row's
bottom border to change its height. A row set to Exactly stays Exactly; any other becomes At
Least, so text still has room. Edit > Undo takes a drag back in one step.

A column can be as narrow as its left and right cell margins and 1 pt of text
(0.16 in with the standard margins in a .docx from Word), in Table Properties or
by dragging. Table Properties says so when a width or margin would leave less,
and changes nothing.

A table from another file with more padding than its cells can hold is drawn
with the padding shrunk to fit, and saved with the padding it had.

A new table has real borders that print, thin and black unless
`table_border_color` or `table_border_dotted` in the settings file say
otherwise. Those are only the starting point: the table keeps its borders, and
Format > Borders and Shading changes them.

Gridlines are a separate screen guide for cells with no border, as in tables
from other programs, and have their own `table_gridline_color` and
`table_gridline_dotted`.

To make numbering part of a paragraph style, edit the style and choose
**Bullets and Numbering…**. Pick a bullet, number or outline preset, or
choose another style's numbering to share its sequence. For an outline,
choose the level this style uses. **OK** saves the style and **Apply**
also gives it to the selected paragraphs. Choose **None** in the
numbering picker to remove numbering supplied by the style.

**Format > Stylesheet...** opens the same list of styles as the Stylesheets
palette. The selector above the list shows **All Styles**, only **Paragraph**
styles or only **Character** styles, and each row starts with the symbol that
marks its kind (a paragraph mark or an A). **Styles in Use** under the list
shows Normal, the styles the document uses and the styles it defines; **All
Styles** adds the automatic ones. Under the list are the chosen style's
description and how many paragraphs use it.

- **+** opens the style editor on a new style made from the selection's
  formatting (a character style when the Character selector is chosen).
  **Edit...** (or a double-click) opens it on the chosen style. The buttons
  work on a character style the way they do on a paragraph style.
- **-** removes a style the document defines (Normal and the automatic styles
  stay). When paragraphs use it, Quill asks what they become: **No Style
  (Normal)** or another style chosen from the menu. **Duplicate** makes a copy
  named "... copy".
- **Apply** gives the style to the selected paragraphs and **Remove Style** puts
  them back to Normal. **Update to Selection** redefines the chosen style from
  the selection's paragraph and character formatting.

Each of these can be undone, deleting included.

**Format > Clear Formatting** puts the selected paragraphs (or the paragraph at
the caret) back to Normal with nothing set by hand: paragraph formatting,
character formatting and character styles are all removed, and the text,
pictures and a table cell's place stay. It is one step to undo. Its key is
Control-Space on the Mac and Ctrl+Space on Windows and Linux. macOS uses
Control-Space to switch input sources when more than one is turned on; turn
that shortcut off in System Settings > Keyboard > Keyboard Shortcuts > Input
Sources to use it in Quill.

The same command is the second choice in the ribbon's style list
(under **No Style**), a row in the Stylesheets palette, and a button in the
Stylesheet list. **No Style** differs: it keeps what was set by hand.

With a character style chosen in the Stylesheet list, its **Clear Formatting**
button, like the matching palette row on the Character tab, clears only the
selected text (its character styles and hand formatting) and leaves the
paragraph alone. With just a caret, the next text typed is plain.

In the style editor, **Paragraph...** edits the style's indents, spacing and
pagination in a dialog of the same kind. The **Character** menu chooses between
**Manual Formatting**, which shows the Character dialog's font, size, color and
effects in the editor itself, and **Character Style**, which shows a menu of the
document's character styles. A **Sample** under the menu shows the formatting.
Neither changes the document until you save.

**OK** saves the style in this document, updating the paragraphs that use it,
and closes the editor; it does not restyle the selection. **Apply** shows the
style on the selected paragraphs as a preview, leaving the editor open;
**Cancel** takes that back and discards edits not yet saved. None of these
writes the document file: use **Save**. Page margins are document settings in
**File > Document Setup...**.

**View > Stylesheets**, or the Stylesheets button on the ribbon's Home and View tabs,
shows and hides the Stylesheets palette: one list of the document's
paragraph styles (marked with a paragraph sign) and character styles (marked with an A),
with **All**, **Paragraph** and **Character** filters. Clicking a style applies it
to the selection. **No Style** removes style assignments while keeping manual
formatting. **Clear Formatting** also removes manual formatting. The style at the
insertion point is highlighted.

The footer's **+** creates a style and **−** deletes a style the document
defines. Double-click a style to edit it, or use **⋯** or a right-click for
**Edit Style...** and **Duplicate**. Deleting a paragraph style in use asks what
its paragraphs become.

Drag the **Stylesheets** header to tear the palette out of the sidebar. Click the inward
arrows in the floating palette's title bar on Mac to dock it again. Drag the
docked sidebar's left edge or a floating window edge to resize it. The sidebar
has an **×** close button, and the floating palette has a system close button.

The floating palette follows the front document. Its visibility, filter and
docked state are saved in settings.

The palette shows Title, Subtitle, and Heading 1 through Heading 3 by default.
It also shows up to two levels beyond the deepest heading used. Header and
Footer appear when their respective stories have content. Footnote Text and
Footnote Reference appear after a footnote is inserted. A table of contents or
an index adds the styles it uses. Custom styles always appear.

Turn on **Show All Styles** at the bottom of the palette to see every style in
the selected tab. Applying a hidden style makes it visible with the checkbox off.

The **Character Style** menu ends with **New Character Style...**, which opens the
character style editor. Saving it closes the editor and returns to the style editor with the
new style listed and chosen; Cancel leaves the menu as it was.

Every document has a built-in **Normal Character** style. New paragraph styles
use it by default and can set their own font, size and emphasis. Choosing a
different character style in the **Character Style** menu layers it over the
paragraph style's character formatting. Choose **Normal Character** again to use the
paragraph style's own formatting.

**Default Font** in **Settings > Fonts** sets the font for **Normal Character**
in newly created documents. Open and saved documents keep
their own fonts. To change **Normal Character** in the current document, edit it from
the **Character** tab of the Stylesheets palette.

The **Character** tab of **View > Stylesheets** lists the document's character styles. To make one,
format and select some text, press **+**, name it and save it. Select other text and
press **Apply**, or click the style in the Stylesheets palette, or choose it at the
caret before typing. The style stores differences from the paragraph's
character defaults, so an emphasis style can inherit the paragraph's font and size.
Bold, italic and similar flags follow DOCX character-style toggle rules.

To change a style, format an example, select it, choose the style in the list and
press **Update to Selection**, or press **Edit...** to change what it sets. Direct
overrides on other text stay in place.

**Remove Style** takes off the named layer; **-** deletes the definition and
leaves its text looking as it does now. Normal is built in and cannot be
deleted. These changes support Undo.

Manage definitions in the main document; existing styles can be applied in
editing panes. Redefinition updates notes, comments and section headers as well
as the main text.

The first link creates a **Hyperlink** style for its normal color and underline.
Later links default to that style; choosing a different color in the link
dialog makes an explicit override for that link. Hover and visited colors
remain properties of each link. Changing only the address of a link leaves the
look of its text as it is. A new address that begins with http:// is not secure,
so Quill asks before it uses it; Cancel goes back to the dialog.

Native files preserve the full named-style model in format 1.7. DOCX and RTF use
named character styles; HTML and ODT exports also carry Quill metadata for
editable round trips, which other programs may discard. Older app versions can
open the native files as direct formatting but lose named-style identity when
saving them.

Existing foreign ODT character styles still import as direct formatting with a
warning; imported style inheritance is resolved when read rather than kept as a
live parent relationship.

Format > Borders and Shading shows a live preview. Click a line in the preview
or use its button to add or select it, then choose a style or color or click
Remove Line. Apply To is Paragraph, Cells or Table. Choose Cells to edit either
diagonal independently. A cell edge that changes is also set on the cell across
it, so a shared edge stays one color. The document shows borders and shading as
you choose them; Cancel puts it back.

A line has a shape, a color and a width. The shapes are None, Solid, Dotted,
Dashed, Double, and nine thin-thick lines that match Word's: Thin-Thick,
Thick-Thin and Thin-Thick-Thin, each with a small, medium or large gap, drawn
beside their names on the Mac. For those the width is the stroke that grows
with it, as Word counts it; the other strokes and the gap are 0.75 or 1.5
points for a small or large gap, and half the width for a medium one. Where two
sides of a paragraph's box meet, each stroke of a double or thin-thick line
joins the matching stroke of the next side, like boxes inside each other.
Width offers 1/4, 1/2, 3/4, 1, 1 1/2, 2 1/4, 3, 4 1/2, 6 and 8 points, each with
its line drawn beside it on the Mac. Custom... shows a field for any width from
1/8 point to 12 points, read as points unless you type another unit; OK refuses
any other width. A dotted line is drawn as round dots as wide as the line,
about one dot's width apart and spread so a dot sits on each corner.

Each side keeps its own width: turn a side on to give it the width shown, or
pick a side and change the width to change only that side. The shape and width
lists show Mixed when the lines they stand for differ; a choice then goes on all
of them.

For cells, Top, Bottom, Left and Right are the outer lines of the cells you
selected (or of the whole table). Inside Horizontal and Inside Vertical are the
lines between them, offered when the cells have something between them. Box
draws the outer lines only; All draws the inside lines too. A line that is not
the same along its length (a thick top edge on one cell and a thin one on its
neighbor) shows as a dash in its box; clicking it makes it one line all along.
A line you leave alone keeps whatever each cell had.

The Background box sets a plain background color (No Color puts it away); gray
percentages are not offered. Imported RGB fills stay exact through native saves,
DOCX, RTF, HTML, ODT and PDF output, and changing only borders keeps the
existing shading. Colored patterns and DOCX theme-only fills without a resolved
RGB value still use a fallback and an import warning. Older app versions can
open the new native files but ignore their added color fields and lose those
colors if they save the document.

When a document uses fonts that are not installed, the message on opening it
can keep them, which stops the message for that document, or replace them, ten
fonts to a page. Edit > Missing Fonts > Replace Missing Fonts does the same at
any time. Highlight Missing Fonts in that submenu marks the affected text on
screen.

In Replace Missing Fonts, Locate Font... adds a folder, an app or a font file as
a font source (see Settings > Font Sources below) and then lists the fonts still
missing. Replace Missing Fonts can offer a font with matching widths, such as
Carlito for Calibri. A Get button beside an available match opens its page on
Google Fonts, after Quill says it is taking you to fonts.google.com, with OK,
Cancel and "Don't show this again". Quill never downloads fonts itself.

A DOCX can name an alternate to display when its original font is unavailable.
When the alternate is also unavailable, the text uses the default font from
Settings. Saving keeps the original font name unless you replace it.

Text typed into a table of contents made editable goes to its headings when you
choose Update Table of Contents, unless lines were added or removed. To rename
headings through six levels, right-click the contents and choose Make Editable,
edit the entry names, then choose Update Table of Contents to make it live
again. The matching headings change together as one Undo step. Later heading
edits continue updating the live contents.

Insert > Table of Contents puts the contents at the insertion point, in a section of its own,
so a cover page or title page can come before it. The text before it ends one section and the
text after it starts another, and choosing it again replaces the contents already there.

Insert > Table of Contents Entry marks selected text, as Word's Mark Table of Contents Entry does,
so a table of contents lists it, among the headings, when its TOC Entries box is ticked
(Headings and TOC Entries are separate boxes, and both are on by default). Insert > Index
Entry does the same for the index. Both save in .docx as Word's own TC and XE fields,
and the index saves as an INDEX field, so Word can update them.

A table of contents, a table of figures or an index made in Word is kept as Word wrote
it: Quill shows its last result and saves it in .docx as the same field, with its
switches (such as an index's tab leader), so Word can still update it.

To bring a table of contents or a table of figures from Word up to date in Quill,
click in it and choose Update on the References tab, or right-click it and choose
Update Table of Contents. With the insertion point elsewhere, Update on the ribbon
updates the first one, unless the document has a table of contents Quill made. The
lines are made again from the headings, styles, marked entries or captions Word's
settings name, with Quill's page numbers. Unlike Quill's own, it does not follow the
headings by itself. Changes typed into its lines are lost, as in Word.

Some can only be updated in Word: one that is locked, is inside a table, or uses a
bookmark or chapter numbers. Quill says so and leaves it alone, as it does when it finds
nothing to list. Word can also list ordinary paragraphs by their outline level, which
Quill does not keep, so Quill asks before it leaves such lines out. An index from Word
is not updated in Quill.

Caption numbers (SEQ fields) are kept as Word last put them. Hidden text, shown with View > Hidden Text, holds the
marks that say where each field starts and ends. Leave them in place.
Quill documents preserve the marks for later DOCX saves. Text and Markdown
exports include the displayed result without the marks.

A document opens in the view it was saved in; Settings > View > In View is for
new documents. Settings > View also has Interface Size and Ribbon Size, and
Advanced has Smart Quotes.

The Custom row of the color palette holds the colors saved in Settings >
Colors, for every document, and then the colors this document uses. Pointing at
a saved color shows its name.

Settings > Spelling > Reset List forgets the words passed with Ignore All, so
they are checked again. It takes effect with Save or Save and Close, and Cancel
keeps the list. The button is dimmed when there are no such words.

Advanced also has Reset Warnings, which brings back every message turned off
with "Don't show this again" and the missing-font warning for documents whose
fonts were kept, including the autosave failure warning, whose checkbox lasts
only until Quill quits. It also clears Default Save Format, so Quill asks for
one the next time it starts. Save or Save and Close applies it.

Every color box opens the same palette. Click a color to use it, or click back
into the dialog to keep the one chosen. The ribbon's Font Color palette works a
little differently: clicking a color marks it and previews it on the selected
text, and **OK** (or Return) keeps it. **Cancel**, Escape or a click outside
closes it unchanged, and a double-click on a color applies it at once.

**Highlight**, the lettered box beside Font Color, puts a color behind the
selected text, or behind what is typed next. It offers Word's highlighter
colors, and **None** takes the highlight off. The same list is **Format >
Highlight**, and the Character dialog and the paragraph and character style
editors have it too. A highlight is as tall as the line
without any extra line spacing, and it prints. It is
kept in .qwp, .docx, .odt, .rtf and HTML files, but not in Markdown or plain
text. Text from another program can have a highlight of some other color: the
Character dialog shows that as **Other** and leaves it alone.

**New...** makes a color in the color panel, adds it to the saved colors so it is
in every palette, and brings the palette back with it marked.

**More Colors...** on a custom color changes it wherever it is used: in the
document's text and styles (one Undo step, "Change Color"), or, for a color
saved in Settings, it changes there. On a standard color it makes a new custom
color.

**Delete** takes the chosen custom color out of the palette, and out of the colors
saved in Settings if it is one. If the text uses it, Quill asks first: **Keep**
leaves the text as it is, **Replace...** opens a Replace Color palette (black to
start, with More Colors... for a color that is not in it), and Cancel changes
nothing. A kept color stays out of the palette until the document is closed;
opened again, the palette lists it as one of the document's colors. The standard
colors cannot be deleted.

Settings > Font Sources loads fonts without installing them. It lists up to
eight sources, each as its name over where it is. A source is a folder, an
application or a single font file (`.ttf`, `.otf`, `.ttc` or `.otc`); a font
file loads just that file, and a file that is not a font is refused.

Add... chooses a new source, Change... replaces the chosen one, and Remove takes
it off the list. "Use Fonts from This Source" switches the chosen source on or
off without removing it. Save or Save and Close applies the changes, and Cancel
leaves the previous settings unchanged. A source that is no longer there (moved,
renamed or deleted) is taken off the list.

On macOS, Add... and Change... accept `.app` bundles: select an application to
use the fonts stored inside it. Quill searches only `Contents/Resources` and
`Contents/Library/Fonts` there, and the folder search depth counts from the
application, so the default of four levels reaches `Contents/Resources/Fonts`.
Increase it for fonts stored deeper inside an application. If the application is
moved, removed or updated, its fonts may no longer be available, and documents
that use them may look different.

When a font family is installed on the system and also in a source, the system's
copy is used; when two sources have the same family, the one added first is
used. A family is taken whole from one place, so two versions of a font never
mix.

So that one source cannot set Quill searching a whole disk, Add... refuses the
top of a disk, the home folder or a folder holding it, the folders the system
already loads fonts from, and the big program and system folders
(`/Applications`, `/System` and `/Library` on macOS). A folder inside one of
them, such as one application, is fine, and so is a font file anywhere but in the
system's own font folders.

One search looks in at most 2,000 folders and takes at most 20,000 font files
across all the sources; when it stops early, Font Sources says so. The sources
are searched in the background, and the new fonts come into use when the search
is done.

Settings > View > Appearance chooses Light, Dark or Auto. Auto, the default,
follows the system's light or dark setting and changes with it while Quill is
running.

In Dark the ribbon, rulers, panes and dialogs go dark, and so does the
document: the page turns near-black, black and automatic text shows white,
white text shows dark, and other colors turn lighter or darker so text stays as
readable against its highlight or shading as it was. Pictures keep their colors.

Only the screen changes. The document keeps its own colors, and printing, Save
as PDF and every saved format are the same as in Light.

Quill uses near-white bars, quiet dividers, roomier controls, grouped tools and monochrome
icons, with blue reserved for active tools. Settings > View > Appearance controls whether
that interface is Light, Dark or Auto.

## Building

    cargo build --release               # target/release/quill
    python3 tools/package.py            # the Mac app, in target/release/Quill.app
    python3 tools/package.py --debug    # a debug build, in target/debug/Quill Debug.app
    python3 tools/package.py --dist     # the disk image to share, in dist/
    python3 tools/package.py --sandbox  # a separate App Sandbox test app
    python3 tools/package.py --web      # the version for a web browser, in target/release/web
    python3 tools/footprint.py          # sizes and memory against the budget
    python3 tools/smoketest.py          # a quick check of a build, offscreen
    python3 tools/fake_zotero.py --open # try the Zotero commands without Zotero
    python3 tools/overnight.py --until 06:00   # the overnight tests

The debug build is a separate program from Quill, with its own settings and
recovery files under the "Quill Debug" profile..

On the Mac, the release package `--dist` makes (the regular Quill) runs in the
App Sandbox. The debug package (`--dist --debug`) does not, so testers can
reach its settings and crash log in `~/Library/Preferences/`. The apps built
beside the source do not either, so tests can run them with a home folder of their
own; `--sandbox` adds a separate sandboxed test app, Quill Sandbox.app (or
Quill Debug Sandbox.app), with its own container.

`tools/overnight.py` is the overnight test run. It checks formatting, clippy and
every test, rebuilds and smoke tests the debug app, then opens every document in
a folder of test documents (`test-documents/` beside the repository, or
`--corpus`) as the app opens it, each with a time and memory limit, and a sample
again in the debug build.

Each run keeps a report in `tests/overnight/runs/`, starting with what got worse
since the run before, and adds new failures to `overnight-test-fails.md` beside
the repository.

After a run ends early, `--resume` carries it on from where it was. With
`--stop-for-fixes` a run ends after any set of tests that found something new
(exit code 3), to be fixed and then resumed.

`--pause`, `--resume`, `--stop` and `--status` control a run in progress, and
`--print-schedule` prints a launchd agent to start it every night. With
`QUILL_OVERNIGHT_MAIL` set (and a password in the keychain, as
`tools/overnight_mail.py` describes), it sends a message when a run starts and
when it ends; that file only sends mail.

Packaging requires Python 3.11 or newer and the Rust toolchain. Without
`--dist` the script builds the app to run in place; with `--dist` it also makes
a disk image. Use `--check` to run formatting, strict lint and tests before
building.

To transfer the source to another machine, run
`python3 tools/package.py --source`. The resulting
`dist/quill-<version>-source.zip` includes source, images, tests, tools, and
language data, including uncommitted working-tree changes. It excludes build
caches, compiled applications, Git history, and generated fuzzing output.
`--with-source` builds both the disk image and the source ZIP; `--output
<folder>` selects a different output directory.

On macOS, Quill uses system hyphenation. Tools > Thesaurus… opens
the macOS lookup panel for the word at the insertion point or selection.
Synonyms depend on the sources enabled in Dictionary settings. To use a
synonym, edit the document after dismissing the panel.

Word's F keys work too: F7 opens Tools > Spelling, Shift+F7 the
Thesaurus, and F1 opens this guide in the browser (Help > Quill Help).
The former keys still work: Option-Command-L for Spelling, and
Control-Command-D on the Mac for Look Up.

Tools > Check Grammar on macOS checks the selection or starts at the insertion
point and continues to the end of the document. Choose Wrap to Beginning to
check the text before the original insertion point. The Grammar window highlights each flagged
sentence in yellow as you move through the results with Find Next and Find
Previous. It shows explanations supplied by macOS. If you edit the document,
run Check Grammar again to refresh the results.

Spelling uses the host OS service and its installed languages. When the Mac is
set to detect the language by itself, Quill checks each word in the language of
its sentence and paragraph; text too short to tell, such as a lone word, passes
if it is right in any of the Mac's languages. Added words
default to Quill's own dictionary. Settings > Spelling provides New and Choose
for custom UTF-8 word lists and an Add New Words To chooser. System Dictionary
is an explicit opt-in, remembered across sessions; the Spelling window also lets
you change that choice.

The Quill dictionary is created on first Add, beside Quill's settings, as
`Quill Dictionary.txt`. It contains one UTF-8 word per line; you can edit it in
a text editor while Quill is closed.

See [docs/release.md](release.md) for making a release.

## License

Quill is available under either the [MIT license](../LICENSE-MIT) or the
[Apache License 2.0](../LICENSE-APACHE). Packaged builds also include
[third-party notices](../THIRD-PARTY-NOTICES.txt) generated from the locked
Cargo dependency set, listing what that platform's build uses. `Quill Licenses`, in the
`Quill` menu on the Mac, shows the MIT and Apache texts and links to those notices.
