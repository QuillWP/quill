# Quill fuzz targets

These developer-only libFuzzer targets exercise Quill's untrusted-input
boundaries without becoming part of the application or its packages.

Install the minimal nightly toolchain and `cargo-fuzz`, then run a target from
the repository root, for example:

```sh
cargo +nightly fuzz run docx
```

The targets cover ZIP containers, XML, DOCX, ODT, RTF, HTML, native .qwp files,
image identification and decoding, settings, print-merge data,
Markdown, BibTeX and RIS reference files, and .docx list numbering, plus
`editing`, `sections`, `character_styles` and `clipboard`, described below.
`sources` reads the same text as BibTeX and as RIS and then reads Quill's own
.bib back; `numbering` reads a document whose numbering.xml is the fuzz input,
counts its lists as Word does and writes their numbers into the text.
`citation_paste` copies a range of a .qwp or .docx and pastes it, through
the app's own paste, into a document whose sources share its tags, at the
start of its text, a footnote or a header (or into the same document). The
citations already there must still name the same works, no two sources may
share a tag, citation marks may only be left in the text and footnotes, every
save must reopen and Undo must restore the document. `list_limits` runs list
programs (both kinds of list, levels, restarts, deletes, Undo and Redo) on six
plain items, on a document a few lists short of the limit, or on a .qwp or
.docx, and checks that the lists stay within the limits and that every list a
paragraph or style names is still there after saving.
The `sections` target runs programs of section breaks of every kind, changing a break's
kind, putting a table of contents in at any point, deleting across breaks, and Undo and
Redo, checking the text, the contents and every save format after each.

The `list_editing` target exercises paragraph styles that share outline
numbering, direct list overrides, restarts, Undo and Redo. It checks native
list state and visible DOCX labels after reopening. The workspace suite
replays fixed editing programs through the same harness.

`table_spacing` builds tables, nested ones among them, with their own widths,
row heights, header rows, alignment, indents, rows that do not line up, cells merged down, room above
and below and padding in their cells, and requires .qwp, DOCX, RTF and ODT to
give all of it back. ODT has padding on cells only, so there a table's default top
and bottom padding may come back as its first cell's. The workspace suite
replays 256 fixed seeds through the same harness.

## Overnight campaign

Combined-feature Word fixtures live in the ignored `fuzz/word-fixtures/` directory.
`python3 tools/make_combination_seeds.py` prepares three RTF sources combining
nested tables, cell pictures, footnotes, sections, fields and review markup.
Open these sources in Microsoft Word and save DOCX copies under the corresponding
`word/` folder. The sources are generated inputs; the DOCX files are Word's output.
Retain native Word edits, round-trip copies and comparison evidence alongside them.

After checking the Word files, run
`python3 tools/make_combination_seeds.py --seed-corpus` to copy the DOCX fixtures
into the DOCX and ZIP corpora and the RTF sources into the RTF corpus. Seed names
use content hashes; Word lock files and macOS metadata files are excluded.
This prepares inputs only and does not launch a fuzz campaign. CI uses
`python3 tools/overnight_fuzz.py --seed-only` to generate the built-in
corpora without requiring a local document collection.

Run `python3 tools/overnight_fuzz.py` from the repository root under
`caffeinate -i` to seed the missing corpora, build all the targets with
AddressSanitizer and checked arithmetic, and run each for three hours.
Three targets run concurrently with three workers apiece. `--hours 8` instead
shares eight hours, giving three quarters to the targets that read whole
documents. `--targets native,editing` runs only those targets, sharing the
hours evenly between them. Original sample documents are only read.

`--until 06:00` shares the time left before that hour instead, counted from
when the build finishes. `--recent` runs the targets written for 0.30 and later
first (`citation_paste`, `list_limits`, `sources`, `sections`, `list_editing`,
`numbering`, `pagination`, `print_merge`, 55% of the time), then the older
targets whose code changed most since (`docx`, `odt`, `rtf`, `editing`,
`native`, `clipboard`, and smaller shares for the rest).

`--corpus DIR` gives a run corpora of its own, seeded from `QUILL_TEST_CASES`
and the built-in seeds only. Use it to concentrate on newly collected
documents, which the large shared corpora would otherwise drown out. Keep the
folder under the ignored `fuzz/corpus/`.

A run can be paused and resumed. `python3 tools/overnight_fuzz.py --pause` (or
Ctrl-C in the runner's terminal) stops the fuzzers within 20 seconds and
records how long each target has run; what they found is already in the
corpus. `python3 tools/overnight_fuzz.py --resume` continues the latest run
with the same build, each target where it stopped, shrinking what is left to
fit its deadline; `--resume --until 08:00` moves the deadline. Each session is
marked in the targets' `fuzzer.log`.

Character-style sources are made by `python3 tools/make_character_style_seeds.py`.
Save them through Word into `fuzz/word-fixtures/2026-11-01/word`, then run
`cargo run -p quill-formats --example seed_exports fuzz/word-fixtures/2026-11-01`
for Quill's own .qwp, .rtf, .htm, .docx and .odt, and the script again with
`--seed-corpus`.

`python3 tools/make_feature_seeds.py` prepares the seeds for the features added
since: border and shading colors, cropped and adjacent pictures, bullets, line
numbers, links, character styles in every story and paragraph styles linked to
them, and symbol fonts (Wingdings, Webdings, Symbol and Zapf Dingbats as font
bytes, Word's F0xx codes, SYMBOL fields and a Wingdings bullet). Quill builds
those documents itself, Word and LibreOffice save copies, Quill saves those
again, and everything goes into the corpora. Its docstring lists the steps.

`python3 tools/make_citation_seeds.py` prepares the documents for the
features changed since 0.30: citations in each bibliography style, in footnotes
and pasted between documents, .bib and RIS files (one whose macros double),
footnotes holding pictures, page count fields, column breaks and hundreds of
lists. Quill builds them (cargo example `citation_seeds`), Word saves .docx and
.rtf copies, Quill saves those again, and everything goes into the corpora,
with the header bytes `citation_paste` and `list_limits` read first. Its
docstring lists the steps.

Each campaign has an ignored `fuzz/runs/<timestamp>/` directory containing
`report.md` (updated every thirty seconds and finalized on completion),
`status.json`, build and per-target logs, exact commands, source snapshot,
and saved failure inputs. `fuzz/runs/latest.txt` identifies the latest run.
The report distinguishes failures, unusually slow inputs and incomplete runs.
Saved failures still need reproduction and minimization before they are treated
as confirmed bugs. Slow inputs need replay and measurement first; a large valid
document can be slow because a target deliberately checks several export formats.

## Save integrity and editing properties

The DOCX and RTF targets now require every Quill export to reopen successfully,
and every character set in a symbol font to come back from DOCX and RTF with
the same code and font.
Their native saves are compared semantically with the imported document: text,
formatting, stories, sections, comments and revision records must survive.
Exchange formats intentionally cannot preserve every imported feature, so full
semantic comparison of DOCX/RTF uses the supported documents generated by the
`editing` target instead of imposing false lossless guarantees on arbitrary imports.

`cargo +nightly fuzz run -a -O editing` exercises bounded programs of Unicode
insertions, typing in symbol fonts (codes, high bytes and Word's F0xx form),
paragraph splits/joins, selected deletions, formatting, tracking toggles,
three authors, Accept/Reject, comments, resolution, saves and branching Undo/Redo.
An independent String model checks plain edits; saved semantic snapshots check
history; run lengths and UTF-8 boundaries are checked after each operation.
The same harness runs 128 fixed seeds (64 operations each) in the normal test suite:
`cargo test -p quill-formats --test fuzz_properties`.

Two existing behaviors are explicit in the oracle: exchange saves give each
comment one continuous first-to-last range, and resolving comments is outside
text Undo. Resolution ends the reference model's history segment; native saves
still check comment content and resolved state. This tests core editing, not
mouse hit testing, caret navigation or rendering. Those remain separate UI tests.

`character_styles` runs programs of define, apply, remove, redefine, rename,
delete, Replace Fonts, paragraph style, join, linking a paragraph style to a
character style and Undo/Redo. After every step, text must show the style it
names unless it overrides that field by hand, and a linked paragraph style must
show its character style and keep the link through a .qwp save. The same
programs run in the normal test suite. `clipboard` pastes RTF or clipboard HTML
into a document that already has conflicting style names, checks those rules,
saves, and undoes. `native` reads .qwp files and `markdown` reads Markdown,
never looking for pictures on disk. `html` and `odt` now also save and reopen,
and every target that saves checks HTML and ODT as well as native, DOCX and RTF.

Overnight campaigns also include `editing`. Failed property
checks save replayable operation programs just like parser crash inputs. Reduce
one with `cargo +nightly fuzz tmin -a -O editing <artifact>` and retain the small
program as a permanent test fixture.
