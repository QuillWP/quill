#!/usr/bin/env python3
"""Serve the browser version of Quill to try it. This builds nothing: make the
version you want with tools/package.py first (see docs/web.md).

  python3 tools/serve_web.py                 what package.py --web made
  python3 tools/serve_web.py --debug         what --web --debug made
  python3 tools/serve_web.py --dist          what --web --dist made
  python3 tools/serve_web.py --lan           let tablets on the same network open it
"""

import argparse
import functools
import http.server
import sys

import package

PORT = 8017


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".js": "text/javascript",
        ".wasm": "application/wasm",
    }

    def end_headers(self):
        # Always the build just made, never the browser's copy of the last.
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def log_request(self, code="-", size="-"):
        if str(code) not in {"200", "304"}:
            super().log_request(code, size)


def serve(folder, lan, port):
    address = "0.0.0.0" if lan else "127.0.0.1"
    handler = functools.partial(Handler, directory=str(folder))
    with http.server.ThreadingHTTPServer((address, port), handler) as server:
        print(f"Quill is at http://localhost:{port}, from {folder}", flush=True)
        if lan:
            print("Other devices on this network can open it at this computer's address.", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    options.add_argument("--debug", action="store_true", help="the debug build")
    options.add_argument("--dist", action="store_true", help="the package to publish, in dist")
    options.add_argument("--lan", action="store_true", help="listen to the whole network")
    options.add_argument("--port", type=int, default=PORT)
    args = options.parse_args()
    if args.dist:
        folder = package.ROOT / "dist" / package.web_name(args.debug)
    else:
        folder = package.web_folder(package.target_folder(), args.debug)
    if not (folder / "index.html").is_file():
        chosen = "".join(flag for flag, on in ((" --dist", args.dist), (" --debug", args.debug)) if on)
        sys.exit(f"{folder} is not there. Build it with: python3 tools/package.py --web{chosen}")
    serve(folder, args.lan, args.port)


if __name__ == "__main__":
    main()
