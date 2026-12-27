#!/usr/bin/env python3
"""Quill's interoperability and real-window tests, for the overnight run.

    python3 tools/interop.py libreoffice            # unattended, headless
    python3 tools/interop.py word                   # attended: drives Word
    python3 tools/interop.py appkit                 # attended: drives the debug app
    python3 tools/interop.py all --docs 300
    python3 tools/interop.py preflight --attended   # ask for every permission now

Three groups, each over the same sample of test documents (300 by default,
chosen by format with a fixed seed, so every night sees the same list):

libreoffice  Quill saves each document as .docx, .rtf, .odt and .txt. Headless
             LibreOffice must open and print every save to PDF (a failure only
             counts when it opened the original). LibreOffice also converts the
             original to .docx and .odt, and Quill must open those. Text that
             changed between the original and a save is noted, not failed.
word         Word opens Quill's .docx and .rtf saves with no error, its text is
             compared with Quill's, Word saves them again as .docx, and Quill
             opens that. Needs Microsoft Word, and a Mac nobody is using.
appkit       The Quill Debug app is started in a real window with its own HOME
             and driven through System Events: every menu command that opens a
             dialog must open one titled as the menu item, Cancel must change
             nothing, the window must come back where it was left. Needs
             Accessibility access for the program running this script.

Everything works on copies in the run's own folder. A run keeps
tests/overnight/interop/<timestamp>/ (report.md, results.tsv, work/ for the
files of failures) and tests/overnight/interop/latest.txt names it. Failures
are added to overnight-test-fails.md beside todo.md, as overnight.py does.
Interrupt with Ctrl-C or --stop; --resume carries on the latest run without
repeating a document that has a result. --pause waits between documents.

Python 3.11+, standard library only.
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures as futures
import datetime as dt
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
RUNS = ROOT / "tests/overnight/interop"
CORPUS = Path(os.environ.get("QUILL_TEST_DOCUMENTS", ROOT.parent / "test-documents"))
FAILS = ROOT.parent / "overnight-test-fails.md"
SOFFICE = "/Applications/LibreOffice.app/Contents/MacOS/soffice"
RELEASE = ROOT / "target/release/quill"
DEBUG_APP = ROOT / "target/debug/Quill Debug.app"

# How many documents of each kind make up the default 300.
QUOTAS = {"docx": 120, "odt": 40, "rtf": 40, "fodt": 20, "html": 30, "qwp": 20, "txt": 30}
ALIASES = {"htm": "html", "text": "txt"}
MAX_BYTES = 3 << 20
CONTROL = RUNS / "control"
COLUMNS = ["group", "outcome", "ms", "detail", "path"]
# Text under this similarity (shared words over the larger count) is noted.
SIMILAR = 0.90


def log(*words):
    print(time.strftime("%H:%M:%S"), *words, flush=True)


# ---------------------------------------------------------------- the sample

def sample(count: int, seed: int) -> list[str]:
    """Paths relative to the corpus: count documents split by format as in
    QUOTAS, the same ones every time for one seed."""
    by_kind: dict[str, list[str]] = collections.defaultdict(list)
    for folder, dirs, names in os.walk(CORPUS):
        dirs[:] = sorted(d for d in dirs if not d.startswith("."))
        for name in sorted(names):
            if name.startswith((".", "~$")) or "." not in name:
                continue
            ext = name.rsplit(".", 1)[-1].lower()
            kind = ALIASES.get(ext, ext)
            path = Path(folder) / name
            if kind in QUOTAS and 0 < path.stat().st_size <= MAX_BYTES:
                by_kind[kind].append(str(path.relative_to(CORPUS)))
    rng = random.Random(seed)
    total = sum(QUOTAS.values())
    chosen: list[str] = []
    for kind, quota in QUOTAS.items():
        pool = by_kind[kind]
        rng.shuffle(pool)
        chosen += pool[: round(count * quota / total)]
    return sorted(chosen)


# ---------------------------------------------------------------- the run

class Run:
    def __init__(self, directory: Path):
        self.dir = directory
        self.work = directory / "work"
        self.work.mkdir(parents=True, exist_ok=True)
        self.results = directory / "results.tsv"
        self.lock = threading.Lock()
        self.rows: dict[tuple[str, str], dict] = {}
        if self.results.is_file():
            for line in self.results.read_text(encoding="utf-8").splitlines()[1:]:
                cells = line.split("\t")
                if len(cells) == len(COLUMNS):
                    row = dict(zip(COLUMNS, cells))
                    self.rows[(row["group"], row["path"])] = row
        else:
            self.results.write_text("\t".join(COLUMNS) + "\n", encoding="utf-8")

    def done(self, group: str, path: str) -> bool:
        return (group, path) in self.rows

    def add(self, group: str, path: str, outcome: str, ms: int, detail: str = ""):
        detail = re.sub(r"\s+", " ", detail).strip()[:400]
        row = dict(group=group, outcome=outcome, ms=str(ms), detail=detail, path=path)
        with self.lock:
            self.rows[(group, path)] = row
            with self.results.open("a", encoding="utf-8") as out:
                out.write("\t".join(row[c].replace("\t", " ") for c in COLUMNS) + "\n")

    def report(self, plan: dict[str, int], note: str = ""):
        lines = ["# Quill interoperability report\n", f"Run: {self.dir.name}  ", f"Updated: {dt.datetime.now():%Y-%m-%d %H:%M:%S}  ", note, ""]
        for group, total in plan.items():
            rows = [r for (g, _), r in self.rows.items() if g == group]
            count = collections.Counter(r["outcome"] for r in rows)
            lines.append(f"## {group}: {len(rows)} of {total} documents")
            lines.append(", ".join(f"{k} {v}" for k, v in sorted(count.items())) or "nothing run yet")
            for kind in ("fail", "differs"):
                shown = [r for r in rows if r["outcome"] == kind]
                if shown:
                    lines.append(f"\n{kind.capitalize()} ({len(shown)}):\n")
                    lines += [f"- `{r['path']}`: {r['detail']}" for r in sorted(shown, key=lambda r: r["path"])[:80]]
            lines.append("")
        lines.append("Documents are only read: every file opened is a copy in work/. "
                     "'differs' is noted, not failed: the words of a save or a conversion changed by more than "
                     f"{round((1 - SIMILAR) * 100)}%.")
        (self.dir / "report.md").write_text("\n".join(lines) + "\n", encoding="utf-8")

    def record_failures(self, groups: list[str]):
        known = FAILS.read_text(encoding="utf-8") if FAILS.is_file() else "# Overnight test failures\n"
        new = [r for (g, _), r in self.rows.items() if g in groups and r["outcome"] == "fail"
               and f"`{r['path']}`" not in known]
        if new:
            text = f"\n## {dt.date.today().isoformat()} interoperability (run {self.dir.name})\n"
            for r in sorted(new, key=lambda r: r["path"]):
                text += f"- [ ] `{r['path']}`: {r['group']}: {r['detail'][:300]}\n"
            FAILS.write_text(known.rstrip("\n") + "\n" + text, encoding="utf-8")
        return len(new)


def gate():
    """Wait while paused; True when the run has been told to stop."""
    while CONTROL.is_file() and CONTROL.read_text().strip() == "pause":
        time.sleep(2)
    return CONTROL.is_file() and CONTROL.read_text().strip() == "stop"


# ---------------------------------------------------------------- helpers

def words(path: Path) -> collections.Counter:
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return collections.Counter()
    return collections.Counter(re.findall(r"\w+", text.lower()))


def similarity(a: collections.Counter, b: collections.Counter) -> float:
    big = max(sum(a.values()), sum(b.values()))
    return 1.0 if big == 0 else sum((a & b).values()) / big


def run(cmd: list, timeout: float, env: dict | None = None) -> tuple[int, str]:
    """(exit code, stderr text); 124 for a time-out, 127 if it would not start."""
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout,
                           env={**os.environ, **(env or {})})
        return p.returncode, (p.stderr or "") + (p.stdout or "")
    except subprocess.TimeoutExpired:
        return 124, f"timed out after {timeout:.0f} s"
    except OSError as e:
        return 127, str(e)


def quill_save(source: Path, outputs: list[Path], home: Path, timeout: float = 120) -> str:
    """Open `source` in an offscreen Quill and save it as each of `outputs`
    (the extension picks the format). Returns "" or what went wrong."""
    home.mkdir(parents=True, exist_ok=True)
    script = "|".join(f"save:{o}" for o in outputs)
    code, text = run([str(RELEASE), "--snapshot", str(home / "x.png"), "--size", "800x600",
                      "--open", str(source), "--script", script], timeout,
                     {"HOME": str(home), "QUILL_PROFILE": "interop"})
    # A document with no text saves an empty .txt, which is right.
    missing = [o.name for o in outputs if not o.is_file() or (o.stat().st_size == 0 and o.suffix != ".txt")]
    problems = [l for l in text.splitlines() if l.startswith("quill: cannot") or "panicked" in l]
    if code != 0:
        return f"Quill exited {code}: {' '.join(problems) or text[-200:]}"
    if problems:
        return " ".join(problems)[:300]
    return f"no save of {', '.join(missing)}" if missing else ""


class LibreOffice:
    """One headless LibreOffice profile; used by one worker at a time."""

    def __init__(self, directory: Path):
        self.profile = directory / "lo-profile"

    def convert(self, source: Path, fmt: str, outdir: Path, timeout: float = 180) -> tuple[Path | None, str]:
        outdir.mkdir(parents=True, exist_ok=True)
        code, text = run([SOFFICE, f"-env:UserInstallation=file://{self.profile}", "--headless",
                          "--convert-to", fmt, "--outdir", str(outdir), str(source)], timeout)
        out = outdir / (source.stem + "." + fmt.split(":")[0])
        if code == 0 and out.is_file() and out.stat().st_size > 0:
            return out, ""
        subprocess.run(["pkill", "-f", f"UserInstallation=file://{self.profile}"], capture_output=True)
        return None, f"exit {code} {text.strip().splitlines()[-1] if text.strip() else ''}"[:200]


def pdf_pages(pdf: Path) -> int:
    code, text = run(["pdfinfo", str(pdf)], 30)
    m = re.search(r"Pages:\s+(\d+)", text)
    return int(m.group(1)) if code == 0 and m else 0


# ---------------------------------------------------------------- LibreOffice

def libreoffice_one(rel: str, directory: Path, lo: LibreOffice) -> tuple[str, str]:
    """Returns (outcome, detail) for one document."""
    work = directory
    work.mkdir(parents=True, exist_ok=True)
    src = work / ("original" + Path(rel).suffix.lower())
    shutil.copyfile(CORPUS / rel, src)
    saves = [work / f"quill.{e}" for e in ("docx", "rtf", "odt", "txt")]
    problem = quill_save(src, saves, work / "home")
    if problem:
        return refused_or_failed(problem)
    notes, failures = [], []
    # What LibreOffice makes of the original: the yardstick for everything below.
    lo_txt, why = lo.convert(src, "txt:Text", work / "lo-original")
    original_words = words(lo_txt) if lo_txt else None
    for save in saves[:3]:
        pdf, why = lo.convert(save, "pdf", work / "pdf")
        if pdf is None:
            if lo_txt:
                failures.append(f"LibreOffice cannot open Quill's .{save.suffix[1:]} ({why})")
            continue
        if pdf_pages(pdf) < 1:
            failures.append(f"LibreOffice printed Quill's .{save.suffix[1:]} to a PDF with no pages")
        pdf.rename(pdf.with_name(save.suffix[1:] + ".pdf"))
    if original_words is not None and original_words:
        again, why = lo.convert(saves[0], "txt:Text", work / "lo-saved")
        if again:
            same = similarity(original_words, words(again))
            if same < SIMILAR:
                notes.append(f"LibreOffice reads {round(same * 100)}% of the original's words in Quill's .docx")
    # What Quill makes of LibreOffice's own conversions.
    quill_text = words(saves[3])
    if lo_txt:
        for fmt in ("docx", "odt"):
            converted, why = lo.convert(src, fmt, work / "lo-converted")
            if converted is None:
                continue
            out = work / f"from-lo-{fmt}.txt"
            problem = quill_save(converted, [out], work / "home")
            if problem:
                failures.append(f"Quill cannot open LibreOffice's .{fmt}: {problem}")
            elif quill_text and (same := similarity(quill_text, words(out))) < SIMILAR:
                notes.append(f"Quill reads {round(same * 100)}% of its own words in LibreOffice's .{fmt}")
    if failures:
        return "fail", "; ".join(failures)
    return ("differs", "; ".join(notes)) if notes else ("ok", "" if lo_txt else "LibreOffice cannot open the original")


def refused_or_failed(problem: str) -> tuple[str, str]:
    """A document Quill says it cannot open, such as one with a password, is
    no failure here: overnight.py opens every document, and stops if one that
    opened before is refused."""
    outcome = "refused" if "Quill exited 1: quill: cannot open " in problem else "fail"
    return outcome, f"Quill could not open and save it: {problem}"


def group_libreoffice(run_: Run, docs: list[str], workers: int):
    if not Path(SOFFICE).is_file():
        log("LibreOffice is not installed: skipping")
        return
    todo = [d for d in docs if not run_.done("libreoffice", d)]
    log(f"libreoffice: {len(todo)} documents, {workers} at a time")
    queue_ = list(reversed(todo))
    mutex = threading.Lock()
    stopped = threading.Event()

    def worker(n: int):
        lo = LibreOffice(run_.work / f"worker-{n}")
        while not stopped.is_set():
            with mutex:
                if not queue_:
                    return
                rel = queue_.pop()
            if gate():
                stopped.set()
                return
            started = time.time()
            folder = run_.work / ("doc-" + re.sub(r"\W+", "_", rel)[-60:] + f"-{abs(hash(rel)) % 10**6}")
            try:
                outcome, detail = libreoffice_one(rel, folder, lo)
            except Exception as e:  # noqa: BLE001 - a bug here must not end the night
                outcome, detail = "fail", f"the test itself failed: {e!r}"
            run_.add("libreoffice", rel, outcome, int((time.time() - started) * 1000), detail)
            if outcome == "ok":
                shutil.rmtree(folder, ignore_errors=True)
            else:
                shutil.rmtree(folder / "home", ignore_errors=True)
            if len(run_.rows) % 5 == 0:
                run_.report(PLAN)
    threads = [threading.Thread(target=worker, args=(n,)) for n in range(workers)]
    [t.start() for t in threads]
    [t.join() for t in threads]


# ---------------------------------------------------------------- Word

WORD_SCRIPT = '''
on run argv
  set src to POSIX file (item 1 of argv)
  set dst to item 2 of argv
  set txtOut to item 3 of argv
  tell application "Microsoft Word"
    set display alerts to alerts none
    open src
    set d to active document
    set n to count of paragraphs of d
    set t to content of text object of d
    close d saving no
  end tell
  set f to open for access POSIX file txtOut with write permission
  set eof f to 0
  write t to f as «class utf8»
  close access f
  return n
end run
'''

WORD_SAVE_SCRIPT = '''
on run argv
  set src to POSIX file (item 1 of argv)
  set dst to item 2 of argv
  tell application "Microsoft Word"
    set display alerts to alerts none
    open src
    set d to active document
    save as d file name dst file format format document
    close d saving no
  end tell
  return "saved"
end run
'''


def osa(script: str, args: list[str], timeout: float) -> tuple[int, str]:
    return run(["osascript", "-e", script, *args], timeout)


def word_close_ours(folder: str):
    """Close only the documents this test opened (their files are under
    `folder`), never one the person has open, and never save any."""
    run(["osascript", "-e", f'''set hfs to (POSIX file "{folder}") as text
tell application "Microsoft Word"
  repeat with i from (count of documents) to 1 by -1
    set d to document i
    if (full name of d) starts with hfs then close d saving no
  end repeat
end tell'''], 30)


# Word is sandboxed and asks before it opens a folder it has not been given.
# macOS stops this script writing into Word's own container, so Word's files
# live in one fixed folder: grant it once, in Word's "Grant File Access" box
# (it remembers the folder and everything under it), and no file asks again.
WORD_HOME = RUNS / "word-work"


def word_cleanup():
    """Leave nothing of ours in Word's folder or open in Word: close our
    documents, then delete every file (the folder itself stays, because
    Word's grant is for it). Runs after every document, so an interrupted
    night leaves at most one document's files."""
    if WORD_HOME.is_dir():
        word_close_ours(str(WORD_HOME))
        for f in WORD_HOME.iterdir():
            if f.is_file() or f.is_symlink():
                f.unlink(missing_ok=True)


def word_one(rel: str, directory: Path) -> tuple[str, str]:
    """`directory` is this document's own folder in the run; Word only ever
    touches copies staged flat in WORD_HOME (one folder, so one grant)."""
    directory.mkdir(parents=True, exist_ok=True)
    WORD_HOME.mkdir(parents=True, exist_ok=True)
    tag = directory.name
    src = directory / ("original" + Path(rel).suffix.lower())
    shutil.copyfile(CORPUS / rel, src)
    saves = [directory / "quill.docx", directory / "quill.rtf", directory / "quill.txt"]
    problem = quill_save(src, saves, directory / "home")
    if problem:
        return refused_or_failed(problem)
    quill_text = words(saves[2])
    failures, notes = [], []
    staged: list[Path] = []
    try:
        for save in saves[:2]:
            kind = save.suffix[1:]
            given = WORD_HOME / f"{tag}-quill.{kind}"
            shutil.copyfile(save, given)
            staged.append(given)
            text_out = directory / f"word-{kind}.txt"
            code, text = osa(WORD_SCRIPT, [str(given), "", str(text_out)], 150)
            if code != 0:
                failures.append(f"Word cannot open Quill's .{kind}: {text.strip()[-160:]}")
                word_close_ours(str(WORD_HOME))
                continue
            if quill_text and (same := similarity(quill_text, words(text_out))) < SIMILAR:
                notes.append(f"Word reads {round(same * 100)}% of Quill's words in its .{kind}")
            resaved = WORD_HOME / f"{tag}-resaved-{kind}.docx"
            staged.append(resaved)
            code, text = osa(WORD_SAVE_SCRIPT, [str(given), str(resaved)], 150)
            if code != 0 or not resaved.is_file():
                failures.append(f"Word cannot save Quill's .{kind} as .docx: {text.strip()[-160:]}")
                word_close_ours(str(WORD_HOME))
                continue
            kept = directory / f"word-resaved-{kind}.docx"
            shutil.copyfile(resaved, kept)
            back = directory / f"back-{kind}.txt"
            problem = quill_save(kept, [back], directory / "home")
            if problem:
                failures.append(f"Quill cannot open Word's re-save of its .{kind}: {problem}")
            elif quill_text and (same := similarity(quill_text, words(back))) < SIMILAR:
                notes.append(f"Quill keeps {round(same * 100)}% of its words after Word re-saves its .{kind}")
    finally:
        for f in staged:
            f.unlink(missing_ok=True)
    if failures:
        return "fail", "; ".join(failures)
    return ("differs", "; ".join(notes)) if notes else ("ok", "")


def group_word(run_: Run, docs: list[str]):
    if not Path("/Applications/Microsoft Word.app").is_dir():
        log("Word is not installed: skipping")
        return
    code, text = osa('tell application "Microsoft Word" to return version', [], 120)
    if code != 0:
        log("Word cannot be driven (Automation permission?):", text.strip()[:200])
        run_.add("word", "(start)", "skipped", 0, f"Word could not be started or driven: {text.strip()[:200]}")
        return
    # Documents opened for a test must be closed again. Word 16.115 rejects
    # AppleScript's close command here, so find out before opening hundreds.
    problem = word_problem()
    if problem:
        run_.add("word", "(start)", "skipped", 0, f"Word cannot open and close a test document: {problem}")
        return
    log(f"word {text.strip()}: {sum(1 for d in docs if not run_.done('word', d))} documents")
    try:
        _word_documents(run_, docs)
    finally:
        word_cleanup()


def word_problem() -> str:
    """Open, read and close a one-word document. "" if Word can, else what it
    said. An alert left open by an earlier file makes this fail."""
    WORD_HOME.mkdir(parents=True, exist_ok=True)
    probe = WORD_HOME / "probe.rtf"
    probe.write_text(r"{\rtf1\ansi probe\par}")
    code, text = osa(f'''tell application "Microsoft Word"
  open POSIX file "{probe}"
  set d to active document
  set t to content of text object of d
  close d saving no
end tell''', [], 60)
    word_cleanup()
    return "" if code == 0 else text.strip()[-160:] or "no answer"


def _word_documents(run_: Run, docs: list[str]):
    for rel in docs:
        if run_.done("word", rel):
            continue
        if gate():
            return
        started = time.time()
        folder = run_.work / ("word-" + re.sub(r"\W+", "_", rel)[-60:] + f"-{abs(hash(rel)) % 10**6}")
        try:
            outcome, detail = word_one(rel, folder)
        except Exception as e:  # noqa: BLE001
            outcome, detail = "fail", f"the test itself failed: {e!r}"
        # A file can leave Word showing an alert, and then every one after it
        # fails too. Stop there, so the night's report names the place.
        stuck = outcome == "fail" and word_problem() != ""
        if stuck:
            detail = ("Word stopped working here (this file or the one before it), so the rest "
                      "were not tried. Answer any alert, quit Word, then --resume. " + detail)
            log("word:", rel, "- Word stopped working; the rest were not tried")
        run_.add("word", rel, outcome, int((time.time() - started) * 1000), detail)
        shutil.rmtree(folder / "home", ignore_errors=True)
        if outcome == "ok":
            shutil.rmtree(folder, ignore_errors=True)
        if stuck:
            run_.report(PLAN)
            return
        if len(run_.rows) % 5 == 0:
            run_.report(PLAN)


# ---------------------------------------------------------------- AppKit

def group_appkit(run_: Run):
    import interop_appkit  # next to this file
    interop_appkit.run(run_, DEBUG_APP, CORPUS, log, gate)


# ---------------------------------------------------------------- preflight

def preflight(attended: bool) -> bool:
    """Ask for every permission the night will need, now, while someone is at
    the Mac: macOS and Word raise each box the first time a program is used,
    and an unattended run would stall on it. Returns True when all is ready."""
    ready = True

    def report(name: str, ok: bool, text: str):
        nonlocal ready
        ready = ready and ok
        log(f"preflight {name}: {'ready' if ok else 'NOT READY'}{' - ' + text if text else ''}")

    log("preflight: approve any box that appears; each check waits up to two minutes")
    if Path(SOFFICE).is_file():
        scratch = Path(tempfile.mkdtemp(prefix="quill-preflight-"))
        (scratch / "p.rtf").write_text(r"{\rtf1\ansi probe\par}")
        out, why = LibreOffice(scratch).convert(scratch / "p.rtf", "txt:Text", scratch / "out", 120)
        report("LibreOffice", out is not None, why)
        shutil.rmtree(scratch, ignore_errors=True)
    else:
        report("LibreOffice", False, "not installed")
    if attended:
        if Path("/Applications/Microsoft Word.app").is_dir():
            WORD_HOME.mkdir(parents=True, exist_ok=True)
            probe = WORD_HOME / "probe.rtf"
            probe.write_text(r"{\rtf1\ansi probe\par}")
            # The first call raises macOS's "control Word" box, then Word's
            # Grant File Access box for the folder (choose Select... and confirm).
            code, text = osa(f'''tell application "Microsoft Word"
  open POSIX file "{probe}"
  set d to active document
  close d saving no
end tell''', [], 120)
            word_cleanup()
            report("Word", code == 0, text.strip()[-160:] if code else f"may open and close files in {WORD_HOME}")
        else:
            report("Word", False, "not installed")
        code, text = osa('tell application "System Events" to return UI elements enabled', [], 60)
        report("Accessibility (the Quill Debug window group)", code == 0 and text.strip() == "true",
               "" if text.strip() == "true" else "turn this program on in System Settings > Privacy & Security > Accessibility")
        report("Quill Debug app", DEBUG_APP.is_dir(), "" if DEBUG_APP.is_dir() else "build it: python3 tools/package.py --debug")
    log("preflight: " + ("all approvals are in place" if ready else "some groups will skip themselves"))
    return ready


# ---------------------------------------------------------------- main

PLAN: dict[str, int] = {}


def latest() -> Path | None:
    pointer = RUNS / "latest.txt"
    return Path(pointer.read_text().strip()) if pointer.is_file() else None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("group", nargs="?", choices=["libreoffice", "word", "appkit", "all", "preflight"], default="all")
    ap.add_argument("--docs", type=int, default=300, help="documents in the sample (default 300)")
    ap.add_argument("--seed", type=int, default=20261212)
    ap.add_argument("--workers", type=int, default=3, help="LibreOffice conversions at a time")
    ap.add_argument("--attended", action="store_true", help="for preflight: also check Word and Accessibility")
    ap.add_argument("--resume", action="store_true", help="carry on the latest run")
    ap.add_argument("--pause", action="store_true")
    ap.add_argument("--unpause", action="store_true")
    ap.add_argument("--stop", action="store_true")
    ap.add_argument("--status", action="store_true")
    args = ap.parse_args()
    RUNS.mkdir(parents=True, exist_ok=True)
    if args.pause or args.stop or args.unpause:
        CONTROL.write_text("stop" if args.stop else "pause")
        if args.unpause:
            CONTROL.unlink()
        return 0
    if args.status:
        last = latest()
        print(last / "report.md" if last else "no run yet")
        return 0
    if args.group == "preflight":
        return 0 if preflight(attended=args.attended) else 1
    CONTROL.unlink(missing_ok=True)
    if not RELEASE.is_file() and args.group != "appkit":
        print("build the release app first: cargo build --release -p quill-app", file=sys.stderr)
        return 1
    directory = latest() if args.resume and latest() else RUNS / time.strftime("%Y%m%d-%H%M%S")
    run_ = Run(directory)
    (RUNS / "latest.txt").write_text(str(directory))
    docs = sample(args.docs, args.seed)
    groups = ["libreoffice", "word", "appkit"] if args.group == "all" else [args.group]
    PLAN.update({g: (len(docs) if g != "appkit" else 0) for g in groups})
    log(f"run {directory.name}: {len(docs)} documents; groups {', '.join(groups)}")
    try:
        if "libreoffice" in groups:
            group_libreoffice(run_, docs, args.workers)
        if "word" in groups:
            group_word(run_, docs)
        if "appkit" in groups:
            sys.path.insert(0, str(Path(__file__).parent))
            group_appkit(run_)
    except KeyboardInterrupt:
        log("interrupted: the run can be resumed with --resume")
    run_.report(PLAN)
    added = run_.record_failures(groups)
    log(f"report: {directory / 'report.md'}; {added} new failures listed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
