<p align="center">
  <img src="assets/quill.png" alt="Quill app icon" width="128" height="128">
</p>

<h1 align="center">Quill</h1>

<p align="center">
  <strong>Word compatibility in a much smaller package.</strong><br>
  A capable word processor for the Mac, Windows and now Ubuntu, that opens and saves
  DOCX. The Apple Silicon version is less than 10 MB.<br>
  Styles, pictures, tables, long-document tools and modern file formats.
</p>

<p align="center"><a href="https://quillwp.com">quillwp.com</a></p>

**Status: version 0.43.0.** Testers wanted.
**[Download a build](https://github.com/QuillWP/quill/releases)** from the releases page.

**Windows.** Quill has a 64-bit Windows build. The Windows build has had far less
use than the Mac app and has a few known issues (see [Installing on Windows](#installing-on-windows)).

**Ubuntu.** There is a beta for Ubuntu and other 64-bit Linux desktops, as
a program folder or an AppImage. See
[Installing on Ubuntu](#installing-on-ubuntu). As with Windows, I've done a lot less
testing with Ubuntu, except to see that it passes all tests.

**In a browser.** You can try an experimental version at
[quillwp.com/app](https://quillwp.com/app/), with nothing to install.
[docs/web.md](docs/web.md) lists what it lacks.

**Quill's document format is changing.** Quill is moving from its own `.qwp`
format to Word's DOCX, and new documents are now DOCX. Your `.qwp` files still
open and can still be saved. To move one, use Save As and keep the original,
since a few Quill-only features do not carry over: see
[Moving from QWP to DOCX](docs/docx-migration.md).

**Word compatibility is a work in progress.** Quill opens and saves DOCX, and
the goal is for documents to go to Word and back with nothing lost. It is not
100% there yet: some documents will look different in Word than in Quill, and
a few features do not survive the round trip. Quill warns when a format cannot
keep everything. Keep a copy of anything important, and please report files
that come out wrong.

## Screenshots

Illustrated page in macOS Light and Dark Mode

<p align="center">
  <a href="assets/screenshots/quill-light-mode.webp"><img src="assets/screenshots/quill-light-mode.webp" alt="Introduction to Quill cover with an inserted picture in macOS Light Mode" width="48%"></a>
  <a href="assets/screenshots/quill-dark-mode.webp"><img src="assets/screenshots/quill-dark-mode.webp" alt="The same illustrated cover in macOS Dark Mode" width="48%"></a>
</p>

Table formatting and index references

<p align="center">
  <a href="assets/screenshots/quill-tables.webp"><img src="assets/screenshots/quill-tables.webp" alt="A formatted comparison table with a shaded header and alternating row colors" width="48%"></a>
  <a href="assets/screenshots/quill-index.webp"><img src="assets/screenshots/quill-index.webp" alt="An index with alphabetical entries and page references" width="48%"></a>
</p>

## New in 0.43.0

- New documents are DOCX, and Save offers a DOCX copy of an older `.qwp` file.
- Edits to simple paragraphs of a Word file are saved into that file, and what
  Quill does not show stays as it was. For other changes Quill offers a
  converted copy and leaves the original alone.
- Charts, SmartArt, shapes and much formatting that Quill cannot show are kept
  in DOCX.
- Highlight text, and see highlights from Word, RTF, OpenDocument and web files.
- Undo after editing a note, comment, header or footer in its pane no longer
  crashes or damages a note.
- `.qwp` files are now format 1.19. Update every copy of Quill you use before
  opening them there: earlier versions lose highlights and the objects kept from Word.

The full list is in [VERSION-HISTORY.md](VERSION-HISTORY.md).

## What it does

- **Styles that travel.** Named paragraph and character styles, kept in Quill's
  own format and exchanged with DOCX and RTF.
- **A two-way table of contents.** Headings update the contents. Edit an entry
  and Quill can apply the new name to its heading.
- **Pictures and page layout.** Resize, crop and position pictures, with frames,
  borders, shading, page borders, sections, columns, headers and footers.
- **Long documents.** Footnotes and endnotes, outline view, tables of contents,
  indexes, hyperlinks and page numbering.
- **Tables.** Nested and floating tables, merged and split cells, Table
  Properties, pasting into selected cells and cell borders you can drag.
- **Review.** Comments with replies and resolution, and tracked changes with
  accept and reject in one Review pane.
- **Lists and citations.** Lists that number themselves, as Word's do, and
  sources, citations and a bibliography in four styles, or citations from
  Zotero in any of its styles.
- **Writing tools.** Live spelling, custom dictionaries, thesaurus, hyphenation,
  Find and Replace, a live word count in the status bar, sorting and mail merge.
- **Fonts without installing them.** Load fonts from files, folders and Mac apps
  you choose without adding them to the system Fonts folder.
- **Your choice of format.** Open `.qwp`, DOCX, RTF, ODT, HTML, Markdown
  and plain text; save as `.qwp`, DOCX, RTF, ODT, HTML, Markdown or text;
  and export PDF.
  Save a document as a template (`.qwt`) to start new ones from it. Quill
  warns when a format cannot keep everything.
- **Indexes and contents that Word can update.** A table of contents or index
  made in Quill saves in DOCX as Word's own field, and its entries as TC and
  XE fields. One made in Word keeps its field and switches, so Word can still
  update it. Quill can update most tables of contents and tables of figures from
  Word too, but not an index.

## See Quill at work

**Normal view and tables**

| | |
|---|---|
| ![Quill showing a table of contents with dotted leaders above a section break, then a title page with a moon illustration](docs/images/normal-view.webp) | ![Quill showing a consolidated income statement as a formatted table, with the Stylesheets pane open beside it](docs/images/table-formatting.webp) |
| *Normal view: a table of contents with dot leaders and page numbers, a section break, and a title page with a picture and caption.* | *A financial table with a shaded header and total row, indented line items, right-aligned figures and heavier rules between groups. A chart follows below it.* |

**Light and dark**

| | |
|---|---|
| ![Quill in light mode showing a title page with a drop cap, a picture and a caption](docs/images/light-mode.webp) | ![The same title page in Quill's dark mode](docs/images/dark-mode.webp) |
| *Light mode: a centered title, a captioned picture, a chapter heading and a drop cap in Page Layout view.* | *The same document in dark mode. The ribbon, ruler and page follow the system appearance, and the document's colors are adjusted to stay readable.* |

**Long documents and styles**

| | |
|---|---|
| ![Quill showing a Contents page with chapter titles, dotted leaders and page numbers](docs/images/table-of-contents.webp) | ![Quill's Stylesheets pane listing paragraph and character styles, with Normal selected](docs/images/stylesheets.webp) |
| *A table of contents built from chapter headings, with dot leaders and page numbers that update with the document.* | *The Stylesheets pane lists every paragraph and character style. Create, edit, copy or delete styles, and apply one to the current paragraph with a click.* |

**Pictures**

| | |
|---|---|
| ![Quill showing a short article with a photograph of a man at a typewriter, inserted and centered between two paragraphs](docs/images/picture-typewriter.webp) | ![Quill showing field notes with a photograph of a male lion in profile inserted below the first paragraph](docs/images/picture-lion.webp) |
| *An inserted photograph, centered between paragraphs and scaled to fit the column.* | *A large photograph keeps its shape when it is scaled to fit.* |

Photographs by Tima Miroshnichenko (typewriter) and Elize Bezuidenhout (lion), from [Pexels](https://www.pexels.com/).

## Built to protect your work

Quill has multi-level undo, document recovery, atomic saving and read-back
validation: before it replaces a file, it checks that it can open what it just
wrote. Recovery copies are written in the background, and Quill warns you if
one cannot be saved. With Always Make Backup on, each save keeps the version it
replaces beside the document, as `Report.qwp-backup` (or `Report.docx-backup`).
Import reports and format warnings explain anything that could not be kept.
Links open only for web and mail addresses.

On the Mac, the regular build runs in the App Sandbox, Apple's way of limiting
an app to what you give it. It opens and saves only the documents you choose,
uses the network only when you choose Help > Check for Updates (one request to
GitHub, with no document data) or a Zotero command (which talks to Zotero on
your own computer), and remembers what you opened so Open Recent
works after a restart. (The debug build, and an app you build from source with
`tools/package.py`, do not run in the sandbox; see Building.)

When a Mail Merge data document sits in a folder you did not choose, it asks
you once to allow that folder.

Quill is beta software. Keep backups of important documents. The native
`.qwp` format may still change during the beta.

## Why Quill exists

A capable word processor does not need hundreds of megabytes. Quill has
styles, tables, footnotes, pictures and outlines, and explores what focused
word processing looks like on a modern computer: modern document formats and
useful writing tools, in an app measured in megabytes.

## Help test the beta

Quill is a good fit if you use a Mac with a recent macOS, a 64-bit Windows PC,
or Ubuntu or another 64-bit Linux desktop, write real documents
(letters, reports, manuscripts, notes), have DOCX, RTF or OpenDocument files to
try, and are willing to report what breaks. Please
[open an issue](https://github.com/QuillWP/quill/issues) for anything that breaks, changes or looks wrong.
Say whether you are on the Mac, Windows or Linux, which version (and which
desktop on Linux), and attach a document that shows the problem if you can.

Screen reader support is new: VoiceOver can read the main document text, but
it is experimental. See
[KNOWN-ISSUES.md](KNOWN-ISSUES.md) for what is missing or different, and
[CONTRIBUTING.md](CONTRIBUTING.md) for how to report a problem.

### Reporting a freeze

If Quill freezes or misbehaves, start it from a terminal with
`quill --with-events` (a debug build is best). It writes `quill-events.log`,
and says where when it starts: for the downloaded app that is
`~/Library/Containers/com.quillwp.Quill/Data/`, and for a build from source the
folder you started it from. The log has every action, dialog and slow step,
with a "STUCK" line when Quill sits busy and silent. Send the end of that file with
your report. `quill --help` lists the other options, and
[CONTRIBUTING.md](CONTRIBUTING.md) has the details.

### About the AI agent files

`AGENTS.md` and `CLAUDE.md` are in the repository because AI coding agents are
used to work on Quill. They hold the rules those agents follow (build commands,
limits, how dialogs behave). Everything is reviewed and tested by the
maintainer before release.

### Installing a beta build

Quill needs macOS 11 Big Sur or later. Downloads are built for Apple Silicon
Macs (M1 or newer) and for Intel Macs. The Intel builds are made on an Apple
Silicon Mac and have not been tested on Intel hardware yet, so treat them as
experimental and please report problems.

1. Download the newest disk image from the
   [releases page](https://github.com/QuillWP/quill/releases), open it and drag
   Quill to Applications.
2. The builds are not signed with an Apple developer certificate or notarized
   yet, so macOS stops Quill the first time you open each new version. Apple
   explains how to
   [open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/mh40616/mac).

The first version that runs in the App Sandbox starts with fresh settings:
earlier versions kept them in another place, and beta builds do not carry
settings over.

### Installing on Windows

The Windows build is for 64-bit Intel and AMD PCs, tested on
Windows 10. There is no build for ARM PCs yet.

1. Download the Windows ZIP from the
   [releases page](https://github.com/QuillWP/quill/releases) and unzip it into
   a folder of its own. There is no installer: open `quill.exe` in that folder.
2. The build is not signed yet, so Windows may say it protected your PC. Choose
   More info, then Run anyway. Microsoft explains
   [why the warning appears](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).

Known issues in the Windows build:

- Quill does not register itself for `.qwp` and `.qwt` files yet. Use Open
  With to open them in Quill; they then show Quill's app icon, not a document
  icon.
- Spelling uses the spell checker built into Windows, so it needs the
  spelling pack for your language (Windows installs it with the language, in
  Settings > Time & Language).
- Windows has no thesaurus Quill can use, so the ZIP carries thesaurus and
  hyphenation data in its `data` folder, about 1.4 MB. Keep that folder beside
  `quill.exe`. The thesaurus has not yet been tried on Windows.
- Quill was designed on the Mac first. A few screens, such as Bullets and
  Numbering, still look more like the Mac than Windows, and the font menus show
  names in plain text rather than each in its own font.
- Grammar checking and Read Aloud are on the Mac only. Printing has had little
  testing on Windows.

### Installing on Ubuntu

The Linux build is a beta for 64-bit Intel and AMD PCs with GTK 3, on
Ubuntu 22.04 or later. It has been tried by hand on Ubuntu 24.04 only, and
checked to start on Debian, Fedora and Arch. The build is not signed yet, and
there is none for ARM.

1. Download one of the two Linux files from the
   [releases page](https://github.com/QuillWP/quill/releases) and unpack it:
   the one ending in `-AppImage.tar.gz` holds Quill as an AppImage, one file with
   the whole program in it, and the other holds the program and its files in a
   folder. They are the same Quill.
2. Move the folder to where you want to keep it, open it, and double-click the
   AppImage or `quill`.
3. To put Quill in your applications and dock with its icon, choose Settings >
   Advanced > Add Icon to App Menu. Until then the desktop shows a plain icon.
   Running `./install-linux.sh` in the folder does the same. If you move the
   folder later, do it again.

If the AppImage does not start, it may need FUSE: `sudo apt install fuse3`.
Grammar checking and Read Aloud are on the Mac only, and printing has had
little testing on Linux.

If you would rather build Quill yourself, follow the
[build instructions for the Mac](BUILD_INSTRUCTIONS_MAC.md) or
[for Ubuntu](BUILD_INSTRUCTIONS_UBUNTU.md). A Mac app built from
source runs without the App Sandbox, so it can open any file you can; the
downloadable release is the sandboxed one.

## Building

Step-by-step instructions, including installing the tools, are in
[BUILD_INSTRUCTIONS_MAC.md](BUILD_INSTRUCTIONS_MAC.md) and
[BUILD_INSTRUCTIONS_UBUNTU.md](BUILD_INSTRUCTIONS_UBUNTU.md). In short, you
need Rust and Python 3.11 or newer, with the Xcode Command Line Tools on a Mac
or a C compiler and the GTK 3 development files on Linux.

```sh
python3 tools/package.py            # target/release/Quill.app on the Mac, target/release/quill on Linux
python3 tools/package.py --debug    # debug build
python3 tools/package.py --check    # fmt, clippy and the full test suite first
python3 tools/package.py --sandbox  # a separate App Sandbox test app beside it
python3 tools/package.py --dist     # the packages: release in the sandbox, debug without
python3 tools/package.py --web      # the version for a web browser (docs/web.md)
cargo test --workspace
python3 tools/overnight.py --until 06:00   # the overnight tests (see the user guide)
```

See the [user guide](docs/user-guide.md) and the
[release instructions](docs/release.md) for more.

## License

Available under either the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Packaged builds include
[third-party notices](THIRD-PARTY-NOTICES.txt).
