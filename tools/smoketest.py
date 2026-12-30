#!/usr/bin/env python3
"""Quick smoke test of a built Quill, for dev (quill-review) and prod (quill).

    python3 tools/smoketest.py                     # finds a build in this repo
    python3 tools/smoketest.py --app "dist/Quill.app"
    python3 tools/smoketest.py --app target/debug/quill-debug --launch

It runs the app with its own scratch HOME (and APPDATA and XDG folders, and a
profile name of its own), so settings, recovery files and crash logs never
touch anyone's real ones, and it only opens documents it writes itself. It checks that the program starts, reports its version, draws
a blank page, draws typed text, and opens and draws one small document in each
of these formats: plain text, Markdown, HTML, RTF and DOCX. It also cites from
a stand-in for Zotero (tools/fake_zotero.py), saves and reopens. A panic anywhere
shows up as a crash log in the scratch HOME and fails the run.

--launch also starts the real windows for a few seconds (they appear on
screen): the start window, then a document. On Linux each must answer the
desktop's "are you responding" message. Leave it off when you do not want a
window to open.

A Mac app signed with the App Sandbox entitlement (package.py --sandbox) may
only read inside its container, so for it the scratch folder goes in the
container's tmp folder, and one more check makes sure a document outside the
container is refused.

Exits 0 when every check passes, 1 otherwise. Needs Python 3.11 or later, as
package.py does.
"""

import argparse
import ctypes
import os
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import tomllib
import zipfile

from fake_zotero import FakeZotero

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# The profile the test copy keeps its files under, so even a copy that
# somehow found a real settings folder would not read or write its files.
PROFILE = "Quill Smoketest"

SAMPLE_TEXT = "Smoke test heading\n\nThe quick brown fox jumps over the lazy dog.\n"

SAMPLES = {
    "sample.txt": SAMPLE_TEXT,
    "sample.md": "# Smoke test heading\n\nThe quick **brown** fox jumps over the "
    "lazy dog.\n\n- one\n- two\n",
    "sample.html": "<html><body><h1>Smoke test heading</h1><p>The quick "
    "<b>brown</b> fox jumps over the lazy dog.</p></body></html>",
    "sample.rtf": r"{\rtf1\ansi\deff0{\fonttbl{\f0 Times New Roman;}}"
    r"\f0\fs24 Smoke test heading\par The quick {\b brown} fox jumps over "
    r"the lazy dog.\par}",
}

DOCX_PARTS = {
    "[Content_Types].xml": '<?xml version="1.0" encoding="UTF-8"?>'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="xml" ContentType="application/xml"/>'
    '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    "</Types>",
    "_rels/.rels": '<?xml version="1.0" encoding="UTF-8"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
    "</Relationships>",
    "word/document.xml": '<?xml version="1.0" encoding="UTF-8"?>'
    '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
    "<w:p><w:r><w:t>Smoke test heading</w:t></w:r></w:p>"
    "<w:p><w:r><w:t>The quick </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>brown</w:t></w:r>"
    "<w:r><w:t> fox jumps over the lazy dog.</w:t></w:r></w:p>"
    "</w:body></w:document>",
}


class Results:
    def __init__(self):
        self.failed = 0

    def check(self, name, ok, detail=""):
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + (f": {detail}" if detail and not ok else ""))
        if not ok:
            self.failed += 1
        return ok


def find_binary(app):
    """The program an .app bundle names in its Info.plist, or the path itself."""
    if not app.endswith(".app"):
        return app
    try:
        with open(os.path.join(app, "Contents", "Info.plist"), "rb") as f:
            name = plistlib.load(f)["CFBundleExecutable"]
    except (OSError, KeyError, plistlib.InvalidFileException) as e:
        sys.exit(f"smoketest: cannot read the program name from {app}: {e}")
    binary = os.path.join(app, "Contents", "MacOS", name)
    if not os.path.isfile(binary):
        sys.exit(f"smoketest: {app} names {name}, which is not there")
    return binary


def default_app():
    """Look for a build in this repository, newest first."""
    candidates = [
        "dist/Quill.app",
        "dist/Quill Debug.app",
        "target/release/Quill.app",
        "target/debug/Quill Debug.app",
        "target/release/quill",
        "target/debug/quill-debug",
        "target/debug/quill",
    ]
    found = [os.path.join(ROOT, c) for c in candidates if os.path.exists(os.path.join(ROOT, c))]
    if not found:
        sys.exit("smoketest: no build found; pass --app PATH")
    return max(found, key=os.path.getmtime)


def sandbox_container(app):
    """The data folder of an App Sandbox app's container, or None when the
    app is not sandboxed. macOS makes the folder the first time the app runs."""
    if sys.platform != "darwin" or not app.endswith(".app"):
        return None
    p = subprocess.run(["codesign", "-d", "--entitlements", "-", "--xml", app],
                       capture_output=True)
    try:
        entitlements = plistlib.loads(p.stdout) if p.stdout.strip() else {}
        if entitlements.get("com.apple.security.app-sandbox") is not True:
            return None
        with open(os.path.join(app, "Contents", "Info.plist"), "rb") as f:
            bundle_id = plistlib.load(f)["CFBundleIdentifier"]
    except (OSError, KeyError, plistlib.InvalidFileException) as e:
        sys.exit(f"smoketest: cannot read the signature of {app}: {e}")
    return os.path.expanduser(f"~/Library/Containers/{bundle_id}/Data")


def repo_version():
    """The workspace version in Cargo.toml, read the way package.py reads it."""
    try:
        with open(os.path.join(ROOT, "Cargo.toml"), "rb") as f:
            return tomllib.load(f)["workspace"]["package"]["version"]
    except (OSError, KeyError, tomllib.TOMLDecodeError):
        return None


def scratch_env(home):
    """The environment for the test copy: every folder Quill keeps files in
    points into the scratch HOME, and the profile is the smoke test's own."""
    env = dict(os.environ)
    env.update(
        HOME=home,
        QUILL_PROFILE=PROFILE,
        XDG_CONFIG_HOME=os.path.join(home, ".config"),
        XDG_DATA_HOME=os.path.join(home, ".local", "share"),
        XDG_CACHE_HOME=os.path.join(home, ".cache"),
        XDG_STATE_HOME=os.path.join(home, ".local", "state"),
    )
    if os.name == "nt":
        env.update(
            USERPROFILE=home,
            APPDATA=os.path.join(home, "AppData", "Roaming"),
            LOCALAPPDATA=os.path.join(home, "AppData", "Local"),
        )
    for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME",
                "APPDATA", "LOCALAPPDATA"):
        if key in env and env[key].startswith(home):
            os.makedirs(env[key], exist_ok=True)
    return env


def choose_save_format(env):
    """Give the test copy a default save format. Without one Quill stops at a
    question before it opens a window."""
    home, profile = env["HOME"], env["QUILL_PROFILE"]
    if sys.platform == "darwin":
        path = os.path.join(home, "Library", "Preferences", f"{profile} Settings")
    elif os.name == "nt":
        path = os.path.join(env["APPDATA"], profile, "Quill Settings.txt")
    else:
        config = env.get("XDG_CONFIG_HOME") or os.path.join(home, ".config")
        path = os.path.join(config, profile.lower().replace(" ", "-"), "settings")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if not os.path.exists(path):
        with open(path, "w", encoding="utf-8") as f:
            f.write("save_format = qwp\n")


def crash_logs(home):
    """Crash logs anywhere under the scratch HOME, by the name each system
    gives them ("<profile> Crash Log" on the Mac, "Quill Crash Log.txt" on
    Windows, "crash-log" elsewhere)."""
    found = []
    for dirpath, _, files in os.walk(home):
        found += [os.path.join(dirpath, f) for f in files
                  if "Crash Log" in f or f == "crash-log"]
    return found


def png_size(path):
    with open(path, "rb") as f:
        head = f.read(24)
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return struct.unpack(">II", head[16:24])


def write_samples(folder):
    paths = []
    for name, text in SAMPLES.items():
        path = os.path.join(folder, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        paths.append(path)
    path = os.path.join(folder, "sample.docx")
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for part, text in DOCX_PARTS.items():
            z.writestr(part, text)
    paths.append(path)
    return paths


def docx_parts(path):
    """The parts of a .docx the Zotero checks look in, by name."""
    try:
        with zipfile.ZipFile(path) as z:
            names = [n for n in ("word/document.xml", "word/footnotes.xml", "docProps/custom.xml")
                     if n in z.namelist()]
            return {n: z.read(n).decode("utf-8") for n in names}
    except (OSError, zipfile.BadZipFile):
        return {}


def check_zotero(r, run, out):
    """Every Zotero command, against the stand-in, with the document saved
    and opened again between them."""
    zotero = FakeZotero()

    def quill(script, document=None):
        p = run(["--snapshot", os.path.join(out, "zotero.png"), "--script", script]
                + (["--open", document] if document else []),
                {"QUILL_ZOTERO_PORT": str(zotero.port)})
        return p.stderr.strip()

    def at(name):
        return os.path.join(out, name)

    body = "word/document.xml"
    try:
        said = quill("type:Ants build hills|cmd:ZoteroCitation|type:. Bees too|cmd:ZoteroCitation"
                     "|cmd:NewParagraph|cmd:ZoteroBibliography|goto:0,4|cmd:ZoteroCitation"
                     f"|save:{at('cited.docx')}|save:{at('cited.qwp')}")
        parts = docx_parts(at("cited.docx"))
        text = parts.get(body, "")
        r.check("three citations and a bibliography",
                text.count("ADDIN ZOTERO_ITEM") == 3 and text.count("ADDIN ZOTERO_BIBL") == 1, said)
        r.check("numbered in the order cited", "".join(re.findall(r"\[\d\]", text)[:3]) == "[1][2][3]", said)
        r.check("the style is kept in the document",
                "fake-numbers" in parts.get("docProps/custom.xml", ""), said)

        for name in ("cited.docx", "cited.qwp"):
            zotero.log.clear()
            said = quill("cmd:ZoteroRefresh", at(name))
            asked = [a for a, _ in zotero.log]
            shown = [len(v) for a, v in zotero.log if a == "Document.getFields"]
            r.check(f"{name} opens with its citations",
                    shown == [4] and asked.count("Field.setText") == 1, said or str(asked))

        said = quill(f"cmd:ZoteroPreferences|save:{at('notes.docx')}|cmd:ZoteroPreferences"
                     f"|save:{at('back.docx')}|cmd:ZoteroUnlink|save:{at('unlinked.docx')}", at("cited.qwp"))
        notes = docx_parts(at("notes.docx"))
        r.check("a note style moves citations to footnotes",
                notes.get("word/footnotes.xml", "").count("ADDIN ZOTERO_ITEM") == 3
                and "ZOTERO_ITEM" not in notes.get(body, ""), said)
        r.check("and back", docx_parts(at("back.docx")).get(body, "").count("ADDIN ZOTERO_ITEM") == 3, said)
        unlinked = docx_parts(at("unlinked.docx")).get(body, "")
        r.check("unlinking keeps the text", "[3]" in unlinked and "ADDIN ZOTERO" not in unlinked, said)

        zotero.log.clear()
        zotero.tell({"cancel": "1"})
        said = quill(f"type:Text|cmd:ZoteroCitation|save:{at('canceled.docx')}")
        canceled = docx_parts(at("canceled.docx")).get(body, "")
        r.check("Cancel in Zotero adds nothing", "Text" in canceled and "ADDIN" not in canceled
                and "Field.delete" in [a for a, _ in zotero.log], said)
        zotero.tell({"quit": "1"})
        r.check("Zotero quitting partway is reported", "stopped answering" in quill("cmd:ZoteroCitation"))
        r.check("no request Zotero would refuse", not zotero.problems, "; ".join(zotero.problems))
    finally:
        zotero.close()
    r.check("Zotero not running is reported", "could not reach Zotero" in quill("cmd:ZoteroCitation"))


class ClientMessage(ctypes.Structure):
    """Xlib's XClientMessageEvent, padded to the size of an XEvent."""
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                ("display", ctypes.c_void_p), ("window", ctypes.c_ulong),
                ("message_type", ctypes.c_ulong), ("format", ctypes.c_int),
                ("data", ctypes.c_long * 5), ("pad", ctypes.c_long * 24)]


class Desktop:
    """Asks an X11 window whether it is alive, as a desktop does before it
    says a program is not responding (_NET_WM_PING)."""

    CLIENT_MESSAGE = 33
    SUBSTRUCTURE_NOTIFY = 1 << 19

    def __init__(self):
        x = self.x = ctypes.CDLL("libX11.so.6")
        x.XOpenDisplay.restype = ctypes.c_void_p
        x.XDefaultRootWindow.restype = x.XInternAtom.restype = ctypes.c_ulong
        # A window may close while it is looked at, which is not an error.
        self.ignore = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)(lambda *_: 0)
        x.XSetErrorHandler(self.ignore)
        self.display = ctypes.c_void_p(x.XOpenDisplay(None))
        if not self.display:
            raise OSError("cannot open the X display")
        self.root = ctypes.c_ulong(x.XDefaultRootWindow(self.display))
        self.protocols = x.XInternAtom(self.display, b"WM_PROTOCOLS", 0)
        self.ping_atom = x.XInternAtom(self.display, b"_NET_WM_PING", 0)
        x.XSelectInput(self.display, self.root, ctypes.c_long(self.SUBSTRUCTURE_NOTIFY))

    def takes_pings(self, window):
        atoms, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_int()
        if not self.x.XGetWMProtocols(self.display, ctypes.c_ulong(window),
                                      ctypes.byref(atoms), ctypes.byref(count)):
            return False
        found = self.ping_atom in atoms[:count.value]
        self.x.XFree(atoms)
        return found

    def find_window(self, seconds):
        """The top-level window that answers pings, once there is one. Only
        windows straight under the root count (there is no window manager in
        a test display), so not the editor inside Quill's window."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            root, parent = ctypes.c_ulong(), ctypes.c_ulong()
            children, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
            self.x.XQueryTree(self.display, self.root, ctypes.byref(root), ctypes.byref(parent),
                              ctypes.byref(children), ctypes.byref(count))
            windows = children[:count.value]
            if windows:
                self.x.XFree(children)
            found = next((w for w in windows if self.takes_pings(w)), None)
            if found:
                return found
            time.sleep(0.1)
        return None

    def ping(self, window, seconds):
        """How long the window took to answer, or None."""
        event = ClientMessage(type=self.CLIENT_MESSAGE, window=window,
                              message_type=self.protocols, format=32)
        event.data[0], event.data[2] = self.ping_atom, window
        start = time.monotonic()
        self.x.XSendEvent(self.display, ctypes.c_ulong(window), 0, ctypes.c_long(0), ctypes.byref(event))
        self.x.XFlush(self.display)
        got = ClientMessage()
        while time.monotonic() - start < seconds:
            while self.x.XPending(self.display):
                self.x.XNextEvent(self.display, ctypes.byref(got))
                if (got.type == self.CLIENT_MESSAGE and got.message_type == self.protocols
                        and got.data[0] == self.ping_atom and got.data[2] == window):
                    return time.monotonic() - start
            time.sleep(0.01)
        return None


def check_window(r, name, command, env):
    """Open the real window, see that it stays up and, on Linux, that it
    answers the desktop while nothing is touching it."""
    choose_save_format(env)
    proc = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        if sys.platform == "linux":
            desktop = Desktop()
            started = time.monotonic()
            window = desktop.find_window(20)
            r.check(f"{name} appears", window is not None)
            print(f"        after {time.monotonic() - started:.1f} s")
            time.sleep(3)
            if window is not None:
                took = desktop.ping(window, 3)
                r.check(f"{name} answers the desktop", took is not None, "no answer in 3 seconds")
        else:
            time.sleep(4)
        r.check(f"{name} stays up", proc.poll() is None, f"exit {proc.returncode}")
    finally:
        if proc.poll() is None:
            # terminate() is SIGTERM where there are signals and
            # TerminateProcess on Windows, which has no SIGTERM to send.
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--app", help="a Quill .app bundle or the bare quill program")
    ap.add_argument("--launch", action="store_true", help="also open the real window for a few seconds")
    args = ap.parse_args()

    app = os.path.abspath(args.app) if args.app else default_app()
    if not os.path.exists(app):
        sys.exit(f"smoketest: {app} does not exist")
    binary = find_binary(app)
    if not os.access(binary, os.X_OK):
        sys.exit(f"smoketest: cannot run {binary}")
    print(f"Testing {app}")

    container = sandbox_container(app)
    if container:
        # Running it once makes the container.
        subprocess.run([binary, "--version"], capture_output=True, timeout=60)
        if not os.path.isdir(container):
            sys.exit(f"smoketest: the sandboxed app made no container at {container}")
        os.makedirs(os.path.join(container, "tmp"), exist_ok=True)
        print("Sandboxed: the scratch folder is in its container")
    scratch = tempfile.mkdtemp(prefix="quill-smoketest-",
                               dir=os.path.join(container, "tmp") if container else None)
    home = os.path.join(scratch, "home")
    docs = os.path.join(scratch, "docs")
    out = os.path.join(scratch, "out")
    for d in (home, docs, out):
        os.makedirs(d)
    env = scratch_env(home)
    print(f"Scratch HOME: {home}")
    r = Results()

    def run(extra, more_env=None, timeout=60):
        return subprocess.run([binary] + extra, env=env | (more_env or {}), capture_output=True, text=True, timeout=timeout)

    def snapshot(name, extra=()):
        png = os.path.join(out, name + ".png")
        try:
            p = run(["--snapshot", png, "--size", "720x820", "--scale", "1"] + list(extra))
        except subprocess.TimeoutExpired:
            return None, "timed out"
        if p.returncode != 0:
            return None, (p.stderr.strip().splitlines() or [f"exit {p.returncode}"])[-1]
        if not os.path.exists(png) or png_size(png) is None:
            return None, "no valid PNG written"
        return png, ""

    print("Start and version")
    p = run(["--version"])
    shown = p.stdout.strip()
    r.check("--version runs", p.returncode == 0 and shown.startswith("Quill "), shown or p.stderr)
    want = repo_version()
    # A build from another folder may be another version, so only compare
    # when the program sits inside this repository.
    if want and app.startswith(ROOT):
        r.check(f"version is {want}", shown in (f"Quill {want}", f"Quill Debug {want}"), shown)

    print("Drawing")
    blank, why = snapshot("blank")
    r.check("blank page draws", blank is not None, why)
    if blank:
        r.check("page is 720x820", png_size(blank) == (720, 820), str(png_size(blank)))
    typed, why = snapshot("typed", ["--script", "type:" + SAMPLE_TEXT.replace("\n", " ")])
    r.check("typed text draws", typed is not None, why)
    if blank and typed:
        same = open(blank, "rb").read() == open(typed, "rb").read()
        r.check("typed text changes the page", not same)

    print("Opening documents")
    for path in write_samples(docs):
        name = os.path.basename(path)
        png, why = snapshot(name, ["--open", path])
        r.check(f"{name} opens and draws", png is not None, why)
        if blank and png:
            same = open(blank, "rb").read() == open(png, "rb").read()
            r.check(f"{name} shows its text", not same)

    print("Zotero (a stand-in for it)")
    try:
        check_zotero(r, run, out)
    except subprocess.TimeoutExpired:
        r.check("Zotero commands finish", False, "timed out")

    if container:
        print("Sandbox")
        outside = tempfile.mkdtemp(prefix="quill-smoketest-outside-")
        try:
            path = write_samples(outside)[0]
            png, why = snapshot("outside", ["--open", path])
            # The refusal reads "Operation not permitted" or, in macOS's own
            # words, "You do not have permission to open".
            refused = "not permitted" in why or "do not have permission" in why
            r.check("a document outside the container is refused",
                    png is None and refused, why or "it opened")
        finally:
            shutil.rmtree(outside, ignore_errors=True)

    if args.launch:
        print("Real window")
        # The start window goes first, while there is no last session or
        # recovery file to open in its place.
        check_window(r, "start window", [binary], env)
        check_window(r, "document window", [binary, os.path.join(docs, "sample.txt")], env)

    print("Crashes")
    crashes = crash_logs(home)
    r.check("no crash log in the scratch HOME", not crashes, ", ".join(crashes))
    for c in crashes:
        print(open(c, errors="replace").read()[-800:])

    if r.failed:
        print(f"\n{r.failed} check(s) failed. Scratch files kept in {scratch}")
        sys.exit(1)
    shutil.rmtree(scratch, ignore_errors=True)
    print("\nAll checks passed.")


if __name__ == "__main__":
    main()
