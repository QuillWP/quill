#!/usr/bin/env python3
"""Crash-recovery tests for a Quill build: kill it the hard way and see what comes back.

    python3 tools/crashtest.py DOC [DOC ...] [--scenario edit-kill ...]

Each document is copied into a scratch folder with its own HOME and a
2 second autosave, so nothing of anyone's settings, recovery files or
documents is touched. Quill is started on the copy and killed with SIGKILL
(no chance to clean up), then started again with no arguments, as a person
relaunching it would.

Scenarios:
  no-edit-kill     Kill an unedited document. No recovery file may appear and
                   the next launch must start cleanly.
  edit-kill        Edit, wait for the autosave, kill. The next launch must
                   keep the edit in a recovery file and must not crash.
  corrupt-recovery Like edit-kill, but the recovery file is cut in half
                   before the next launch. Quill must survive it, twice, and
                   leave the damaged file for salvage.
  save-kill        Edit, Save, kill. The saved file must be intact and hold
                   the edit.

Quill's window is not an accessibility text field and System Events has no
keyboard access here, so the typing and the Save are done by a person (or an
agent with computer use) at two points. The script prints "ACTION:" and waits
for a file in the work folder: `touch WORK/edited` after typing the marker
into the document, `touch WORK/saved` after File > Save, and
`touch WORK/answered-relaunch` after clicking Don't Reopen on the box Quill
shows when it was not quit normally. Pass --inspect to
also pause after the last launch so the window titles can be read
(`touch WORK/inspected` to go on).

Exit status is 0 when every check passed.
"""

import argparse
import glob
import hashlib
import os
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

import smoketest

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_APP = ROOT / "target/debug/Quill Debug.app/Contents/MacOS/quill"
PROFILE = "Quill Debug"
SCENARIOS = ["no-edit-kill", "edit-kill", "corrupt-recovery", "save-kill"]


class Run:
    """One document in one scenario: its folders, its checks and its processes."""

    def __init__(self, app, doc, scenario, base, inspect):
        self.app, self.scenario, self.inspect = app, scenario, inspect
        stem = f"{Path(doc).name}-{scenario}".replace(" ", "_")
        self.work = Path(base) / stem
        self.home = self.work / "home"
        self.prefs = self.home / "Library/Preferences"
        self.prefs.mkdir(parents=True)
        self.doc = self.work / Path(doc).name
        shutil.copy(doc, self.doc)
        self.original = digest(self.doc)
        self.marker = "CRASHMARK" + secrets.token_hex(3).upper()
        self.checks = []
        self.proc = None
        (self.prefs / f"{PROFILE} Settings").write_text("autosave_secs = 2\n")

    # Checks.
    def check(self, name, ok, detail=""):
        self.checks.append((name, bool(ok), detail))
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + (f": {detail}" if detail else ""))
        return ok

    # Processes.
    def launch(self, *args):
        env = dict(os.environ, HOME=str(self.home), QUILL_PROFILE=PROFILE)
        smoketest.choose_save_format(env)
        log = open(self.work / "quill.log", "ab")
        self.proc = subprocess.Popen(
            [str(self.app), *map(str, args)], env=env, stdout=log, stderr=log
        )

    def alive_for(self, seconds):
        end = time.time() + seconds
        while time.time() < end:
            if self.proc.poll() is not None:
                return False
            time.sleep(0.2)
        return True

    def kill(self):
        if self.proc and self.proc.poll() is None:
            self.proc.send_signal(signal.SIGKILL)
            self.proc.wait()

    # Files.
    def recovery_files(self):
        return sorted(Path(p) for p in glob.glob(str(self.prefs / "* Recovery/*.wrec")))

    def crash_log(self):
        return self.prefs / f"{PROFILE} Crash Log"

    def wait_for(self, name, what, timeout=300):
        print(f"ACTION: {what}  (then: touch '{self.work / name}')", flush=True)
        flag = self.work / name
        end = time.time() + timeout
        while time.time() < end:
            if flag.exists():
                return True
            time.sleep(0.5)
        self.check(f"{name} handshake", False, "timed out")
        return False

    def wait_for_marker(self, timeout=30):
        end = time.time() + timeout
        while time.time() < end:
            if any(holds(p, self.marker) for p in self.recovery_files()):
                return True
            time.sleep(0.5)
        return False


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def holds(path, marker):
    """Whether the text `marker` is in a document file, zipped or not."""
    needle = marker.encode()
    try:
        data = Path(path).read_bytes()
        if needle in data:
            return True
        if zipfile.is_zipfile(path):
            with zipfile.ZipFile(path) as z:
                return any(needle in z.read(n) for n in z.namelist())
    except (OSError, zipfile.BadZipFile, RuntimeError):
        pass
    return False


def start(r):
    r.launch(r.doc)
    return r.check("starts and stays up", r.alive_for(5))


def edit(r):
    ok = r.wait_for("edited", f"type {r.marker} into the document in pid {r.proc.pid}")
    return ok and r.check(
        "autosave captured the edit within 30 s", r.wait_for_marker(), r.marker
    )


def relaunch(r, label, answer=False):
    """Start Quill again as a person would. After a kill it asks, in a modal
    box, whether to reopen the last session, and a recovered window is only
    drawn (and its file released from the crash marker) once that is
    answered. With `answer`, a person clicks Don't Reopen at this point."""
    r.launch()
    ok = r.alive_for(8)
    r.check(f"{label}: survives the launch", ok)
    r.check(f"{label}: no crash log", not r.crash_log().exists())
    if ok and answer and r.wait_for(
        f"answered-{label}",
        "click Don't Reopen on the 'did not quit normally' box (if a Skip Recovery box "
        "comes first, click Try Again)",
    ):
        end = time.time() + 15
        while time.time() < end and any(".opening" in p.name for p in r.recovery_files()):
            time.sleep(0.5)
    return ok


def finish(r):
    if r.inspect and r.proc and r.proc.poll() is None:
        r.wait_for("inspected", "read the window titles, then continue")
    r.kill()


def no_edit_kill(r):
    if not start(r):
        return
    time.sleep(5)
    r.kill()
    r.check("no recovery file for an unedited document", not r.recovery_files())
    r.check("document file untouched", digest(r.doc) == r.original)
    relaunch(r, "relaunch")
    r.check("still no recovery file", not r.recovery_files())
    finish(r)


def edit_kill(r):
    if not (start(r) and edit(r)):
        r.kill()
        return
    r.kill()
    r.check("document file untouched by the kill", digest(r.doc) == r.original)
    r.check("recovery file keeps the edit", any(holds(p, r.marker) for p in r.recovery_files()))
    if relaunch(r, "relaunch", answer=True):
        r.check(
            "recovery file still holds the edit",
            any(holds(p, r.marker) for p in r.recovery_files()),
        )
        r.check(
            "recovered window drew, so no file is left under a crash marker",
            not any(".opening" in p.name for p in r.recovery_files()),
        )
    finish(r)


def corrupt_recovery(r):
    if not (start(r) and edit(r)):
        r.kill()
        return
    r.kill()
    files = r.recovery_files()
    if not r.check("one recovery file to damage", len(files) == 1, f"{len(files)} found"):
        return
    damaged = files[0]
    size = damaged.stat().st_size
    damaged.write_bytes(damaged.read_bytes()[: size // 2])
    for n in (1, 2):
        if not relaunch(r, f"relaunch {n} with a damaged recovery file"):
            return
        r.kill()
    r.check(
        "damaged file is kept for salvage",
        any(glob.glob(str(r.prefs / "* Recovery/*"))),
    )
    r.check("document file untouched", digest(r.doc) == r.original)


def saved_files(r):
    """Files in the work folder that are the document or a copy of it saved
    next to it (a Save of an imported file asks for a new name)."""
    skip = {"edited", "saved", "quill.log"}
    return [
        p
        for p in r.work.iterdir()
        if p.is_file()
        and p.name not in skip
        and not p.name.startswith("answered")
        and (p != r.doc or digest(p) != r.original)
    ]


def save_kill(r):
    if not (start(r) and edit(r)):
        r.kill()
        return
    if not r.wait_for(
        "saved",
        "choose File > Save; if a Save panel appears (an imported file asks for a "
        "new name), click Save",
    ):
        r.kill()
        return
    # A save in a debug build takes a moment: kill only once a saved file is
    # there, or say that none appeared.
    end = time.time() + 20
    while time.time() < end and not saved_files(r):
        time.sleep(0.25)
    found = saved_files(r)
    r.check("save finished within 20 s", found, ", ".join(p.name for p in found))
    r.kill()
    for p in found:
        if zipfile.is_zipfile(p):
            with zipfile.ZipFile(p) as z:
                r.check(f"{p.name} is a sound archive", z.testzip() is None)
        r.check(f"{p.name} holds the edit", holds(p, r.marker))
    relaunch(r, "relaunch", answer=True)
    finish(r)


RUNNERS = {
    "no-edit-kill": no_edit_kill,
    "edit-kill": edit_kill,
    "corrupt-recovery": corrupt_recovery,
    "save-kill": save_kill,
}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("docs", nargs="+", help="documents to copy and test")
    ap.add_argument("--scenario", action="append", choices=SCENARIOS, help="default: all")
    ap.add_argument("--app", default=str(DEFAULT_APP), help="the Quill executable")
    ap.add_argument("--work", help="scratch folder (default: a new temporary one)")
    ap.add_argument("--inspect", action="store_true", help="pause to read window titles")
    args = ap.parse_args()
    if subprocess.run(["pgrep", "-x", "quill"], capture_output=True).stdout:
        sys.exit("A Quill is running. Close it first; its windows would be confused with the tests'.")
    base = args.work or tempfile.mkdtemp(prefix="quill-crashtest-")
    print(f"Work folder: {base}")
    failures = []
    for doc in args.docs:
        for name in args.scenario or SCENARIOS:
            print(f"\n== {Path(doc).name}: {name}")
            r = Run(args.app, doc, name, base, args.inspect)
            try:
                RUNNERS[name](r)
            finally:
                r.kill()
            failures += [(Path(doc).name, name, c) for c, ok, _ in r.checks if not ok]
    print("\nSummary")
    if failures:
        for doc, name, check in failures:
            print(f"  FAIL {doc} / {name}: {check}")
        sys.exit(1)
    print("  all checks passed")


if __name__ == "__main__":
    main()
