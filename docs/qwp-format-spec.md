# The .qwp file format, version 1.19

This is the technical specification of `.qwp`, Quill's own document format.
It is meant for people writing programs that read, write or repair Quill
documents. It describes format 1.19 as Quill's code reads and writes it.
A Quill template (`.qwt`) is the same format, marked with the template flag
(5.22, 8.1).

Contents:

1. [About this document](#1-about-this-document)
2. [The container](#2-the-container)
3. [document.bin](#3-documentbin)
4. [The document model in brief](#4-the-document-model-in-brief)
5. [Tag tables](#5-tag-tables)
6. [The text](#6-the-text)
7. [What the reader repairs, refuses and
   limits](#7-what-the-reader-repairs-refuses-and-limits)
8. [Versioning](#8-versioning)
9. [Writing a .qwp file](#9-writing-a-qwp-file)
10. [Recovering a damaged file](#10-recovering-a-damaged-file)
11. [Worked example](#11-worked-example)
12. [What was verified, and open
    questions](#12-what-was-verified-and-open-questions)
- [Appendix A: the decoder](#appendix-a-the-decoder)

## 1. About this document

### 1.1 Citations

Every rule cites the code that carries it out, by name:
`native::read_revision` is the function `read_revision` in `native.rs`,
and `character_styles::StyleSheet::push_character` is the method
`push_character` of `StyleSheet` in `character_styles.rs`. Names are used
rather than line numbers so the citations stay right as the code moves.
`cargo test` checks that every cited function, type and constant still
exists in the file named (`crates/quill-formats/tests/qwp_future.rs`).

The rules were first written from the source of 2026-12-11, between Quill
0.35.0 and 0.36.0, when the tags and encoding in `native.rs` were the same
as in Quill 0.35.0, and updated for format 1.15 on 2026-12-13, for
what a row height measures (5.19) on 2026-12-16, for format 1.16 on
2026-12-17, for format 1.17 on 2026-12-21, which adds the field marker in
section 5.7, for format 1.18 on 2026-12-23, which adds Zotero's codes
(5.38), and for format 1.19 on 2026-12-28, which adds Word's layout version
(5.22), the objects kept from Word (5.39), highlighted text (5.7), Word's
settings that Quill has nothing for (5.40), on 2026-12-29 the fields of a
form (5.41) and on 2026-12-30 bookmarks (5.42).
Section 12 says what was verified and when.

### 1.2 File names used in citations

A citation's first part names the file; `quill_formats` is
`crates/quill-formats/src/lib.rs`.

| Short name | Path |
|---|---|
| `native.rs` | `crates/quill-formats/src/native.rs` |
| `zip.rs` | `crates/quill-formats/src/zip.rs` |
| `lib.rs` | `crates/quill-formats/src/lib.rs` |
| `report.rs` | `crates/quill-formats/src/report.rs` |
| `props.rs`, `para.rs`, `document.rs`, `styles.rs`, `character_styles.rs`, `numbering.rs`, `sources.rs`, `bibstyle.rs`, `revision.rs`, `notes.rs`, `link.rs`, `limits.rs`, `picture.rs`, `contents.rs`, `table.rs`, `merge.rs`, `control.rs` | `crates/quill-core/src/` |
| `sections.rs`, `objects.rs` | `crates/quill-core/src/document/` |
| `qwp-compatibility.md` | `docs/qwp-compatibility.md` |

Paragraphs starting with **Note:** mark things that are unclear in the code,
surprising, or not confirmed.

### 1.3 Two stages of reading

Quill reads a file in two stages, and they matter to anyone who writes one:

1. **The native reader** (`native::read_reported`)
   parses the file and repairs structural problems.
2. **Opening a file** (`quill_formats::load_reported`)
   calls the native reader, refuses documents over the size limits, and then
   forces every measurement into range (`quill_formats::load_reported`).

## 2. The container

A `.qwp` file is a ZIP archive (the module comment of `native.rs`).

### 2.1 Entries

| Entry | Required by the reader | Contents |
|---|---|---|
| `mimetype` | yes | Exactly the 21 bytes `application/x-quillwp`, no newline (`native::MIMETYPE`, `native::read_reported`) |
| `meta.txt` | no, never read | A note for people (`native::write_compact`) |
| `document.bin` | yes | The document, section 3 (`native::read_reported`) |
| `objects/N.png`, `objects/N.jpeg` | when a picture names it | Picture files (`native::write_compact`, `picture::ImageFormat::extension`) |
| `previews/N.png` | when a picture names it | Smaller display copies of pictures (`native::write_compact`) |
| `kept/N.EXT` | when a kept object names it | Files of objects kept from Word (5.39), with the extension each had (`native::pack_pictures`). Since 1.19 |

Quill writes them in this order: `mimetype`, `meta.txt`, `document.bin`,
then the picture and preview files (`native::write_compact`).

`meta.txt` is two lines, each ending in a newline (`native::write_compact`):

```
Quill document, format 1.19
Written by Quill 0.40.1
```

(A file from Quill 0.35.0 or 0.36.0 says format 1.14. The second line is
whichever Quill wrote the file.)

`N` in picture names is one counter shared by `objects/`, `previews/` and
`kept/`, starting at 1, so a file may hold `objects/1.png` and `previews/2.png`
(`native::write_compact`). Two pictures with identical bytes share one entry
(`native::write_compact`). The reader does not depend on these names: it
reads whatever entry a picture record names (`native::read_picture`).

### 2.2 What Quill writes

(`zip::Writer::new`, `zip::Writer::add`, `zip::Writer::add_stored`,
`zip::Writer::add_body`, `zip::Writer::finish`)

- Local file header, "version needed" 20, general purpose flag `0x0800`
  (UTF-8 names) and nothing else.
- Method 8 (deflate, level 6) when that is smaller than the data, otherwise
  method 0 (stored) (`zip::Writer::add`).
- CRC-32 and both sizes in the local header. No data descriptors.
- No extra fields, no file comments, no archive comment.
- A central directory and one end-of-central-directory record, single disk.
- All entries carry the same MS-DOS date and time, in UTC, from the save
  time (`zip::dos_time`).

**Note:** `mimetype` is first and stored, but only because 21 bytes do not
shrink when deflated. The writer calls the ordinary `add`
(`native::write_compact`), not `add_stored`, which exists for ODF
(`zip::Writer::add_stored`).

### 2.3 What Quill accepts

(`zip::Archive::open`, `zip::Archive::names`, `zip::Archive::entry_size`,
`zip::Archive::read`)

| Rule | Where |
|---|---|
| The file must start with the bytes `PK\x03\x04` to be treated as a package when opened | `quill_formats::read_any` |
| Whole archive at most 512 MiB | `zip::MAX_ARCHIVE_BYTES`, `zip::Archive::open`; `quill_formats::MAX_FILE_BYTES` |
| End-of-central-directory record searched for in the last 65,557 bytes, last match first; its comment must fit in the file | `zip::Archive::open` |
| Multi-disk archives refused | `zip::Archive::open` |
| At most 16,384 entries | `zip::MAX_ENTRIES`, `zip::Archive::open` |
| Directory offsets are absolute: data placed before the archive breaks it | `zip::Archive::open` |
| Encrypted entries (flag bit 0) refused | `zip::Archive::open`, `zip::Archive::read` |
| ZIP64 refused (any size or offset equal to `0xFFFFFFFF`) | `zip::Archive::open` |
| One entry at most 512 MiB, all entries together at most 1 GiB (declared sizes, and again as read) | `zip::MAX_ENTRY_BYTES`, `zip::MAX_EXPANDED_BYTES`, `zip::Archive::open`, `zip::Archive::read` |
| Methods 0 and 8 only | `zip::Archive::read` |
| Names compare ignoring ASCII case; the first match wins | `zip::Archive::read` |
| Entry order does not matter; `mimetype` may be anywhere and may be deflated | `zip::Archive::read` |
| Sizes and CRC come from the central directory, so data descriptors are harmless | `zip::Archive::read` |
| The local header must have its signature, the same method as the directory, and no encryption flag. Its name, sizes and CRC are not checked | `zip::Archive::read` |

### 2.4 Checksums

Each entry Quill reads must decompress to exactly the declared size
(`zip::Archive::read`) and match the CRC-32 in the central directory
(`zip::Archive::read`). The CRC is the standard ZIP one, polynomial
`0xEDB88320` (`zip::crc32`, `zip::TABLE`). A mismatch refuses the file.
Entries Quill never reads (`meta.txt`, unused pictures) are never checked.

## 3. document.bin

### 3.1 Header

| Offset | Size | Value |
|---|---|---|
| 0 | 8 | ASCII `QUILLDOC` (`native::MAGIC`) |
| 8 | 2 | Major version, u16 little-endian, 1 (`native::MAJOR`, `native::write_compact`) |
| 10 | 2 | Minor version, u16 little-endian, 18 (`native::MINOR`, `native::write_compact`) |
| 12 | rest | The fields of the Document structure (section 5.1) |

A file with the wrong magic or fewer than 12 bytes is damaged
(`native::read_reported`).

### 3.2 Fields

Everything after the header is a sequence of fields. A field is
(`native::Out::bytes`, `native::fields`, `native::MAX_FIELDS`):

```
tag     unsigned LEB128
length  unsigned LEB128, the number of bytes in the body
body    that many bytes
```

A structure is a body that is itself a sequence of fields. Which fields a
tag means depends on the structure it is in. There is no type byte: a
reader must know each tag's type from the tables.

### 3.3 Types

| Type | Body | Reading rules |
|---|---|---|
| uint | One unsigned LEB128 number | At most 10 bytes (`native::unleb`). Bytes after the number are ignored (`native::uint`). An empty body is damage |
| int | Zigzag, then unsigned LEB128 | Encode `(v << 1) ^ (v >> 63)` (`native::Out::int`); decode `(u >> 1) ^ -(u & 1)` (`native::int`) |
| bool | uint | 0 is false, anything else true (`native::flag`) |
| text | UTF-8, no terminator, no inner length | Bad UTF-8 becomes U+FFFD (`native::text`). Exceptions are noted in the tables |
| color | uint `0xRRGGBB` | Higher bits are discarded (`native::read_chp_in`) |
| enum | uint | Each table says what an unknown value becomes |
| structure | Fields | |

LEB128 stores 7 bits a byte, low bits first, with the top bit set on every
byte but the last (`native::leb`). For example 24 is `18`, 190 is
`be 01`, and the int -300 is zigzag 599, `d7 04`.

Numbers too large for their field are clamped, not wrapped
(`native::i32_of`, `native::u16_of`, `native::u32_of`). In the tables, "i32"
and "u16" and "u32" give the width a value is clamped to.

### 3.4 General rules

- **Lists** are the same tag repeated, in order (the module comment of
  `native.rs`).
- **A repeated single value:** the last one wins, because each occurrence
  overwrites the one before (see any reader loop, such as
  `native::read_chp_in`).
- **Unknown tags are skipped** (the module comment of `native.rs`, and the
  `_ => {}` arm of every reader). Their bodies are not examined, but their
  framing must be right.
- **Missing fields take defaults** (the module comment of `native.rs`).
- **Field order** is not significant between different tags. Order within a
  repeated tag is, since many things are numbered by position.
- **Any damage is fatal.** A field whose length runs past the end of its
  structure, or a number that does not parse, in any structure the reader
  enters, refuses the whole document (`native::fields`,
  `native::read_reported`).
- One structure may hold at most 1,001,024 fields (`native::MAX_FIELDS`,
  `native::fields`).
- Tag numbers above u32 are clamped to u32 maximum (`native::fields`).

## 4. The document model in brief

A document holds:

- three **stories** (lists of paragraphs): the main text, the footnotes'
  text and the comments' text; plus six header and footer stories for the
  first section, and optionally six more for each later section
  (`document::StoryId`, `document::HEADERS`, `document::Document`);
- a **font table**, **paragraph styles**, **character styles** and
  **lists**;
- **document settings**, **section settings** and **summary** information;
- **pictures**, **footnote marks**, **comment details**, **sources** and
  **citations**.

**Units.** Lengths are twips (1/20 point; 1440 to the inch) and font sizes
are half-points, unless a table says otherwise (`props::Twips`,
`props::TWIPS_PER_INCH`).

**How things refer to each other.** These numbering schemes differ, so take
care:

| Reference | Counts | Refers to |
|---|---|---|
| Font id | from 0 | The Nth Document tag 1 |
| Paragraph style id | from 0; 0 is Normal | The Nth Document tag 2 (`styles::NORMAL`) |
| Character style id | **from 1**; 0 is none | The Nth Document tag 13 (`character_styles::StyleSheet::character`) |
| List definition index | from 0 | The Nth Document tag 14 (`numbering::ListInstance`) |
| List id | **from 1** | The Nth Document tag 15 (`numbering::Numbering::list`) |
| Picture object id | **from 1**; 0 is none | The Nth Document tag 10 (`objects::Document::object`) |
| Footnote or comment id | any non-zero u32, stored | A note, by its mark in the text (section 6.3). Footnotes and comments share one id space (`notes::Document::fresh_note_ids`) |
| Citation id | u32, stored | The Document tag 17 with that id |
| Source tag | text | The Document tag 16 whose tag text matches |
| Header slot | 0 to 5 | Header, footer, first header, first footer, even header, even footer (`document::HEADERS`) |

## 5. Tag tables

How to read the tables:

- **Default** is what a missing field reads as.
- **Since** is the minor version that added the field, taken from the
  history beside `MINOR` (`native::MINOR`). A dash means that history
  does not mention the field; treat it as part of the format.
- "W:" says when the writer leaves a field out. With no "W:" it is always
  written.
- Tags not listed for a structure are unused in 1.19.

The history, as the code gives it: 1.1 sections' own headers and footers;
1.2 picture previews; 1.3 hyperlinks; 1.4 tracked changes, and comments'
ranges, replies and resolved state; 1.5 live tables of contents; 1.6 solid
shading colors; 1.7 named character styles and direct-format masks; 1.8
paragraph styles linked to a character style; 1.9 vertically merged cells;
1.10 superscript and subscript as a flag (and per-document sizes for them,
since removed, see 5.37); 1.11 lists; 1.12 automatic paragraph spacing; 1.13
sources, citations, the citation style and the live bibliography; 1.14
bibliography entries marked independently of paragraph style; 1.15 the
template flag, the window a document was saved from, the thin-thick
border line styles, table rows' cell spacing and outline, and cells'
hidden end marks; 1.16 tab stops' own fill character and the character a
Decimal tab lines up on; 1.17 imported DOCX field boundaries; 1.18 Zotero's citations and
bibliographies; 1.19 the version of Word whose layout Word uses,
objects from Word that Quill keeps but cannot show, highlighted text, Word's
settings that Quill has nothing for, the fields of a form, and bookmarks.

### 5.1 Document

The top level of `document.bin`. Writer: `native::write_compact`. Reader:
`native::read_body`.

The starting point for a read is a new empty Quill document with its
character styles removed (`native::read_body`,
`document::Document::for_import`). Anything the file does not supply keeps
that value.

| Tag | Field | Type | Repeats | Default when none | Since |
|---|---|---|---|---|---|
| 1 | Font name | text | yes | `["Helvetica", "Monaco"]` on macOS; the first is `Arial` on Windows and `Liberation Sans` elsewhere (`document::default_font`, `styles::StyleSheet::standard`) | - |
| 2 | Paragraph style | Style (5.26) | yes | Quill's 37 built-in styles (`styles::StyleSheet::standard`) | - |
| 3 | Document settings | DocumentProps (5.22) | no | 5.22 defaults | - |
| 4 | The last section's settings | Section (5.15) | no | 5.15 defaults | - |
| 5 | Summary | Summary (5.25) | no | all empty | - |
| 6 | Main text | Story (5.2) | no | one empty Normal paragraph | - |
| 7 | Footnotes' text | Story | no | one empty paragraph in "footnote text" (`document::blank_notes`) | - |
| 8 | Comments' text | Story | no | one empty Normal paragraph (`document::blank_annotations`) | - |
| 9 | A header or footer of the first section | HeaderSlot (5.3) | yes, one per slot | an empty paragraph in style "header" or "footer" (`document::blank_header`) | - |
| 10 | Picture | Picture (5.32) | yes | none | - |
| 11 | Footnote's own mark | NoteMark (5.33) | yes | none | - |
| 12 | Comment details | CommentInfo (5.34) | yes | none | - (tags 5 and 6 inside: 1.4) |
| 13 | Character style | CharacterStyle (5.27) | yes | only "Normal Character", added after reading | 1.7 |
| 14 | List definition | ListDefinition (5.28) | yes | none | 1.11 |
| 15 | List | List (5.30) | yes | none | 1.11 |
| 16 | Source | Source (5.35) | yes | none | 1.13 |
| 17 | Citation | Citation (5.36) | yes | none | 1.13 |
| 18 | Alternative font name | FontAlternate (5.4) | yes | none | - |
| 19 | Zotero code | ZoteroCode (5.38) | yes | none | 1.18 |
| 20 | A set of Word's settings | WordSettings (5.40) | yes, one per set | none | 1.19 |
| 21 | A field of a form | Control (5.41) | yes, one per field | none | 1.19 |
| 22 | A bookmark of a .docx | Bookmark (5.42) | yes, one per bookmark | none | 1.19 |

(Defaults for 6, 7, 8 and 9 come from
`document::Document::with_default_font`.)

The writer emits them in the order 1, 18, 2, 13, 14, 15, 19, 3, 4, 5, 6, 7, 8,
9 (all six slots), 10, 11, 12, 16, 17, 21, 20. Tags 11, 12 and 17 are sorted by id
(`native::write_compact`).

### 5.2 Story

`native::story`, `native::read_story`.

| Tag | Field | Type | Repeats | Default |
|---|---|---|---|---|
| 1 | Paragraph | Paragraph (5.5) | yes | A story with none gets one empty paragraph (`native::repair`) |

Stories can sit inside one another (a section in the main text holds header
stories). More than 8 deep is damage (`native::MAX_STORY_DEPTH`,
`native::STORY_DEPTH`, `native::DepthGuard`, `native::DepthGuard::enter`,
`native::DepthGuard::drop`).

### 5.3 HeaderSlot

Used by Document tag 9 and SectionHeaders tag 1. `native::write_compact`,
`native::section`, `native::read_body`, `native::read_section`.

| Tag | Field | Type | Default and rules |
|---|---|---|---|
| 1 | Slot | uint | 0 header, 1 footer, 2 first header, 3 first footer, 4 even header, 5 even footer. Missing or above 5: the whole record is ignored |
| 2 | Story | Story | Missing: the record is ignored |

### 5.4 FontAlternate

A display-only substitute for a font that may not be installed, from a
.docx font table. Runs still name the original font (`document::Document`).
`native::write_compact`, `native::read_body`.

| Tag | Field | Type | Rules |
|---|---|---|---|
| 1 | Original font name (lowercase) | text | Must be valid UTF-8 or the file is refused. 1 to 1020 bytes |
| 2 | Alternative name | text | Must be valid UTF-8 or the file is refused. 1 to 255 bytes |

A record with an empty or over-long name is ignored. Records after the
4,096th stored one are ignored.

### 5.5 Paragraph

Writer: `native::paragraph`. Reader: `native::read_paragraph`. Model:
`para::Paragraph`.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | text | text | empty | - | The paragraph's characters, without its end mark (section 6). Invalid UTF-8 refuses the file |
| 2 | run | Run (5.6), repeated | none | - | Character formatting, in order |
| 3 | pap | ParaProps (5.10) | 5.10 defaults | - | Paragraph formatting |
| 4 | mark | enum | 0 | - | What ends the paragraph: 0 paragraph mark, 1 end of table cell, 2 end of table row, 3 section break. Unknown: 0 (`native::read_paragraph`, `para::Mark`) |
| 5 | mark_chp | CharProps (5.7) | 5.7 defaults | - | Format of the paragraph mark itself |
| 6 | row | Row (5.18) | none | - | On a row's end mark, the row's settings. W: only when present |
| 7 | section | Section (5.15) | none | - | On a section break, the settings of the section it ends. W: only when present |
| 8 | bibliography_entry | bool | false | 1.14 | The paragraph is an entry of the generated bibliography. W: only when true |
| 9 | control_range | ControlRange (5.41), repeated | none | 1.19 | The text of a field of a form, in order. W: one per field |
| 10 | bookmark_edge | BookmarkEdge (5.42), repeated | none | 1.19 | Where a bookmark begins or ends, in order. W: two per bookmark, in one paragraph or two |

### 5.6 Run

`native::paragraph`, `native::read_paragraph`.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | length | uint | 0 | Length in **bytes** of UTF-8 (`para::Run`) |
| 2 | chp | CharProps | 5.7 defaults | The format of those bytes |

The runs of a paragraph follow one another from byte 0 and should cover the
text exactly. See section 7.1 for what happens otherwise.

### 5.7 CharProps (character formatting)

Writer: `native::chp`. Reader: `native::read_chp_in`. Defaults:
`props::CharProps::default`.

| Tag | Field | Type | Default | Since | Meaning, allowed values |
|---|---|---|---|---|---|
| 1 | font | uint (u16) | 0 | - | Font id |
| 2 | size | uint (u16) | 24 | - | Half-points. On open, clamped to 2..3276 |
| 3 | bold | bool | false | - | |
| 4 | italic | bool | false | - | |
| 5 | underline | enum | 0 | - | 0 none, 1 single, 2 words only, 3 double, 4 dotted. Unknown: none |
| 6 | strike | bool | false | - | Strikethrough |
| 9 | small_caps | bool | false | - | |
| 10 | all_caps | bool | false | - | |
| 11 | hidden | bool | false | - | Hidden text |
| 12 | color | color | `#000000` | - | |
| 13 | position | int (i32) | 0 | - | Baseline shift in twips, positive is up. On open, clamped to +/-31680 |
| 14 | spacing | int (i32) | 0 | - | Extra letter spacing in twips, negative condenses. Same clamp |
| 15 | object | uint (u32) | 0 | - | Id of the picture, footnote, comment or citation the character stands for (section 6.3) |
| 16 | link | Link (5.8) | none | 1.3 | Hyperlink. W: only when linked |
| 17 | revision | Revision (5.9) | none | 1.4 | Tracked change. W: only when there is one |
| 18 | comment | uint (u32) | 0 | 1.4 | This text is what comment N is about. W: only when non-zero |
| 19 | character_style | uint (u16) | 0 | 1.7 | Character style id, from 1. W: only when non-zero |
| 20 | direct_format | uint (u16) | 0 | 1.7 | Bit mask of fields set directly, over the character style. Masked with `0xFF3F` (`native::read_chp_in`). W: only with tag 19 |
| 21 | script | enum (u16) | 0 | 1.10 | 0 normal, 1 superscript, 2 subscript. Unknown: normal. W: only when 1 or 2 |
| 22 | field_marker | bool | false | 1.17 | Imported DOCX field boundary. W: only when true |
| 23 | zotero | uint (u32) | 0 | 1.18 | This text is shown by the Zotero citation or bibliography whose code has this number (5.38). A number with no code reads as 0. Read only on text: ignored in styles, on paragraph marks and in a tracked change's old format. W: only when non-zero |
| 24 | highlight | color | none | 1.19 | The color behind the text, as tall as its line is with single spacing. Not there: no highlight, and white is a color like any other. Names of the colors Word's highlighter has: `props::HIGHLIGHTS`. W: only when highlighted (`native::chp`) |
| 25 | word | uint (u32) | 0 | 1.19 | The set of Word's settings (5.40) this text has, for a .docx. In a style, those the style gives. W: only when non-zero |

A hidden boundary run contains `.quill-field.begin.INSTRUCTION;` or
`.quill-field.locked.INSTRUCTION;` and its paired end is `.quill-field.end;`.
A field is a begin or locked marker and the next unmatched end marker
after it, in the same story (the main text, a header or footer, a note),
possibly in a later paragraph, and nested fields pair innermost first. Every
character of both markers must be hidden (tag 11) and carry tag 22. The
instruction is trimmed of white space and may contain anything but the `;`
that ends the marker. A marker missing either flag, an unpaired marker and
a partly copied marker are ordinary hidden text that happens to look like
one, and are kept as such. `locked` records that the field's lock flag was
set in the .docx, so Quill saves it locked again. A reader that does not know
tag 22 (Quill 0.35.0 to 0.39.0) shows the markers as hidden text and loses
the tag when it saves, so the fields come back as plain text.

Tags 1 to 6 and 9 to 15 are always written.

The bits of `direct_format`, and of the `mask` in character styles and list
levels (`character_styles::ALL`):

| Bit | Field | Bit | Field |
|---|---|---|---|
| 0 | font | 9 | all_caps |
| 1 | size | 10 | hidden |
| 2 | bold | 11 | color |
| 3 | italic | 12 | position |
| 4 | underline | 13 | spacing |
| 5 | strike | 14 | script |
| 8 | small_caps | 15 | highlight (since 1.19) |
| 6, 7 | unused | | |

Before 1.19, bit 15 was not used and a reader clears it. A file from then has it
clear, so its styles say nothing about highlighting.

A run's tags 1 to 14, 21, 24 and 25 hold the **final** appearance. Tags 19 and 20
only record where it came from; the reader does not rebuild a run's
appearance from its character style.

### 5.8 Link

`native::chp`, `native::read_link`; `link::Link`, `link::Link::new`.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | url | text | empty | Web address, mailto: address or file. Empty: no link |
| 2 | new_window | bool | false | Open in a new window (HTML export) |
| 3 | hover | color | `#0000EE` | Color under the pointer (HTML export) |
| 4 | visited | color | `#551A8B` | Color once followed (HTML export) |

All four are written. A url over 16,384 bytes is dropped and the text stays
unlinked (`link::MAX_URL_BYTES`, `link::Table::add`). Neighboring runs with
equal Link records are one link.

### 5.9 Revision and Stamp (tracked changes)

`native::chp`, `native::stamp`, `native::read_revision`; `revision::Stamp`,
`revision::Stamp::new`, `revision::clip`, `revision::Revision`,
`revision::Revision::is_empty`.

Revision:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | inserted | Stamp | none | This text was inserted |
| 2 | deleted | Stamp | none | This text was deleted (it is still in the file) |
| 3 | formatted_by | Stamp | none | Who changed the formatting |
| 4 | old_format | CharProps | none | The formatting before that change |

Tags 3 and 4 only count together; one without the other is ignored
(`native::read_revision`). A tag 17 inside tag 4 is ignored, so changes do
not nest (`native::read_revision`, `native::read_chp_in`). The old format's
object, link and comment are discarded (`revision::intern`). A Revision with
none of the three is no change (`revision::intern`).

Stamp:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | author | text | empty | Cut to 255 bytes (`revision::MAX_AUTHOR`, `revision::Stamp::new`) |
| 2 | date | text | empty | Written as ISO 8601, `2026-10-23T09:00:00Z`. Cut to 32 bytes; not validated (`revision::Stamp`, `revision::Stamp::new`) |

A tracked paragraph break, insertion or deletion, is a revision on the
paragraph's `mark_chp`.

### 5.10 ParaProps (paragraph formatting)

Writer: `native::pap`. Reader: `native::read_pap`. Defaults:
`props::ParaProps::default`.

| Tag | Field | Type | Default | Since | Meaning, allowed values |
|---|---|---|---|---|---|
| 1 | style | uint (u16) | 0 | - | Paragraph style id |
| 2 | align | enum | 0 | - | 0 left, 1 center, 2 right, 3 justified. Unknown: left (`native::read_align`) |
| 3 | left | int | 0 | - | Left indent |
| 4 | right | int | 0 | - | Right indent |
| 5 | first | int | 0 | - | First-line indent relative to left; negative hangs |
| 6 | before | int | 0 | - | Space before |
| 7 | after | int | 0 | - | Space after |
| 8 | line | LineSpacing (5.11) | auto | - | Line spacing |
| 9 | tab | TabStop (5.12), repeated | none | - | Tab stops |
| 10 | page_break_before | bool | false | - | |
| 11 | keep_with_next | bool | false | - | |
| 12 | keep_together | bool | false | - | |
| 13 | suppress_line_numbers | bool | false | - | |
| 14 | borders | Borders (5.13) | none | - | |
| 16 | in_table | bool | false | - | Inside a table cell |
| 17 | frame | Frame (5.14) | none | - | The paragraph is in a frame. W: only when framed |
| 18 | nest | uint | 0 | - | Table depth beyond the first. Clamped to 4 (`native::read_pap`). W: only when above 0 |
| 19 | shading_color | color | none | 1.6 | Background. W: only when set |
| 20 | widow control **off** | bool | false (so widow control is **on**) | - | Stored inverted. W: only when off (`native::pap`) |
| 21 | list_back | uint (u16) | 0 | - | Style to restore when the paragraph leaves its list. W: only when non-zero |
| 22 | list | ListRef (5.12) | none | 1.11 | List membership. W: only when in a list |
| 23 | before_is_auto | bool | false | 1.12 | Automatic space before. Holds only while `before` is 280. W: only when in force (`native::pap`, `props::AUTO_SPACING`, `props::ParaProps::auto_before`) |
| 24 | after_is_auto | bool | false | 1.12 | The same for space after |
| 25 | contextual_spacing | bool | false | - | No space between paragraphs of the same style |
| 26 | word | uint (u32) | 0 | 1.19 | The paragraph's set of Word's settings (5.40). W: only when non-zero |

### 5.11 LineSpacing

`native::pap`, `native::read_pap`; `props::LineSpacing`.

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | kind | enum | 0 |
| 2 | value | int | 0 |

| kind | Meaning | value |
|---|---|---|
| 0 | Auto | not written |
| 1 | At least | twips |
| 2 | Exactly | twips |
| 3 | Multiple | 240ths of single spacing (240 is single, 480 double). Clamped to 0..65535 |

Unknown kinds read as auto.

### 5.12 TabStop and ListRef

TabStop (`native::pap`, `native::read_pap`):

| Tag | Field | Type | Default | Values |
|---|---|---|---|---|
| 1 | pos | int | 0 | Twips from the left margin. On open clamped to 0..31680, sorted, duplicates removed |
| 2 | align | enum | 0 | 0 left, 1 center, 2 right, 3 decimal, 4 bar. Unknown: left |
| 3 | leader | enum | 0 | 0 none, 1 dots, 2 dashes, 3 underline; since 1.16, 4 character: tag 5 repeated across the tab. Unknown: none |
| 4 | on | uint | 46 (`.`) | Since 1.16. The Unicode code point a decimal tab (align 3) lines its text up on: the first such character after the tab sits at the stop (`TabStop::on`). Only a decimal tab uses it; any other type keeps it, so a tab changed back to decimal lines up as before. A control character or a value that is not a character reads as the period. W: only when it is not the period |
| 5 | fill | uint | none | Since 1.16. Leader 4's character, a Unicode code point (`TabLeader::Char`), drawn repeated from the margin on a fixed step so leaders on different lines line up. Leader 4 without it, or with a value that is not a character, a space or other whitespace, or a control character, reads as no leader; a period, hyphen or underscore reads as leader 1, 2 or 3. W: only with leader 4 |

ListRef (`native::pap`, `native::read_pap`; since 1.11):

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | list | uint (u32) | 0 | List id, from 1 |
| 2 | level | uint | 0 | 0 to 8; larger values become 8 |

### 5.13 Borders and BorderLine

Borders (`native::borders`, `native::read_borders`):

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | top | BorderLine | no line |
| 2 | bottom | BorderLine | no line |
| 3 | left | BorderLine | no line |
| 4 | right | BorderLine | no line |
| 5 | between | BorderLine | no line (the line between bordered paragraphs) |
| 6 | shadow | bool | false |

BorderLine (`native::border_line`, `native::read_border_line`; `props::BorderLine`):

| Tag | Field | Type | Default | Values |
|---|---|---|---|---|
| 1 | style | enum | 0 | 0 none, 1 dotted, 2 hairline, 3 single, 4 thick, 5 double, 6 dashed; since 1.15, Word's thin-thick lines, named as .docx names them: 7 thinThickSmallGap, 8 thickThinSmallGap, 9 thinThickThinSmallGap, 10 thinThickMediumGap, 11 thickThinMediumGap, 12 thinThickThinMediumGap, 13 thinThickLargeGap, 14 thickThinLargeGap, 15 thinThickThinLargeGap (`native::thin_thick_code`). Unknown: none |
| 2 | space | int | 0 | Twips between line and text |
| 3 | color | color | black | Black also means "automatic". W: only when not black. Read by truncating to 32 bits then masking |
| 4 | width | uint | 0 | Eighths of a point, capped at 96. 0 means the style's own width: hairline 2, thick 16, the thin-thick lines 24, others 8 (`props::BorderStyle::default_width`). For a double line it is each stroke's thickness, and for a thin-thick line the width .docx calls `w:sz`; the line's other strokes and gaps follow from it (`props::BorderStyle::parts`). W: only when non-zero |

### 5.14 Frame, FrameH, FrameV

`native::frame`, `native::position`, `native::rel`, `native::read_rel`,
`native::read_align`, `native::read_frame`; defaults
`props::Frame::default`.

Frame:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | h | FrameH | left | Horizontal placing |
| 2 | h_rel | enum | 0 column | What h is measured from |
| 3 | v | FrameV | in line | Vertical placing |
| 4 | v_rel | enum | **1 margin** | What v is measured from |
| 5 | width | int | none (automatic) | W: only when set |
| 6 | from_text | int | 0 | Gap to surrounding text |
| 7 | drop_lines | uint | 0 | For a drop cap, lines spanned (capped at 255) |
| 8 | in_margin | bool | false | Drop cap in the margin |
| 9 | overlay | bool | false | Drawn over the text without moving it |
| 10 | avoid_body | bool | false | A wrapping header drawing pushes the body down |

h_rel and v_rel: 0 column, 1 margin, 2 page. Unknown: column
(`native::read_rel`).

**Note:** a missing `v_rel` reads as margin but an unknown one reads as
column.

FrameH and FrameV each hold a kind and, only with "at offset", an
offset:

FrameH:

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | kind | enum | 0, left |
| 2 | offset | int | 0, twips |

FrameV:

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | kind | enum | 0, in line |
| 2 | offset | int | 0, twips |

Their kinds:

| kind | FrameH | FrameV |
|---|---|---|
| 0 | left | in line (where the paragraph would be) |
| 1 | center | top |
| 2 | right | center |
| 3 | inside | bottom |
| 4 | outside | at offset |
| 5 | at offset | (unknown) |
| unknown | left | in line |

Neighboring paragraphs with identical frames share one frame
(`props::ParaProps`).

### 5.15 Section

Writer: `native::section`. Reader: `native::read_section`. Defaults:
`document::SectionProps::default`.

| Tag | Field | Type | Default | Since | Meaning, allowed values |
|---|---|---|---|---|---|
| 1 | start | enum | **0 no break** | - | 0 no break, 1 new column, 2 new page, 3 even page, 4 odd page. Unknown: **new page** |
| 2 | columns | uint (u16) | 1 | - | At least 1; on open at most 45 |
| 3 | column_spacing | int | 720 | - | |
| 4 | header_from_top | int | 720 | - | |
| 5 | footer_from_bottom | int | 720 | - | |
| 6 | different_first_page | bool | false | - | |
| 7 | page_number_format | enum | 0 | - | 0 1 2 3, 1 I II III, 2 i ii iii, 3 A B C, 4 a b c. Unknown: 0 |
| 8 | restart_page_numbers | bool | false | - | |
| 9 | margin_page_numbers | bool | false | - | Page number printed in the margin |
| 10 | page_number_from_top | int | 720 | - | |
| 11 | page_number_from_right | int | 720 | - | |
| 13 | line_numbers | enum | 0 | - | 0 off, 1 restart each page, 2 each section, 3 continuous. Unknown: off |
| 14 | line_count_by | uint (u16) | 1 | - | Number every Nth line; at least 1 |
| 15 | line_from_text | int | none (automatic, 0.25 in) | - | W: only when set |
| 16 | headers | SectionHeaders (5.16) | none (same as previous section) | 1.1 | W: only when the section has its own |
| 17 | margins | Margins (5.16) | none (use document margins) | - | W: only when set |
| 18 | page_number_start | uint | 1 | - | At least 1; on open at most 99999. W: only when not 1 |
| 19 | page_borders | PageBorders (5.17) | none | - | W: only when set |
| 20 | word | uint (u32) | 0 | 1.19 | The section's set of Word's settings (5.40). W: only when non-zero |

Tags 1 to 11, 13 and 14 are always written.

### 5.16 SectionHeaders and Margins

SectionHeaders (`native::section`, `native::read_section`):

| Tag | Field | Type | Meaning |
|---|---|---|---|
| 1 | one header or footer | HeaderSlot (5.3), repeated | Slots not given are one empty default paragraph |

The presence of Section tag 16, even empty, means the section has its own
set. Only sections of the main story, and the last section, can own headers.
Headers on a section anywhere else are discarded (`native::repair`).
The first section's headers are Document tag 9, not here
(`document::SectionProps`).

Margins (`native::section`, `native::read_section`), each int, default 0:

| Tag | Field | Type |
|---|---|---|
| 1 | left | int |
| 2 | right | int |
| 3 | top | int (negative: exact distance, headers may overlap the body) |
| 4 | bottom | int (negative: the same) |
| 5 | gutter | int |

### 5.17 PageBorders and PageBorderLine

PageBorders (`native::page_borders`, `native::read_page_borders`):

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | top side | PageBorderLine | none |
| 2 | left side | PageBorderLine | none |
| 3 | bottom side | PageBorderLine | none |
| 4 | right side | PageBorderLine | none |
| 5 | display | enum | 0: 0 all pages, 1 first page only, 2 all but the first. Unknown: all |
| 6 | from_page_edge | bool | false |
| 7 | behind_text | bool | false |

Note the order: top, left, bottom, right (`document::PageBorders`), unlike
Borders.

PageBorderLine (`native::page_borders`, `native::read_page_border_line`):

| Tag | Field | Type | Default | Rules |
|---|---|---|---|---|
| 1 | style | text | `single` | A .docx border style name. Kept only if at most 64 ASCII letters and digits; otherwise the default. Invalid UTF-8 refuses the file |
| 2 | color | color | automatic | W: only when set |
| 3 | size | uint (u16) | 4 | Eighths of a point for lines, whole points for art borders |
| 4 | space | uint (u16) | 0 | Points |
| 5 | shadow | bool | false | |

### 5.18 Row (table row)

Writer: `native::row`. Reader: `native::read_row`.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | cell | Cell (5.20), repeated | no cells | Left to right |
| 2 | gap | int | 0 | Space between columns; half pads each side. Quill's new tables use 158 |
| 3 | indent | int | 0 | Where the first cell's text starts, from the left margin |
| 4 | height | RowHeight (5.19) | auto | |
| 5 | align | enum | 0 | As ParaProps align |
| 6 | pad_top | int | 0 | Padding above text in every cell. W: only when non-zero |
| 7 | pad_bottom | int | 0 | W: only when non-zero |
| 8 | space_before | int | 0 | Room above the table (on its first row). W: only when non-zero |
| 9 | space_after | int | 0 | Room below the table (on its last row). W: only when non-zero |
| 10 | repeat_header | bool | false | Repeat on each page. W: only when true |
| 11 | keep_whole | bool | false | Do not split across pages. W: only when true |
| 12 | alt title | text | empty | The table's alternative text, on its first row. W: only when there is alternative text |
| 13 | alt description | text | empty | As 12 |
| 14 | float | TableFloat (5.21) | none (in the text) | Text flows around the table. Every row carries the same |
| 15 | cell_spacing | int | 0 | Since 1.15. Word's cell spacing, in twips, 0 to 2880 (a larger value reads as 2880): each cell stands in a box of its own, twice this far from its neighbors and from the table's outline. 0 is none, the cells sharing their edges. W: only when non-zero |
| 16 | outline | Borders (5.13) | none | Since 1.15. The table's outside lines, drawn round its cells when tag 15 is set: top, bottom, left and right (tags 5 and 6 of Borders unused). Every row of the table carries the same; the first row draws the top line and the last the bottom. W: only when a line is set |
| 17 | word | uint (u32) | 0 | Since 1.19. The row's set of Word's settings (5.40). W: only when non-zero |
| 18 | table_word | uint (u32) | 0 | Since 1.19. The table's set (5.40). Every row of the table carries the same; the first row's is used. W: only when non-zero |

The history beside `MINOR` mentions none of these but 15 to 18.

### 5.19 RowHeight

`native::row`, `native::read_row`.

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | kind | enum | 0, auto |
| 2 | value | int | 0, twips |

Kind 0 auto, 1 at least, 2 exactly. Unknown: auto.

The value is the room for the row's text, as Word's `w:trHeight`: an
at-least row is the larger of the value and its text, plus the cells'
padding above and below (Row tags 6 and 7, or Cell tags 8 and 10) and the lines
along the row's edges; an exact row is the value plus the padding below.
Quill 0.36.0 and earlier counted the padding inside the value, so such a
row with top or bottom padding drew shorter there.

### 5.20 Cell

`native::row`, `native::read_row`; `props::CellProps`.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | width | int | 0 | - | From this cell's left edge to the next |
| 2 | borders | Borders | none | - | |
| 4 | valign | enum (u16) | 0 | - | 0 top, 1 center, 2 bottom. Unknown: top. W: only when not top |
| 5 | shading_color | color | none | 1.6 | W: only when set |
| 6 | vmerge | enum (u16) | 0 | 1.9 | 0 not merged, 1 top of a vertical merge, 2 continues the cell above. Unknown: 0. W: only when 1 or 2 |
| 7 | pad left | int | the table's | - | W: only when set |
| 8 | pad top | int | the table's | - | W: only when set |
| 9 | pad right | int | the table's | - | W: only when set |
| 10 | pad bottom | int | the table's | - | W: only when set |
| 11 | diagonal_down | BorderLine | none | - | From top left. W: only when not the default line |
| 12 | diagonal_up | BorderLine | none | - | From top right. W: only when not the default line |
| 13 | hide_mark | bool | false | 1.15 | Word's `hideMark`: the row's height leaves out the cell's last line when that line holds nothing (an empty last paragraph, or the line a closing line break leaves), with that paragraph's space after; even a cell's only line, except in a row that starts the document. W: only when true |
| 14 | word | uint (u32) | 0 | 1.19 | The cell's set of Word's settings (5.40). W: only when non-zero |

A merge-continuation cell stays in its row but is empty
(`props::VMerge`).

### 5.21 TableFloat

`native::row`, `native::read_float`.

| Tag | Field | Type | Default when missing |
|---|---|---|---|
| 1 | h | FrameH | left |
| 2 | h_rel | enum | column |
| 3 | v | FrameV | in line |
| 4 | v_rel | enum | margin |
| 11 | from_text left | int | 0 |
| 12 | from_text top | int | 0 |
| 13 | from_text right | int | 0 |
| 14 | from_text bottom | int | 0 |

The writer always writes all eight.

**Note:** tags 1 to 4 are parsed with the Frame reader
(`native::read_float`), so missing fields take **Frame** defaults, not the
model's own `TableFloat::default` (at 0 from the column, 180 twips from the
text at left and right, `props::TableFloat::default`). An empty TableFloat
therefore reads as in line, relative to the margin, with no gap. Frame tags
5 to 10 here are parsed and then discarded.

### 5.22 DocumentProps

Writer: `native::document_props`. Reader: `native::read_document_props`.
Defaults: `document::DocumentProps::default`.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | page_width | int | 12240 | - | On open 1440..31680 |
| 2 | page_height | int | 15840 | - | On open 1440..31680 |
| 3 | margin_left | int | 1800 | - | |
| 4 | margin_right | int | 1800 | - | |
| 5 | margin_top | int | 1440 | - | |
| 6 | margin_bottom | int | 1440 | - | |
| 7 | top_exact | bool | false | - | Top margin is exact, not "at least" |
| 8 | bottom_exact | bool | false | - | |
| 9 | gutter | int | 0 | - | Binding margin |
| 10 | mirror_margins | bool | false | - | Facing pages |
| 11 | default_tab | int | 720 | - | On open 36..31680 |
| 14 | even_odd_headers | bool | false | - | |
| 15 | footnote_position | enum | 0 | - | 0 bottom of page, 1 beneath text, 2 end of section, 3 end of document. Unknown: 0 |
| 16 | footnote_restart_each_page | bool | false | - | |
| 17 | footnote_start | uint (u16) | 1 | - | At least 1 |
| 18 | track_changes | bool | false | - | Changes are being tracked |
| 19 | live_toc | Toc (5.23) | none | 1.5 | A table of contents Quill keeps up to date. W: only when there is one |
| 20 | view | enum | none | - | View to open in: 0 normal, 1 outline, 2 page layout. Unknown: none. W: only when set |
| 22 | citation_style | enum | 0 | 1.13 | 0 APA 7, 1 MLA 9, 2 Chicago author-date, 3 IEEE. Unknown: APA (`bibstyle::BibStyle`, `native::style_code`, `native::read_style_code`) |
| 23 | bibliography | Bibliography (5.24) | none | 1.13 | The document has a generated bibliography. W: only when it has |
| 24 | template | bool | false | 1.15 | The file is a template: opening it opens a new untitled copy, and the file is left as it was. Written only in a `.qwt` (8.1). W: only when true (`native::document_props`, `native::read_document_props`) |
| 25 | window | Window | none | 1.15 | The window the document was saved from, to open it in again. W: only when set; Quill sets it on every save to .qwp or .qwt, so a file Quill wrote has it (`document::SavedWindow`) |
| 26 | zotero_data | text | empty | 1.18 | Zotero's settings for the document (its citation style and preferences), as Zotero gave them. Quill does not read them. Over 65,536 bytes: dropped on open (`zotero::MAX_DATA_BYTES`). W: only when not empty |
| 27 | word_mode | uint | 15 | 1.19 | The version of Word whose layout rules Word follows for the document, `compatibilityMode` in a .docx: 11 Word 2003, 12 Word 2007, 14 Word 2010, 15 Word 2013 and later. Kept from a .docx so that a .docx made from this file lays out in Word as the first one did. Quill's own layout does not use it. Below 11 reads as 11, above 15 as 15. W: only when not 15 (`DocumentProps::word_mode` in `document.rs`) |
| 28 | word | uint (u32) | 0 | 1.19 | The whole document's set of Word's settings (5.40). W: only when non-zero |

Tags 1 to 11, 14 to 18 and 22 are always written. Tag 24 is written only
when true. A file another program writes may leave out tag 25, and then
the document opens at the default window size and the zoom set in
Quill's settings.

Window (`native::document_props`, `native::read_window`):

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | left | int | - | Left edge of the window's outer frame, in points from the main screen's left edge. W: only with a frame |
| 2 | top | int | - | Top edge of the outer frame, in points from the top of the main screen. W: only with a frame |
| 3 | width | uint | - | Width in points. W: only with a frame |
| 4 | height | uint | - | Height in points. W: only with a frame |
| 5 | zoom | uint | 0 | The zoom in hundredths of a percent (15000 is 150%). On open, clamped to 10%..800% |

The frame is tags 1 to 4 together. A window in full screen is saved with
no frame, only its zoom. A frame with a tag missing, a width or height
outside 1..100000, or a left or top beyond 1000000 points either way is
ignored and the zoom kept. Coordinates are in points (logical pixels), on
the screens of the computer that saved the file: Quill opens a frame whose
title bar is on no screen it has now at the top left corner of the main
screen, shrinks one larger than that screen to fit, and moves one that
would cover another window's corner down and right.

### 5.23 Toc

`native::document_props`, `native::read_document_props`;
`contents::TocOptions`, `contents::TocOptions::default`. Since 1.5.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | outline | bool | true | Collect headings |
| 2 | page_numbers | bool | true | |
| 3 | from | uint | 1 | First heading level, clamped to 1..9 |
| 4 | to | uint | 9 | Last level, clamped to 1..9 and raised to `from` if lower |
| 5 | entries | bool | true | Also collect `.c.` entries (section 6.6) |

### 5.24 Bibliography

`native::document_props`, `native::read_document_props`;
`sources::BibliographyOptions::default`. Since 1.13.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | title | text | empty | Heading above the entries, or none |
| 2 | cited_only | bool | true | List only cited sources |

### 5.25 Summary (document properties shown to the user)

`native::summary`, `native::read_summary`. All text, default empty.

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | title | text | empty |
| 2 | subject | text | empty |
| 3 | author | text | empty |
| 4 | version | text | empty |
| 5 | keywords | text | empty |

There are no created or modified dates in the format.

### 5.26 Style (paragraph style)

Writer: `native::style`. Reader: `native::read_style`. Model:
`styles::Style`.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | name | text | empty | - | Built-in names are lowercase ("heading 1", "toc 2") |
| 2 | based_on | uint (u16) | none | - | Style id. W: only when set |
| 3 | next | uint (u16) | 0 | - | Style of the paragraph after Return |
| 4 | pap | ParaProps | defaults | - | The **complete** paragraph format |
| 5 | chp | CharProps | defaults | - | The **complete** character format |
| 6 | builtin | bool | false | - | One of Quill's automatic styles |
| 7 | character | uint (u16) | 0 | 1.8 | Linked character style id. W: only when non-zero |
| 8 | own_chp | CharProps | = chp when tag 7 is 0 or missing | 1.8 | The style's own format under the linked one. W: only with tag 7 |
| 9 | word | uint (u32) | 0 | 1.19 | What Word's list of styles says of this one (5.40), such as where it is listed. What its text and paragraphs have is in tags 4, 5 and 8. W: only when non-zero |

Styles are numbered by position, from 0. Style 0 is Normal. Styles are not
resolved through `based_on` on reading: each record is complete. When a
character style is linked (and is not "Normal Character"), opening
recomputes `chp` from `own_chp` and that character style, so the stored tag
5 is replaced (`limits::Document::keep_in_bounds`,
`styles::StyleSheet::linked_chp`).

Built-in style ids in a new document (`styles::StyleSheet::standard`,
`styles::StyleSheet::ensure_title_styles`): 0 Normal, 1-9 heading 1-9, 10
header, 11 footer, 12 footnote text, 13 footnote reference, 14 page number,
15 line number, 16-22 index 1-7, 23-31 toc 1-9, 32 PostScript, 33 Title, 34
Subtitle, 35 Caption, 36 List Paragraph.

### 5.27 CharacterStyle

`native::write_compact`, `native::read_body`;
`character_styles::CharacterFormat`, `character_styles::CharacterStyle`,
`character_styles::DEFAULT_CHARACTER_NAME`,
`character_styles::CharacterStyle::is_normal`. Since 1.7.

| Tag | Field | Type | Default | Rules |
|---|---|---|---|---|
| 1 | name | text | empty | Trimmed. Must be non-empty, at most 255 characters, and unique ignoring ASCII case, or **the whole file is refused** (`character_styles::StyleSheet::push_character`, `character_styles::CharacterNames::add`) |
| 2 | mask | uint (u16) | 0 | Which fields of tag 3 the style sets (bits in 5.7). Masked with `0xFF3F` |
| 3 | chp | CharProps | defaults | Only the fields named in the mask are kept (`character_styles::CharacterFormat::new`) |
| 4 | word | uint (u32) | 0 | Since 1.19. As tag 9 of a paragraph style (5.26). What its text has is in tag 3, whatever the mask says. W: only when non-zero |

When applied over a paragraph's format, the boolean fields bold, italic,
strike, small_caps, all_caps and hidden **toggle** the paragraph's value
rather than set it (`character_styles::CharacterFormat::resolved`).

If there is no style named "Normal Character", the reader renames one named
"Normal", or else appends one with mask 15 (font, size, bold, italic); every
paragraph style with no valid link is then linked to it
(`character_styles::StyleSheet::ensure_normal_character`,
`native::read_body`).

### 5.28 ListDefinition

`native::list_definition`, `native::read_list_definition`;
`numbering::ListDefinition`. Since 1.11.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | name | text | empty | |
| 2 | kind | enum | 1 | 0 single level, 1 hybrid multilevel, 2 multilevel. Unknown: 1 |
| 3 | nsid | uint (u32) | 0 | .docx identifier, kept for round trips |
| 4 | template | uint (u32) | 0 | .docx template code |
| 5 | style_link | text | none | Numbering style this defines. W: only when set |
| 6 | num_style_link | text | none | Numbering style it takes levels from. W: only when set |
| 7 | level | ListLevel (5.29), repeated | | Levels 0 to 8 in order. Missing levels are filled with the standard numbered list's. A tenth refuses the file |

At most 32,768 definitions (`limits::MAX_LIST_DEFINITIONS`,
`native::read_body`).

### 5.29 ListLevel

`native::list_level`, `native::read_list_level`; defaults
`numbering::ListLevel::numbered`. Since 1.11.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | start | int | 1 | First number; negative becomes 0 |
| 2 | format | text | `decimal` | A .docx number format name: `decimal`, `lowerLetter`, `lowerRoman`, `bullet`, `none` and so on. Not validated |
| 3 | custom | text | none | Custom format pattern. W: only when set |
| 4 | text | text | `%1.` | Label; `%1` to `%9` stand for the numbers of levels 1 to 9; for bullets, the bullet. Cut to 255 characters |
| 5 | restart | uint | none | None: restart after any higher level; 0: never; n: after level n or higher. Capped at 8. W: only when set |
| 6 | legal | bool | false | Show every number in Arabic |
| 7 | align | enum | 0 | 0 start, 1 center, 2 end. Unknown: start |
| 8 | suffix | enum | 0 | After the number: 0 tab, 1 space, 2 nothing. Unknown: tab |
| 9 | left | int | 720 | Left indent |
| 10 | hanging | int | 360 | How far the first line hangs |
| 11 | tab | int | none | Tab stop after the number. W: only when set |
| 12 | style | uint (u16) | none | Paragraph style tied to this level. W: only when set |
| 13 | mask | uint (u16) | 0 | Which fields of tag 14 apply to the number |
| 14 | chp | CharProps | defaults | The number's own format |

The defaults are those of level 0, whichever level is being read.

### 5.30 List

`native::list_instance`, `native::read_list_instance`. Since 1.11.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | definition | uint (u32) | 0 | Index of the definition, from 0. If any list names a definition that does not exist, **the file is refused** (`native::read_body`) |
| 2 | override | LevelOverride (5.31), repeated | none | At most 9; a tenth refuses the file |

At most 32,768 lists (`limits::MAX_LISTS`, `native::read_body`).

### 5.31 LevelOverride

`native::list_instance`, `native::read_list_instance`. Since 1.11.

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | level | uint | 0 | 0 to 8 |
| 2 | start | int | none | Restart the level at this number; negative becomes 0 |
| 3 | definition | ListLevel | none | Replaces the level (its start and restart are not used, `numbering::Numbering::levels`) |

### 5.32 Picture

Writer: `native::picture`. Reader: `native::read_picture`. Model:
`picture::Crop`, `picture::CROP_WHOLE`, `picture::Picture`. The Nth picture
record is object id N.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | format | enum | 0 | - | 1 JPEG; anything else PNG |
| 2 | pixel width | uint (u32) | 0 | - | |
| 3 | pixel height | uint (u32) | 0 | - | |
| 4 | natural width | int | 0 | - | Twips at the image's own resolution (72 dpi if none) |
| 5 | natural height | int | 0 | - | |
| 6 | shown width | int | 0 | - | Size on the page after scaling and cropping |
| 7 | shown height | int | 0 | - | |
| 8 | crop left | int | 0 | - | In 1/100000 of the natural size; negative adds space |
| 9 | crop top | int | 0 | - | |
| 10 | crop right | int | 0 | - | |
| 11 | crop bottom | int | 0 | - | |
| 12 | file | text | empty | - | ZIP entry name of the image. **Must exist** or the file is refused |
| 13 | preview file | text | none | 1.2 | ZIP entry of a display preview. W: only with a preview |
| 14 | preview pixel width | uint | none | 1.2 | W: with 13 |
| 15 | preview pixel height | uint | none | 1.2 | W: with 13 |
| 16 | description | text | empty | - | Alt text, cut to 1000 characters. W: only when non-empty |
| 17 | caption | text | empty | - | Cut to 1000 characters. W: only when non-empty |
| 18 | link | text | empty | - | Address opened by clicking; dropped if over 16,384 bytes. W: only when non-empty |
| 19 | decorative | bool | false | - | Screen readers skip it. W: only when true |
| 20 | kept | KeptObject | none | 1.19 | The object from Word this picture stands for (5.39). W: only with one (the `kept` field of `picture::Picture`) |

Tags 1 to 12 are always written.

**Previews.** If tag 13 names an entry, that entry must exist, must be a
PNG, and its pixel size must equal tags 14 and 15. Otherwise the file is
refused (`native::read_picture`).

**On open** (`picture::Picture::keep_in_bounds`,
`picture::Picture::from_bytes`): format, pixel size and natural size are
recomputed from the image data when it can be parsed; shown size is clamped
to 1..31680; crops are clamped so that something remains; a decorative
picture loses its description.

### 5.33 NoteMark

`native::write_compact`, `native::read_body`. A footnote that shows a custom
mark instead of a number.

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | footnote id | uint (u32) | 0 |
| 2 | mark | text | empty |

### 5.34 CommentInfo (comment details, replies, resolved state)

`native::write_compact`, `native::read_body`; `notes::AnnotationInfo`.

| Tag | Field | Type | Default | Since | Meaning |
|---|---|---|---|---|---|
| 1 | comment id | uint (u32) | 0 | - | |
| 2 | initials | text | empty | - | |
| 3 | author | text | empty | - | |
| 4 | date | text | empty | - | ISO 8601 time, or just the day in older files |
| 5 | parent | uint (u32) | none | 1.4 | This comment is a reply to that one. W: only for replies |
| 6 | done | bool | false | 1.4 | Marked resolved |

A later record with the same id replaces an earlier one.

### 5.35 Source and Name

Writer: `native::source`. Reader: `native::read_name`,
`native::read_source`. Model: `sources::SourceKind`, `sources::Name`,
`sources::Source`. Since 1.13.

Source:

| Tag | Field | Type |
|---|---|---|
| 1 | tag (citations use it) | text |
| 2 | kind | enum |
| 3 | author | Name, repeated |
| 4 | editor | Name, repeated |
| 10 | title | text |
| 11 | container (journal, book, website) | text |
| 12 | year | text |
| 13 | month | text |
| 14 | day | text |
| 15 | volume | text |
| 16 | issue | text |
| 17 | pages | text |
| 18 | edition | text |
| 19 | publisher | text |
| 20 | city | text |
| 21 | url | text |
| 22 | doi | text |
| 23 | accessed | text |

All default to empty. Tags 10 to 23 are written only when non-empty.

kind: 0 book, 1 journal article, 2 book chapter, 3 conference paper, 4
report, 5 website, 6 other. Missing or unknown: book (`sources::SourceKind`,
`native::kind_code`, `native::read_kind_code`).

On reading: a source whose tag is empty or only spaces is dropped; so is a
second source with the same tag; tag is cut to 255 characters, other fields
to 4,096; at most 100 authors and 100 editors; at most 20,000 sources
(`limits::Document::keep_sources_in_bounds`,
`sources::Source::keep_in_bounds`, `native::read_body`).

Name:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | organization | bool | false | W: only for organizations |
| 2 | last name, or the organization's name | text | empty | |
| 3 | first name | text | empty | People only |
| 4 | middle name | text | empty | People only |

### 5.36 Citation and CitationEntry

`native::write_compact`, `native::read_entry`, `native::read_body`. Since
1.13.

Citation:

| Tag | Field | Type | Default |
|---|---|---|---|
| 1 | citation id | uint (u32) | 0 |
| 2 | entry | CitationEntry, repeated | none; at most 50, extra ignored |

CitationEntry:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | source tag | text | empty | |
| 2 | prefix | text | empty | Such as "see" |
| 3 | suffix | text | empty | |
| 4 | pages | text | empty | Pages cited |
| 5 | flags | uint | 0 | Bit 0 hide author, bit 1 hide year, bit 2 hide title |

At most 250,000 citations; each text field is cut to 4,096 characters
(`limits::Document::keep_sources_in_bounds`, `native::read_body`).

The bibliography settings are DocumentProps tags 22 and 23 (5.22, 5.24) and
its entries are paragraphs flagged with Paragraph tag 8.

### 5.37 Tags not used in 1.19

Earlier builds (before the 0.35.0 baseline) wrote these. A 1.19 reader
skips them. Do not reuse them. This list comes from the repository history,
not from the current source.

| Structure | Tag | Was | Removed in commit |
|---|---|---|---|
| CharProps | 7, 8 | outline, shadow | `83c3c9e` |
| ParaProps | 15 | shading percentage | `171bb8e` |
| Cell | 3 | shading percentage | `171bb8e` |
| Section | 12 | include endnotes | `bd258b7` |
| DocumentProps | 12 | widow control (moved to paragraphs) | `133aba8` |
| DocumentProps | 13 | print hidden text | `a5cc5af` |
| DocumentProps | 21 | superscript and subscript sizes | `f1b5935` |

### 5.38 ZoteroCode

A citation or bibliography made by Zotero. Writer:
`native::write_body_fields`. Reader: `native::BodyFields`. Model:
`crates/quill-core/src/zotero.rs`. Since 1.18.

| Tag | Field | Type | Default and rules |
|---|---|---|---|
| 1 | Number | uint (u32) | What CharProps tag 23 names it by. Missing or 0: the record is ignored. Numbers have no order and no meaning outside the file; Quill gives new ones each time it runs |
| 2 | Code | text | What Zotero stores for the field, which Quill keeps and never reads beyond its first word. At most 1,048,576 bytes; a longer or empty one is dropped, leaving its text as ordinary text (`zotero::MAX_CODE_BYTES`) |

A citation's code is `ITEM CSL_CITATION ` and a JSON object; a
bibliography's is `BIBL `, a JSON object and ` CSL_BIBLIOGRAPHY`. These are
Zotero's own notation, the same as in a Word document it has worked on,
after the words `ADDIN ZOTERO_`.

The field itself is the text: the longest stretch of runs with the same
number, not counting text a tracked change deleted. A bibliography carries
on over a paragraph mark when the text on both sides of the mark has its
number; its paragraph marks do not hold the number themselves. Each code is
written once however many runs use it, and one no text uses is not written.

### 5.39 KeptObject, KeptFile and KeptLink

An object from a .docx that Quill cannot show or edit, such as a chart,
SmartArt, a shape or an EMF picture, kept so that a .docx made from this file
has it as Word wrote it. It belongs to a Picture record (tag 20), which gives
its size in the text and what to show in its place. Writer:
`native::kept_object`, `native::kept_link`. Reader: `native::read_kept`,
`native::read_kept_link`. Model: `crates/quill-core/src/kept.rs`. Since 1.19.

KeptObject:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | kind | enum | 0 | 0 shape, 1 chart, 2 SmartArt, 3 picture; anything else reads as a shape. Only for the word in the box |
| 2 | xml | text | empty | The object's element: `w:drawing`, `w:pict` or `mc:AlternateContent`. It declares every namespace it uses. Relationship ids in it are ids of its links |
| 3 | link | KeptLink, repeated | none | The relationships the element uses |
| 4 | file | KeptFile, repeated | none | The files it needs, numbered from 0 in this order |
| 5 | floating | bool | false | It floats over or under the text in Word and takes no room: a small mark here, which does not print. W: only when true |
| 6 | likeness | bool | false | The Picture's image shows what the object looks like. Without it Quill draws a box with the kind's name. W: only when true |

KeptFile:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | file | text | empty | ZIP entry name of its bytes. **Must exist** or the file is refused |
| 2 | content type | text | empty | Its type in the .docx package |
| 3 | link | KeptLink, repeated | none | Its own relationships, whose ids its bytes use |

KeptLink:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | id | text | empty | The relationship id |
| 2 | type | text | empty | The relationship type's address |
| 3 | outside | text | empty | A target outside the document. Quill never opens it. W: only without 4 |
| 4 | file number | uint (u32) | none | The KeptFile it leads to. W: only without 3 |

An object that would break a .docx is dropped on reading, and its Picture is
then an ordinary picture: one whose element is of another kind, is not well
formed, uses a namespace it does not declare or a link it does not have, or
whose link leads to a file it does not have (`is_sound` in
`crates/quill-formats/src/docx/kept.rs`).

### 5.40 WordSettings and WordSetting

Formatting from a .docx that Quill has nothing for, kept so that a .docx saved
again still has it. Each different set is in the file once, at Document tag 20,
and what has it gives the set's number. Writer: `native::write_compact`.
Reader: `native::read_word_settings`. Model:
`crates/quill-core/src/word_settings.rs`. Since 1.19.

WordSettings:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | number | uint (u32) | 0 | What the rest of the file calls this set. Quill numbers them from 1 in the order the file first names them. A number with no set reads as 0, no settings |
| 2 | setting | WordSetting, repeated | none | Its settings, in order of their names |

WordSetting:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | name | text | empty | Which setting |
| 2 | value | text | empty | What it is |

A set is complete, like the format it belongs to: text has what its paragraph
style and character style give it as well as its own. A setting is one of these:

- An element, by its name in WordprocessingML, whose value is the element
  written with the prefix `w`: `kern` is `<w:kern w:val="28"/>`. A name from
  another namespace has its prefix, `w14` or `m`, and so has the element.
- One attribute, as `element@attribute`, whose value is the attribute's:
  `lang@eastAsia` is `ja-JP`.
- What text in other scripts has where it differs from what Quill shows for
  all text: `bCs`, `iCs`, `szCs`, `rFonts@cs` and `rFonts@hAnsi`. The value is
  that, `|`, and Quill's own value when it was read, as a .docx has them:
  `szCs` is `28|24` for 14 point beside 12 point. It counts only while
  Quill's value is still that one, or whatever that is where the file has `*`
  after the `|`, in a character style that does not set Quill's.

The settings `u`, `dstrike`, `shd`, `jc`, `cols` and `pgNumType@fmt` say more of
something Quill does have, such as a wavy underline, which it shows as a plain
one. They count only while the format in the file is what Quill shows for them.

The settings Quill keeps are listed in `RUN`, `PARAGRAPH`, `CELL`, `ROW`,
`TABLE`, `SECTION`, `STYLE`, `DOCUMENT`, `RUN_ATTRIBUTES` and
`SECTION_ATTRIBUTES` in `crates/quill-formats/src/docx/word_settings.rs`. On
reading, any other is dropped, and so is one whose value is not that element
alone, names a color or font of the document's theme, or is longer than 4 KB
(256 KB for a setting of the whole document), since it would go into a .docx as
it is (`is_sound` there). A set over 256 KB is dropped whole.

### 5.41 Control and ControlRange

The fields of a form: Word's plain text content controls with a line of text in
them. What each is comes at Document tag 21, and the text in it is said by the
paragraph, at Paragraph tag 9, so a field is still that field when all its text
is replaced. Writer: `native::control`, `native::paragraph`. Reader:
`native::read_control`, `native::read_control_ranges`,
`native::settle_controls`. Model: `crates/quill-core/src/control.rs`. Since 1.19.

Control:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | number | uint (u32) | required | What the paragraphs of this file call it. Quill numbers them from 1 in the order of the text. It says nothing outside the file |
| 2 | word_id | int (i32) | none | The number a .docx gives it (`w:id`). W: only when it has one |
| 3 | name | text | empty | The name people see (`w:alias`). W: only when not empty |
| 4 | tag | text | empty | The name for programs (`w:tag`). W: only when not empty |
| 5 | lock | uint | 0 | Bit 0: the field cannot be taken out. Bit 1: what is in it cannot be changed. Any other bit set: both. W: only when non-zero |
| 6 | look | CharProps (5.7) | 5.7 defaults | How text looks that is typed in the field while it is empty. Its tracked change, object, link, comment, field marker and Zotero number are not used |

All the fields of a ControlRange are required.

ControlRange:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | control | uint (u32) | required | The number of the Control |
| 2 | start | uint | required | Where its text begins, in **bytes** of the paragraph's text |
| 3 | end | uint | required | Where it ends. The same as the start: a field with nothing in it |

The ranges of a paragraph are in the order of the text, and none begins before
the last one ends. Where two are at one place their order in the file counts.
Only paragraphs of the main text have them. Section 7.1 says what happens
otherwise.

### 5.42 Bookmark and BookmarkEdge

The bookmarks of a .docx that Quill keeps in place while the text is edited. What
each is comes at Document tag 22, and the paragraphs say where it begins and
ends, at Paragraph tag 10. They can cross, be in one another, hold nothing and go
over paragraphs. Nothing shows them. As of 1.19 no window reads them from a .docx,
so only a document of Quill's tests has any. Writer: `native::write_body_fields`,
in the module `native/bookmarks.rs`. Reader: `native::read_body`, in the same
module. Model: `bookmark::Bookmark`, `bookmark::Edge`. Since 1.19.

Bookmark:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | number | uint (u32) | required | What the paragraphs of this file call it. Quill numbers them from 1 in the order of the text. It says nothing outside the file |
| 2 | part | text | required | The part of the .docx that it was in, such as `word/document.xml`. It says where the bookmark came from, and is no file to save to |
| 3 | word_id | text | required | The number that part gave it (`w:id`), in decimal digits |
| 4 | name | text | required | Its name (`w:name`) |
| 5 | owner | uint | 0 | The text it is in: 0 the main text, 1 a header or footer, 2 a footnote, 3 an endnote of the .docx |
| 6 | note | text | none | The number the .docx gave the note. Required with owner 2 and 3, and not there with 0 and 1 |

BookmarkEdge:

| Tag | Field | Type | Default | Meaning |
|---|---|---|---|---|
| 1 | bookmark | uint (u32) | required | The number of the Bookmark |
| 2 | at | uint | required | Where it begins or ends, in **bytes** of the paragraph's text |
| 3 | ends | bool | false | It ends here. W: only when true |

The edges of a paragraph are in the order of the text. Where some are at one place
their order in the file counts: text typed there can be in one and not in another.
Each bookmark has one edge that begins it and, after that, one that ends it, both in
one story, and for notes in one note. Section 7.1 says what happens otherwise.

Saving leaves out what Undo alone has, and a bookmark without both of its
edges. A header that a section got as a copy of another has none
(`bookmark::Document::settle_bookmarks`).

## 6. The text

### 6.1 Offsets

Paragraph text is UTF-8. Run lengths count **bytes**, and every run boundary
must fall between characters (`para::Run`). A paragraph's end mark is
not a character in the text; Paragraph tag 4 says what kind it is.

### 6.2 Special characters

(the character constants at the top of `para.rs`, such as `para::TAB`)

| Code point | UTF-8 bytes | Meaning | Needs a record |
|---|---|---|---|
| U+0009 | `09` | Tab | no |
| U+000B | `0b` | Line break within the paragraph | no |
| U+000C | `0c` | Manual page break | no |
| U+000E | `0e` | Manual column break | no |
| U+00A0 | `c2 a0` | Non-breaking space | no |
| U+00AD | `c2 ad` | Optional hyphen | no |
| U+2011 | `e2 80 91` | Non-breaking hyphen | no |
| U+E000 | `ee 80 80` | Page number field | no |
| U+E001 | `ee 80 81` | Date field | no |
| U+E002 | `ee 80 82` | Time field | no |
| U+E003 | `ee 80 83` | Footnote mark | footnote id |
| U+E004 | `ee 80 84` | Comment mark | comment id |
| U+E005 | `ee 80 85` | Citation | citation id |
| U+E006 | `ee 80 86` | Number of pages field | no |
| U+FFFC | `ef bf bc` | Picture | picture object id |

Fields store no value: Quill shows the current page, date or time.

### 6.3 How a special character finds its record

The run covering the character has the id in CharProps tag 15. Give each
such character a run of its own: Quill never merges two runs that have a
non-zero object id (`native::repair`).

**Pictures** (U+FFFC). Object id N is the Nth Document tag 10, from 1.
Pictures can appear in any story. When Quill saves, it writes only pictures
the text uses and renumbers them
(`objects::Document::compact_owned_for_save`).

**Footnotes** (U+E003). The mark appears twice with the same id:

1. in the main text, where the reference is; and
2. in the footnote story, as the **first character** of the paragraph that
   starts that note (`notes::NoteKind`, `notes::starts`).

The note's text is that paragraph and all following paragraphs up to the
next one starting with a U+E003. Quill puts one space after the mark
(`notes::text_start_in`, `notes::Document::blank`). Notes are kept in the
order of their references, and numbered in that order, from DocumentProps
tag 17. A NoteMark record with the same id replaces the number with its own
text. Only references in the main story count (`notes::ref_ids`,
`notes::Document::reconcile`).

**Comments** (U+E004). The same arrangement, using the comment story:

- the mark in the main text sits **after** the text being commented on;
- every run of the commented text has CharProps tag 18 set to the id (where
  comments overlap, the innermost) (`props::CharProps`,
  `notes::Document::insert_annotation`);
- the comment story has a paragraph starting with the same mark and id;
- the CommentInfo record with that id says who wrote it;
- a **reply** is a comment of its own whose CommentInfo tag 5 names the
  parent. Its mark follows the parent's mark and earlier replies
  (`notes::Document::set_comment_range`, `notes::Document::annotation_mark`,
  `notes::Document::insert_reply`);
- **resolved** is CommentInfo tag 6.

**Citations** (U+E005). The object id matches the id in a Citation record
(Document tag 17), whose entries name sources by tag text. What is shown is
computed from the sources and the citation style; no display text is stored.
Citations count in the main text and the footnotes
(`sources::Document::citation_ids`, `para::CITATION`). Citations nothing
refers to are removed on save
(`sources::Document::forget_unused_citations`).

**Links and tracked changes** are not looked up by id in the file. Each run
carries the whole Link or Revision record.

### 6.4 Tables

There is no table structure. A table is a stretch of ordinary paragraphs
(`para::Mark`, `props::ParaProps`, `table::repair`, `table::row_at_level`):

```
paragraph  in_table   mark = paragraph     (first paragraph of cell 1)
paragraph  in_table   mark = cell end      (last paragraph of cell 1)
paragraph  in_table   mark = cell end      (cell 2)
paragraph  in_table   mark = row end       (empty; carries Row, tag 6)
paragraph  in_table   mark = cell end      (next row, cell 1)
...
```

- Every paragraph of a table has `in_table` set.
- Each cell ends with a "cell end" paragraph.
- Each row ends with an empty "row end" paragraph carrying the Row record,
  with one Cell per column.
- A table inside a cell uses `nest` = 1 (up to 4) on its paragraphs,
  including its own cell and row ends. The outer cell must still end with a
  paragraph at its own depth after the inner table.
- Consecutive rows form one table.

### 6.5 Sections

A paragraph whose mark is "section break" ends a section and carries that
section's settings (Paragraph tag 7). The last section's settings are
Document tag 4. A section break without tag 7 uses those of Document tag 4.
A section break on the very last paragraph does not start another section
(`sections::Document::section_props_iter`, `sections::Document::sections`).

### 6.6 Things that are ordinary text

- Table of contents and index entries are hidden text such as `.c.Title;`,
  `.c2.Title;` (level 2) or `.i.Term;` (`contents::TocOptions`).
- Mail merge fields are text between U+00AB and U+00BB (`merge::OPEN`).
- A generated table of contents is ordinary paragraphs in "toc" styles.

No field marks which paragraphs belong to a live table of contents
(DocumentProps tag 19). Quill finds them as the first section of the main
text whose paragraphs are all in "toc" styles and that ends with a section
break, not the last section (`contents::Document::existing_toc`). When a
document is open and there is no such section, Quill stops keeping the
contents up to date and clears tag 19, so it is not written again
(`keep_toc_live` in `crates/quill-view/src/docview/contents.rs`).
A writer that sets tag 19 should put the contents in a section of its own.

## 7. What the reader repairs, refuses and limits

### 7.1 Repaired by the native reader

(`native::repair` unless noted)

| Problem | Repair |
|---|---|
| A story with no paragraphs | One empty paragraph added |
| Run lengths do not add up to the text length, a run is empty, or a boundary splits a character | All runs replaced by one covering the text, with the first run's format (or the mark's if there were no runs) |
| Neighboring runs with identical format and no object id | Merged |
| Font id out of range | 0 (in runs, marks, style and character style formats) |
| Paragraph style id out of range | 0 |
| Style `based_on` out of range | none |
| Style `next` out of range | 0 |
| Styles based on each other in a loop | The loop is cut by basing one on Normal; Normal is based on nothing (`styles::StyleSheet::break_based_on_loops`) |
| Character style id out of range | 0, and `direct_format` 0 |
| Headers owned by a section outside the main story | Discarded |
| Sources with empty or duplicate tags, over-long fields | Dropped or cut (5.35) |
| No "Normal Character", Title, Subtitle, Caption or List Paragraph style | Added (`native::read_body`, `styles::StyleSheet::ensure_title_styles`) |
| A Control that cannot be read or has no number, two with one number, or more than 100,000 (`control::MAX_CONTROLS`) | Left out, with a warning (`native::read_control`) |
| A ControlRange that cannot be read, lacks a field, names no Control, ends outside the text or inside a character, begins before the last one ends, or has a line break, page break, picture or date in it | Left out, with a warning (`native::read_control_ranges`) |
| A second range for one Control, a range outside the main text, or a Control with no range | Left out, with a warning (`native::settle_controls`) |
| A Bookmark that cannot be read, lacks a field, has an owner not in 5.42, a text that is empty, over 1,024 bytes (`bookmark::MAX_BYTES`) or has a control character, U+FFFE or U+FFFF, two with one number, or more than 100,000 (`bookmark::MAX_BOOKMARKS`) | All bookmarks of the file left out, with a warning (`native::read_body`) |
| A BookmarkEdge that cannot be read, lacks a field, names no Bookmark, is outside the text, inside a character or before the last one; a Bookmark that does not begin once and then end once in one story and one note, or is not in the kind of story its owner says | The same (`bookmark::Document::settle_bookmarks`) |
| A live bibliography whose paragraphs are not flagged | Flagged, if they can be identified (`native::read_body`, `sources::Document::existing_bibliography`, `sources::parse_names`) |

**Not repaired.** These are kept as they are:

- a picture object id with no picture;
- a footnote, comment or citation id with no record;
- a list id with no list, or a `list_back` style out of range;
- ids inside `own_chp`, list level formats and tracked old formats.

The text of a form field that is left out stays, as ordinary text
(`report::DAMAGED_FIELDS`), and so does all text when bookmarks are left out
(`report::DAMAGED_BOOKMARKS`). A recovery file read with any warning is kept beside
the new one, with the ending `.damaged`. One with damaged bookmarks is not
recovered at all: the file is kept, and can be opened as a document.

Saving drops unused lists, and lists that paragraphs name but that do not
exist (`numbering::Document::prune_lists`), and sets a missing picture's id
to 0 (`objects::Document::compact_owned_for_save`).

**Note:** the module comment of `native.rs` and the comment on
`repair` (`native::repair`) both say picture numbers that point nowhere
are repaired. The code does not do that: `repair` only checks fonts,
paragraph styles and character styles. Confirmed by reading a file with a
picture id of 77 and no pictures: the id survived.

### 7.2 Forced into range when a file is opened

(the `keep_in_bounds` functions in `limits.rs`, such as
`limits::Document::keep_in_bounds`; applied at
`quill_formats::load_reported`)

| What | Range |
|---|---|
| Page width and height | 1440 .. 31680 |
| Document margins and gutter | 0 .. 31680, then shrunk in proportion to leave 720 of text each way |
| Default tab | 36 .. 31680 |
| Word's layout version | 11 .. 15 |
| Section columns | 1 .. 45 |
| Section margins | +/-31680; gutter 0 .. 31680 |
| Page number start | 1 .. 99999 |
| Section distances (column spacing, header, footer, page number, line number) | 0 .. 31680 |
| Font size | 2 .. 3276 half-points |
| Position, letter spacing | +/-31680 |
| Left, right, first-line indents | +/-31680 |
| Space before and after, line spacing values, tab positions, border spacing | 0 .. 31680 |
| Tab stops | sorted, one per position |
| Table nest | 0 .. 4 |
| Frame offsets | +/-31680; width 1 .. 31680; gap 0 .. 31680 |
| Row gap, height, padding, cell width and padding | 0 .. 31680 |
| Row indent | +/-31680 |
| Font and style names | cut to 255 characters |
| Table alt title, description | 255 and 1000 characters |
| `direct_format` with no character style | 0 |
| A style's own formats naming a character style | cleared |
| A style linked to a missing character style | unlinked |
| A style linked to a character style other than "Normal Character" | `chp` recomputed from `own_chp` and that style (5.26) |

Tables are also made well formed: paragraphs that cannot be fitted into
complete rows become ordinary paragraphs, keeping their text
(`limits::Story::keep_in_bounds`, `table::repair`, `table::repair_range`).

### 7.3 What refuses a file

- Not a readable ZIP, or any rule in 2.3 broken.
- No `mimetype`, or the wrong one; no `document.bin`.
- Bad CRC or size on any entry that is read.
- Bad magic or short header; a newer major version.
- A field that does not parse, anywhere the reader looks.
- Stories nested more than 8 deep.
- A picture or preview entry that is missing; a preview that does not match
  (5.32); a kept object's file that is missing (5.39).
- An empty, over-long or duplicate character style name.
- A list naming a missing definition; too many definitions, lists, levels or
  overrides.
- Invalid UTF-8 in paragraph text, a font alternate or a page border style.
- Any size limit below marked "refused".
- When opening: more distinct tracked changes than Quill can hold
  (`quill_formats::load_reported`, `revision::intern`).

Messages: "This is not a Quill document.", "The document is missing from
the file.", "The document in the file is damaged.", or "The document is too
large for Quill: ..." (`native::read_reported`).

### 7.4 Size limits

From `quill_core::limits` unless noted. Counts cover **all stories
together**.

| Limit | Value | Over it | Where |
|---|---|---|---|
| Paragraphs | 250,000 | refused | `limits::MAX_PARAGRAPHS` |
| Characters (code points) | 33,554,432 | refused | `limits::MAX_CHARACTERS` |
| Runs | 1,000,000 | refused | `limits::MAX_RUNS` |
| Table cells in all Row records | 250,000 | refused | `limits::MAX_CELLS` |
| Picture files, previews and the files of kept objects included | 4,000 | refused | `limits::MAX_PICTURES` |
| Picture data bytes | 268,435,456 (256 MiB) | refused | `limits::MAX_PICTURE_DATA_BYTES` |
| Header and footer stories | 4,800 | refused on open | `limits::MAX_HEADERS`, `quill_formats::load_reported` |
| List definitions | 32,768 | refused | `limits::MAX_LIST_DEFINITIONS` |
| Lists | 32,768 | refused | `limits::MAX_LISTS` |
| List levels, overrides | 9 each | refused | `numbering::LEVELS` |
| Table depth | 5 | clamped | `limits::MAX_TABLE_LEVEL` |
| Sources | 20,000 | extra dropped | `limits::MAX_SOURCES` |
| Citations | 250,000 | extra dropped | `limits::MAX_CITATIONS` |
| Entries in one citation | 50 | extra ignored | `limits::MAX_CITATION_ENTRIES` |
| Source field | 4,096 characters | cut | `limits::MAX_SOURCE_FIELD` |
| Authors or editors per source | 100 | extra ignored | `limits::MAX_SOURCE_NAMES` |
| Font or style name | 255 characters | cut on open | `limits::MAX_NAME` |
| Picture description, caption | 1,000 characters | cut | `limits::MAX_PICTURE_TEXT` |
| Form fields | 100,000 | extra dropped, with a warning | `control::MAX_CONTROLS` |
| Form field name, tag | 255 characters | cut, with a warning | `limits::MAX_NAME` |
| List level text | 255 characters | cut | `numbering::MAX_LEVEL_TEXT` |
| Link address | 16,384 bytes | link dropped, with a warning on open | `link::MAX_URL_BYTES`, `quill_formats::load_reported` |
| Distinct links | 500,000, and 64 MiB of them | further links dropped | `link::MAX_LINKS`, `link::MAX_TABLE_BYTES` |
| Distinct tracked changes, opening a file | 90,000, and 28 MiB of them | refused | `revision::MAX_REVISIONS`, `revision::MAX_TABLE_BYTES`, `revision::TYPING_RESERVE`, `revision::TYPING_RESERVE_BYTES`, `revision::intern` |
| Revision author, date | 255 and 32 bytes | cut | `revision::MAX_AUTHOR`, `revision::Stamp::new` |
| Page and measurement ranges | see 7.2 | clamped on open | `limits::MAX_LENGTH`, `limits::MAX_TABLE_INDENT`, `limits::MIN_PAGE`, `limits::MIN_TEXT`, `limits::MIN_SIZE`, `limits::MAX_SIZE`, `limits::MAX_COLUMNS` |
| Whole file | 512 MiB | refused | `quill_formats::MAX_FILE_BYTES`, `zip::MAX_ARCHIVE_BYTES` |
| ZIP entries | 16,384 | refused | `zip::MAX_ENTRIES` |
| One entry / all entries | 512 MiB / 1 GiB | refused | `zip::MAX_ENTRY_BYTES`, `zip::MAX_EXPANDED_BYTES` |

## 8. Versioning

The format version (major.minor in `document.bin`) is separate from Quill's
version ("The baseline" in `qwp-compatibility.md`).

**The promise.** 1.14, written by Quill 0.35.0, is the first supported
format. Every later Quill opens any file in format 1.14 or later with
nothing lost, and saving it again keeps everything. Earlier files carry no
promise ("The baseline" in `qwp-compatibility.md`).

**Rules for changes** ("Changing the format" in `qwp-compatibility.md`):

- A minor version only adds fields. A file without a new field means what it
  meant before.
- The meaning and default of an existing field never change, nor does a
  value it could already hold.
- Changing a meaning or default, or removing a field, needs a new major
  version.

**What a reader must do:**

| File's version | A reader must | Quill's code |
|---|---|---|
| Same major, same or older minor | Open it | `native::read_reported` |
| Same major, **newer minor** | Open it, skip unknown fields, and warn that the file is from a newer version, that features could be lost, and that saving is at the user's risk. Saving drops the unknown fields | "A file from a newer Quill" in `qwp-compatibility.md`, `native::read_reported`, `report::NEWER_QUILL` |
| **Newer major** | Refuse it and say to open it in the newer Quill: known fields may no longer mean what the reader thinks | "A file from a newer Quill" in `qwp-compatibility.md`, `native::read_reported` |

Quill does not refuse an older major (0); it is read like version 1.

**Note:** the newer-minor warning first shipped in Quill 0.36.0. Quill
0.35.0 reads the minor version and ignores it, so it opens such a file
silently.

A third-party program that rewrites a file with a newer minor version should
either keep the fields it does not understand byte for byte, or warn that
they will be lost.

### 8.1 Minor versions since the baseline

| Version | First Quill to write it | Adds |
|---|---|---|
| 1.14 | 0.35.0 | The baseline (above) |
| 1.15 | 0.37.0 | The template flag, DocumentProps tag 24, the saved window, tag 25 (5.22), BorderLine styles 7 to 15, the thin-thick lines (5.13), Row tags 15 and 16, cell spacing and the outline (5.18), and Cell tag 13, the hidden end mark (5.20) |
| 1.16 | 0.38.0 | TabStop leader 4 with tag 5, a tab's own fill character, and TabStop tag 4, the character a decimal tab lines up on (5.12) |
| 1.17 | 0.40.0 | CharProps tag 22 identifies imported DOCX field boundaries |
| 1.18 | 0.42.0 | Zotero's codes, Document tag 19 (5.38), the text each shows, CharProps tag 23 (5.7), and Zotero's settings for the document, DocumentProps tag 26 (5.22) |
| 1.19 | 0.43.0 | The version of Word whose layout Word uses for the document, DocumentProps tag 27 (5.22), objects kept from Word, Picture tag 20 (5.32, 5.39), highlighted text, CharProps tag 24 and bit 15 of the format masks (5.7), and Word's settings that Quill has nothing for, Document tag 20 (5.40) and the tags that name one: CharProps 25, ParaProps 26, Cell 14, Row 17 and 18, Section 20, DocumentProps 28, Style 9 and CharacterStyle 4, the fields of a form, Document tag 21 and Paragraph tag 9 (5.41), and the bookmarks of a .docx, Document tag 22 and Paragraph tag 10 (5.42) |

Every file a Quill writes carries that Quill's minor version, whether or
not it uses the new fields. So Quill 0.36.0, which knows 1.14, opens every
file saved by a 1.15 Quill with the newer-version warning, templates or
not. It shows everything but five things: it skips the template flag and
the window, so a template opens there as an ordinary document, under its
own name, and every document in 0.36.0's default window; it reads a
thin-thick border line, a style it does not know, as no line; and it skips
a table's cell spacing and outline, so spaced cells share their edges
there and the outline is not drawn; and it skips a cell's hidden end
mark, so such a row is a line taller there.

Quill 0.37.0, which knows 1.15, opens a 1.16 file with the same warning.
It reads a tab's own fill character as no leader and lines every decimal tab up
on a period.

Quill 0.42.0, which knows 1.18, opens a 1.19 file with the same warning and
shows all of it but the highlights: it skips CharProps tag 24 and clears bit 15
of the format masks. It skips tag 27, so a .docx it saves from the file asks Word
for its newest layout. It skips Picture tag 20 too: a kept object is a gray
picture there, with nothing written in it, and a file it saves has only that.
Word's settings (5.40) it skips and does not save. It shows the same without them. The fields of a form (5.41) are
ordinary text there: a locked one can be changed, and a file it saves has none.
Bookmarks (5.42) it skips and does not save.

**Templates.** A `.qwt` file is a `.qwp` file in every byte (the same
`mimetype` too, `application/x-quillwp`), with DocumentProps tag 24 set.
Quill chooses the format by the file's contents, not its name, so either
name opens. What makes a template is the flag, and Quill also treats any
file named `.qwt` as one (`quill_formats::Format::from_path`;
`open_documents` in `crates/quill-app/src/app/files.rs`). Quill writes the
flag when saving as Quill Template (`.qwt`) and clears it when saving as
`.qwp` (`quill_formats::save_reading_back`), so renaming a `.qwt` to `.qwp`
does not make it an ordinary document, but saving it as one does.

## 9. Writing a .qwp file

### 9.1 What Quill requires

1. A ZIP archive within the rules of 2.3, starting at byte 0 with a local
   file header.
2. An entry `mimetype` containing exactly `application/x-quillwp`.
3. An entry `document.bin` starting with `QUILLDOC`, a major version of 1
   (u16 LE) and a minor version (u16 LE).
4. Correct CRC-32 values and sizes.
5. Well formed fields, and none of the refusals in 7.3.

Nothing else is required. Every field of the Document may be omitted.

### 9.2 The smallest valid file

`document.bin` is 12 bytes:

```
51 55 49 4c 4c 44 4f 43  01 00  0e 00
Q  U  I  L  L  D  O  C   1      14
```

With `mimetype` and `document.bin`, both stored, the whole file is 247
bytes. Quill opens it as an empty document with its built-in styles. This
Python makes it:

```python
import zipfile

with zipfile.ZipFile("smallest.qwp", "w") as z:
    z.writestr("mimetype", "application/x-quillwp")
    z.writestr("document.bin", b"QUILLDOC\x01\x00\x0e\x00")
```

A file with one paragraph, "Hello", needs only this after the header:

```
06 09            Document tag 6, main story, 9 bytes
   01 07         Story tag 1, paragraph, 7 bytes
      01 05      Paragraph tag 1, text, 5 bytes
         48 65 6c 6c 6f
```

With no runs and non-empty text, the reader gives the text one run in the
mark's format.

### 9.3 Advice for writers

- Put `mimetype` first and stored; write `meta.txt`, saying what wrote the
  file; write the minor version of the format you follow (15 for this
  document).
- Write a font table and a full style sheet. Without fields 1 and 2, the
  defaults depend on the platform and the Quill version.
- Make style 0 "Normal". Include "Normal Character" as a character style.
- Write complete formats in styles and runs; nothing is inherited when
  reading.
- Make run lengths add up exactly, in bytes. Merge identical neighbors.
- Give every picture, footnote, comment and citation character its own run.
- Give footnotes and comments distinct non-zero ids across both kinds, with
  their story paragraphs in reference order.
- Write all six first-section headers (Quill does).
- Stay inside 7.2 and 7.4, or Quill will change what you wrote when it
  opens the file.
- Do not invent tags. A future Quill may give them a meaning.

## 10. Recovering a damaged file

Quill is strict: one bad byte in a structure it reads refuses the whole
document (3.4, 7.3). A recovery tool should be lenient. The decoder in
Appendix A does steps 1 to 5 with `--salvage`.

**Step 1. Work on a copy.** Never write over the original.

**Step 2. Get the entries out.**

- Try the central directory first.
- If it is missing or broken (it is at the **end** of the file, so a
  truncated file always loses it), scan for the local header signature
  `50 4b 03 04`. At each one: method at offset 8, CRC at 14, compressed size
  at 18, size at 22, name length at 26, extra length at 28, then the name,
  extra data and body. Quill writes sizes in local headers and uses no data
  descriptors.
- If junk precedes the archive (Quill refuses this), the same scan finds the
  entries.
- Because Quill writes `document.bin` before the pictures, a truncated file
  often keeps the text and loses only pictures.

**Step 3. Get the most out of each entry.**

- **Wrong checksum:** use the bytes anyway and treat them as suspect. A
  stored entry with a few changed bytes is usually almost all readable.
- **Broken deflate stream:** decompress a little at a time and keep
  everything produced before the error. Deflate damage often garbles
  everything after it, and garbage can come out for a while before an error
  is reported.
- **No usable ZIP:** search the whole file for `QUILLDOC` (this finds a
  bare or stored `document.bin`).

**Step 4. Parse `document.bin` leniently.**

1. Check the magic. If only the version bytes are damaged, assume 1.19.
2. Walk the fields. If a field's length runs past the end of its structure,
   take the bytes that remain as its body, parse them the same way, and stop
   that level. This recovers the first part of a cut-off story, paragraph or
   run.
3. If a nested structure will not parse, drop that field only. A missing
   field has a default, so dropping is always legal.
4. Keep unknown tags; they are not errors.
5. If a story tag (6, 7, 8) appears more than once, garbage may be posing
   as a second story. Keep the one with the most paragraphs.

**Step 5. Know what is where.** Quill writes the top-level fields in a fixed
order (5.1): fonts and styles first, then settings, then the main story,
footnotes, comments, headers, and last the picture records, marks, comment
details, sources and citations. A cut-off file therefore loses the records
at the end before it loses text. In the baseline files the styles take
roughly the first 8 KB of the uncompressed data, so the main text starts
after that.

**Step 6. Rebuild what refers to something lost.**

| Lost or broken | What to do |
|---|---|
| Runs | Drop them all for that paragraph; the reader gives the text one run |
| A paragraph's formatting | Omit tag 3 |
| A style, character style, font, list definition, list or picture record | **Replace it with a placeholder, never delete it**: they are numbered by position |
| A picture file | Substitute any small PNG under the same name, or turn the picture character into ordinary text and keep a placeholder record |
| A preview | Remove Picture tags 13, 14, 15 |
| A duplicate or empty character style name | Give it a unique name |
| A list naming a missing definition | Point it at a definition that exists, or add one (an empty ListDefinition is valid) |
| Footnote or comment story | The references remain in the main text. Add a paragraph starting with the mark for each id |
| Comment details | The comments still read; author and date are empty |
| Sources | Citations remain but have nothing to show |
| Damaged table structure | Quill repairs it on open (7.2) |
| Stories nested too deep | Remove the inner section's tag 16 |

**Step 7. Write a new file.** Re-encode every structure so that all lengths
are right, then zip it as in section 9. Writing the damaged bytes back will
not work, since their lengths no longer match.

**Step 8. Check it** by opening the new file in Quill, and compare the text
with anything else you have.

**Last resort.** Text is stored as plain UTF-8. If the structure is beyond
parsing, extracting runs of valid UTF-8 from the decompressed bytes
recovers readable text, mixed with style and font names.

Results of the decoder's salvage mode on deliberately damaged copies:

| Damage | Recovered |
|---|---|
| Central directory cut off (`kitchen-sink.qwp`) | All 25 main paragraphs |
| File truncated in the middle of the compressed `document.bin` | First 2 main paragraphs |
| One byte flipped in the middle of the compressed `document.bin` | 25 paragraph records, but most text after the first was lost |
| `document.bin` 3 bytes short | Both paragraphs, the last one partial ("Wo" of "World") |
| Wrong checksum, stored entry | All text, with the changed byte |
| 4 junk bytes before the archive | Everything |

## 11. Worked example

The file is `crates/quill-formats/tests/qwp-baseline/comments.qwp`, 1,510
bytes, written by Quill 0.35.0. It has two paragraphs, three comments, one
of them a reply and one resolved.

### 11.1 The archive

| Entry | Method | Size | Compressed | CRC-32 |
|---|---|---|---|---|
| `mimetype` | stored | 21 | 21 | `38dd4b5e` |
| `meta.txt` | stored | 52 | 52 | `d35623bc` |
| `document.bin` | deflate | 10425 | 1131 | `59c54a59` |

### 11.2 document.bin

Header: `51 55 49 4c 4c 44 4f 43 01 00 0e 00` (format 1.14). Then:

| Offset | Tag and length bytes | Field | Decodes to |
|---|---|---|---|
| 0x000c | `01 09` | 1 font | "Helvetica" (font 0) |
| 0x0017 | `01 06` | 1 font | "Monaco" (font 1) |
| 0x001f to 0x1cb2 | `02 xx 01` | 2 style, 37 times | Normal, heading 1-9, header, footer, footnote text, footnote reference, page number, line number, index 1-7, toc 1-9, PostScript, Title, Subtitle, Caption, List Paragraph |
| 0x1d7f | `0d 3e` | 13 character style | "Normal Character", mask 15, size 24 |
| 0x1dbf | `03 3c` | 3 document settings | 12240 x 15840, margins 1800/1800/1440/1440, default tab 720, footnotes start at 1, not tracking |
| 0x1dfd | `04 2c` | 4 last section | 1 column, spacing 720, header and footer 720, no break |
| 0x1e2b | `05 0a` | 5 summary | all five strings empty |
| 0x1e37 | `06 8a 05` | 6 main story | 2 paragraphs |
| 0x20c4 | `07 8c 01` | 7 footnote story | 1 empty paragraph, style 12 (footnote text) |
| 0x2153 | `08 dc 05` | 8 comment story | 3 paragraphs |
| 0x2432 to 0x2798 | `09 ab 01` | 9 header or footer, 6 times | slots 0 to 5, each one empty paragraph |
| 0x2846 | `0c 24` | 12 comment details | id 1, "A", "Ada", 2026-10-23T09:00:00Z |
| 0x286c | `0c 26` | 12 comment details | id 2, "B", "Bo", 2026-10-23T09:05:00Z, **parent 1** |
| 0x2894 | `0c 23` | 12 comment details | id 3, "C", "Cy", 2026-10-23T10:00:00Z, **resolved** |

The main story, second paragraph, is `The\uE004\uE004 second one\uE004`:

| Bytes | Characters | Run format | Meaning |
|---|---|---|---|
| 3 | "The" | comment 1 | The text comment 1 is about |
| 3 | U+E004 | object 1 | Comment 1's mark |
| 3 | U+E004 | object 2 | Its reply's mark |
| 11 | " second one" | plain | |
| 3 | U+E004 | object 3 | Comment 3's mark |

The first paragraph's last 15 bytes ("first paragraph") are also marked
comment 1, so that comment's range runs from there across the paragraph
break to "The".

The comment story:

| Paragraph | Text | The mark's object id |
|---|---|---|
| 0 | `\uE004 Is this right?` | 1 |
| 1 | `\uE004 Yes.` | 2 |
| 2 | `\uE004 Fixed.` | 3 |

### 11.3 The first paragraph, byte by byte

The main story field starts at 0x1e37 with `06 8a 05` (tag 6, 650 bytes).
Its first paragraph starts at 0x1e3a. Each line shows the offset, the bytes
and what they are.

```
1e3a  01 fb 01                           paragraph (251 bytes)
1e3d    01 13                              1 text = 'The first paragraph'
1e3f      54 68 65 20 66 69 72 73 74 20
1e49      70 61 72 61 67 72 61 70 68
1e52    02 2c                              2 run (Run, 44 bytes)
1e54      01 01 04                           1 length = 4
1e57      02 27                              2 chp (CharProps, 39 bytes)
1e59        01 01 00                           1 font = 0
1e5c        02 01 18                           2 size_half_points = 24
1e5f        03 01 00                           3 bold = False
1e62        04 01 00                           4 italic = False
1e65        05 01 00                           5 underline = 0 (none)
1e68        06 01 00                           6 strike = False
1e6b        09 01 00                           9 small_caps = False
1e6e        0a 01 00                           10 all_caps = False
1e71        0b 01 00                           11 hidden = False
1e74        0c 01 00                           12 color = #000000
1e77        0d 01 00                           13 position = 0
1e7a        0e 01 00                           14 spacing = 0
1e7d        0f 01 00                           15 object_id = 0
1e80    02 2f                              2 run (Run, 47 bytes)
1e82      01 01 0f                           1 length = 15
1e85      02 2a                              2 chp (CharProps, 42 bytes)
1e87        01 01 00                           1 font = 0
1e8a        02 01 18                           2 size_half_points = 24
1e8d        03 01 00                           3 bold = False
1e90        04 01 00                           4 italic = False
1e93        05 01 00                           5 underline = 0 (none)
1e96        06 01 00                           6 strike = False
1e99        09 01 00                           9 small_caps = False
1e9c        0a 01 00                           10 all_caps = False
1e9f        0b 01 00                           11 hidden = False
1ea2        0c 01 00                           12 color = #000000
1ea5        0d 01 00                           13 position = 0
1ea8        0e 01 00                           14 spacing = 0
1eab        0f 01 00                           15 object_id = 0
1eae        12 01 01                           18 comment_id = 1
1eb1    03 59                              3 pap (ParaProps, 89 bytes)
1eb3      01 01 00                           1 style = 0
1eb6      02 01 00                           2 align = 0 (left)
1eb9      03 01 00                           3 left = 0
1ebc      04 01 00                           4 right = 0
1ebf      05 01 00                           5 first_line = 0
1ec2      06 01 00                           6 before = 0
1ec5      07 01 00                           7 after = 0
1ec8      08 03                              8 line_spacing (LineSpacing, 3 bytes)
1eca        01 01 00                           1 kind = 0 (auto)
1ecd      0a 01 00                           10 page_break_before = False
1ed0      0b 01 00                           11 keep_with_next = False
1ed3      0c 01 00                           12 keep_together = False
1ed6      0d 01 00                           13 suppress_line_numbers = False
1ed9      19 01 00                           25 contextual_spacing = False
1edc      0e 2b                              14 borders (Borders, 43 bytes)
1ede        01 06                              1 top (BorderLine, 6 bytes)
1ee0          01 01 00                           1 style = 0 (none)
1ee3          02 01 00                           2 space = 0
1ee6        02 06                              2 bottom (BorderLine, 6 bytes)
1ee8          01 01 00                           1 style = 0 (none)
1eeb          02 01 00                           2 space = 0
1eee        03 06                              3 left (BorderLine, 6 bytes)
1ef0          01 01 00                           1 style = 0 (none)
1ef3          02 01 00                           2 space = 0
1ef6        04 06                              4 right (BorderLine, 6 bytes)
1ef8          01 01 00                           1 style = 0 (none)
1efb          02 01 00                           2 space = 0
1efe        05 06                              5 between (BorderLine, 6 bytes)
1f00          01 01 00                           1 style = 0 (none)
1f03          02 01 00                           2 space = 0
1f06        06 01 00                           6 shadow = False
1f09      10 01 00                           16 in_table = False
1f0c    04 01 00                           4 mark = 0 (paragraph)
1f0f    05 27                              5 mark_chp (CharProps, 39 bytes)
1f11      01 01 00                           1 font = 0
1f14      02 01 18                           2 size_half_points = 24
1f17      03 01 00                           3 bold = False
1f1a      04 01 00                           4 italic = False
1f1d      05 01 00                           5 underline = 0 (none)
1f20      06 01 00                           6 strike = False
1f23      09 01 00                           9 small_caps = False
1f26      0a 01 00                           10 all_caps = False
1f29      0b 01 00                           11 hidden = False
1f2c      0c 01 00                           12 color = #000000
1f2f      0d 01 00                           13 position = 0
1f32      0e 01 00                           14 spacing = 0
1f35      0f 01 00                           15 object_id = 0
```

## 12. What was verified, and open questions

### 12.1 Checked by `cargo test`

These run with the test suite, so they hold for every commit
(`crates/quill-formats/tests/qwp_future.rs`, `qwp_baseline.rs`):

- Every structure and tag in the tables of section 5, with its type,
  matches the decoder's tables, and no tag in 5.37 is listed.
- Every function, type and constant this document cites exists in the
  file it names, and no citation is a line number.
- The decoder and this document's title name the format version Quill
  writes.
- The decoder reads every baseline file (1.14 to 1.16), and a template
  Quill writes now, with no unknown tags.
- Each baseline file opens with no warning, reads as its description says,
  and saves and reopens the same.
- Files from a future Quill (`tests/qwp-future/`): format 1.65535 opens
  with the newer-version warning and reads as the file it was made from;
  2.0 and 65535.65535 are refused. The decoder treats them the same way.

What these cannot check is whether each table row's description (its
default, meaning and "W:" rule) is right. That is checked by reading the
row against `native.rs` when the format changes.

### 12.2 Verified for 1.19, on 2026-12-28 to 2026-12-30

By `cargo test`, on a Mac: .docx files that name Word's layout version 11, 12,
14 and 15, one out of range each way and one that names none save as .qwp and
read back with the version 5.22 gives, the .docx saved from each names the
same version, and the decoder reads the files Quill writes with no unknown
tags. A chart with its workbook, an EMF picture and shapes from .docx files
save as .qwp and read back the same, and the .docx saved from each is the same,
byte for byte, as one saved without the .qwp between. Text highlighted in each
of the 16 colors of `props::HIGHLIGHTS` and in one other, and a character style
that sets a highlight, read back the same. Each setting of text and paragraphs
in 5.40, with several of cells, rows, tables, sections, styles and documents, read
from a .docx, saves as .qwp and makes the same .docx from it. Settings Quill does
not keep, and ones with anything else in them, are dropped. A file from an older
Quill reads as version 15. Four fields of a form, two that touch, one that is empty and
each kind of lock, save and read back the same, and the files damaged in each way
7.1 names keep all their text and warn. Bookmarks in the main text, a header, a footer,
a footnote and an endnote, some empty, crossing or over two paragraphs, save and
read back in the same places, and the files damaged in each way 7.1 names keep their
text, have no bookmark and warn. The permanent 1.19
baseline is still to be written, by the first release that writes 1.19.

### 12.3 Verified for 1.18, on 2026-12-23

By `cargo test`, on a Mac: a document with a citation in the text, one in a
footnote, a bibliography of several paragraphs and Zotero's settings saves
as .qwp and reads back the same, the decoder reads it with no unknown tags,
and a number with no code, a code on a style and one that is too long read
as the rules in 5.38 say. The codes came from Quill's own stand-in for
Zotero, not from Zotero. Files with codes from Zotero 11 were saved and read
back on 2026-12-26.

The permanent 1.18 baselines are `tests/qwp-baseline/zotero.qwp` and
`zotero-notes.qwp`, written by the release build of this code from two small
.docx files with made-up works: citations in the text with a bibliography, and
citations in footnotes. Both open with no warning, and save and reopen the
same.

### 12.4 Verified for 1.17, on 2026-12-21

With the debug build of the code that became Quill 0.40.0, and its
`convert` example:

- `complex.docx`, a Word document with a contents list, a table of figures,
  a SEQ caption number and an index, saved as `.qwp`: `meta.txt` says
  "format 1.17" and "Written by Quill 0.40.0", the decoder reads
  `document.bin` as format 1.17 with no unknown tags and no problems, and the
  four fields it finds (two TOCs, a SEQ and an INDEX, each a begin and an
  end marker) are hidden runs with tag 22, with the marker text in 5.7.
- The rules in 5.7 about pairing, hiding and unpaired markers were read
  against the writer, reader and the field code in `quill-core`, not
  exercised on files from other writers.
- The permanent 1.17 baseline is `tests/qwp-baseline/field-markers.qwp`,
  written by the release build of this code from a small .docx: a locked
  and an unlocked SEQ caption number (four tag-22 runs), ordinary hidden
  text, and hidden text that only looks like a field end, which stays
  without tag 22. It opens with no warning and saves and reopens the same.
- Quill 0.36.0 to 0.39.0 opening a 1.17 file with their warning, and
  0.35.0 opening it without one, were not run again; they follow from the
  version rules in 8.

### 12.5 Verified for 1.15, on 2026-12-13

On a Mac, with the release build of the code that became Quill 0.37.0, run
with its own scratch settings:

- **File > Save As** lists Quill Template (.qwt) right after Quill
  Document (.qwp). Choosing it changes the name's extension to `.qwt`.
  Typing a name ending in `.qwt` with Quill Document chosen saves
  `name.qwt.qwp`: the Format menu decides, as on any Mac.
- The saved file is `meta.txt` "format 1.15" with DocumentProps tag 24
  true, and macOS gives it the type `com.quillwp.template`, kind "Quill
  Template", and the template icon.
- Opening it through Launch Services, as a Finder double-click does,
  opens a window named "Untitled1" and leaves the file unchanged byte for
  byte. That build is the app the Finder chooses for `.qwt` and `.qwp`.
- That file is `tests/qwp-baseline/template.qwt`. The five baseline files
  together use 235 of the 314 tags in these tables.
- The live table of contents rule in 6.6: `later-features.qwp`, whose
  "toc 1" paragraph is not in a section of its own, loses tag 19 when it is
  opened in the window and saved.

### 12.6 Verified for 1.14, on 2026-12-11

With the decoder in Appendix A and helper scripts:

- All four baseline files decode with no unknown tags and no errors.
- For each, the `.txt` description was rebuilt from the decoded fields and
  the defaults in this document: all 589 lines matched exactly (102
  comments, 246 kitchen sink, 148 later features, 93 tracked changes).
  This covers text, paragraph counts, formatting, tables, sections, styles,
  comments, notes, settings and summary.
- The baseline files use 233 of the 313 tags of format 1.14. A test
  document written by Quill's own writer, built to use the others, brought
  this to 313 of 313 with no unknown tags.
- Against Quill's reader, with hand-made files: the smallest file opens;
  `mimetype` may be last and deflated; bad runs are repaired; bad font and
  style ids become 0 while a bad picture id stays; an empty TableFloat takes
  Frame defaults; a newer minor opens with a warning; a newer major is
  refused and major 0 accepted; a bad checksum, a cut-off `document.bin`, a
  missing picture entry, a duplicate character style name, a list without a
  definition, an empty number and data before the archive are refused;
  the reader tested then accepted invalid UTF-8 in text and an unknown
  paragraph mark. The current reader rejects invalid paragraph text even
  when the archive checksum is valid.

### 12.7 Not verified, and open questions

- The rebuilt descriptions cannot check what the `.txt` files do not
  contain: font alternates, list definitions and lists, sources, citations
  and picture alt text are not listed in them.
- Most clamps and limits in section 7 are taken from the code and were not
  exercised.
- Nothing was run on Windows or Linux, or on an Intel Mac. Apart from 12.5,
  "Quill opens it" means the library's reader accepted it.
- What Quill displays for the unrepaired dangling ids in 7.1.
- What happens with a "row end" paragraph that has no Row record, or whose
  number of Cell records differs from the number of "cell end" paragraphs.
- Opening `later-features.qwp` and saving it changes its "heading 1"
  style from 12 pt bold underlined to 16 pt bold, not underlined. This is
  the rule in 5.26, not a loss: the style is linked (tag 7) to the
  character style "Heading 1 Char" (16 pt, not bold, not underlined, every
  field in its mask), and opening recomputes its `chp` from `own_chp` (12
  pt bold underlined) and that link. Size and underline come from the
  character style; bold toggles, so it stays on. The file's stored tag 5
  equals its `own_chp`, which a linked style edited in Quill does not
  hold: `style_sheet::Document::redefine_style_linked` computes `chp` the
  same way. The 0.35.0 file was most likely built by code that set the
  link directly; the code that built it is not in the repository.
  The change is made by `quill_formats::load_reported` (which the app
  uses), not by `native::read`, which is why `tests/qwp_baseline.rs` and
  the baseline's `.txt` description still show 12 pt. The text of the
  heading paragraph keeps its own 12 pt underlined runs either way, so
  nothing on the page moves; only the style's definition, and what the
  next paragraph given that style looks like, follow the link. Quill's
  save now refuses a document that opening would change in this way
  (`native_loss` compares the styles with the file read back and kept in
  bounds), so the current Quill cannot write such a file itself.

## Appendix A: the decoder

`tools/qwp_decode.py` in the repository. Python 3, standard library only.
Its tag tables are the ones in section 5, and a change to one is made to
the other in the same change. `cargo test` checks it
(`crates/quill-formats/tests/qwp_future.rs`): it must name the format
version Quill writes, as this document's title must, decode every
baseline file and a file Quill writes now with no unknown tags, and treat
files from a future Quill as Quill does.

```bash
python3 tools/qwp_decode.py file.qwp
```

```bash
python3 tools/qwp_decode.py --text file.qwp
```

```bash
python3 tools/qwp_decode.py --salvage --text damaged.qwp
```
