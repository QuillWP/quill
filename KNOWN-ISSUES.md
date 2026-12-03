# Known issues

Quill is beta software. Keep backups of important documents. This list is
what is missing or different today, so you do not have to find it yourself.

## Platforms

- The published builds are for Macs with macOS 11 or later. The Intel builds
  are made on an Apple Silicon Mac and have not been tested on Intel hardware.
  There is no universal build.
- Windows and Linux builds exist in the source but are not supported. The
  Windows build now has native menus and toolbars but is still unreliable
  (it can crash on simple documents), and the Linux build is untested.
- Beta builds are ad hoc signed and are not notarized. See the README for the one-time
  steps to open one.
- The regular Mac app runs in the App Sandbox (a build from source or the
  debug package does not). It arrived in 0.30.0, so settings saved by
  0.25.1 and earlier, which ran outside it, are not carried over. It asks once for the folder of a Markdown file with pictures,
  or of a Print Merge data document. Pictures a Markdown file names in other
  folders are not loaded.

## Not there yet

- Saving a document as Markdown, and the Markdown Source and WYSIWYG views, are
  on hold: no menu offers them. Markdown files still open, and one you opened
  still saves as itself.
- Accessibility: VoiceOver support on the Mac is experimental. Only the main
  document text is exposed, and it has not been tested by people who use
  VoiceOver every day. Reports from VoiceOver users are welcome. Voice
  Control and other accessibility tools see the text only while VoiceOver
  is running.
- Toolbar customization uses drag and drop. Adding, removing and reordering
  commands do not have keyboard equivalents yet.
- Lists: plain text gets list numbers and bullets written into the text.
  HTML's ol and ul show only numbers like "1." and "a.": other numbers
  (such as "1.1." or "a)") go into the text for browsers, marked so Quill
  reads them back as the list. Markdown keeps only bullets and 1, 2, 3
  numbering; letters and outline numbers save as their numbers. In RTF and ODT, a list that
  replaces a whole level's format for itself saves with a definition of
  its own, so it no longer numbers on from other lists of that look. ODT
  letters past z count as Word's do (aa, bb), not as ODF's (aa, ab), and a
  level text ODT cannot say (such as "%1-%2") keeps only its own number. Customize has no
  Font… yet for a number's own font, and lists in headers,
  footers and footnotes show no numbers yet. Picture bullets show as plain
  bullets. Copying list items as plain text leaves their numbers out.
- Citations: the citation dialogs have been tested offscreen and in tests
  more than in everyday use. Arrow keys do not move through the source list
  from the Search box. A source nobody cites is not kept in an ODT file, and
  LibreOffice drops a citation's pages, prefix and suffix when it saves one.
  When Word updates Quill's citation fields it may show them in its own APA
  style rather than the style the file names. Citations in headers and
  footers are not supported.
- Text shaping: letters are placed one at a time with kerning. Standard
  ligatures (fi, fl, ff) are an experimental option in Preferences.
  Right-to-left and complex scripts (Arabic, Hebrew, Indic) do not display
  correctly.
- Tools > Check Grammar is available on macOS. Editing the document clears
  the current results. Run Check Grammar again to refresh them.
- Use As Default in the Document, Section and Style dialogs.
- Spelling follows the system. The thesaurus (and hyphenation off the Mac) are
  US English only. The interface is English only.
- ODT and HTML saves are basic: no headers, footers, columns, frames or
  cropping. Saving to them, or to text or Markdown, keeps what the format can
  hold and the rest is gone once you close the window.
- Annotations: Word's RTF has no resolved state, so an annotation marked
  resolved in Quill opens unresolved in Word from an RTF file (.docx and ODT
  keep it). An ODT annotation about nothing but a picture anchored to a
  character can come back about the text after the picture as well.
- Some RTF features are dropped on import: shapes and text boxes, highlight,
  bookmarks, nested tables (flattened) and double-byte code pages. Old `.doc`
  files are refused.
- The `.qwp` format may still change during the beta.

## Different from other Mac apps

Some Quill keys differ from other Mac apps: Command-Left and Right move by
word; Command-G is Go To; and Command-M opens the Paragraph dialog. Plain Text
has no shortcut, and keys cannot be rebound yet.

## Reporting a problem

See [CONTRIBUTING.md](CONTRIBUTING.md).
