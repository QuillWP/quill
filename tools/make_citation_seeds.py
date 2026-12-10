#!/usr/bin/env python3
"""Prepare test documents and fuzz seeds for the features changed since 0.30:
citations and sources, pasted citations, .bib and RIS files, footnotes with
pictures, page count fields, column breaks and many lists.

The steps run in order, each with its own option:

  --quill        Quill builds the documents (cargo example citation_seeds) and
                 writes the reference files into refs/.
  --word         Microsoft Word opens Quill's .docx, .rtf and .odt and saves
                 .docx and .rtf copies into word/.
  --return       Quill reads what Word wrote and saves it again in every
                 format, into return/.
  --seed-corpus  Copy every file into the ignored corpora of the targets that
                 read it, including the sources, citation_paste and
                 list_limits targets.

With no option, all of them run. Output goes to --out, by default the ignored
fuzz/word-fixtures/2026-12-06 folder. Word must be installed, and the first
save into a new folder may wait for Word's file access prompt.
"""

import argparse
import subprocess
import sys
import time
from pathlib import Path

from make_feature_seeds import copy_seed

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "fuzz/word-fixtures/2026-12-06"
WORD_FORMATS = {".docx": "format document", ".rtf": "format rtf"}


def make_quill():
    subprocess.run(["cargo", "run", "--release", "-p", "quill-formats", "--example", "citation_seeds", str(OUT)],
                   cwd=ROOT, check=True)


def word(script, timeout=120):
    """Run AppleScript against Word; None if it failed or Word did not answer."""
    try:
        done = subprocess.run(["osascript", "-e", script], capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None
    return done.stdout.strip() if done.returncode == 0 else None


def quote(path):
    return '"' + str(path).replace("\\", "\\\\").replace('"', '\\"') + '"'


def opened(name):
    """Wait until Word lists the document `name`; it opens files in the
    background and answers `open` before the document exists."""
    for _ in range(60):
        names = word('tell application "Microsoft Word" to get name of every document') or ""
        if name in names.split(", "):
            return True
        time.sleep(1)
    return False


def make_word():
    """Each input opened alone, saved in each format by name, and closed
    unsaved. Word is restarted after a failure, since one stuck dialog stops
    everything after it."""
    target = OUT / "word"
    target.mkdir(parents=True, exist_ok=True)
    inputs = [p for p in sorted((OUT / "quill").iterdir()) if p.suffix in (".docx", ".rtf", ".odt")]
    for path in inputs:
        stem = path.stem + "-" + path.suffix[1:]
        if all((target / (stem + ext)).exists() for ext in WORD_FORMATS):
            continue
        word('tell application "Microsoft Word" to open (POSIX file %s)' % quote(path))
        if not opened(path.name):
            print("%-50s Word could not open it" % stem, flush=True)
            restart_word()
            continue
        made = []
        for ext, kind in WORD_FORMATS.items():
            out = target / (stem + ext)
            word('tell application "Microsoft Word" to save as document %s file name %s file format %s'
                 % (quote(path.name), quote(out), kind))
            # After a save as, Word's document carries the new name.
            if out.exists():
                made.append(ext)
                path = out
        closed = word('tell application "Microsoft Word" to close every document saving no')
        print("%-50s saved %s" % (stem, " ".join(made) or "nothing"), flush=True)
        if closed is None or len(made) < len(WORD_FORMATS):
            restart_word()
    word('tell application "Microsoft Word" to quit saving no')


def restart_word():
    word('tell application "Microsoft Word" to quit saving no', timeout=60)
    for _ in range(30):
        if subprocess.run(["pgrep", "-x", "Microsoft Word"], capture_output=True).returncode != 0:
            break
        time.sleep(1)
    else:
        subprocess.run(["pkill", "-x", "Microsoft Word"])
        time.sleep(3)


def make_return():
    subprocess.run(["cargo", "run", "--release", "-p", "quill-formats", "--example", "seed_exports", str(OUT), "word"],
                   cwd=ROOT, check=True)


# Header bytes the targets read before a document: for citation_paste, where
# the paste goes and the range copied; for list_limits, a document read after
# eight list operations.
HEADERS = {
    "citation_paste": [bytes([story, 0, 0, 255, 255]) for story in (0, 1, 2, 4)],
    "list_limits": [bytes([(8 << 2) | 2]) + bytes([0, 0, 5, 0, 1, 2, 9, 1, 3, 4, 0, 7, 2, 1, 3, 0,
                                                    5, 1, 3, 2, 6, 0, 0, 0, 7, 0, 0, 0, 4, 6, 0, 0])],
}


def seed_corpus():
    """Copy every file into the targets that read it."""
    wanted = {".docx": ["docx", "zip", "citation_paste", "list_limits"], ".odt": ["odt", "zip"],
              ".rtf": ["rtf"], ".htm": ["html"], ".html": ["html"], ".md": ["markdown"],
              ".qwp": ["native", "citation_paste", "list_limits"], ".bib": ["sources"], ".ris": ["sources"]}
    counts = {}
    for path in sorted(OUT.rglob("*")):
        if path.name.startswith(("._", "~$")) or not path.is_file():
            continue
        data = path.read_bytes()
        suffix = path.suffix.lower()
        for target in wanted.get(suffix, []):
            for head in HEADERS.get(target, [b""]):
                counts[target] = counts.get(target, 0) + copy_seed(head + data, target, suffix)
    for target, count in sorted(counts.items()):
        print("%-15s %d new seeds" % (target, count))


def main():
    global OUT
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=OUT)
    steps = ["quill", "word", "return", "seed_corpus"]
    for step in steps:
        parser.add_argument("--" + step.replace("_", "-"), action="store_true")
    args = parser.parse_args()
    OUT = args.out.resolve()
    chosen = [s for s in steps if getattr(args, s)] or steps
    for step in chosen:
        print("==", step, flush=True)
        {"quill": make_quill, "word": make_word, "return": make_return, "seed_corpus": seed_corpus}[step]()


if __name__ == "__main__":
    sys.exit(main())
