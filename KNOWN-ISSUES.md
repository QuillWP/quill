# Known issues

Quill is beta software. Keep backups of important documents. This list is
what is missing or different today, so you do not have to find it yourself.

## Platforms

- The Mac builds are for macOS 11 or later. The Intel Mac builds
  are made on an Apple Silicon Mac and have not been tested on Intel hardware.
  There is no universal build.
- Windows: the first Windows build is for 64-bit Intel and AMD PCs and has
  been tested on Windows 10 only. It is not signed, has no installer and has
  had far less use than the Mac app. Please report problems.
- Windows: Quill does not register a document type for `.qwp` or `.qwt`
  files. Windows opens them in Quill only after you choose it with Open With,
  and then shows Quill's app icon on them, not the document icon built into
  `quill.exe`.
- Windows: spelling needs Windows' spelling pack for your language. The
  thesaurus data ships in the `data` folder but has not been tried on
  Windows yet. Grammar checking and Read Aloud are Mac only, and printing
  has had little testing.
- Windows: a few screens (Bullets and Numbering) are still drawn the Mac
  way, and font menus do not show names in their own fonts.
- Linux: the first Linux build is for 64-bit Intel and AMD PCs with GTK 3. It
  has been tried by hand on Ubuntu 24.04 only. Its files show a plain icon, and
  so does the dock until you choose Settings > Advanced > Add Icon to App Menu.
  Grammar checking and Read Aloud are Mac only, and printing has had little
  testing.
- No build is signed yet. The Mac builds have no Apple developer certificate
  (they are ad hoc signed) and are not notarized. macOS and Windows warn the
  first time you open one: see the README.
- The regular Mac app runs in the App Sandbox (a build from source or the
  debug build does not). It arrived in 0.30.0, so settings saved by
  0.25.1 and earlier, which ran outside it, are not carried over. It asks once for the folder of a Mail Merge data
  document.

## Not there yet

- Markdown keeps only what it can write: saving a document as Markdown
  leaves out fonts, colors, page layout, headers and footers, footnotes,
  comments and tracked changes (Quill lists them first).
- Accessibility: VoiceOver support on the Mac is experimental. Only the main
  document text is exposed, and it has not been tested by people who use
  VoiceOver every day. Reports from VoiceOver users are welcome. Voice
  Control and other accessibility tools see the text only while VoiceOver
  is running.
- Lists: plain text gets list numbers and bullets written into the text.
  HTML's ol and ul show only numbers like "1." and "a.": other numbers
  (such as "1.1." or "a)") go into the text for browsers, marked so Quill
  reads them back as the list. Markdown keeps only bullets and 1, 2, 3
  numbering; letters and outline numbers save as their numbers. In RTF and ODT, a list that
  replaces a whole level's format for itself saves with a definition of
  its own, so it no longer numbers on from other lists of that look. A level
  text ODT cannot say (such as "%1-%2") keeps only its own number. Lists in
  headers, footers and footnotes show no numbers yet. Picture bullets show
  as plain bullets.
- Citations: the citation dialogs have been tested offscreen and in tests
  more than in everyday use. LibreOffice drops a citation's pages, prefix
  and suffix when it saves one.
  When Word updates Quill's citation fields it may show them in its own APA
  style rather than the style the file names. Citations in headers and
  footers are not supported.
- Zotero: commands work only in the main text, endnote styles use footnotes,
  and a bibliography that Zotero updates is not recorded as a tracked change.
  Documents moved from Google Docs through Zotero's transfer are not read.
  Zotero's citation window can grow past the bottom of the screen when you
  switch it from the list to the library. Zotero sizes that window, not Quill:
  drag it up first, or make it shorter, which Zotero remembers.
- Style names that differ only in capitals are one name in Quill. When a DOCX
  has two such styles, the second is shown with a number ("normal 2"), and
  keeps that name when the document is saved.
- Text shaping: letters are placed one at a time with kerning. Standard
  ligatures (fi, fl, ff) are an experimental option in Settings.
  Right-to-left and complex scripts (Arabic, Hebrew, Indic) do not display
  correctly.
- Tools > Check Grammar is available on macOS. Editing the document clears
  the current results. Run Check Grammar again to refresh them.
- Spelling follows the system. The thesaurus (and hyphenation off the Mac) are
  US English only. The interface is English only.
- ODT and HTML saves are basic: no headers, footers, columns, frames or
  cropping. Saving to them, or to text or Markdown, keeps what the format can
  hold and the rest is gone once you close the window.
- Comments: Word's RTF has no resolved state, so a comment marked
  resolved in Quill opens unresolved in Word from an RTF file (.docx and ODT
  keep it). An ODT comment about nothing but a picture anchored to a
  character can come back about the text after the picture as well.
- Charts, SmartArt, shapes without text and EMF or WMF pictures in a .docx
  show as labeled boxes, on screen and in print. Quill keeps them in .docx and
  .qwp but cannot edit, resize or draw them. One that floats over the text is a
  small mark on screen and does not print. Text boxes become frames, and
  embedded objects such as spreadsheets are kept only as their picture.
- Formatting in a .docx that Quill has nothing for is kept in .docx and .qwp but
  not shown, or shown as the nearest Quill has. Right to left paragraphs are laid
  out left to right, and one aligned left or right in Quill has the other side
  in Word. Editing restrictions are kept but do not apply in Quill. Colors and
  fonts from the file's theme are saved as plain ones, and text effects that use
  them are left out.
- Some RTF features are dropped on import: shapes and text boxes,
  bookmarks, nested tables (flattened) and double-byte code pages (list text in
  a Traditional Chinese RTF opens garbled). Old `.doc`
  files are refused.
- Plain text: only UTF-8, UTF-16, Windows-1252 and Simplified Chinese (GBK,
  two-byte only) are recognised. Big5, Shift-JIS and EUC-KR text opens as
  Windows-1252.
- Tracked changes in an ODT: a deletion that holds a section or frame loses
  its text on import.
- Floating tables: ODT and HTML keep a table's floating position for Quill
  only; other programs show it in line with the text. A floating table does
  not break across pages.
- The `.qwp` format may still gain fields during the beta. Files from
  Quill 0.35.0 on keep opening in every later version, but Quill 0.35.0
  opens a file from a newer version without warning and drops what it
  does not know when saving it. Later versions warn.
- An index made in Word is kept as Word's field and shows its last result.
  Quill does not update it, and its page numbers are as Word last put them.
  Update it in Word. The same goes for a table of contents that is locked,
  is inside a table, or uses a bookmark or chapter numbers.
- A table of contents from Word can list paragraphs by an outline level set
  on the paragraph. Quill keeps that level for Word but does not use it, and
  asks before an update leaves those lines out.

## Different from other Mac apps

Some Quill keys differ from other Mac apps: Command-Left and Right move by
word. Go To is Option-Command-G and the Paragraph dialog is Option-Command-M,
so Command-G stays Find Again. Plain Text has no shortcut, and keys cannot be
rebound yet.

## Reporting a problem

See [CONTRIBUTING.md](CONTRIBUTING.md).
