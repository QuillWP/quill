# Version history

I'm developing in a separate private repo and tag and squash each version when
I add a new release version, just to keep things readable.

Versions 0.1.0 to 0.14.0 all share the same commit date, 2026-11-05, because
that is when the public repository was created.

## 0.43.0 - 2026-12-30

This prerelease moves Quill's working format from .qwp to Word's DOCX. New
documents are DOCX, and Quill can now save many edits into a Word file while
leaving the rest of it as it was. It also adds highlighting. .qwp files still
open and save. They are now format 1.19: Quill 0.36.0 to 0.42.0 open them with a
"newer version of Quill" warning and show no highlights, and Quill 0.35.0 does
the same without any warning, so update before opening them there. Some small
bugs are known to remain. The Windows and Linux builds have had far less use
than the Mac app, and Intel Mac builds are made but have not been run on an
Intel Mac.

### Downloads

- The builds are not signed yet, so macOS and Windows warn the first time you
  open one. On a Mac, see Apple's
  [Open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/mh40616/mac).
  On Windows, choose More info, then Run anyway; Microsoft explains
  [why the warning appears](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).

### Word as the working format

- New documents default to Word (.docx) unless you chose another format.
  Save offers a DOCX copy for old QWP files.
  New DOCX files omit Quill's private XML. Keep the original when converting.
  See [Moving from QWP to DOCX](docs/docx-migration.md) for known differences.
- .qwp files are now format 1.19. It keeps highlights, and what Quill now keeps
  from Word files: the Word version a file is laid out for, charts and other
  objects, and formatting Quill does not show. It can also hold
  bookmarks and the fields of a form, which Quill only reads from a .docx when it
  is started with a switch for tests (see [Being tried](docs/docx-migration.md#being-tried)).

### Saving Word documents

- Save no longer replaces a DOCX with one that lacks something, such as its
  bookmarks, content controls or data from another program. It saves your change
  in the file, as below, or offers a converted copy and leaves the original as it
  was. Save As on a DOCX you have not changed copies it exactly.
- Before first saving edits over a DOCX from another app or an unknown
  source, Quill offers Save a Copy. Saving edits records Quill in the
  application properties when possible.
- Changes to the text and formatting of simple paragraphs of a DOCX from Word
  or another program are saved into the file while preserving other content.
  That covers styles, lists, table cells, headers, footers, the
  text of footnotes and endnotes, and changes made with Track Changes on. Paragraphs can be added, split, joined
  and deleted, and can hold tabs, links, bookmarks, notes, fields and
  pictures. A bookmark stays with its own text when the same words are next to
  it. Other changes still go into a converted copy. Save leaves a file
  alone when something else has changed it since it was opened. See
  [Moving from QWP to DOCX](docs/docx-migration.md) for what is covered.
- A converted copy still turns cross-references (REF and PAGEREF fields) into the
  text they showed, and leaves out bookmarks and the fields of a form. If a
  document has footnotes and endnotes, all become endnotes. Quill said the
  opposite of the notes when it opened such a file.
- Text beside a comment in a file from Word can be changed and saved in that
  file. The words the comment is on, and text right beside them, still need a
  converted copy.
- Giving a link in the main text of a file from Word another web address is
  saved in that file, if that is all that changed but for typing in one other
  paragraph. Other links with the same address keep it. After Undo of the
  link past that save, typing in the main text no longer stops the next one, and
  the new address does not stay in the file.
- Text typed between the first and last letter of a plain text field of a form
  (a content control) in a file from Word is saved in that field. Text typed
  right before or after the field's text is saved beside the field, not in it.
  Fields that are locked, tied to other data or show a placeholder still need
  a converted copy.
- Typing over all the text of a form's field no longer takes the field out of
  the file. Quill offers a converted copy instead, which has the text but not
  the fields, and the original stays as it is. Deleting a field's text without
  typing anything there still takes the field out, unless it is locked.
- Saving in place no longer takes out a content control that is locked against
  deletion, or changes the look of one whose contents are locked. Quill offers
  a converted copy instead.
- Deleting a citation from a file from Word, in the text or in a note, is saved
  in that file. Only its own field goes. A locked citation, and one in a document
  with tracked changes, still needs a converted copy. After Undo brings one back
  in a footnote, typing in the main text no longer stops the next save.
- Save writes text changed in a DOCX footnote or endnote that has a mark of its
  own, such as an asterisk, back to the file. The mark stays as it is. Where it
  is not clear which words are the mark, Quill still offers a converted copy.
- Text typed at the start of a bookmark in a .docx is now in the bookmark, as
  in Word. Text typed right after a bookmark is still outside it.
- Text typed where the text of a bookmark was deleted is not in the bookmark
  of the saved .docx, even if it is the same text. It was, unless the document
  had been saved in between. Undo still puts the text back in the bookmark, and
  text typed over a bookmark's text is still in it.
- Save no longer asks for a converted copy when Undo brought text back in a
  paragraph with a bookmark after a save, and you then edited that paragraph.

### What Word documents keep

- Word (.docx) files keep more on their way through Quill. Fixed:
  - Tables that touch stay separate when their outlines differ, a merged
    cell with nothing under it keeps its merge, and thick borders and the
    outlines of tables with spaced cells keep their lines.
  - A link in the first line of a table of contents, index or bibliography,
    round an index entry or inside a Zotero citation is no longer lost.
  - A tracked change of formatting on an index entry is kept, and part of an
    index entry that is not hidden is no longer dropped.
  - A footnote's own mark is kept when it is a symbol, and a footnote in the
    header of a section shows its words there.
  - Cells merged across the older way (w:hMerge) are one cell. They came
    apart, the first too narrow to read.
  - Endnotes are numbered 1, 2, 3 in Word too, not i, ii, iii.
  - A section's own header or footer stays its own while it says the same as
    the section before's. It came back as Same as Previous.
  - A footnote whose later paragraph starts with its number twice no longer
    ends there.
  - A comment whose last paragraph mark was deleted no longer joins the next
    comment, and spaces at the start of a comment stay.
  - A bibliography Word laid out as a table keeps its heading when Quill
    updates it.
  - The date a source was accessed is saved, quotation marks in a citation
    become single ones instead of going, and the bibliography styles stay
    Quill's own.
  - A character from Unicode's private range, which Quill uses for its own
    fields and notes, is no longer read as a page number or a note.
  - Text in a character style that uses a symbol font keeps its letters.
  - A file made by or for an older Word keeps that Word's layout, so Word
    breaks its lines and pages where it did before. Every file was marked for
    the newest Word, which could move text and add a page.
  - Charts, SmartArt, shapes without text and pictures Quill cannot show (EMF,
    WMF) are kept when the file is saved as .docx again. They used to be left
    out. Each shows as a labeled box of its size, a horizontal line as a line,
    and one that floats over the text as a small mark that does not print. They
    can be moved, copied and deleted, but not edited.
  - Formatting Quill has nothing for is kept when the file is saved as .docx
    again: the language of text, fonts and sizes for Hebrew, Arabic and Asian
    text, right to left paragraphs, wavy and colored underlines, double
    strikethrough, patterned shading, outline, emboss and other text effects,
    kerning and ligatures, columns of unequal width, vertical centering on the
    page, automatic hyphenation, editing restrictions and more. Quill does not
    show most of it. Formatting changed in Quill takes the place of what it
    stood for. Colors and fonts from the file's theme are still saved as plain
    ones.
- Citations in the footnotes and endnotes of a .docx stay citations when it is
  opened. They were plain text, so a second save lost them.
- A paragraph style followed by itself stays so in DOCX. Headings, Title and
  Caption came back followed by Normal.
- Shapes and charts kept from Word no longer change a little in the file
  each time it is opened and saved.

### Highlighting

- Text can be highlighted: with the Highlight pop-up beside the font color in the
  ribbon, Format > Highlight, or Highlight in the Character dialog and in
  paragraph and character styles. Highlights print, and are kept in every format
  but Markdown and plain text. Those in Word, RTF, OpenDocument and web files,
  which used to be dropped, are read.

### Notes, undo and recovery

- Undo could crash, or leave part of a note in the one before it, after a note,
  comment, header or footer was edited in its pane. Now each visit to a pane is
  one step, such as Undo Footnotes, once the pane is closed or the text has the
  keyboard. Undo of a header's edit also lets the section show the header of
  the one before again, if it did. Undo in the pane is as it was.
- Delete and Backspace in the footnote pane no longer take out a note's own mark
  or join two notes. After Select All each note is left empty, with its number.
  Text cut or copied there is pasted without the marks. Before, such a note lost
  its text, and its number stayed in the document. The same went for text typed
  or pasted in front of the mark, which now goes after it.
- A citation pasted in a footnote brings its source to the document. It had
  neither once the footnote pane was closed, and showed a question mark. In a
  header, footer or comment it is pasted as the text it showed.
- After a crash, Quill reopens only its own recovery files. One that was cut to
  nothing, or holds something else, used to open as a document of its own. It is
  now reported and kept, and a later one with the same name does not replace it.
- A document that comes back after a crash says so if some bookmarks of its .docx
  may be missing from it. The .docx itself is unchanged.

### Links, styles and layout

- The Hyperlink dialog asks before it gives a link an http:// address, which is
  not secure.
- Changing only the address of a link keeps the look of its text. It was given
  the Hyperlink style and an underline.
- A link in a .docx whose address already goes to a place in the page, and that
  also names another place, opens the one in the address, as in Word. Quill
  put both in the address, which then led nowhere.
- Text typed or pasted without formatting over a selection looks like the
  text it replaces, as the toolbar shows. It took the format of the text
  before it, so a bold word typed over was no longer bold.
- Changing a style's contextual spacing, automatic space before or after, or
  frame now also changes the paragraphs in that style and the styles based on
  it. They kept the old setting before. What a paragraph sets differently
  stays.
- A New Column section break before a section with other columns starts a
  page. The new section was drawn over the one before it.
- The rows of a table make way for a floating table on their page: a row that
  would be under it goes below it, with the heading row when that repeats
  there. Quill drew the floating table over them.

## 0.42.0 - 2026-12-27

This beta cites from Zotero, updates tables of contents made in Word, and
closes 14 findings of a security review. It also tidies the ribbon and keeps far
more of a Markdown file the same when it is saved again. Files saved by this
version are .qwp format 1.18: Quill 0.36.0 to 0.41.0 open them with a "newer
version of Quill" warning and keep a Zotero citation's text but drop its link to
Zotero, and Quill 0.35.0 does the same without any warning, so update before
opening them there. The Windows and Linux builds have had far less use than
the Mac app, and Intel Mac builds are made but have not been run on an Intel Mac.

### Downloads

- The builds are not signed yet, so macOS and Windows warn the first time you
  open one. On a Mac, see Apple's
  [Open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/mh40616/mac).
  On Windows, choose More info, then Run anyway; Microsoft explains
  [why the warning appears](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).

### Zotero

- Use Zotero, on the References tab and in Settings > View, adds a Zotero tab
  and Insert > Zotero. From there you can add and edit citations and a
  bibliography from Zotero running on the same computer, refresh them, change
  the citation style and turn them into ordinary text. Styles that use notes put
  citations in footnotes.
- If Zotero is closed, Quill offers to open it.
- Citations are kept in .qwp and in .docx. In .docx they are in the form Zotero's
  own plugin for Word uses, so a document can go between Word and Quill and be
  cited in from either.
- This has been tested with Zotero on the Mac, Windows and Ubuntu, and with
  Zotero's plugin for Word.

### Word documents

- Update Table of Contents works on tables of contents and tables of figures
  made in Word or LibreOffice. The Word field stays in the DOCX, so Word can
  still update it. Opening one no longer warns, unless only Word can update it.
- Opening a DOCX with an index Quill made no longer warns that Word is needed to
  update it when a blank line ends the index. Quill updates that index itself.
- A table of contents gives the right page for a heading that comes straight
  after a page break. It gave the page before.
- A DOCX with two paragraph styles whose names are the same, or differ only in
  capitals ("Normal" and "normal"), keeps both. The second is shown with a
  number, as "normal 2". Before, it took the first one's place, and text could
  open in the wrong font, size or indent.
- INCLUDE in Mail Merge keeps the included document's own pictures, fonts,
  styles, lists, footnotes and comments. Before, it could show the main
  document's picture and font in their place.

### Ribbon and panes

- The ribbon's tabs run Home, Insert, Layout, View, Review, References. Paste
  has an arrow for Paste Special and Paste as Text. Layout starts with Document
  Setup and has Header and Footer, which were on Insert. The Picture tab is
  gone; its commands are in a picture's right-click menu. Marks is on View
  only, Comment on Review only, Hyphenation in the Tools menu and Mail Merge
  Helper in the View menu.
- In a narrow window the ribbon's tab names shrink to fit. Before, the last
  tabs could be cut off or missing, most of all with the Large ribbon.
- Show Comments, in the View menu and on the Review tab, hides comments' marks
  and shading in the text. Show Changes and Show Comments work while a pane has
  the keyboard.
- The Review tab's Comments button is now Comments Pane, and it and View >
  Comments close the pane as well as open it. So do Header, Footer and
  Footnotes.
- The mouse wheel scrolls the lists in the dialogs Quill draws itself, and
  clicking a menu row that has a submenu no longer closes the menu Quill draws.
  The Font menu Quill draws is wide enough for every name in its own font.
- Windows and Linux: there is a little room between the menu bar and the
  ribbon's tabs.
- Windows: the help under a switch in Settings is no longer covered by the
  switch's checkbox.

### Printing and PDF

- Print and Save as PDF show tracked changes and comments as the window does.
  Before, both always printed.
- Hidden text prints while View > Hidden Text is on, as the user guide says.
  Before, it was left out.

### Markdown

- A Markdown file saved, opened and saved again changes in far fewer cases.
  Bold, italic and strikethrough marks beside punctuation or a web address, web
  addresses beside code, text right after a web address, tables side by side, a
  "|" at the start of a line and the marks in a picture's description stay as
  they were.
- Code blocks, headings, rules, tables and later paragraphs inside a list item
  stay in it, even in an item numbered 100 or more. Headings and tables in a
  quote stay in the quote, and lists and quotes inside each other keep their
  places.
- Numbered lists keep their own numbers after an empty item, after an empty
  heading and inside another item. Lists numbered 1), 2), 3) keep the
  parenthesis. A heading that ends in "#" keeps it.
- A document that starts with a rule and has another one further down opens
  again as it was. Before, everything between the two came back as plain text,
  and a picture there was lost at the next save.
- A page break character opens as a space, and many thousands of links in one
  paragraph open quickly.

### Security and privacy

- Text deleted from a footnote or comment with Track Changes on is no longer in
  what Quill copies for other programs.
- A PDF of some of a document's pages no longer holds pieces of text (the
  letters of fi, fl and other ligatures) from the pages left out.
- Three files or selections that closed Quill no longer do: a frame in a very
  narrow column, a list number padded to thousands of digits, and Calculate on
  very many brackets. Four kinds of small DOCX and ODT files made to keep Quill
  busy without end now open or are refused at once.
- A document's font names can no longer add lines to Quill's settings file.
- Linux: saving under a name typed without its extension asks before replacing
  a file of the full name.
- Windows: a link to a file on another computer is recognized however it is
  written, and is not opened as a local file.

### For developers

- Quill can be built to run in a web browser, with touch for tablets, from the
  same code: see [docs/web.md](docs/web.md). It is experimental and not part of
  this release's downloads, but you can try it at
  [quillwp.com/app](https://quillwp.com/app/). It keeps a document's Zotero
  citations but has no Zotero commands.
- The program is split into more crates: drawing, commands and settings
  (`quill-base`), dialogs and native controls (`quill-widgets`) and the document
  view (`quill-view`).

## 0.41.0 - 2026-12-23

This beta brings the first Linux build, for Ubuntu, along with spelling
correction as you type on the Mac and headers and footers edited right on the
page. Files are still .qwp format 1.17, as in 0.40.0. The Linux build has been
tried by hand on Ubuntu 24.04 only, the Windows build has had far less use than
the Mac app, and Intel Mac builds are made but have not been run on an Intel
Mac.

### Downloads

- The builds are not signed yet, so macOS and Windows warn the first time you
  open one. On a Mac, see Apple's
  [Open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/mh40616/mac).
  On Windows, choose More info, then Run anyway; Microsoft explains
  [why the warning appears](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).
- Releases no longer include debug builds. To make one, for a detailed crash
  report, see "A debug build" in the build instructions.

### Linux

- Quill comes for 64-bit Linux desktops with GTK 3, built on Ubuntu 22.04. The
  download is a `.tar.gz` with the program, or an AppImage (one file with the
  whole program in it) in a folder with a README and an install script.
- Settings > Advanced > Add Icon to App Menu puts Quill, with its icon, in the
  desktop's applications and dock. `install-linux.sh` in each package does the
  same from a terminal.
- Dialogs and alerts are GTK windows, in the desktop's own theme, font and dark
  or light look. They can be moved off the text; GNOME keeps alerts fixed to
  their window. Find, Spelling and the others that stay open let the document
  be used beside them. One taller than the screen scrolls. On native Wayland
  (`QUILL_BACKEND=wayland`) Quill still draws them all.
- The start window answers the desktop at once. Before, Quill slept for up to
  30 seconds with only that window open, so it came up slowly or blank and
  Ubuntu said it was not responding.
- After a crash, Quill can ask whether to reopen the documents that were open.
  Before, on Linux it stopped before showing the question, at every start.
- The mouse wheel scrolls the menu bar's Font menu, three fonts a notch as in
  the ribbon's list. Passing over a font with a submenu no longer turns its
  check mark on or off.
- Step-by-step instructions for building on Ubuntu are in
  `BUILD_INSTRUCTIONS_UBUNTU.md`.

### Spelling

- On the Mac, Quill corrects spelling mistakes as you type, using the system's
  corrections. Undo puts back what was typed, and Settings > General turns it
  off.
- On a Mac that detects the language by itself, Tools > Spelling and the red
  underlines check each word in the language of its sentence. Before, common
  mistakes such as "teh" and "dont" passed because another language has those
  words.
- Settings > Spelling > Reset List waits for Save, so Cancel keeps the Ignore
  All words, and it is dimmed when there are none. Before, it cleared them at
  once.

### Headers, footers and stylesheets

- In Page Layout view, double-click above or below a page's text to edit or
  make its header or footer right on the page. A single click there no longer
  opens the pane at the bottom of the window, which Normal view and headers with
  tables or positioned frames still use.
- The ribbon has a Stylesheets button, in Styles on the Home tab and in Show on
  the View tab, that shows and hides the palette. On the Home tab it takes the
  place of the button for the Stylesheet dialog, which is still at Format >
  Stylesheet. View > Stylesheet and the palette's title are now "Stylesheets".

### Find and replace

- Edit > Advanced > Sed works: before, its Apply button and Return did nothing.
  It has Replace Next, which shows each change and then makes it, and Replace
  All.
- Regex Search and Sed always work on the whole document. The Selection choice
  is gone; it could change the whole document when nothing was selected any
  more. Regex Search's Replace is now Replace Next.
- Grep says "1 paragraph matches" for a single result.

### Recovery and wording

- If a recovery file cannot be opened at startup, Quill says so and where the
  file is, instead of leaving the document out without a word.
- If the background recovery save itself fails with a fault, the usual autosave
  warning appears.
- Undo calls a change what its menu does: Numbering and Bullets, Change to
  Numbered List and Change to Bulleted List, Document Setup, and Replace Missing
  Fonts. Find's Special menu says Nonbreaking Space, as the other menus do.

## 0.40.1 - 2026-12-21

This patch cleans up the Windows downloads and changes no program behavior.
Files are still .qwp format 1.17, as in 0.40.0. Intel Mac builds are made but
have not been run on an Intel Mac.

### Windows

- The Windows ZIPs (release and debug) now hold only `quill.exe`, the `data`
  folder with the hyphenation and thesaurus files, `LICENSE-MIT`,
  `LICENSE-APACHE`, `THIRD-PARTY-NOTICES.txt` and `README.md`. The 0.39.0 and
  0.40.0 ZIPs also carried loose icon, picture and file-type files that the
  program never reads, since it has its icons and About artwork built in. The
  Linux package keeps the files its install script uses.

### All platforms

- The About box, the Linux desktop entry, the README and the user guide
  describe Quill on its own terms.

## 0.40.0 - 2026-12-21

This beta is mostly about Word documents and fields: a table of contents,
table of figures or index made in Word now survives a DOCX save as Word's
own field, and locked fields stay locked. It also changes how Spelling and
the status bar follow the document, adds Word's F keys, and fixes a run of
slowdowns and edge cases in long documents. Files saved by this version are
.qwp format 1.17: Quill 0.36.0 to 0.39.0 open them with a "newer version of
Quill" warning, and Quill 0.35.0 opens them without any warning and drops
the new mark when it saves, so update before opening them there. Intel Mac
builds are made but have not been run on an Intel Mac, and the Windows build
has had far less use than the Mac app.

### Word documents and fields

- A table of contents, table of figures or index made in Word stays a Word
  field when saved to .docx, so Word can still update it. Before, only a
  contents list laid out as Quill's own survived, and the rest became plain
  text. An index keeps its switches, so its tab leader and right-aligned
  page numbers survive a Word update. Caption numbers (SEQ fields) are kept
  too. Quill does not update these itself.
- DOCX saves keep locked fields locked and keep nested captions in contents
  lists. A caption beside an index no longer disables the index. Hidden text
  that only looks like a field boundary stays intact.
- The DOCX import notice explains that Word can update the fields after a
  DOCX save. A TOC with Word-specific switches keeps its original field even
  if its section looks like a contents list made in Quill.
- Native format 1.17 remembers which hidden runs mark DOCX fields
  (CharProps tag 22). Text and Markdown exports leave those marks out.
- Quill refuses invalid UTF-8 in native paragraphs, malformed UTF-16 and
  invalid UTF-8 after a byte order mark in text and Markdown files, instead
  of opening damaged text.

### Other formats

- RTF page number and page count fields stay live when the file leaves out
  their cached values.
- After opening an RTF with several sections, saving as RTF or DOCX keeps
  inherited first-page, odd-page and even-page headers and footers with
  their page fields. Quill takes each omitted variant from the preceding
  section.
- ODT saves keep tab alignment and leaders, including the dotted leaders and
  right-aligned page numbers in contents entries.
- Saving an ODT document warns when its headers or footers would be left
  out, and asks again if they change after a save you accepted. Moving the
  same text between headers, footers or sections triggers a fresh warning.
- ODT bibliography source types are read as BibTeX reads them, so a
  periodical, report, thesis, web page and the other types no longer become
  a miscellany.
- HTML saves write one link anchor for a link across many formatting runs,
  not one per run. A link with 1,000 one-letter runs wrote 2.1 MB before and
  writes 67 KB now.
- Markdown saves finish writing each picture before giving it its name. If
  reopening a file after granting picture access fails, Quill reports the
  error and stops opening the document.

### Spelling and counting

- Spelling follows what is on screen. Hidden text is checked, in Tools >
  Spelling and in the live underlines, while View > Hidden Text shows it,
  and skipped while it is hidden. Words with hidden letters inside are read
  as the letters that show.
- If you edit the document or undo an edit while Spelling is open, Quill
  asks you to run Spelling again before using the old result.
- Spelling keeps a Unicode prefix and the letter it belongs to together,
  Change All edits each matching paragraph in one pass, and checking
  continues up to the original starting point after a replacement changes
  the length of an earlier word.
- Tools > Word Count is gone. The status bar already shows the words,
  paragraphs and characters of the whole document live, and the words of a
  selection. The dialog's lines count and footnote column are not replaced.
  The status bar keeps a count per paragraph and recounts only what an
  edit touches, so typing in a very large document no longer recounts all
  of it.

### Interface

- Word's F keys: F7 opens Tools > Spelling, Shift+F7 the Thesaurus (the
  Mac's Look Up panel) and F1 Help. The menus show these keys. The former
  keys still work, unlisted: Option-Command-L for Spelling, and
  Control-Command-D on the Mac for Look Up. On Linux the menu bar also
  binds F4 (Repeat) and Shift+F3 (Cycle Case) to the right keys at last.
- Ribbon buttons that borrowed another command's icon (Previous Change,
  Reply, Review, Paste as Text, Stylesheet, Column Break, Header, Footer and
  the Table of Contents and Bibliography updates) have icons of their own.
- Heading styles in new documents use the same default font as Normal
  (Helvetica on the Mac, Arial on Windows), so a new document on Windows no
  longer reports a missing Helvetica on every save. Existing documents keep
  their fonts.
- Check Grammar is left out of the Tools menu on Windows and Linux, where
  it does not exist, instead of showing greyed out.
- With tracked changes in the document, the strip kept for change badges no
  longer cuts a page short and leaves a blank gap beside the Review sidebar
  when the page is wider than the window. The badges are drawn over the
  page's edge then.
- On macOS, reopening the Open dialog no longer adds to its width.

### Speed and safety

- Pasting paragraphs with many pictures no longer processes every run for
  each picture, and spelling replacements stream through each paragraph once.
- Undo keeps the saved version when a live table of contents updates after
  saving.
- Saving or closing a document no longer hides autosave failures in other
  windows, and Quill warns if it cannot remove an old recovery copy.
- Footnotes rewrap when hidden text or tracked change visibility changes.

### Under the hood

- Long functions across the program were split into smaller ones, and the
  length cap is now 125 lines. Behavior is meant to be unchanged.
- One-command fuzz runners for macOS and Windows, and new fuzz corpora for
  contents and index documents, RTF page fields and ODT tab stops.

## 0.39.0 - 2026-12-18

This beta adds the first Windows build, a ZIP for 64-bit Windows tested on
Windows 10, and the Windows fixes that came from its first hands-on test. On
the Mac the only visible change is that Format > Default Font is gone.
Files are still .qwp format 1.16, as in 0.38.0. Intel Mac builds are made
but have not been run on an Intel Mac, and the Windows build has had far
less use than the Mac app.

### Windows

- Closing the last window quits Quill. Before, the window stayed on screen
  and Quill kept running; the spell checker is now released before the
  process exits so it does not wait on a call that can no longer be
  answered.
- Message boxes and file dialogs belong to the document window. They open
  centered on it and stay in front, and the window keeps drawing and is not
  marked "Not Responding" while they are up.
- A new window stays hidden until its menu and size are set, so it shows at
  its final size. The note about missing fonts or other changes in an
  opened document comes up after the document has drawn.
- Settings, Style, Character Style, the citation source dialogs and the
  other dialogs with a list open as Windows dialogs with Windows controls,
  instead of being drawn inside the document window in the Mac's style.
  Bullets and Numbering, whose gallery Quill draws itself, is still drawn
  by Quill.
- The README, KNOWN-ISSUES.md and the website describe the first Windows
  build and what it lacks: no document type is registered for .qwp and
  .qwt files, spelling needs Windows' spelling pack for the language,
  Grammar and Read Aloud are Mac only, and printing has had little
  testing.

### All platforms

- Format > Default Font is gone from the menus. The default font is set in
  Settings > Fonts, as before.
- The settings file is written only when a setting changes, instead of
  several times a session with the same contents.
- The event log (when switched on) says "waiting for an answer" while a
  dialog is up, instead of reporting a freeze every two seconds.

## 0.38.0 - 2026-12-18

This beta makes the ribbon Quill's only toolbar, with tabs in the usual
order (Home, Insert, Layout, References, Review, View), a Table tab and
the missing buttons, and gives every command one name and one shortcut
table, with the keys most word processors use. Markdown opens and saves
again. The Tabs dialog gains any fill character and decimal tabs on any
character, Insert > Optional Hyphen arrives, and there is a Help menu.
Files saved by this version are .qwp format 1.16: Quill 0.35.0 to 0.37.0
open them with a "newer version of Quill" warning, so update before
opening them there. Intel builds are made but have not been run on an
Intel Mac.

### Ribbon and menus

- The ribbon is now the only toolbar, on the Mac, Windows and Linux. The
  classic formatting, paragraph and standard toolbars, Edit > Customize
  Toolbar and Settings > Toolbar are gone, and so are their settings
  (old settings files still open; the unused lines are ignored). View >
  Ribbon and Settings > View > Show Ribbon show or hide it. Windows uses
  the same drawn ribbon as the Mac in place of its native toolbar.
- The ribbon's tabs are Home, Insert, Layout, References, Review and View.
  Citations became References and gained the table of contents,
  footnotes, the index and mail merge. A Table tab appears in a table
  (insert and delete rows and columns, merge and split cells, borders,
  properties). Home gains Paste Special, Paste Text, Clear Formatting and
  Show/Hide ¶; Insert gains Hyperlink, Comment, Header and Footer; Layout
  gains Hyphenation.
- The ribbon greys out the same commands the menus do, from one table:
  Cut and Copy without a selection, Change Case without a selection,
  Update Table of Contents without one, the Review tab's change buttons in
  a document with no tracked changes, table and picture commands outside a
  table or picture, and so on.
- Every command has one set of names, kept in one table: its menu label,
  the full name its tooltip shows and its ribbon caption, so a button and
  its menu item can no longer disagree. Several use the names people
  know from other word processors: Strikethrough (was Strikethru),
  Increase and Decrease Indent (Nest and Unnest Paragraph), Bullets and
  Numbering on the ribbon, Mail Merge and Mail Merge Helper (Print Merge),
  File > Properties (Summary Info), Align Left, Center, Align Right and
  Justify, and Superscript and Subscript. View > Show/Hide ¶ is one
  checked item instead of switching between Show ¶ and Hide ¶. Repeat's
  menu item no longer shows a dialog's "…".
- A Help menu with Quill Help (this version's user guide) and Report a
  Problem. On the Mac it is the system's Help menu, so its Search field
  finds any menu command. Elsewhere About, Licenses and Check for Updates
  stay in it. The Mac's Window menu gains Zoom and Bring All to Front.
- Edit > Paste Special… is back (Control-Command-V on the Mac,
  Ctrl+Alt+V elsewhere). It offers Formatted Text, Unformatted Text and,
  on the Mac, Picture, as the clipboard allows.
- Fill Horizontally and Fill Vertically are one pair of commands, in the
  View menu, the zoom pop-up and the ribbon's View tab (which called it
  Fit Width). Both fit the visible page and move to Page Layout.
- Format > Default Font… is back. It left the menus by accident in
  0.31.0, when the font commands were regrouped; it opens Settings at
  Default Font.
- File > Print Preview… and Insert > Time are in the menus; the first had
  only its shortcut and the second only its ribbon button.
- Tools > Thesaurus… is called that on the Mac too (it read "Thesaurus
  (Look Up)").
- The ribbon's View Comments, Header and Footer buttons show pressed
  while their pane is open, as Footnotes did, and Crop and Resize show
  which one is on for the selected picture. The One, Two and Three
  Columns buttons each show their own number of columns; all three showed
  two.
- Page Break, Column Break, View Footnotes, Settings and Insert Citation
  show their shortcuts on the ribbon's tooltips and in the context menu,
  not only in the menu bar. Settings shows Ctrl+, on Windows and Linux,
  where it always worked, and Insert Citation shows Command-Option-C.

### Keyboard

- The common word-processor shortcuts (Command on the Mac, Ctrl
  elsewhere): L, E, R and J align left, center, right and justify; K is
  Hyperlink; Y is Redo (Command-Shift-Z still works); Shift-8 shows and
  hides ¶; Shift-K is Small Caps, Shift-A All Caps, Shift-H Hidden Text,
  Shift-D Double Underline, Shift-W Word Underline, Shift-L Bullets and
  Shift-N the Normal style; Option-1, 2 and 3 apply Heading 1 to 3;
  Option-F inserts a footnote and Option-L checks spelling. Increase
  Indent is Control-Shift-M on the Mac and Ctrl+M on Windows; Shift-M
  decreases it. Several of these keys did something else before (Shift-K
  was All Caps, Shift-H Small Caps, Shift-N Increase Indent,
  Shift-L/C/R/J alignment).
- Repeat moves to F4 (on a Mac keyboard, Fn-F4 unless the function keys
  are set to act as standard keys).
- Format > Clear Formatting has a key: Control-Space on the Mac,
  Ctrl+Space on Windows and Linux (where it was Nonbreaking Space on
  Linux, which keeps Alt+Space).
- Bold, Italic and Underline take only Command-B, I and U; with Shift
  added they no longer toggle too.
- Formatting keys toggle over the whole selection: Bold, Italic, the
  underlines, Strikethrough, Small Caps, All Caps, Hidden, Superscript and
  Subscript turn on for the whole selection unless all of it has the
  format, then off (before, the first selected character decided, so a
  selection starting in bold text lost its bold). Center, Align Right and
  Justify on paragraphs already aligned that way return them to the left.
- Linux: Ctrl+R is Align Right again; it toggled the ruler. Full Screen
  no longer shows a key that could not work there. On Windows and Linux,
  Insert > Break > Page Break's shortcut now reads Shift+Num Enter, the
  keypad's Enter key that it takes; it read Shift+Enter, which makes a
  line break.

### Tabs and hyphens

- The Tabs dialog lists the paragraph's tab stops under Position, then
  Type, Fill Character, and New, Delete All and Delete. A Decimal tab
  lines up on the character in the Character box under it (a period by
  default; a comma or colon works too), open only while Decimal is
  chosen. Fill Character is None, dots, dashes, a line, or any one
  character of your own. .qwp format 1.16 keeps both; .docx and RTF keep
  the dot, hyphen and line leaders and decimal tabs.
- Copying paragraphs with tab stops into Microsoft Word keeps the tab
  stops and their leaders: Quill's clipboard HTML now carries them in
  the form Word reads, where Word used to turn them into spaces. Pasting
  Word's HTML into Quill keeps them too.
- Insert > Optional Hyphen, Control-hyphen on the Mac and Ctrl+Alt+hyphen
  on Windows and Linux. With Show/Hide ¶ on, optional hyphens show as
  "¬" with room of their own; before, they could not be seen at all.

### Markdown

- Markdown (.md and .markdown) opens and saves again, and Save As offers
  it. A Markdown file opens as an ordinary document in the standard font,
  and saving as Markdown lists what the file cannot carry first. The
  Markdown Source and WYSIWYG views, and the Markdown fonts in Settings,
  which were hidden while Markdown was on hold, are gone.
- A file that names pictures outside its folder asks whether to load
  them, with Don't Load as the default and Show Paths to list them.
- Headings open at their sizes (they had opened at body size), and a file
  Quill saved no longer changes when it is opened and saved again: nested
  lists keep their kind and numbers, quotes and lists inside list items
  stay there, code blocks stay apart, link addresses, backslashes,
  backticks, runs of asterisks and control characters are written the
  same way each time, and Heading 4 and 6 no longer gain bold marks. A
  picture used more than once is written as one file.

### Files and pasting

- Footnotes in RTF files written by LibreOffice (`{\*\footnote ...}`)
  open with their text; Quill used to drop the note and keep only its
  mark. A footnote or comment mark whose note an RTF file leaves out now
  gets an empty note.
- A .docx Quill saves always holds each footnote and comment its text
  refers to (an empty one where the document has none), so Word no longer
  reports such a file as unreadable.
- Text Only (.txt) saves no longer carry Quill's own marker characters:
  footnote references are written as their numbers or marks, citations as
  their text, fields as `[Page]`, `[Pages]`, `[Date]` and `[Time]`, and
  comment marks are left out.
- Text pasted from an app in dark mode (Notes, Mail and others copy it
  white or light gray) comes in as ordinary text color, so it no longer
  disappears on a white page or shows near-black in dark mode. Light text
  on a background of its own keeps its color.
- Paste and Paste as Text say "The Clipboard is empty." (or that it holds
  no text) instead of doing nothing.

### Commands that did the wrong thing

- Insert > Page Number and Page Count put the field at the insertion
  point in the text, and it shows the page it is on. They used to open
  the footer and insert only if it was empty. In a header or footer pane
  they insert there as before; footnotes and comments take neither.
- In a header, footer, footnote or comments pane, page, column and section
  breaks, Insert Comment, Table of Contents and Index are greyed out, on
  the ribbon, in the menus and from the keyboard. They used to put a break
  or a table of contents in the pane's text, and a comment made there left
  its mark without the comment.
- Accept Change and Reject Change are greyed out unless the insertion
  point is at a tracked change or the selection holds one. Next and
  Previous Change still need only a change somewhere in the document.
- Index Entry and Table of Contents Entry are greyed out when the
  selection spans paragraphs, and say why if run from the keyboard.
  Insert Frame is greyed out when every selected paragraph is framed
  already, and says so if run from the keyboard.
- Insert Table keeps the exact column width it showed when it is left as
  it was. It used the rounded width the field displays, which could make
  a table of many columns slightly wider than the text.
- The Footnote dialog no longer shows the Separator, Cont. Separator and
  Cont. Notice buttons, which were always disabled.

### Platforms

- These packages are for the Mac; there are no Windows or Linux packages.
  Two errors that stopped the Linux source from compiling are fixed, and
  there Check for Updates and Help open their pages in the browser as on
  the Mac, but this release has not been built on Linux.

## 0.37.0 - 2026-12-16

This beta adds Quill templates (.qwt) and Format > Page Borders, and draws
tables, borders and pages much more as Word does: Word's thin-thick lines,
one line where two cells meet, Word's cell spacing and row heights, and
page breaks closer to Word's. A document reopens in the window it was saved
from. Settings > View > Ribbon Size adds a Large ribbon near Word's size,
and a file that trips a bug in one of Quill's readers is refused instead of
closing Quill. Files saved by this version are .qwp format 1.15. Intel
builds are made but have not been run on an Intel Mac.

### Templates and documents

- Templates: Save As offers Quill Template (.qwt). Opening a .qwt opens a
  new Untitled copy, leaving the template as it was, and the copy saves as
  a new document. File > Open as Template, or Open as Copy in the Mac's
  Open dialog, opens any document as a new Untitled copy. Files saved by
  this version are .qwp format 1.15, so Quill 0.36.0 warns that they come
  from a newer Quill. On the Mac, a template shows in the Finder as a pad
  of pages.
- A .qwp or .qwt document reopens where its window was when it was saved,
  at the same size and zoom. A window saved on a display that is no longer
  connected opens at the top left of the main screen. New documents and
  other formats open at the default size and the zoom chosen in
  Preferences: Quill no longer carries the last window's size and zoom
  over to every new window.
- Use as Default in the Document dialog no longer makes the document's
  template flag or view the default for new documents.
- The document center that opens when Quill starts without a file has an
  Open... tile before New Document. Left and Right arrows move between the
  two tiles, and Tab steps through both and the recent documents. Its
  recent list shows each document's name with the icon the Finder shows for
  its kind of file, and no longer the folder it is in; a name too long for
  the row ends in an ellipsis. It lists the same documents as File > Open
  Recent, as many as Settings > Advanced asks for, where it used to stop at
  10. Past 10 documents the list scrolls, with the wheel or trackpad and
  as the arrow keys and Tab move through it. In both, two documents with
  the same name show the folder each is in after it, written from the home
  folder (`Letter.qwp - ~/Documents/Work`), or in full outside it.
  A recent document that cannot be found (moved, deleted, or on a disk
  that is not connected) shows greyed with an amber warning beside it.
  Right-clicking a recent row offers Open, Remove from Recent and Clear
  Recent, and Delete takes the picked row off the list. The window's text
  is in the system font. VoiceOver reads the tiles and recent rows,
  follows the arrow keys and Tab, and opens a choice with VO-Space
  (experimental, not yet tried by a VoiceOver user).
- Opening a recent document that is no longer there says it could not be
  found and may have been moved, renamed or deleted, and offers Remove from
  Recent, where it used to show the system's "os error 2".
- The status bar says "Autosaving..." while a recovery copy is written and
  "Autosaved" for a few seconds after. A changed document with no file yet
  says to save the file.

### Tables, borders and page layout

- Format > Page Borders sets page borders for the whole document or by
  section, and .docx page borders now open.
- Borders and Shading and Page Borders offer Word's nine thin-thick
  lines (Thin-Thick, Thick-Thin and Thin-Thick-Thin, with a small, medium
  or large gap), each shown beside its name on the Mac. They are drawn
  with Word's own strokes and gaps, measured from its PDFs, as shapes
  that stay sharp at any zoom and in print. They open from and save to
  .docx, RTF and .qwp; .odt keeps the two-stroke ones and saves the
  three-stroke ones as double lines. A .docx thin-thick border used to
  open as a double line. They need .qwp format 1.15: Quill 0.36.0 opens
  such a file without those lines.
- Dotted borders are round dots as wide as the line, about one dot's width
  apart and spread so a dot sits on each corner, on screen, in print and
  in PDF. They used to be one-pixel dots at every width.
- Where two table cells meet, side by side or one above the other, the
  edge has one line, chosen as Word chooses it: a solid line over a
  dotted or dashed one, then the heavier (its width times its style's
  weight), and the other cell's lines stop at it. Where a page cuts a table, each row keeps its own line. Both cells' lines used
  to be drawn on top of each other, which looked muddled when they
  differed. A cell's double and thin-thick lines now meet at its corners
  like a paragraph box's, and the on-screen gridlines are hidden where a
  border is drawn.
- Table rows make room for the lines along their top and bottom, as
  Word does: each line takes its whole width, on top of the cell
  padding, so the text clears it. A heavy line between two rows used to
  run over the text of the row it did not come from.
- Word's cell spacing: a table whose cells Word sets apart, as in many
  forms and SOP templates, now opens with each cell in a box of its own
  inside the table's outline, spaced and placed as Word draws it, and
  keeps it through .qwp, .docx, RTF and HTML. Quill used to draw such a
  table as an ordinary grid of shared lines. Table Properties > Table >
  Options has Allow spacing between cells, as Word's Table Options does.
- A row's height set as At least or Exactly is the room for its text,
  as in Word: at least that height and the cells' padding above and
  below it, or exactly that height and the padding below. Quill used to
  count the padding inside the height, so such rows in tables with top
  or bottom cell margins came out shorter than Word's (8 pt short in
  tdf123104.docx). Dragging a row's bottom still moves it with the
  pointer.
- Rows from Word that are set to hide their cells' end marks (`hideMark`,
  common in tables pasted from web pages into Word) are as tall as Word
  draws them: a cell's last line is left out when it is empty, as after
  a closing line break or below empty paragraphs. Quill used to draw
  such rows a line taller, and much taller with space after. Kept in
  .qwp, .docx and RTF.
- Paragraph borders are drawn at each side's own width, and the text
  makes room for them. They were drawn at the style's usual width (1 pt
  for a solid line) whatever width the dialog or the file gave.
- The strokes of a double or thin-thick paragraph border meet the next
  side's strokes at the corners, as in Word, instead of crossing them.
- A double page border is as thick as Word draws it, three times its
  width (9 pt for 3 pt), where Quill drew it as thick as the width.
- Page layout is closer to Word's: space before a paragraph is left out at the
  top of a page, the space between two paragraphs is the larger of the space
  after one and before the next (not the sum), and a tab no longer makes a
  line taller than its text. A paragraph that starts with a
  page break no longer needs room for that break, so a full page does not
  push it onto a page of its own, and its list number is drawn on the line
  after the break. With more than single line spacing, the
  extra room under the last line of a page may hang into the margin.
- Floating pictures and text boxes on a page that ends at a manual page
  break stay on that page instead of moving to the next one.
- A line holding only a picture is as tall as the picture, with no room
  for the font's descent under it, and line spacing adds the font's line
  as Word does; beside text, the font's line gap no longer adds to it.
  Documents with large inline pictures now break pages where Word does.

### Ribbon, menus and dialogs

- Settings > View > Ribbon Size: Large draws the ribbon's captions at 12
  points and its large icons at 30, near Word's ribbon; Default, as its
  name says, keeps the smaller ribbon of earlier versions. The Settings
  window is one row taller to hold it.
- In a narrower window the ribbon drops its small buttons' captions one
  group at a time, from the right, before it scrolls.
- The style list and palette are named Stylesheet everywhere: Format >
  Stylesheet..., View > Stylesheet, the Home ribbon, the palette's header
  and its own window. Editing a character style opens "Character Style:"
  and the style's name, as a paragraph style's editor already did.
- Alignment is named Left, Right, Centered and Justified everywhere: the
  toolbar, the ribbon, the Paragraph dialog, Table Properties and the
  shortcut list. Labels no longer capitalize short words inside them:
  Revert to Style, Use as Default, Keep with Next, Same as Previous,
  Distance from Text.
- A toolbar control clipped into the toolbar's overflow menu is named
  there as its tooltip names it, with the same shortcut, and runs the same
  command: Font Color no longer shows as "Font Color...", and the bar tab
  is "Vertical Line Tab" in both places.
- Toolbar overflow items that open a dialog end in "…" (Hyperlink…,
  Change Case…, Insert Picture…, Borders and Shading…), as in the menus.
- The Find window is titled Find and Replace while its Replace part shows,
  including when Edit > Replace... opens it, and Find again when that part
  is hidden. It stays one window either way.
- Text cut short to fit (change and comment excerpts in the review panes,
  link tooltips) ends in an ellipsis character instead of three periods,
  as menus already do.
- Undo and Redo clear a status bar message such as Replace All's "2
  Changes", which no longer described the text, so the counts show again.
- The Citations ribbon tab's big button reads Add Citation. It opens the
  same Citation dialog as Insert > Citation.

### Citations

- A citation of several sources offers Edit Source for each of them on
  its right-click menu, where it used to open only the first.
- After Add Another in the Citation dialog, the list moves on to a source
  not yet in the citation, so pressing Enter no longer cites the same one
  twice.
- Bibliographies follow the style guides' examples more closely: Chicago
  and MLA shorten page ranges as their manuals do (167-95); Chicago
  chapters show the book's edition; MLA web pages name a publisher that
  is not the site itself; and a report has a Number field in the source
  editor, which APA ("Report No. 12") and IEEE ("Rep. 12") print.

### Opening, saving and other programs

- A file that trips a bug in one of Quill's readers no longer closes Quill
  with every open window. That file alone is refused, with a message
  saying so, and the bug is written to the crash log. The app is about
  1 MB larger for it (8.3 MB).
- An RTF file whose list number (`\listtext`) runs on past the end of its
  paragraph no longer crashes Quill as it opens. Found by fuzzing.
- Plain text that Word saved with manual line breaks (which it writes as
  vertical tabs) opens, each break as a line break, and a short text file
  with one or two stray control characters is no longer refused as "not a
  document Quill can read".
- A .docx file that names a font with an empty name no longer saves as a file
  Word cannot open.
- A font whose name is only control characters (from a damaged RTF file)
  no longer comes back from .docx in its style's font, Symbol perhaps,
  and no longer lists a nameless font, which Word cannot open. The text
  is saved in the Normal style's font.
- Fixed a crash on opening a document whose footnote numbers restart on each
  page, with footnotes on more than one page.
- Links in a .docx table of contents are drawn plain, as Word draws them,
  where Quill drew them blue and underlined in the Hyperlink style.
- After Select All, Copy and Paste on an empty line, the last paragraph
  keeps its own format, as in Word. It used to take the empty line's,
  losing its border, list number or alignment.
- Copying a single picture puts the picture itself on the Mac clipboard
  too, so programs that paste only pictures (Preview, image editors) can
  take it. Word still pastes it with its link, as before.
- Copying thin-thick borders and pasting them into Word keeps them: the
  HTML on the clipboard, which Word pastes first, now names each line
  for Word beside the double line a browser draws. Word used to paste
  them all as double lines, and joined paragraphs of the same width into
  one box.

### Testing

- Four hours of fuzzing on 2026-12-16 found one bug, the control-character
  font name above; the overnight run of 2026-12-15 found the RTF list
  number crash and the plain text refusals. The overnight Word pass stops
  when Word stops responding, and the overnight run builds the fuzz
  targets and the release app.
- The fuzz targets and their tools stay in the development repository:
  the published source no longer carries them. The document generators
  they share with the tests are in `crates/quill-formats/tests/support`.

## 0.36.0 - 2026-12-12

This beta redoes the ribbon and menus: the ribbon is two rows tall, scrolls
when the window is narrow and keeps its fold arrow and Picture tab in view,
comments are called comments everywhere, and Format > Columns is a dialog.
Saving asks before it writes a different format over a file, and the
readers and writers hold more to the limits that Open applies. Intel
builds are made but have not been run on an Intel Mac.

### Ribbon, menus and dialogs

- The ribbon is two rows tall with smaller icons and text and Title Case
  captions, and a Fit Width button on View that keeps the current view.
- A ribbon wider than the window scrolls: small arrows at its ends glide
  the groups to that end, instead of the buttons losing their captions or
  running off the edge. The tabs squeeze together in a narrow window so
  they stay clear of the fold arrow and the zoom box, the fold arrow stays
  visible when the ribbon is folded, and the Picture tab stays visible at
  the narrowest window.
- Comments are called comments everywhere: the menus, the Review sidebar,
  the comments pane and Undo no longer say "annotation". Insert > Comment
  and View > Comments lost their "...", since they open the comments pane,
  not a dialog. The Insert menu groups the comment items under Comments;
  Reply, Resolve and Delete Comment are dimmed when the insertion point is
  not by a comment, and Insert Frame is dimmed when the selection is wholly
  in a table. Resolve reads "Reopen" on a resolved comment.
- New Format > Columns dialog (also More Columns on the Layout ribbon) for
  the number of columns and their spacing, for the whole document or from
  the section at the insertion point to the end. It says why OK did nothing
  when a value is not valid and refuses spacing above 22 inches.
- Menu names are consistent: Insert > Frame has no "..." because it opens
  no dialog, the right-click menu's Font... is now Character... like the
  Format menu, every menu says Remove Link, and the menus, messages and
  guide say Settings, not Preferences. On the ribbon the Accept and Reject
  group is named Accept/Reject, Show markup is Show changes, and Review,
  Page setup and Section have clearer icons.
- Document Setup and the style editor no longer show buttons that could
  never be clicked (File Series and Use As Default).
- Table Properties keeps border edits in its draft, so Cancel discards them.
  Frame and Table Positioning explain invalid offsets, and macOS Page Setup
  keeps room for text when switching to smaller paper.
- On the Mac, Go To is Option-Command-G and the Paragraph dialog is
  Option-Command-M, so Command-G stays Find Again.

### Saving and opening

- A file named .txt or .text always opens as its own characters. Before,
  one that held HTML tags or RTF codes opened as a formatted document, so
  saving Text Only and reopening could lose the tags.
- Save asks before it writes a different format over a file than the one
  the file was opened as, such as a Word document named .qwp, or raw RTF
  opened as text and saved as .rtf. Saving RTF warns once that citations
  become plain text, and Save As over the file a window opened asks first.
  Save As refuses a file that is open in another Quill window.
- Save as Text Only checks the lines it writes against the limits Open
  applies, and Save as .qwp checks the file as Open will show it, so a value
  Open would change (such as 100 in of column spacing) is refused instead
  of changing on reopening.
- Save As on the Mac keeps a dot in the name ("Proposal v1.2") when you
  change the format, and replaces only a suffix of a known format.
- A .qwp file saved by a newer version of Quill opens with a warning that
  this version may lose features it does not know.
- Plain text in Simplified Chinese (GBK or GB2312, no byte-order mark) opens
  as Chinese instead of accented Latin letters. The test is strict so
  Western text is never taken for it; four-byte GB18030, Big5, Shift-JIS and
  EUC-KR text is still read as Windows-1252.
- A stray quote inside an unquoted HTML attribute value (`<body dir=ltr">`)
  no longer swallows the rest of the page.

### Files and other programs

- Saving a reopened .docx again writes the same file, with the fonts,
  character styles and tracked changes in the same order.
- A .docx bibliography that Word saved as a plain BIBLIOGRAPHY field opens
  as a bibliography Quill can update, and stays one when saved. Comments
  from Word keep the format of their first character, and index and contents
  entries keep their size and font, through a .docx save.
- Text typed or pasted inside a comment becomes part of it. A document with
  no footnotes or comments gives a new one its own styles when reopened.
- Saved as RTF, a paragraph keeps the line spacing, shading and similar
  settings it turns off against its style; text boxes and pictures drawn over
  the text stay that way; and margins set for one section are kept, with no
  warning that they are lost.
- A deleted comment no longer leaves its author, initials and date in the
  saved file, and a deleted footnote no longer leaves its custom mark.
- Saving a DOCX refuses a row that would lose cells when reopened, a table
  row of more than 255 cells is refused for .odt and .html, and ODT import
  holds calculated table widths within range. Table edits check how many
  cells they would add before allocating.
- Copying list text works from the selection, and formatting previews share
  glyph layouts for unchanged paragraphs.

### Testing

- The overnight run now also sends a fixed sample of 300 test documents
  through headless LibreOffice, and can drive Word and a Quill Debug
  window. It found the HTML and Chinese text fixes above. Known and left
  for after 1.0: list text in a Traditional Chinese (CP950) RTF opens
  garbled, and an ODT tracked deletion that holds a section or frame loses
  its text on import.

## 0.35.0 - 2026-12-09

This beta rebuilds tables and borders: a Table Properties dialog, tables
that float with text around them, border lines with their own thickness and
a dashed shape, and many fixes to merged and nested cells. It also hardens
the readers against damaged files, keeps copied citations working in another
document, and makes .docx wrap and break pages more like Word. Intel builds
are made but have not been run on an Intel Mac.

### Tables

- Format > Table Properties, also on a table's right-click menu, has Table,
  Row, Column, Cell and Alt Text tabs: table, column and cell widths in a
  length or a percentage, alignment and indent, row height, header rows,
  rows that may not break across pages, default and per-cell margins, and a
  title and description. Format > Table Cells is gone; Table Properties does
  its work, and Insert Table's Format... button opens it (Cancel there
  inserts no table).
- Tables can float with text flowing around them (Table Properties > Text
  Wrapping and Positioning), placed in Page Layout and printing and moved by
  the table's handle. Kept in QWP, DOCX and RTF; ODT and HTML keep it for
  Quill only. A floating table does not break across pages. A copied
  floating table pastes into Word still floating.
- A column can be as narrow as its cell margins and 1 pt of text, in place
  of a fixed 0.17 in. On the Mac, the length fields in Table Properties and
  its Options and Positioning dialogs have up and down arrows. The
  right-click Insert menu starts with Table....
- Table and border dialogs refuse a length past what a file can hold (22
  inches; a table indent, 15 inches either way) with a message that names
  the limit in the unit typed, instead of quietly shortening it. Insert
  Table refuses a column wider than 22 inches. A Custom line width outside
  1/8 to 12 pt is refused too.
- Fixed: shaded rows painted over the text of a cell merged down into them;
  a merged cell is now shaded all over, can be centered or set at the
  bottom of its rows, merges inside a table in a cell, and breaks between
  pages. Insert Row or Column, Split Cell and merging down beside a nested
  table no longer damage it, and deleting the top row of a merged cell no
  longer joins the rest to the row above.

### Borders and shading

- Border lines keep their own thickness, in eighths of a point. Cell borders
  are drawn at it, centered on the cell's edges, and the text and rows
  around a thick border keep clear of it. .docx, RTF, ODT, HTML and .qwp
  save and read it. A hairline is now a quarter point, as the files already
  said; HTML and copied text give each line the thickness Quill draws.
- Borders and Shading has Solid, Dotted, Dashed and Double shapes and widths
  of 1/4 to 8 pt, or up to 12 pt with Custom, and previews in the document
  before OK. Dashed is new in every format (before, it imported as dotted).
- For a block of cells or a whole table the dialog has Inside Horizontal and
  Inside Vertical lines and an All preset, and Top, Bottom, Left and Right
  are the block's outer lines (before, they went on every cell). Lines that
  differ show as a dash in their box, and as Mixed in the shape and width
  lists.

### Files and other programs

- Helvetica, Times and Courier have the line spacing Word gives them, and
  justified text squeezes its spaces by up to a quarter to fit one more
  word, so a .docx wraps and breaks pages more nearly as in Word. Documents
  in those fonts are longer than before.
- Saving DOCX no longer marks every table row as unbreakable. A DOCX Quill
  saved before still carries the mark; Table Properties turns it off.
- RTF keeps repeating header rows, Word's own cell padding and "no space
  between paragraphs of the same style", so lists saved as RTF are no
  longer spread out in Word. ODT saves column widths, row heights, header
  rows, alignment, indent and the room around a table; tables with merged
  cells from other programs open at the right widths.
- Copied plain text has list numbers and bullets written into it. Pasting
  into Word no longer turns a few words into a paragraph of their own, and
  keeps blank lines and cell alignment. Copying from a table into the text
  after it keeps that text. Pictures in copied footnotes and annotations
  paste with them.
- Copied citations bring their sources into the other document, under a
  new tag if that tag is taken, and are citations of their own. Source tags
  can no longer contain spaces, quotes or backslashes, and a tag that
  already has a space is quoted in .docx.
- The built-in character style is now Normal Character, so Word no longer
  warns about a name collision in a Quill RTF.
- On macOS, saving a PDF from the Print dialog keeps the document's page
  placement on a printer with margins.

### Damaged and hostile files

- Importing a .bib file can no longer use gigabytes of memory or stall:
  each entry keeps only the fields Quill reads, and macros and entries
  together have limits. A .bib title with a tilde or a double hyphen comes
  back unchanged.
- A .docx row keeps at most 255 cells (the rest of the text joins the last
  cell), and a document holds at most 250,000 table cells, so a huge or
  damaged .docx or .qwp stops with the "too large" message instead of
  running out of memory. A table row with no cells is left out instead of
  crashing the table dialogs, and a row too wide to measure saves without
  garbled cell positions.
- An RTF file or paste with a damaged list table no longer saves as a .qwp
  that will not open. A document can no longer get more lists than Quill
  can open again (32,768), and saving drops lists nothing uses, so a
  document with thousands of them saves as .docx again. Saving an ODT again
  no longer changes a paragraph that begins with a column break.
- When one of two identical pictures was linked, opening a .docx, RTF or
  HTML file no longer gives the link to both.

### Interface

- The ribbon's Strikethrough, Bullets, Numbers, Footnotes and Split buttons
  show pressed while on, and ribbon text is 10% smaller. With the ribbon
  on, the View menu offers Ribbon in place of Standard Toolbar.
- The Font Color palette previews each color on the selected text (OK keeps
  it, Cancel puts it back). Deleting a color the text uses asks whether to
  Keep or Replace... it. The Mac palette's empty boxes are faint in dark
  mode, and the style editor's sample is readable there.
- A Page Count field in the body or a footnote shows the real page count.
  The paragraph style editor says why it cannot save a style, and Cancel
  after a preview also restores undo and redo. Update Bibliography is
  unavailable when there is no bibliography.
- Linux gets Help > Check for Updates, and the manual check says what to do
  if curl is missing on every platform. The Linux Styles palette build is
  fixed (not built or tried here). The explanation under Capitalize First
  Letter of Sentences is no longer cut off.

## 0.34.0 - 2026-12-06

This beta moves document windows to a ribbon, makes the paragraph style editor
and Stylesheets list handle character styles, draws superscripts and subscripts
the way Word does, drops the Outline and Shadow text effects, and fixes a
number of DOCX layout problems. Intel builds are made but have not been run on
an Intel Mac.

### Ribbon and menus

- Document windows open with a ribbon (Home, Insert, Layout, Review, Citations
  and View tabs, plus a Picture tab while a picture is selected) in place of the
  standard, formatting and paragraph toolbars. Settings > Toolbar > Use the
  Ribbon, or Edit > Customize Toolbar, switches back to the classic toolbars.
  Mac and Linux only; Windows keeps the classic toolbars. The icons are Tabler
  Icons (MIT).
- The ribbon and bars draw in the macOS system font, tooltips name the command
  and its shortcut, and unavailable buttons are lighter. The Home ribbon loses
  Larger, Smaller, Clear and Character; the Paragraph group shows icons only,
  with alignment first.
- The Format menu loses Font Size, Font Style and Document Setup (which stays
  in File). The Font Size dialog and Command-Option-F are removed; the size
  keys still work.
- Edit offers Paste and Paste as Text directly. Mac and Windows get more of
  Word's keyboard shortcuts. The toolbar and ribbon Style menu lists the same
  styles as the Stylesheets palette.
- Starting Quill without a file opens a document center with a New Document
  tile and recent files. The status bar shows word counts. Check for Updates
  opens the releases page when a newer version exists.

### Styles and character formatting

- The paragraph style editor has a Character menu (Manual Formatting or
  Character Style), a sample of the result, Apply as a preview and Cancel that
  takes the preview back. Format > Stylesheets lists character styles too.
- Outline and Shadow text effects are removed everywhere. Files that carry
  them open without the effect.
- Superscript and subscript sizes are no longer settings. Quill uses the
  size and offsets in each font, capped at 35% up and 7.5% down, which matches
  Word's output for Arial, Times New Roman, Verdana, Georgia and Aptos and is a
  few percent off for Calibri and Courier New.
- Paragraph styles can attach a bullet, numbering or outline preset.

### Layout and documents

- Insert > Break > Column Break. New Page Count field for headers and footers.
- Sections can have their own margins in Page Layout, print and PDF, kept in
  QWP and DOCX. Diagonal table-cell borders are preserved. Repeating table
  header rows appear on continuation pages and are kept in DOCX and QWP.
- Frames no longer switch the window to Page Layout, and Return in an empty
  frame leaves it. The first letter of a sentence is capitalized (English),
  with a preference to turn it off.
- Split Window in the Window menu. Imported DOCX lists keep their indents.
- Bibliography entries are shaded and Update Bibliography replaces only the
  generated entries. Undated works get n.d.-a style suffixes.

### Fixes

- Extra pages from empty positioned DOCX header or footer text boxes and from
  blank section-break paragraphs are gone. Floating header pictures respect
  their offsets, page numbering keeps a section's starting number, and DOCX
  keeps the setting that suppresses space between paragraphs of one style.
- DOCX font names stay intact when the font is missing.
- Print and PDF keep text after page breaks in sections with custom margins.
- Clicking Comment while the annotations pane is open no longer adds an
  annotation inside the one being read.
- Print Merge checks network paths, and HTML import limits stylesheet
  processing and reports what it omitted.
- ODT keeps uncited sources and both letter-numbering sequences. RTF warns when
  Word will open resolved annotations as unresolved. A .docx with tracked cell
  changes reports that their history was dropped.

## 0.33.0 - 2026-12-03

This beta adds lists that number themselves, citations and bibliographies, a combined
Review pane with shaded tracked changes, annotations that round-trip through
.docx, RTF and ODT, native Windows menus and toolbars, and macOS thesaurus,
grammar and JPEG services. It also splits the longest functions in the code.

### File handling

- Markdown import (.md and .markdown, including backups) is on hold while Quill
  improves round-trip formatting.
- Print Merge blocks network file references supplied by documents. Choose the
  data file directly to use a file from a network share.

### Lists

- Lists work the way Word's do. Numbers and bullets are worked out from the
  list and drawn, not typed, and count again by themselves. A list has nine
  levels with their own formats and indents, as Word defines them (ECMA-376
  17.9, with Word's own differences).
- Word's lists open as lists, with their levels, restarts, legal and
  outline numbering and numbering styles, and save back to .docx as the
  same lists. Checked against Word's own numbers.
- Insert > Numbered List and Bullet, Return, Backspace, Tab and Shift-Tab
  work as in Word, and typing "1.", "a)" or "*" and a space or Tab starts a list.
- A Normal paragraph that joins a list takes the List Paragraph style and
  goes back to Normal when it leaves, as in Word. List Paragraph replaces
  the List Item style, so a list's style is the one Word uses.
- Format > Bullets and Numbering… offers galleries of bulleted, numbered and
  outline lists and Customize… for each of a list's nine levels, and a numbered item's menu offers Restart Numbering,
  Continue Numbering and Set Numbering Value…, as in Word.
- RTF keeps lists as lists, read and written as Word and LibreOffice write
  them, with each number also written as text for programs
  without lists. Checked against Word's own lists.rtf and lists.docx.
- A .docx paragraph that sets only its left indent now hangs its number as
  its list level does, as in Word.
- A .docx with two numbered paragraph styles whose names differ only in
  case (Quill keeps them as one style) now opens the same way every time:
  the style takes the list of the later one in the file. Before, it took
  either list at random.
- ODT keeps lists as lists too, read and written with OpenDocument's
  lists and list styles, continued and restarted lists and numbered
  headings included. Word's and LibreOffice's ODT of the same document
  open with the same numbers and indents as its .docx.
- An ODT list paragraph that sets only its first-line indent keeps its
  list's left indent, and the other way round.
- HTML and Markdown keep lists as lists too: HTML as ol and ul, with
  start, value, type and list-style-type from other pages read as well,
  and Markdown as its bullet and numbered lists. Quill's own HTML carries
  each level's exact number text, so it reads back the same. Plain text
  gets the numbers written into the text.
- Starting or ending a list changes only the style and the indent the
  list gives: a quote's border and indent and other paragraph format
  stay.
- Word's automatic paragraph spacing (w:beforeAutospacing,
  w:afterAutospacing) is laid out as Word does: 14 pt, none between items
  of one list, and one space where two meet. It saves back to .docx, .qwp
  and RTF as automatic until a value is typed for it in Format >
  Paragraph. Lists pasted from web pages no longer open with gaps between
  their items.

### Citations and bibliographies

- Insert > Citation… (Command-Option-C) cites one or more sources, with
  pages, a prefix and suffix, and the author, year or title left out. A
  Search box narrows the list as you type, and Enter cites the first
  match. Double-click a citation to edit it; its context menu also has
  Edit Source… and Convert Citation to Text.
- Insert > Manage Sources… adds, edits and deletes sources, imports them
  from BibTeX (.bib) and RIS files (Zotero, Mendeley, EndNote), and exports
  them as .bib. Its Style menu chooses APA 7, MLA 9, Chicago author-date or
  IEEE for every citation and the bibliography at once.
- Insert > Bibliography… makes the bibliography (Works Cited, References)
  at the end of the document, and Update Bibliography makes it again.
  Insert > Convert Citations to Text turns citations into plain text.
- .docx keeps sources, citations and the bibliography as Word does, and
  Word's own citations open as citations. ODT keeps them as OpenDocument
  bibliography marks, which LibreOffice reads. .qwp keeps everything
  (format 1.13). Other formats save the text each citation shows.

### Review and tracked changes

- The Review pane is one compact list of annotations and tracked changes
  together, in the order of the text, in the Mac's own colors and controls.
  Each row shows its kind (Annotation, Reply, Insertion, Deletion or
  Formatting), who and when, and a line of its text. All, Annotations and
  Changes filter it, and it scrolls on its own, apart from the document.
- Selecting a row, clicking marked text or clicking a margin badge opens
  that row: a change shows all its text, its other editors, and Accept and
  Reject; an annotation shows its text in a field to edit. The other rows
  stay one line. Arrows by the title move to the previous and next row.
  The selected item is marked more strongly in the text, and a dotted line
  joins its row to it.
- The Review pane opens narrower: 30% of the window, 280 to 320 pt. A
  width you drag to is kept as before.
- Tracked changes are shaded behind the letters in a light tint of their
  author's color, and keep their own color and underline, so an insertion
  no longer looks like a link. Changes of format have a lighter tint.
  Deletions are still struck through in the author's color.

### Annotations

- Edits to annotations are never tracked changes, even with Track Changes
  on. Tracked changes inside comments from other programs are accepted
  when the file opens, with a note.
- Annotations round-trip through .docx, RTF and ODT, checked against Word
  and LibreOffice: the text each is about, author, initials, date and
  time, replies, resolved state, and formatted paragraphs.
  - ODT kept only an annotation's plain text before.
  - RTF now reads and writes Word's annotation dates and reply threads,
    reads LibreOffice's annotations, and no longer gives Word an extra empty
    paragraph at the end of each.
  - No format writes a stray space at the start of an annotation's text.
  - Known gaps: Word's RTF has no resolved state; LibreOffice drops the
    time zone from ODT dates and its RTF loses ranges and replies; an ODT
    annotation on only a picture anchored to a character can widen.
- The notes Quill shows after opening an RTF file now include the ones
  found while finishing the read (some were lost before).

### Panes

- Panes (annotations, footnotes, headers and footers) always show Normal
  view. View > Normal, Outline and Page Layout given while one has the
  keyboard change the main text's view instead.

### macOS

- Tools > Thesaurus (Look Up) and the right-click Look Up command open the
  macOS panel. The panel displays synonyms from sources enabled in
  Dictionary settings. To use a synonym, dismiss the panel and edit the
  document. Quill uses macOS hyphenation and ships without bundled language
  data on the Mac.
- Tools > Check Grammar checks the selection or starts at the insertion
  point. At the end of the document, Wrap to Beginning checks up to the
  original insertion point. Find Next and Find Previous move between
  flagged sentences with a temporary yellow highlight. Any selected text
  shows the selection color over the highlight.
- Quill uses Image I/O to decode JPEGs and make screen previews of large
  photos. Saved documents and direct PDF exports preserve the original RGB
  JPEG bytes.

### Windows

- Quill uses native Windows menus for the document menu bar and its
  drop-downs. Ctrl+F opens Find.
- The standard, formatting, and paragraph toolbars use flat native buttons
  and split controls with aligned, softened icons. Toolbar customization and
  the formatting and zoom editors use the shared toolbar layout.
- Debug builds use the red Quill icon for the executable and window.

### Fixes and robustness

- A line spacing of "Multiple" applies to the text of a line only, not to an
  inline picture, so a picture no longer makes its line taller by the multiple.
- Grammar checking runs over formatting runs, and the selection color stays
  visible over grammar highlights. A remaining gap is in Known Issues.
- The ruler is one band with shaded indent markers. Paragraph handles stop
  at zero during a drag. The lower left arrow moves both left indents
  together, replacing the separate box, and the indent arrows fill in while
  being dragged.
- Autosave leaves undo history on the editing thread, skips snapshot
  capture while the recovery writer is busy, and compacts recovery
  copies in place on the writer thread.
- Edits to an inherited header or footer in the final section survive
  redraws and saving. Input method candidates follow the active toolbar
  or dialog field, and composing in a field no longer draws in the document.
- A refused import cannot roll back links or tracked changes another
  document acquired concurrently. Rolling back a newer revision also
  preserves the previous revision available for tracked typing.
- A display setup failure while opening a document or the Style Sheets
  window leaves existing documents open. A recovery file that could not
  get a window stays in the recovery queue.

### Code

- The longest functions are split, and every function is now 200 code lines or
  shorter (the aim is 150). Nothing changes for the person using Quill: the
  86 sample documents save to identical .qwp, .docx, .odt, .rtf and PDF files,
  and screenshots are pixel identical. Modules import the names they use
  instead of globbing, the settings keys are defined in one schema, and
  document open and save failures are classified at the file boundary.

## 0.32.0 - 2026-11-29

This beta adds in-window toolbar customization, individual font faces,
picture captions and alt text, nested lists, and more control over tables.

### Toolbar and Preferences

- Edit > Customize Toolbar lets you drag commands, fields and spacers into
  up to eight rows. Narrow rows have overflow menus. Done saves the layout
  for every document, Cancel discards it, and closing a window during editing
  asks what to do. The editor scrolls in short windows. Preferences > Toolbar
  can restore the standard layout. The older Preferences customizer and its
  settings have been removed.
- Preferences uses a sidebar with nine categories and a consistent layout.
  Visiting Colors keeps draft Fonts switches intact. Advanced > Reset Warnings
  restores warnings that you dismissed permanently.
- Preferences > Colors holds up to 256 saved colors. The palettes also show
  up to 64 colors found in the document. The Mac toolbar uses a native Font
  Color popover with Apply, Cancel and controls for managing colors.
- The floating Stylesheets palette remembers its position when it is still
  on a screen. Redo works in the dialog field currently being edited.

### Fonts

- Font Sources has its own Preferences panel. Add a font file, folder or
  Mac app, and enable or disable each source independently. Up to eight
  sources can be listed.
- Replace Missing Fonts can locate a source. For six common missing fonts,
  it can offer a substitute with compatible widths or take you to its Google
  Fonts page after confirmation.
- Font menus list and preview individual faces. The toolbar accepts family
  and face names, including names with spaces. In dialogs, choosing a family
  keeps the current Bold and Italic choices. Documents that name an installed
  face such as Avenir Book or Calibri Light can resolve that face. Quill now
  draws Avenir in bold by thickening Avenir Roman. This can change line wraps
  in existing documents.

### Pictures and links

- Edit Metadata adds a caption, description (alt text), picture link or
  Decorative flag. The Caption style controls captions. Descriptions keep
  line breaks. The dialog reports overlong entries and asks before marking
  a picture with a description as decorative.
- Picture text and links travel in QWP, DOCX, ODT, RTF and HTML. The Decorative
  flag is kept in QWP, DOCX and HTML. Markdown does not carry picture metadata.
- Command-click can follow a picture's link. On the Mac, Control-click asks
  before opening a web or mail link. A local file link can show the file in
  Finder after confirmation. Quill does not launch the linked file.
- Removing hyperlinks preserves formatting on unlinked text in the selection.
  HTML export applies the same safe-scheme check to linked text and pictures.
  Resampled pictures are cached for smoother redraws, with a memory limit.

### Lists and tables

- List Item is a built-in style. Typing a list marker can start a list, and
  Quill renumbers numbered lists as items are added or removed. Tab and
  Shift-Tab nest and unnest items, and Return on an empty nested item moves it
  out a level. The context menu changes the list you click. QWP remembers the
  style to return to when a list ends. Other formats may show the list as
  indented paragraphs with typed markers.
- List commands act on the full selection. Converting or renumbering a list
  keeps the caret with its text, including text with multibyte characters.
  List styles keep their return style when styles are deleted or text pasted.
- Format > Table Cells sets per-cell padding and space above and below a table.
  Applying changes preserves unedited widths and mixed row properties. Quill
  limits narrow columns and padding that would leave too little room for text.
- Padding travels through QWP, DOCX, RTF, ODT and HTML. Space around a table
  has more limited interchange support. See the user guide for format details.

### Reliability and compatibility

- Opening a document or Print Merge input rejects non-regular files without
  waiting for a named pipe. Offscreen snapshots validate their dimensions
  before allocating a pixel buffer.
- Opening a DOCX visits each section once to check for unsupported features.
  PDF export avoids repeated allocations while processing pages.
- Mac downloads are separate for Apple Silicon and Intel. Intel builds are
  cross-compiled and have not been tested on Intel hardware. The debug downloads
  are for diagnostics and run outside the App Sandbox. The disk images carry
  ad hoc signed apps, without Apple notarization. Windows and Linux packages
  are not included. See [KNOWN-ISSUES.md](KNOWN-ISSUES.md) for other limitations.

## 0.31.0 - 2026-11-25

A beta release with a redesigned Stylesheets palette, on/off switches in
Preferences, better typography (GPOS kerning, joined emoji and experimental
ligatures) and experimental VoiceOver support. It also has fixes from two
code reviews: memory limits for hostile files, and a much faster DOCX save
for long documents.

**Note:** Windows and Linux builds are still not being created or tested. The
Mac Intel builds are built but not tested, since I do not have an Intel Mac.

### Styles and the Stylesheets palette

- The Stylesheets palette has been redesigned, with compact filters, inset
  selection and actions in its footer. Toggle it from the formatting toolbar
  or View > Stylesheets, and double-click a style to edit it. Drag its header
  or click the toolbar's outward arrows to tear it out, and use the inward
  arrows in the floating palette's title bar to dock it again. Drag the
  docked palette's left edge to resize it.
- The palette lists only the built-in styles a document uses or needs:
  Heading 1 through Heading 3, Title and Subtitle to start, up to two heading
  levels beyond the deepest one used, and Header, Footer, footnote, TOC and
  Index styles once the document has them. Custom styles are always listed.
  Show All Styles shows the full list and is remembered between launches.
- New built-in Title (28 pt bold) and Subtitle (16 pt italic) paragraph
  styles. Quill documents that lack them gain them when opened.
- New documents keep the Preferences > Fonts defaults in the built-in Normal
  character style, which cannot be deleted. Changing the default font
  affects only documents created after the change.
- Format > Stylesheets opens the Paragraph Styles chooser.
- The palette's Edit, Copy and Delete buttons act on the style it shows when
  a header or footer is being edited. Before, they could act on the main
  text's style instead.

### Menus, dialogs and Preferences

- Preferences uses on/off switches in place of checkboxes on every panel,
  with the label at the left and the switch at the right. The window is a
  little taller to fit them. On the Mac they are native switches; Windows
  still shows checkboxes.
- Format > Paragraph and the paragraph style editor offer Left, Center,
  Right and Justify alignment. The disabled Suppress Line Numbers checkbox is
  gone from both.
- Format groups Font Size and Font Style below Character. The Font menu
  lists font families, and Default Font is in Preferences > Fonts.
- Edit > Missing Fonts holds Highlight Missing Fonts and Replace Missing
  Fonts, and the reminder after opening a document with missing fonts names
  that menu.
- Quill opts out of automatic macOS window tabbing, so View no longer shows
  Show Tab Bar.
- Quill Debug has a red app icon, so it is easy to tell from the release
  build in the Finder and the Dock.

### Typography

- Fonts that keep their kerning in GPOS, such as New York, SF, Rockwell and
  the Hiragino fonts, are now kerned.
- Flags, joined families, skin tones and keycaps draw as one emoji instead
  of as separate characters.
- EXPERIMENTAL ligatures: ff, fi, fl, ffi and ffl, and fj, fb, fh, fk, ft
  and their ff forms where the font has them, on screen, in print and in
  PDF. Copied or searched PDF text reads as the separate letters, and
  editing still works letter by letter. Preferences > Fonts > Ligatures turns
  them off.
- In Normal view the first lines of a paragraph with a drop cap wrap beside
  it, as they do in Page Layout.

### Editing fixes

- After a page break at the end of a paragraph, Page Layout shows the
  insertion point on the new page.
- In Normal view, Down Arrow moves across a continuous section break.

### Accessibility

- EXPERIMENTAL VoiceOver support on the Mac. VoiceOver sees the document as
  a text area, and its highlight follows the text as Quill draws it. To read
  from the insertion point, press Control-Option-Shift-Down Arrow to enter
  the text, then Control-Option-A. Only the main document text is exposed,
  and hidden text and hidden tracked deletions are left out, as on screen.
- It has not been tested by people who use VoiceOver every day, and it will
  improve only with their reports. Quill keeps a copy of the text only while
  VoiceOver is running, so it costs nothing for anyone else. Voice Control
  and other accessibility tools see the text only while VoiceOver runs.

### Reliability and speed

- Opening a .docx or .odt file with very large compressed XML or pictures
  stays within fixed memory limits, checked before anything is unpacked.
  One picture size limit applies to every format.
- Saving a long document as .docx no longer slows down with the square of
  its length: a 28-million-character save went from 28 s to 0.33 s.
- The kerning cache has a fixed size, so a document with many different
  letter pairs cannot make it grow without limit.

## 0.30.0 - 2026-11-22

**0.30.0 starts with fresh settings.** The regular Mac build now runs in
Apple's App Sandbox, which stores preferences in a new location. Your documents
stay where they are. Your preferences, recent documents and saved author name
start over in the sandboxed build.

This is Quill's first beta. The native QWP format may still change during the
beta. TestFlight is planned.

### Mac sandbox and file handling

- The regular Mac download uses the App Sandbox and opens and saves documents
  you choose. Quill runs offline. The debug package and ordinary source builds
  run outside the sandbox.
- Quill remembers access to documents you choose, so Open Recent and reopening
  documents can work after you quit and relaunch.
- Save replaces the old file using the system's replacement folder. With
  backups enabled, the previous version is kept beside it as
  `Report.qwp-backup`. You can open the backup in Quill.
- Quill asks for folder access when the sandbox blocks access to pictures
  alongside a Markdown document or to files needed for Print Merge.
- The Mac Save panel uses the extensions for the selected format. Links open
  through macOS, and custom paper sizes from the Print panel are available
  in the sandbox.
- Developers can use `tools/package.py --sandbox` for a separate sandboxed
  test build.

### Pages, sections and printing

- Facing-page spreads support mirrored inside and outside margins and a gutter.
  Document Setup offers system paper sizes, including custom sizes.
- Widow control is a paragraph setting. Print-specific options are in the
  Print panel, and View > Hidden Text controls whether hidden text is shown
  on screen and in print.
- Insert offers section breaks by type. Right-click an existing section break
  to change its type. Normal view has updated page and section break guides,
  with break labels drawn in the interface font.
- Insert Table of Contents places it at the insertion point. Quill refuses
  to insert it inside a table.

### Editing and format fixes

- Quill checks headers and footers owned by individual sections when looking
  for missing fonts, normalizing imported PostScript font names, collecting
  document colors and warning about settings Word may lose on resave.
- DOCX Save As checks the formatted document it will write. Quill remembers
  a Markdown formatting-loss warning only after a successful save, and a
  picture-folder prompt is limited to failures accessing that folder.
- Paste Special uses the same dialog in the app and in scripted checks.
  Paste command handling and alphabetic list numbering also received fixes.
- RTF preserves control characters in font names. Blank paragraphs no longer
  contribute to the paragraph count. Files with thousands of character
  styles open in linear time.

### Known issues and availability

- If inserting a page break in Page Layout has no effect, switch to Normal
  view to insert it, then return to Page Layout.
- Markdown Save As and the Markdown Source and WYSIWYG view commands are on
  hold. Existing Markdown files still open formatted and can be saved back
  to their original files.
- This release provides Apple Silicon and Intel Mac disk images, each with a
  regular and a debug build. The Intel builds were cross-compiled and have
  not been tested on Intel hardware. There are no Windows or Linux packages.

### Testing tools

- The overnight runner runs the project checks, opens a folder of test
  documents under time and memory limits, and fuzzes for the rest of the run.
  Its report distinguishes slow inputs from failures.
- Snapshot scripts can save documents, giving scripted checks a way to
  exercise both editing and writing files.

## 0.25.1 - 2026-11-19

A patch release with fixes from a review of the 0.25.0 code: links that were
dropped without a word, saving through symlinks, Finder tags lost on save, and
the cursor splitting emoji and accented letters.

**Note:** Windows and Linux builds are still not being created or tested. The
Mac Intel builds are built but not tested, since I do not have an Intel Mac.

**Opening files**

- A link whose address is too long to keep (over 16 KB), or one that meets a
  full link table, now comes in as plain text with a warning when the file
  opens. Before, it was dropped silently, and saving over the original made
  the loss permanent.
- A link dropped from an HTML file is plain text, not blue and underlined, so
  it no longer looks like a link.
- In HTML files and pasted web pages, the space before a link or styled text no
  longer takes that text's formatting. It was underlined and part of the link,
  or bold before bold text.
- A file that is read and then refused for being too large no longer uses up
  room in the shared link and tracked change tables for the rest of the
  session.
- Files may fill only part of the tracked change table, so there is always
  room left for changes you type. Before, typing in a full table could go in
  untracked while Track Changes was on.
- Text files with classic Mac line endings (a return alone) are counted
  correctly against the paragraph limit when opened or pasted.

**Saving**

- Saving a document opened through a symlink writes the file the link points
  to and leaves the link in place. Before, the link was replaced with a copy.
- A save keeps the file's owner and group and, on the Mac, its Finder tags,
  other extended attributes and access control list.

**Editing**

- The arrow keys, Backspace and Delete move over whole characters as a reader
  sees them: a letter with its accents, a flag, or a joined emoji like a
  family, instead of splitting them into pieces. Emoji are still drawn with
  plain fallback glyphs; color emoji are not supported yet.

## 0.25.0 - 2026-11-18

Word-compatible index and contents entries in .docx, a quieter and more modern
interface, a round of menu cleanup, color palettes that all work alike, and Helvetica
as the default font.

**Note 1:** Windows and Linux builds are not being created or tested. They may or
may not compile. If you choose to try, please open issues as you find them.

**Note 2:** I am going to start including builds for Mac Intel processors. However,
I do not have an Intel Mac and will not be able to hands on test before release.

**Indexes and contents**

- Index entries and table of contents both survive round-trips to DOCX format.
- Able to manually create table of contents entries (Insert > TOC Entry) just as
  Word's Mark Table of Contents Entry does.
  The Table of Contents dialog has separate Headings and TOC Entries boxes, so a
  contents can list both, in text order, as Word's TOC \o with \f does.
- Fine-tuned the index feature, and fixed a data loss bug where making the index
  again deleted text written after it.

**Colors**

- The color palette has larger swatches, and editing or creating a new swatch opens the system Colors panel.
- All the color pickers (the Character, character style and Hyperlink dialogs,
  Preferences > Colors, Border, the toolbar's Font Color and the Color dialog)
  use the same pop-out and have Delete.
- Delete takes a custom color out of the palette. A color the text uses asks for a replacement, with Cancel;
  a color saved in Preferences is removed from Preferences only, and documents keep it.
- Editing a custom color changes it wherever it is used, as one Undo
  step named Change Color, or in Preferences for a saved color.

**Fonts**

- Opening a file or pasting text with a missing font displays a warning with opportunity to keep
  or replace the missing font.
- Highlight and replace missing fonts in a document.
- Text pasted in one of the Mac's private system fonts keeps that font, after a
  warning that the font will not be available on other platforms. Show Private
  System Fonts in Preferences > Fonts, off by default, lists those fonts in the
  font menus.

**Interface**

- Toolbar and menu items cleaned up.
- The Classic design and the toolbar settings are gone, leaving Airy as the only
  design.
- The toolbar font and size boxes can be typed into, and Font > Other asks for a
  size.
- Style Sheets moved to the Window menu.
- The ruler's indent lanes changed.
- The About window was reshaped.
- Edit > Glossary was removed.

**Writing and layout**

- The status bar shows paragraph and character counts.
- Drop caps are sized and placed from their visible outline, so they line up
  with the first body line. Paragraph offers a Drop Cap... button.

**Mac**

- Window > Size To and Move To set the window's exact size and position
  in pixels.
- Edit > Start Dictation uses macOS Dictation to type where the
  insertion point is, with the language and microphone you set in macOS.

**Safety**

- Links open only for http, https and mailto addresses. ftp and tel links no
  longer open.
- Autosave writes its recovery copy in the background, so typing in a large
  document does not stall.
- If a recovery copy cannot be written, Quill warns
  once, listing likely causes, with a box to stop the warning for the rest of
  the session. Preferences > Advanced sets when Quill warns.

## 0.24.0 - 2026-11-15

Airy Classic, a lighter and roomier interface that is now the default, with
the earlier look kept as Classic. Dialog buttons move to the bottom right.

- Airy Classic has lighter surfaces, quiet dividers, roomier grouped controls,
  monochrome icons and blue active states. The earlier look is still there as
  Classic, chosen separately from the Auto, Light and Dark appearance setting.
  The choice is saved, and the View preferences panel is reorganized around it.
- A toolbar too narrow for its controls gets an overflow button. Its menu lists
  only the controls that are hidden, and each one behaves exactly like its
  visible counterpart.
- OK, Apply, Reset and Cancel sit in one row at the bottom right of every modal
  dialog, in the same order. Controls for the item being edited, such as Frame
  Position and the table Border and tab Set and Clear buttons, stay beside the
  settings they affect.

## 0.23.0 - 2026-11-15

Safer recovery, Read Aloud on the Mac, color boxes in more dialogs, and a
round of fixes found while testing on Windows and Ubuntu.

**Safety**

- A recovered document stays quarantined until its window has drawn a first
  frame. Before, a document that panicked during its first layout or paint was
  already back in the automatic queue and could stop every later launch.
  Autosave is held off while it is quarantined, and either recovery state is
  cleaned up on save or close.
- A saved clipboard crash is kept as a regression test.
- A picture kept only for Undo no longer stops a .qwp save. The save check now
  compares against the same compacted document the writer saves.
- The table of tracked changes has a budget of 100,000 entries and 32 MiB.
  Opening a file that needs more fails with a message instead of opening with
  changes missing or re-dated. Typing is never blocked.
- Updated tokio and rustix to the first releases that fix their RustSec
  unsoundness advisories, and moved the clipboard library to a Windows
  dependency that is not yanked.

**Read Aloud (Mac)**

- Selected text, or the whole document, can be spoken with the voices already
  installed on the Mac. No voice data is bundled. Stop Reading ends it at
  once. The commands are not in the Windows and Linux builds.

**Colors**

- Edit Character Style, the Hyperlink dialog and Format > Character on Windows
  and Linux use the same color box and palette as Border, with the HTML code
  beside it. A character style may set no color, with a None button.
- Paragraphs and table cells keep one flat fill color. The shading percentage
  is gone from the model and every format. Readers fold an imported percentage
  into a flat color so patterns look the same.

**Fixes**

- Settings and Cmd-comma no longer scroll a scrolled document back to the
  caret.
- Right-clicking a table's handle selects the table and shows the table menu.
  Return at the start of a table that begins the document puts a paragraph
  above it.
- Linux: a menu is no longer closed by the focus change around a mouse press.
- The Styles palette sorts paragraph and character styles together on All.
- Find and Replace by format is removed. Find and Replace work on text only.
- The version in Cargo.toml and the README now matches the release.

## 0.22.0 - 2026-11-13

A reworked Border dialog with color boxes and Apply To Table, borders that
join properly, and the end-of-document bar removed.

- The line color is a color box (with its HTML code beside it) that opens the
  same palette as the Character dialog. A new line color goes to the sides
  ticked, and the side checks are one column.
- A Background color box with No Color sets a plain background for the
  paragraph, cells or table. A background and a gray percentage are kept
  together in the model: DOCX stores both, ODT and HTML store the resulting
  color, and the dialog does not offer percentages.
- Apply To is Paragraph, Cells or Table. What you changed in the dialog goes
  with you when you change the target, and OK still writes only what differs
  from what the target showed.
- A side changed on a cell is also set on the cell across it, so a shared edge
  is one color. Cells that do not touch the selection are left alone.
- Clicking the handle of a selected table opens Border on Table. The right-
  click menu in a cell has Borders and Shading..., which opens it on Cells,
  and no longer offers Hyperlink while cells or a whole table are selected.
- A cell's top and bottom lines run on under its right line, so the corner
  joins.
- The short bar drawn under the last line of every document is removed.

## 0.21.0 - 2026-11-13

Windows dialogs use native controls, and the toolbar's Font Color opens the
color palette.

**Windows dialogs**

- The native panel makes color swatch buttons, the palette popup, sliders
  (trackbars) and shown-only color boxes, so Preferences > Colors, the
  Character style dialog and Edit Color look like the rest of the system.
- Labels sit beneath the fields, and are as wide as their text. Choosing
  another Preferences page changes the window in place instead of closing and
  rebuilding it.
- A dialog opened over another (Edit Color over Preferences) is owned by the
  one below, which stays showing, disabled, until the upper one closes.
  Windows keeps them together and raises them together.

**Colors**

- Font Color on the toolbar opens the same palette that pops out beside a
  dialog's color box, below the button. One click on a box colors the
  selection, Edit Color opens the editor and applies its result to the text,
  and a press elsewhere or Escape closes it. This replaces a menu of the
  original's eight color names.

**Removed**

- The Include Endnotes section setting. DOCX has no equivalent, so it was
  stored as private XML that other word processors drop when they resave.
  Notes set to go at the end of a section now always print at the end of the
  document.

## 0.20.0 - 2026-11-12

Hang fixes for Windows and Linux dialogs, and a step-by-step event log for
finding hangs.

**Event log**

- quill --with-events writes each step to quill-events.log in the folder Quill
  was started from (or --events-file=PATH, or QUILL_EVENTS_FILE), falling back
  to the settings folder. --with-events=all adds mouse moves, redraws and
  every wake of the event loop.
- It logs startup, window events, key presses and their commands, menu
  actions, dialog outcomes (a begin with no end means it never came back),
  file reads and writes and panics, and the build commit. A watchdog adds a
  STUCK line every two seconds while the program is busy and has logged
  nothing, and a line repeated in a row is shown three times and then counted.

**Linux**

- Open, Save and message dialogs are GTK dialogs on the main thread. rfd ran
  them on a thread of its own, which froze Quill on Ubuntu 24.04. A finished
  dialog is hidden, destroyed and its pending events run so it releases its
  keyboard and mouse grab.
- Save As lets you pick the file type: choosing a filter changes the name's
  extension, as the Mac's save panel does.

**Windows**

- Message boxes go through TaskDialogIndirect owned by Quill's window, with
  their real button labels, and run on a thread of their own. File dialogs run
  on a thread of their own too. Run on the main thread inside winit's event
  handler, they never appeared or hung on the second use.

## 0.19.0 - 2026-11-12

Paragraph Styles matches Character Styles, Clear Formatting arrives, and Tools
> Commands is taken out.

**Paragraph Styles**

- Paragraph Styles uses the Character Styles layout: +, -, Edit and Duplicate
  under the list, Apply, Remove Style and Update to Selection on the right,
  and the This Document or All Styles choice kept. Update to Selection
  redefines the style from the selection.
- Apply works (it did nothing at first), the question before replacing all
  settings from a file is back, and the formatting toolbar's style list is No
  Style, Clear Formatting, Normal, then every other style by name.
  Character... in a style editor uses the same color palette as Format >
  Character.

**Clear Formatting**

- Format > Clear Formatting (below Revert To Style) puts the selected
  paragraphs back to Normal with no manual paragraph or character formatting
  and no character styles, as one undo step. Text, pictures and a table cell's
  place are kept.
- It is also a row in the toolbar's style list and in the Style Sheets
  palette, and a button in both style lists. In Character Styles it clears
  only the selected text, or makes the next text typed plain when there is
  just a caret.

**Removed for now**

- Style import is deferred until after version 1.0. The Import buttons and
  everything behind them are removed from both style lists.
- Tools > Commands is removed. A key changed there was saved and listed but
  did nothing, because the key handling never read the changes.

## 0.18.0 - 2026-11-11

A security and robustness pass: hard limits on hostile files, faster readers,
writers that stop at the size limits, large files split up, and questions
before risky saves.

**Hostile and oversized files**

- Invalid headers nested inside native stories are dropped. Go To page
  arithmetic saturates, and dialog values, Renumber starts and roman numerals
  stay within the document limits.
- Picture metadata, format numbers and .docx list number text are bounded,
  with checked arithmetic.
- The .odt reader charges every paragraph to the read budget, so a small file
  of millions of empty paragraphs, or a text:s element that makes a billion
  spaces, is refused with the usual too-large message in about 0.2 s. Unique
  pictures are counted as .docx and .odt readers decode them.
- The .qwp, .docx and .odt writers and the Markdown table writer stop building
  a document once it passes the size limits. Oversized Markdown stays in
  Source view.

**Speed**

- Unclosed Markdown links and angle brackets no longer rescan the paragraph:
  seven 80,000-opener files that took up to 8.8 s each now open in about 0.1
  s. HTML raw-text endings are scanned without copying.
- DOCX table style XML is shared across cells, repeated XML and header parts
  are cached, and converted .docx and .odt pictures are reused.

**Questions before risky actions**

- Saving over a file that changed on disk asks Replace File or Cancel.
- Save As says so when it changes an unknown extension to .qwp, and lets you
  cancel.
- Replacing all settings from a file asks first, defaulting to not replacing.
  Print Merge asks before reading files outside the document's own.
- Recovery files are marked while they are opened, license text is written
  inside a private folder, Windows links open through ShellExecuteW, and the
  active modal print panel is identified.

**Editing**

- Command-Shift-Z is Redo, and Edit > Redo names the change. Repeat
  (Command-Y) only repeats. Plain Text has no default key.
- On the Mac the window's close button shows a dot while the document has
  unsaved changes.

**Structure and size**

- Tests move out of app.rs, docview.rs, the formats lib.rs and the core
  document.rs into files of their own. Message boxes, tooltips, font loading,
  menu tracking, printing, effects, and key, text and mouse handling move out
  of app.rs into their own modules, and the atomic write code into atomic.rs.
- Unused code is deleted, six-digit colors are read in one place, and the HTML
  reader looks entity names up in a small table of the 252 HTML 4 references
  instead of a 133 KB function. The format bodies are no longer generic.
  Packaged binaries no longer carry the builder's folder names, and the About
  picture is not copied into the Mac app's Resources twice.
- KNOWN-ISSUES, CONTRIBUTING and SECURITY are added, and stale documentation
  is fixed.

## 0.17.0 - 2026-11-11

Font sources get their own preferences, Linux windows and appearance behave,
and Format > Style becomes a Paragraph Styles list.

**Fonts**

- Additional font sources move into Preferences > Fonts, and a macOS app
  bundle can be a source (only its Resources and Library/Fonts are searched).
- Preferences > Fonts has Markdown settings: the font and size of Source view
  (default Courier New 10) and the body font and size of Markdown files
  (default New York 12). Open documents take a change in place without being
  marked modified.
- Sources are added one at a time in the order they were added. A family the
  system already has keeps its own faces, and a later copy is left out whole.
- A source that has been moved or deleted is dropped from the list. Choose
  refuses the top of a disk, the home folder and system and program folders.
  One search visits at most 2,000 folders and 20,000 font files, and runs on a
  thread of its own so the window does not stop.
- Add Source is greyed out while a row is still waiting for its folder.

**Linux**

- Windows open through X11 (XWayland on a Wayland desktop) so they get the
  theme's title bar and GTK's menu bar. QUILL_BACKEND=wayland keeps native
  Wayland windows.
- The debug program is quill-debug, with its own window class and app ID.
- Auto appearance follows GNOME's color-scheme setting (or a -dark GTK theme,
  or GTK_THEME). The Style Sheets window stays above the documents without
  taking the keyboard, and the palette's chosen row starts over when another
  document comes to the front.

**Styles**

- Style Sheets moves from View to Window. The Character Styles menu is gone;
  Character Styles... is in Format.
- Format > Style is now Paragraph Styles... (still Command-T): a list with
  This Document or All Styles, the style's description and use count, and New,
  Edit and Delete. OK in the editor saves the style without restyling the
  selection; Apply saves it and also gives it to the selected paragraphs.
- Deleting a style that paragraphs use asks what they become: No Style
  (Normal) or another style.

## 0.16.0 - 2026-11-11

The Style Sheets palette, a Light, Dark or Auto appearance and a build stamp
in debug builds.

**Style Sheets palette**

- View > Style Sheets is one list of paragraph and character styles with All,
  Paragraph and Character tabs (Para and Char when it is narrow). Clicking a
  row applies the style the way the toolbar's style menus do. New, Edit, Copy
  and Delete sit beside it and leave Normal, the automatic styles and No Style
  alone.
- It docks to the right of the text, or comes out into a small window of its
  own with the system's title bar (a floating tool window on the Mac that
  hides when Quill is not in front). Whether it shows, its tab and whether it
  is docked are saved in the settings.
- No Style at the top of the paragraph styles puts the selected paragraphs
  back to Normal and takes off their character styles, as one undo step.
- The Style dialog's Character Style menu ends with New Character Style, which
  opens the editor and returns with the new style linked.
- The palette and the style dialogs now share one copy and one delete. That
  fixes the next text taking the wrong style after deleting a character style
  and copies being named "Body copy copy".

**Appearance**

- Preferences > View has Appearance: Auto (follows the system while Quill
  runs), Light or Dark. On the Mac the whole application takes it, including
  alerts and the Open and Save panels.
- In dark mode the page is drawn dark: white paper goes near-black, black and
  automatic text near-white, white text dark, and colors keep their hue.
  Pictures are not touched. Printing, PDF and export are as before.

**Builds and testing**

- A debug build's About window shows when and from what it was built (time,
  branch, commit, and "modified" for uncommitted changes). Release builds are
  unchanged.
- tools/smoketest.py checks a build quickly (version, drawing, opening a small
  document in each main format) in a scratch home folder with its own profile,
  so it never touches real settings.

## 0.15.0 - 2026-11-08

Saving safety, pattern tools, Markdown editing, page breaks and many fixes
from review and fuzzing.

- Naming: the app calls itself Quill everywhere (About box, Info.plist,
  document types, Linux desktop entry and mime type, README and guides), not
  Quill Word Processor. The About box credits Lucas Krupinski and Quill
  contributors.
- Debug builds are a separate app: Quill Debug.app with its own bundle id, no
  document type claims and its own settings, recovery and crash log files
  (QUILL_PROFILE overrides the profile). A debug distribution package gets its
  own bundle, disk volume and place in dist/, and a debug Linux package
  registers nothing.
- Edit > Advanced adds Grep, Regex Search and Sed, using a trimmed regex crate
  (about 440 KB; docs/regex-size.md says what each feature costs). Grep lists
  matching paragraphs and jumps to them, Regex Search works like the Find
  window, and Sed runs s commands with addresses on the document or the
  selection. Each Replace All or Sed run is one Undo step. Follow-up fixes: a
  script that would make the document too big to save changes nothing,
  tracked deleted text is skipped, matches are numbered within the selection,
  Replace All skips empty matches, a refused command leaves Undo and Redo as
  they were, search over many tracked deletions is fast, and Grep searches
  again when its list is older than the document.
- Saving safety: a .qwp save is read back and compared part by part. If it
  differs, Quill says which paragraph and what changed, selects it, and offers
  Save Anyway, which saves, keeps the old file as a backup and makes the window
  match the file in one undoable step. A saved file keeps its permissions when
  it is replaced, and the temporary file is private while it exists.
- Files and limits: .qwp files whose stories nest without end are refused
  instead of overflowing the stack. A document holds at most 4,000 picture
  files and 4,800 header and footer stories, so it can always be saved and
  opened again. Pictures in footnotes and comments are kept when saving .docx.
- Markdown: autosave and crash recovery keep the formatted document while
  Source view is showing, and edited source is recovered as typed. In Source
  view, Paste puts in text only, in the source's font, and formatting commands,
  bars and the ruler are disabled. Pasting into a formatted Markdown file is
  text only too. Return continues numbered items, ends a list on an empty
  item, and takes an empty quoted paragraph out of its quote.
- Fonts and styles: Preferences previews each font in its own face and has a
  Style pop-up for the Default Font's face, which is now saved and used as
  Normal's style in new documents. The panel is called Fonts, and it also now
  saves the default zoom and superscript and subscript sizes. A Color pop-up
  joins the formatting toolbar. Automatic style names show in title case
  (Heading 1, TOC 2, Footnote Text). Revert to Style keeps links, tracked
  changes, comments and table membership.
- Page breaks sit on their own line, can be selected, and their highlight
  stays in their own column or cell. A document that ends in a page break
  shows the page after it. A paragraph that ends in a line break gets an empty
  line after it for the caret.
- Frames and boxes: framed paragraphs are laid out at the frame's width,
  frames measured from their paragraph are placed there, frames are drawn
  whole on the page they start on, and boxes close at page breaks.
- Document-wide changes: Delete Style, Redefine Style, Replace Fonts and
  Replace Color reach every story, including each section's own headers, once
  each and inside Undo.
- Copy and paste: notes and comment replies stay with their copies, pasted
  note ids no longer collide, table cells bring their own notes, and nested
  tables stay whole when cells are pasted.
- Layout: headers and footers are laid out again when the page width, page
  number format or other inputs change. Table rows and merged cells in view
  always have their glyphs. A paragraph can hold any number of fields and
  looks.
- Fixes: Print Merge no longer panics on field names that change length in
  capitals, note ids are safe when a file carries the largest ids, the
  Paragraph dialog keeps a Multiple line spacing it did not change,
  Find/Replace reads font sizes as the Character dialog does, bare modifier
  keys no longer scroll the view, and the settings window stays put when its
  panel changes. An RTF style sheet can no longer put a character style into a
  paragraph style.
- Fuzzing and tests: generated editing programs also check Save Anyway, the
  overnight campaign can run chosen targets (--targets), and the merge data,
  Markdown and clipboard corpora are seeded. The fuzz lock file includes the
  regex and GTK crates.
- README: the 0.14.0 disk image size is corrected to 5.1 MB.

## 0.14.0

Security hardening and publishing, from the eight findings of a security review.

- Numbers from files and dialogs are bounded before arithmetic (DOCX integers,
  HTML list numbers and sizes, dialog lengths). A bad Table Cells row height
  keeps the table as it was.
- HTML export and clipboard write links only for safe schemes; javascript: and
  data: links become plain text.
- HTML style sheets have rule, byte and matching budgets.
- Linux print PDFs are written to a private directory as a new private file.
- Picture, settings, glossary and dictionary files are read with size limits
  and refused if they are pipes, devices or directories. Oversized clipboard
  data is ignored. The link table has size limits.
- Markdown pictures outside the file's folder are left out until you agree.
  A document stops taking pictures after 256 MiB in total.
- Linux: native GTK menus on X11, window icon and application id, and
  tools/install-linux.sh for the desktop entry.
- Publishing: README and user guide cover the Mac (measured sizes, downloads,
  opening an unsigned alpha), BUILD_INSTRUCTIONS_MAC.md, crates marked
  publish = false, third-party notices regenerated.
- Tests pass on Windows. CI runs every crate even after a failure, with the
  Mac job on an Intel runner. The Linux tar.gz sets its own file permissions.

## 0.13.0

- The overnight fuzz script also seeds the DOCX and RTF targets (and the zip
  target from .docx files) from sample documents, and skips Office lock files.
  Version bump only otherwise.

## 0.12.0

- Better font handling in layout: faces supply styles a file leaves out, and
  symbol fonts draw their symbols. Refinements to the DOCX, ODT, HTML and RTF
  readers and writers, which now keep vertical cell merges, symbol font codes
  and hand-set superscripts.
- Tables: cells merge down a column and split again, and adding a column
  that would take a table past the page asks first.
- Colors: deleting a palette color the document uses asks for a replacement.
  The Document dialog sets superscript and subscript sizes. Interface Size
  moves to Preferences > View, which also gains a default zoom.
- Quitting from outside Quill (the Dock, logging out, shutting down) now asks
  about unsaved documents, and the next start no longer takes it for a crash.
- Drop caps wrap the requested number of lines.
- Print Merge, notes and the rich clipboard extended; export tests added.
- Visual baseline images updated.

## 0.11.0

- Branding: new app and document icons, About artwork, MIME type file for
  Linux.
- Character Style dialog and Style dialog finished: Format > Style edits a
  paragraph style's Paragraph and Character settings. A native macOS color
  panel.
- Preferences keeps edits in a draft: Save, Save and Close, or Cancel.
- Alpha builds no longer carry over settings or recovery files from earlier
  versions.
- Feature seed documents and a Markdown fuzz target; license viewer and
  package checks updated.

## 0.10.0

- Character styles added to the document model and carried through the native,
  DOCX, RTF, ODT and HTML formats and the rich clipboard.
- First Character Style dialog (a temporary Character Styles menu) and a
  Preferences pane. Links get a Hyperlink character style.
- Save As in any format, Text Only, ODT and HTML included, makes the new file
  the active document, with a warning first for formats that lose features.
  ODT and HTML move from export only to full save.
- New fuzz targets for character styles, the clipboard and the native format,
  with a seed script.

## 0.9.0

- Border and Picture dialogs, with picture cropping and paragraph and cell
  shading colors; bulleted and numbered lists, started by typing * or -;
  Replace Fonts and Highlight Missing Fonts; native alerts.
- New tables get real borders that print. Context menus for links and
  tables. An editable table of contents sends its edits to the headings.
- Tables of contents and indexes, links, Print Merge and table dialogs
  extended.
- Saving and opening check files more carefully. A script makes combination
  seeds for the fuzzers.

## 0.8.0

- Native macOS Save and Print panels.
- Hyperlinks in the text.
- Fonts given by PostScript name (as other Mac apps and some RTF files name
  them) are recognized.

## 0.7.0

- Picture selection and resizing, moving table rows, and the Table dialogs
  polished, with matching document model changes.

## 0.6.0

- Markdown reader and writer that report what Markdown cannot keep, and a
  Markdown view.
- Comment cards, a crash log and a license viewer.
- winit is built from a patched copy in vendor/winit so a click during a modal
  panel no longer crashes (see vendor/README.md).
- AGENTS.md and the user guide added.

## 0.5.0

- Table Cells dialogs, a color palette (replacing the macOS color well),
  selection across table cells, paragraph and cell borders.
- macOS hyphenation and the system Look Up panel.
- More native macOS dialogs; zoom reworked.
- RTF, ODT and HTML carry more table detail; nested table tests.

## 0.4.0

- Spelling checked as you type; color emoji in text and PDF.
- Paper size and units chosen from the region on first run.
- Footnotes, endnotes, table operations, file handling and Preferences
  extended; more menu commands.

## 0.3.0

- Revisions pane expanded; DOCX table styles, document defaults and tables of
  contents read.
- Handle for selecting and moving a whole table.
- Tables of contents, Find and settings extended; a color well using the macOS
  Colors panel (replaced in 0.5.0).

## 0.2.0

- Editing fuzz target, shared round-trip checks, property tests for the
  readers and writers, and fuzz/VALIDATION.md.
- DOCX and RTF readers keep a formatting revision even when the text was put
  back to its old format.

## 0.1.0

The starting point of the history: document model, format readers and writers,
text layout and the app, with the simulated classic window decoration replaced
by native windows.
