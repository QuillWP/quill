#!/usr/bin/env python3
"""Turn Tabler Icons (MIT, https://tabler.io/icons) into Quill icon specs.

Reads the outline SVGs of the icons named in NAMES from a folder of
`icons/outline/*.svg` files (the @tabler/icons npm package, version
VERSION) and writes crates/quill-app/src/ribbon_icons.rs.

Each icon becomes one `path` line per SVG path in the icon format of
crates/quill-base/src/icon.rs, on Tabler's 24 x 24 grid. Only the path
commands the icons use are accepted; anything else stops the script so a
new icon cannot be misdrawn silently.

    python3 tools/tabler_icons.py <folder with the outline SVGs>
"""

import pathlib
import re
import sys
import xml.etree.ElementTree as ET

VERSION = "3.19.0"
ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "quill-app" / "src" / "ribbon_icons.rs"

# Quill's name for the icon, then Tabler's file name.
NAMES = [
    ("paste", "clipboard"), ("cut", "cut"), ("copy", "copy"),
    ("painter", "paint"), ("bold", "bold"), ("italic", "italic"),
    ("underline", "underline"), ("strikethrough", "strikethrough"),
    ("subscript", "subscript"), ("superscript", "superscript"),
    ("highlight", "highlight"), ("bullets", "list"),
    ("numbering", "list-numbers"), ("outdent", "indent-decrease"),
    ("indent", "indent-increase"), ("line-spacing", "line-height"),
    ("align-left", "align-left"), ("align-center", "align-center"),
    ("align-right", "align-right"), ("align-justify", "align-justified"),
    ("find", "search"), ("replace", "replace"), ("grep", "regex"),
    ("page-break", "page-break"), ("section-break", "section"),
    ("table", "table"), ("picture", "photo"), ("shape", "shape"),
    ("chart", "chart-bar"), ("link", "link"), ("bookmark", "bookmark"),
    ("cross-reference", "arrow-forward-up"), ("footnote", "asterisk"),
    ("endnote", "notes"), ("page-number", "hash"), ("symbol", "omega"),
    ("date", "calendar"), ("margins", "ruler-2"), ("size", "file-text"),
    ("orientation", "rotate"), ("columns", "columns"),
    ("hyphenation", "minus"), ("line-numbers", "separator"),
    ("facing-pages", "book-2"), ("gutter", "arrows-horizontal"),
    ("mirror-margins", "layout-sidebar"), ("space-before", "arrow-bar-up"),
    ("space-after", "arrow-bar-down"), ("spelling", "abc"),
    ("thesaurus", "book"),
    ("track-changes", "git-pull-request"), ("show-markup", "eye"),
    ("hidden-text", "eye-off"), ("accept", "check"), ("reject", "x"),
    ("next-change", "arrow-down"), ("new-note", "message-plus"),
    ("ink", "pencil"), ("read-aloud", "volume"), ("dictate", "microphone"),
    ("citation", "quote"), ("sources", "users"), ("citation-style", "palette"),
    ("bibliography", "books"), ("update", "refresh"),
    ("contents", "list-details"), ("add", "plus"), ("index-mark", "tag"),
    ("index-build", "list-search"), ("page-layout", "layout-board"),
    ("marks", "pilcrow"), ("zoom", "zoom-in"), ("whole-page", "square"),
    ("split", "layout-columns"), ("new-window", "app-window"),
    ("focus", "focus-2"), ("wrap-text", "layers-subtract"),
    ("forward", "arrow-bar-to-up"), ("backward", "arrow-bar-to-down"),
    ("crop", "crop"), ("rotate", "rotate-clockwise"),
    ("reset-size", "arrows-maximize"), ("alt-text", "text-caption"),
    ("new", "file"), ("open", "folder-open"), ("save", "device-floppy"),
    ("print", "printer"), ("undo", "arrow-back-up"), ("redo", "arrow-forward-up"),
    ("font", "typography"), ("case", "letter-case"),
    ("clear-formatting", "clear-formatting"), ("larger", "text-increase"),
    ("smaller", "text-decrease"), ("collapse", "chevron-up"),
    ("expand", "chevron-down"), ("outline-view", "list-tree"),
    ("frame", "frame"), ("zoom-out", "zoom-out"), ("zoom-reset", "zoom-scan"),
    ("borders", "border-all"), ("document", "file-settings"),
    ("previous-change", "arrow-up"), ("reply", "message-reply"),
    ("review", "list-check"), ("paste-text", "clipboard-text"),
    ("column-break", "columns-off"),
    ("header", "layout-navbar"), ("footer", "layout-bottombar"),
    ("update-bibliography", "refresh-dot"),
]

TOKEN = re.compile(r"[MmLlHhVvCcAaZz]|-?(?:\d+\.?\d*|\.\d+)")
ARGS = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "A": 7, "Z": 0}


def tokens(d: str) -> list[str]:
    """Path data as separate commands and numbers, arc flags unglued."""
    out, i, cmd, n = [], 0, "", 0
    while i < len(d):
        if d[i] in " ,\n\t":
            i += 1
            continue
        flag = cmd.upper() == "A" and n % 7 in (3, 4)
        m = re.compile(r"[01]").match(d, i) if flag else TOKEN.match(d, i)
        if not m:
            raise SystemExit(f"cannot read path data at {d[i:i+12]!r}")
        text = m.group()
        i = m.end()
        if text.isalpha():
            if text.upper() not in ARGS:
                raise SystemExit(f"unsupported path command {text}")
            cmd, n = text, 0
        else:
            n += 1
        out.append(text)
    return out

# Icons written out by hand in the same spec form, from Tabler's published
# geometry, for when the SVG folder lacks them (the clock and the pair of
# pages) or, for `unlink`, the link crossed out. They are appended after the ones read from SVG files.
EXTRA = [
    ("clock", """ring k/1.5 11.5 11.5 9 9
path k/1.5 M 12 7 v 5 l 3 3"""),
    ("pages", """path k/1.5 M 15 3 v 4 a 1 1 0 0 0 1 1 h 4
path k/1.5 M 18 17 h -7 a 2 2 0 0 1 -2 -2 v -10 a 2 2 0 0 1 2 -2 h 4 l 5 5 v 7 a 2 2 0 0 1 -2 2 z
path k/1.5 M 16 17 v 2 a 2 2 0 0 1 -2 2 h -7 a 2 2 0 0 1 -2 -2 v -10 a 2 2 0 0 1 2 -2 h 2"""),
    ("stylesheets", """path k/1.5 M 4 4 m 0 2 a 2 2 0 0 1 2 -2 h 12 a 2 2 0 0 1 2 2 v 12 a 2 2 0 0 1 -2 2 h -12 a 2 2 0 0 1 -2 -2 z
path k/1.5 M 15 4 l 0 16"""),
    ("unlink", """path k/1.5 M 9 15 l 6 -6
path k/1.5 M 11 6 l .463 -.536 a 5 5 0 0 1 7.071 7.072 l -.534 .464
path k/1.5 M 13 18 l -.397 .534 a 5.068 5.068 0 0 1 -7.127 0 a 4.972 4.972 0 0 1 0 -7.071 l .524 -.463
path k/1.5 M 3 3 l 18 18"""),
]


def number(text: str) -> str:
    return text if text.count(".") == 0 else text.rstrip("0").rstrip(".") or "0"


def spec(svg: pathlib.Path) -> str:
    lines = []
    for el in ET.parse(svg).getroot():
        tag = el.tag.split("}")[1]
        if tag == "path" and el.get("stroke") != "none":
            lines.append("path k/1.5 " + " ".join(number(t) for t in tokens(el.get("d", ""))))
        elif tag == "path":
            continue
        elif tag == "circle":
            cx, cy, r = (number(el.get(k, "0")) for k in ("cx", "cy", "r"))
            # `ring` centers on grid squares, Tabler's coordinates are edges.
            lines.append(f"ring k/1.5 {float(cx) - 0.5:g} {float(cy) - 0.5:g} {r} {r}")
        else:
            raise SystemExit(f"{svg.name}: unsupported element <{tag}>")
    return "\n".join(lines)


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    src = pathlib.Path(sys.argv[1])
    rows = []
    for name, file in NAMES:
        body = spec(src / f"{file}.svg")
        rows.append(f'    ("{name}", "\\\n{body}\n"),')
    for name, body in EXTRA:
        rows.append(f'    ("{name}", "\\\n{body}\n"),')
    OUT.write_text(
        f"""//! Ribbon icons from Tabler Icons {VERSION} (MIT, see
//! data/licenses/Tabler_Icons_license.txt), on Tabler's 24 x 24 grid.
//!
//! Generated by tools/tabler_icons.py: change the script and run it again
//! instead of editing this file.

/// Every icon as an icon spec (see `icon`), by Quill's name for it.
pub const ICONS: &[(&str, &str)] = &[
{chr(10).join(rows)}
];

/// The spec of a named icon.
pub fn spec(name: &str) -> Option<&'static str> {{
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}}
""",
        encoding="utf-8",
    )
    print(f"wrote {OUT} ({len(rows)} icons)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
