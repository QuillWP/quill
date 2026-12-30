"""The AppKit group of tools/interop.py: Quill Debug in a real window.

Quill Debug starts with its own HOME and profile, on a copy of one test
document, and is driven through System Events (the program running this needs
Accessibility access, and nobody may use the Mac meanwhile). Checks:

  start         the window opens, titled for the document
  menus         the menu bar has the expected menus
  dialog:<menu> every menu command ending in "..." (except the system ones)
                opens a window or sheet; its title is the command's name
                without the dots (a different title is noted, not failed);
                Escape closes it; the window count and the Edit menu's Undo
                state come back as they were
  frame         a window moved and resized is put back where it was after a
                quit and a start (the settings are global, not per document)
  quit          Quit leaves no recovery file behind

The ribbon is drawn on a canvas and has no accessibility elements, so its
scroll arrows, glide and tooltips are not checked here.
"""

from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import subprocess
import time

import smoketest

PROFILE = "Quill Interop"
# System-owned or destructive menu commands: they open panels in other
# processes, print, or leave the app.
SKIP = re.compile(r"^(open|save|save as|print|page setup|quit|services|hide|about|settings|preferences|"
                  r"export|import|check spelling|spelling|emoji|start dictation|show fonts|show colors)\b", re.I)


def osa(script: str, timeout: float = 30) -> tuple[int, str]:
    try:
        p = subprocess.run(["osascript", "-e", script], capture_output=True, text=True, timeout=timeout)
        return p.returncode, (p.stdout + p.stderr).strip()
    except subprocess.TimeoutExpired:
        return 124, "timed out"


class App:
    def __init__(self, exe: Path, doc: Path, home: Path):
        self.exe, self.doc, self.home = exe, doc, home
        self.proc: subprocess.Popen | None = None

    def start(self):
        self.home.mkdir(parents=True, exist_ok=True)
        env = {**os.environ, "HOME": str(self.home), "QUILL_PROFILE": PROFILE}
        smoketest.choose_save_format(env)
        self.proc = subprocess.Popen([str(self.exe), str(self.doc)], env=env,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def alive(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    def stop(self):
        if self.alive():
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()

    def ax(self, body: str, timeout: float = 30) -> tuple[int, str]:
        """Run AppleScript `body` inside this process's System Events handle."""
        script = (f'tell application "System Events"\n set p to first process whose unix id is {self.proc.pid}\n'
                  f' tell p\n{body}\n end tell\nend tell')
        return osa(script, timeout)

    def windows(self) -> list[str]:
        code, text = self.ax("return name of every window")
        return [] if code or not text else [w.strip() for w in text.split(", ")]

    def wait_windows(self, at_least: int, seconds: float = 20) -> bool:
        end = time.time() + seconds
        while time.time() < end:
            if self.alive() and len(self.windows()) >= at_least:
                return True
            time.sleep(0.5)
        return False

    def menus(self) -> list[str]:
        code, text = self.ax("return name of every menu bar item of menu bar 1")
        return [] if code else [m.strip() for m in text.split(", ") if m.strip() != "missing value"]

    def items(self, menu: str) -> list[str]:
        code, text = self.ax(f'return name of every menu item of menu 1 of menu bar item "{menu}" of menu bar 1')
        return [] if code else [i.strip() for i in text.split(", ") if i.strip() and i.strip() != "missing value"]

    def undo_state(self) -> str:
        code, text = self.ax('return (name of menu item 1 of menu 1 of menu bar item "Edit" of menu bar 1) & "/" & '
                             '(enabled of menu item 1 of menu 1 of menu bar item "Edit" of menu bar 1)')
        return text

    def click(self, menu: str, item: str) -> tuple[int, str]:
        item = item.replace('"', '\\"')
        return self.ax(f'click menu item "{item}" of menu 1 of menu bar item "{menu}" of menu bar 1', 20)

    def escape(self):
        self.ax("key code 53")

    def frame(self) -> tuple[list[int], list[int]] | None:
        code, pos = self.ax("return position of window 1")
        code2, size = self.ax("return size of window 1")
        if code or code2:
            return None
        return [int(float(v)) for v in pos.split(", ")], [int(float(v)) for v in size.split(", ")]


def pick_document(corpus: Path, into: Path) -> Path | None:
    for folder in ("Quill Screenshot Showcase", "."):
        for p in sorted((corpus / folder).glob("*.qwp")):
            if 0 < p.stat().st_size < 400_000:
                target = into / "scratch.qwp"
                shutil.copyfile(p, target)
                return target
    return None


def run(run_, app_bundle: Path, corpus: Path, log, gate):
    exes = list((app_bundle / "Contents/MacOS").glob("*"))
    if not exes:
        run_.add("appkit", "start", "skipped", 0, f"no app at {app_bundle}: build it with tools/package.py --debug")
        return
    if subprocess.run(["pgrep", "-x", exes[0].name], capture_output=True).returncode == 0:
        run_.add("appkit", "start", "skipped", 0, "Quill is running: quit it first, so no one's documents are touched")
        return
    work = run_.work / "appkit"
    work.mkdir(parents=True, exist_ok=True)
    doc = pick_document(corpus, work)
    if doc is None:
        run_.add("appkit", "start", "skipped", 0, "no small .qwp in the test documents")
        return
    app = App(exes[0], doc, work / "home")
    started = time.time()

    def row(name, outcome, detail=""):
        run_.add("appkit", name, outcome, int((time.time() - started) * 1000), detail)
        log(f"appkit {name}: {outcome} {detail}")

    app.start()
    if not app.wait_windows(1):
        code, text = osa('tell application "System Events" to return UI elements enabled')
        # Without Accessibility access nothing can be driven: a setup problem, not a Quill failure.
        row("start", "skipped" if text.strip() == "false" else "fail",
            f"no window within 20 s; Accessibility access for this program: {text}")
        app.stop()
        return
    names = app.windows()
    row("start", "ok" if any("scratch" in n for n in names) else "differs", f"windows: {names}")
    menus = app.menus()
    wanted = {"File", "Edit", "Insert", "Format", "Tools", "Window", "Help"}
    row("menus", "ok" if wanted <= set(menus) else "fail", f"menus: {menus}")
    baseline = len(app.windows())
    undo = app.undo_state()
    for menu in menus:
        if menu in ("Apple", "Quill Debug") or gate():
            continue
        for item in app.items(menu):
            if not item.endswith(("...", "…")) or SKIP.match(item):
                continue
            title = item.rstrip(".…").strip()
            name = f"dialog:{menu}/{title}"
            if run_.done("appkit", name):
                continue
            code, text = app.click(menu, item)
            time.sleep(1.2)
            now = app.windows()
            sheets_code, sheets = app.ax("return name of every sheet of window 1")
            opened = [w for w in now if w not in ("", "missing value")]
            if code != 0:
                row(name, "fail", f"the menu item could not be clicked: {text[:120]}")
            elif len(now) <= baseline and (sheets_code != 0 or not sheets):
                row(name, "fail", "no dialog appeared")
            else:
                added = [w for w in now if w != names[0]] or [s for s in sheets.split(", ") if s]
                outcome = "ok" if title in added or any(title in a for a in added) else "differs"
                row(name, outcome, "" if outcome == "ok" else f"dialog titled {added}, menu says {title}")
            app.escape()
            time.sleep(0.8)
            if len(app.windows()) != baseline:
                row(name + " (cancel)", "fail", f"Escape left {len(app.windows())} windows, not {baseline}")
                app.ax("key code 53")
            if app.undo_state() != undo:
                row(name + " (undo)", "fail", f"Cancel changed Undo from {undo} to {app.undo_state()}")
                undo = app.undo_state()
            if not app.alive():
                row(name, "fail", "Quill ended while this dialog was open")
                return
    # The window frame is remembered across a quit.
    app.ax("set position of window 1 to {120, 140}\nset size of window 1 to {760, 520}")
    time.sleep(0.5)
    set_to = app.frame()
    app.click("Quill Debug", "Quit Quill Debug")
    for _ in range(40):
        if not app.alive():
            break
        time.sleep(0.5)
    if app.alive():
        row("quit", "fail", "Quit did not end the app within 20 s")
        app.stop()
        return
    recovery = [p.name for p in (app.home / "Library/Preferences").glob("*ecover*")]
    row("quit", "ok" if not recovery else "fail", f"files left behind: {recovery}" if recovery else "")
    app.start()
    app.wait_windows(1)
    again = app.frame()
    close = set_to and again and all(abs(a - b) <= 4 for a, b in zip(sum(set_to, []), sum(again, [])))
    row("frame", "ok" if close else "differs", f"set {set_to}, after restart {again}")
    app.click("Quill Debug", "Quit Quill Debug")
    time.sleep(2)
    app.stop()
