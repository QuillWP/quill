#!/usr/bin/env python3
"""A stand-in for Zotero, to test Quill's Zotero commands without it.

    python3 tools/fake_zotero.py --open            # with a test copy of Quill
    python3 tools/fake_zotero.py                   # on its own
    python3 tools/fake_zotero.py tell works=Bee    # while it runs

It listens on 127.0.0.1 as Zotero does, refuses the requests Zotero refuses,
and asks Quill for the same things in the same order as Zotero's own code. It
was written from reading that code, not copied from it, so it shows that
Quill keeps to the protocol as we read it, not that real Zotero is happy.
Quill talks to it when QUILL_ZOTERO_PORT names its port. Everything asked and
answered is printed.

It has no windows. What a person would do in them is decided beforehand: a
citation cites the next work of a small made-up library, and Document
Preferences changes between numbers in brackets and footnotes. `tell` changes
that for the commands that follow (the first three for one command only):

    works=Ant,Cat   cite these (Ant, Bee, Cat, Dog)
    cancel=1        press Cancel in Zotero's window
    quit=1          Zotero quits in the middle of the command
    notes=1         the style Document Preferences changes to (0: numbers)
    wait=20         seconds Zotero's window stays open
    reset=1         forget a command that was never finished

Offscreen: tools/smoketest.py runs whole documents through it, so the
overnight run and the release packages' checks do too.

Driving the real window (a person, or an AI agent with computer use): build
the app with `python3 tools/package.py --debug` and run this with --open. It
starts Quill Debug on a scratch document with its own HOME and profile, and
ends when that Quill quits. On the Mac Quill's messages are sheets, windows
of their own: click their buttons there, not in the document's window. Then:

 1. There is no Zotero tab, and no Zotero in the Insert menu, until Use Zotero
    on the References tab is on. Click at the end of the first line, then
    Citation on the Zotero tab (or Insert > Zotero > Add/Edit Citation).
    "Waiting for Zotero" shows, then [1] is in the text.
 2. The same before it in the line: the new citation is [1], the old one [2].
 3. In the last, empty paragraph, Add/Edit Bibliography lists both works.
 4. `tell wait=20`, Add/Edit Citation, Cancel in Quill's message: the text is
    as it was. The same command again at once says Zotero is still working.
    Once DONE is printed it works again (`tell wait=2`).
 5. `tell cancel=1`, Add/Edit Citation: nothing is added.
    After this and after step 4, Undo and Redo offer no "Zotero Citation"
    for the command that was canceled.
 6. Document Preferences: the citations move to footnotes; again: back.
 7. Edit > Undo after each command takes back all of it, and Redo returns it.
 8. Save, close and open the document, then Refresh: nothing changes.
 9. Unlink Citations asks first, then leaves plain text.
10. `tell quit=1`, Add/Edit Citation: Quill says Zotero stopped answering.
    Turn Use Zotero off: the tab stays while the text has a citation.
To see what Quill says when Zotero is closed, start a test copy with
QUILL_ZOTERO_PORT naming a port nothing listens on. It offers to open Zotero if
Zotero is installed; press Cancel, since Open Zotero opens the real one.
No PROBLEM line may be printed: it means Zotero would have refused Quill.

Needs Python 3.11 or later, standard library only.
"""

import argparse
import html
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = 23120  # Zotero's own is 23119.
LIBRARY = {
    "Ant": ("Ant, A.", "A Book of Ants", "2001"),
    "Bee": ("Bee, B.", "Bees & Hives", "2002"),
    "Cat": ("Cat, C.", "Cats at Home", "2003"),
    "Dog": ("Dog, D.", "Dogs Outdoors", "2004"),
}
ITEM = "ITEM CSL_CITATION "
SAMPLE = "Ants build hills.\nBees build hives.\n\n"


class Refused(Exception):
    """Quill answered with an error."""


class Quit(Exception):
    """Zotero goes away without an answer."""


class FakeZotero:
    """Serves until `close`. `log` holds (request, answer) pairs, and
    `problems` what Zotero would not have accepted."""

    def __init__(self, port=0, wait=0.0, show=lambda text: None):
        self.wait, self.show = wait, show
        self.log, self.problems = [], []
        self.once, self.notes = {}, None
        self.running, self.asked, self.doc = None, None, ""
        self.lock = threading.Lock()
        zotero = self

        class Handler(BaseHTTPRequestHandler):
            # As Zotero answers: HTTP/1.0, no length, closed at the end.
            def do_POST(self):
                zotero.post(self)

            def do_GET(self):
                url = urllib.parse.urlsplit(self.path)
                ok = url.path == "/tell" and zotero.tell(dict(urllib.parse.parse_qsl(url.query)))
                self.send_response(200 if ok else 400)
                self.end_headers()

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()

    def tell(self, choices):
        """What the person does next in Zotero. False if it makes no sense."""
        try:
            for key, value in choices.items():
                if key == "works":
                    works = value.split(",")
                    if not set(works) <= set(LIBRARY):
                        return False
                    self.once["works"] = works
                elif key in ("cancel", "quit"):
                    self.once[key] = bool(int(value))
                elif key == "notes":
                    self.notes = bool(int(value))
                elif key == "wait":
                    self.wait = max(0.0, float(value))
                elif key == "reset":
                    self.running = None
                else:
                    return False
        except ValueError:
            return False
        return True

    # The server

    def problem(self, text):
        self.problems.append(text)
        self.show(f"PROBLEM {text}")

    def read(self, request):
        """The body in a list, since null is an answer too, or None for a
        request Zotero's server refuses."""
        h = request.headers
        host = h.get("Host", "").split(":")[0]
        if host not in ("127.0.0.1", "localhost"):
            self.problem(f"Host is {host!r}")
        elif h.get("Content-Type") != "application/json":
            self.problem(f"Content-Type is {h.get('Content-Type')!r}")
        elif h.get("User-Agent", "").startswith("Mozilla/") or h.get("Origin"):
            self.problem("it looks like a web page's request")
        else:
            try:
                return [json.loads(request.rfile.read(int(h.get("Content-Length", ""))))]
            except ValueError as e:
                self.problem(f"the body cannot be read: {e}")
        return None

    def post(self, request):
        body = self.read(request)
        if body is None:
            return self.refuse(request, 400)
        body = body[0]
        if request.path == "/connector/document/execCommand":
            with self.lock:
                if self.running:
                    self.show(f"COMMAND {body.get('command')}: 503, busy")
                    return self.refuse(request, 503)
                self.doc = body["docId"]
                self.running = running = self.command(body["command"])
            self.show(f"COMMAND {body['command']}")
            answer = None
        elif request.path == "/connector/document/respond" and self.running:
            running, answer = self.running, body
            self.log.append((self.asked, answer))
            self.show(f"  {self.asked} -> {json.dumps(answer)[:160]}")
        else:
            self.problem(f"nothing was waiting for {request.path}")
            return self.refuse(request, 400)
        try:
            if isinstance(answer, dict) and "error" in answer:
                name, args = running.throw(Refused(answer.get("message", "")))
            else:
                name, args = running.send(answer)
        except Quit:
            self.running = None
            self.show("QUIT")
            request.close_connection = True
            return None
        except Exception as e:  # An answer the stand-in cannot use.
            self.running = None
            self.problem(f"after {self.asked}: {type(e).__name__}: {e}")
            return self.refuse(request, 500)
        self.asked = name
        if name == "Document.complete":
            self.running = None
            self.show("DONE")
        if name != "Application.getActiveDocument":
            args = [self.doc, *args]
        request.send_response(200)
        request.send_header("Content-Type", "application/json")
        request.end_headers()
        request.wfile.write(json.dumps({"command": name, "arguments": args}).encode())
        return None

    @staticmethod
    def refuse(request, status):
        request.send_response(status)
        request.end_headers()

    # The commands. Each yields what it asks of Quill and is sent the answer.

    def command(self, name):
        once, self.once = self.once, {}
        try:
            yield from self.carry_out(name, once)
        except Refused as e:
            yield "Document.activate", []
            yield "Document.displayAlert", [str(e), 0, 0]
            yield "Document.activate", []
        yield "Document.complete", []

    def carry_out(self, name, once):
        app = yield "Application.getActiveDocument", []
        if app["documentID"] != self.doc or app["outputFormat"] != "html":
            self.problem(f"getActiveDocument answered {app}")
        data = yield "Document.getDocumentData", []
        notes = "fake-notes" in data
        if not data and self.notes is not None:
            notes = self.notes
        if name == "addEditCitation":
            yield from self.cite(notes, once)
        elif name == "addEditBibliography":
            field, _ = yield from self.field_here(False)
            self.window(once)
            yield "Field.setCode", [field["id"], 'BIBL {"uncited":[]} CSL_BIBLIOGRAPHY']
            yield from self.update(notes)
        elif name == "refresh":
            yield from self.update(notes)
        elif name == "setDocPrefs":
            self.window(once)
            if not once.get("cancel"):
                notes = self.notes if self.notes is not None else not notes
                self.notes = None
                fields = yield "Document.getFields", ["Http"]
                ids = [f["id"] for f in fields if f["code"].startswith(ITEM)]
                yield "Document.convert", [ids, "Http", [int(notes)] * len(ids)]
                yield from self.update(notes)
        elif name == "removeCodes":
            question = "Unlink the citations? They can no longer be updated."
            if (yield "Document.displayAlert", [question, 2, 1]) == 1:
                fields = yield "Document.getFields", ["Http"]
                for field in reversed(fields):
                    yield "Field.removeCode", [field["id"]]
        else:
            self.problem(f"there is no command {name!r}")
        style = "fake-notes" if notes else "fake-numbers"
        yield "Document.setDocumentData", [f'<data data-version="3"><style id="{style}"/></data>']

    def window(self, once):
        """Zotero's window is open."""
        time.sleep(self.wait)
        if once.get("quit"):
            raise Quit

    def field_here(self, notes):
        """The field at the insertion point, or a new one."""
        field = yield "Document.cursorInField", ["Http"]
        if field is not None:
            return field, False
        if (yield "Document.canInsertField", ["Http"]) is not True:
            raise Refused("A citation cannot go here.")
        field = yield "Document.insertField", ["Http", int(notes)]
        yield "Field.setCode", [field["id"], "TEMP"]
        return field, True

    def cite(self, notes, once):
        field, new = yield from self.field_here(notes)
        fields = yield "Document.getFields", ["Http"]
        if field["id"] not in [f["id"] for f in fields]:
            self.problem("the field just inserted is not in getFields")
        self.window(once)
        if once.get("cancel"):
            if new:
                yield "Field.delete", [field["id"]]
            return
        cited = {w for f in fields for w in works_of(f)}
        left = [w for w in LIBRARY if w not in cited] or list(LIBRARY)
        works = once.get("works") or left[:1]
        code = {"citationID": field["id"], "citationItems": [{"id": w} for w in works]}
        yield "Field.setCode", [field["id"], ITEM + json.dumps(code)]
        yield from self.update(notes)

    def update(self, notes):
        """Number the works in the order cited and set what has changed."""
        fields = yield "Document.getFields", ["Http"]
        order = list(dict.fromkeys(w for f in fields for w in works_of(f)))
        for f in fields:
            works = works_of(f)
            if not works:
                continue
            if (f["noteIndex"] > 0) != notes:
                self.problem(f"a citation's noteIndex is {f['noteIndex']} in a "
                             f"{'note' if notes else 'text'} style")
            if notes:
                parts = [LIBRARY[w][:2] for w in works]
                plain = "; ".join(f"{a} {t}" for a, t in parts) + "."
                shown = "; ".join(f"{a} <i>{html.escape(t)}</i>" for a, t in parts) + "."
            else:
                plain = shown = "[" + ", ".join(str(order.index(w) + 1) for w in works) + "]"
            if f["text"] != plain:
                yield "Field.setText", [f["id"], shown, True]
        for f in fields:
            if f["code"].startswith("BIBL"):
                yield "Document.setBibliographyStyle", [-384, 384, 240, 120, [384], 1]
                yield "Field.setText", [f["id"], bibliography(order), True]


def works_of(field):
    if not field["code"].startswith(ITEM):
        return []
    return [i["id"] for i in json.loads(field["code"][len(ITEM):])["citationItems"]]


def bibliography(order):
    entries = ""
    for n, work in enumerate(order, 1):
        author, title, year = LIBRARY[work]
        entries += (f'  <div class="csl-entry">\n    <div class="csl-left-margin">[{n}]</div>'
                    f'<div class="csl-right-inline">{author} <i>{html.escape(title)}</i>, {year}.</div>\n  </div>\n')
    return f'<div class="csl-bib-body">\n{entries}</div>'


def open_quill(app, zotero):
    """Run a test copy of Quill on a scratch document until it quits."""
    import smoketest

    scratch = tempfile.mkdtemp(prefix="quill-zotero-")
    try:
        document = os.path.join(scratch, "zotero-test.txt")
        with open(document, "w", encoding="utf-8") as f:
            f.write(SAMPLE)
        home = os.path.join(scratch, "home")
        os.makedirs(home)
        env = smoketest.scratch_env(home)
        env.update(QUILL_PROFILE="Quill Zotero Test", QUILL_ZOTERO_PORT=str(zotero.port))
        smoketest.choose_save_format(env)
        quill = subprocess.Popen([smoketest.find_binary(app), document], env=env)
        print(f"Quill is running, process {quill.pid}, on {document}", flush=True)
        try:
            quill.wait()
        except KeyboardInterrupt:
            quill.terminate()
            quill.wait()
        crashes = smoketest.crash_logs(home)
        for path in crashes:
            print(open(path, errors="replace").read()[-2000:])
        return not crashes
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description="A stand-in for Zotero. See the top of this file.")
    ap.add_argument("tell", nargs="*", help="tell KEY=VALUE ...: what to do next, to one already running")
    ap.add_argument("--port", type=int, default=PORT)
    ap.add_argument("--wait", type=float, default=2, help="seconds its window stays open (2)")
    ap.add_argument("--open", nargs="?", const="", metavar="APP",
                    help="also start a test copy of Quill (target/debug/Quill Debug.app)")
    args = ap.parse_args()
    if args.tell:
        pairs = [a.partition("=") for a in args.tell[1:]]
        if args.tell[0] != "tell" or not pairs or not all(eq for _, eq, _ in pairs):
            ap.error("say tell KEY=VALUE ...")
        query = urllib.parse.urlencode({k: v for k, _, v in pairs})
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{args.port}/tell?{query}", timeout=5)
        except OSError as e:
            sys.exit(f"fake_zotero: {'it does not know that' if hasattr(e, 'code') else 'it is not running'}: {e}")
        return
    try:
        zotero = FakeZotero(args.port, args.wait, lambda text: print(text, flush=True))
    except OSError as e:
        sys.exit(f"fake_zotero: cannot listen on port {args.port}: {e}")
    print(f"Listening. Start Quill with QUILL_ZOTERO_PORT={zotero.port}", flush=True)
    ok = True
    try:
        if args.open is None:
            threading.Event().wait()
        root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        ok = open_quill(args.open or os.path.join(root, "target/debug/Quill Debug.app"), zotero)
    except KeyboardInterrupt:
        pass
    zotero.close()
    sys.exit(0 if ok and not zotero.problems else 1)


if __name__ == "__main__":
    main()
