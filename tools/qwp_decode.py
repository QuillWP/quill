#!/usr/bin/env python3
"""Dump every field of a Quill .qwp or .qwt file (format 1.19).

Standard library only. The tag tables below are the ones in
docs/qwp-format-spec.md.

    python3 tools/qwp_decode.py file.qwp              dump every field
    python3 tools/qwp_decode.py --text file.qwp       only the text of each story
    python3 tools/qwp_decode.py --salvage file.qwp    keep going past damage

Exit status: 0 when everything decoded and every tag is known, 1 when
something is unknown or damaged, 2 when nothing could be read.
"""

import argparse
import io
import re
import struct
import sys
import zipfile
import zlib

MAGIC = b"QUILLDOC"
MIMETYPE = b"application/x-quillwp"
MAJOR, MINOR = 1, 19
MAX_ENTRY_BYTES = 512 * 1024 * 1024

# ----- enums: value -> name -----

UNDERLINE = {0: "none", 1: "single", 2: "word", 3: "double", 4: "dotted"}
SCRIPT = {0: "none", 1: "superscript", 2: "subscript"}
ALIGN = {0: "left", 1: "center", 2: "right", 3: "justify"}
MARK = {0: "paragraph", 1: "cell end", 2: "row end", 3: "section break"}
LINE_KIND = {0: "auto", 1: "at least", 2: "exactly", 3: "multiple"}
TAB_ALIGN = {0: "left", 1: "center", 2: "right", 3: "decimal", 4: "bar"}
TAB_LEADER = {0: "none", 1: "dots", 2: "dashes", 3: "underline", 4: "char"}
BORDER_STYLE = {0: "none", 1: "dotted", 2: "hairline", 3: "single",
                4: "thick", 5: "double", 6: "dashed",
                7: "thinThickSmallGap", 8: "thickThinSmallGap",
                9: "thinThickThinSmallGap", 10: "thinThickMediumGap",
                11: "thickThinMediumGap", 12: "thinThickThinMediumGap",
                13: "thinThickLargeGap", 14: "thickThinLargeGap",
                15: "thinThickThinLargeGap"}
FRAME_H = {0: "left", 1: "center", 2: "right", 3: "inside", 4: "outside",
           5: "at"}
FRAME_V = {0: "in line", 1: "top", 2: "center", 3: "bottom", 4: "at"}
FRAME_REL = {0: "column", 1: "margin", 2: "page"}
VALIGN = {0: "top", 1: "center", 2: "bottom"}
VMERGE = {0: "none", 1: "restart", 2: "continue"}
ROW_HEIGHT = {0: "auto", 1: "at least", 2: "exactly"}
SECTION_START = {0: "no break", 1: "new column", 2: "new page",
                 3: "even page", 4: "odd page"}
PAGE_NUMBERS = {0: "arabic", 1: "upper roman", 2: "lower roman",
                3: "upper letter", 4: "lower letter"}
LINE_NUMBERS = {0: "off", 1: "by page", 2: "by section", 3: "continuous"}
BORDER_DISPLAY = {0: "all pages", 1: "first page", 2: "all but first"}
FOOTNOTE_POS = {0: "bottom of page", 1: "beneath text", 2: "end of section",
                3: "end of document"}
VIEW = {0: "normal", 1: "outline", 2: "page layout"}
BIB_STYLE = {0: "APA 7", 1: "MLA 9", 2: "Chicago author-date", 3: "IEEE"}
LIST_KIND = {0: "single level", 1: "hybrid multilevel", 2: "multilevel"}
LEVEL_ALIGN = {0: "start", 1: "center", 2: "end"}
LEVEL_SUFFIX = {0: "tab", 1: "space", 2: "nothing"}
KEPT_KIND = {0: "shape", 1: "chart", 2: "smartart", 3: "picture"}
IMAGE_FORMAT = {0: "png", 1: "jpeg"}
SOURCE_KIND = {0: "book", 1: "journal article", 2: "book chapter",
               3: "conference paper", 4: "report", 5: "website", 6: "misc"}

# ----- structures: tag -> (name, type) -----
# A type is "uint", "int", "bool", "text", "color", the name of another
# structure, or an enum dictionary.

SCHEMA = {
    "Document": {
        1: ("font", "text"), 2: ("style", "Style"),
        3: ("document_props", "DocumentProps"), 4: ("last_section", "Section"),
        5: ("summary", "Summary"), 6: ("main_story", "Story"),
        7: ("footnote_story", "Story"), 8: ("comment_story", "Story"),
        9: ("header_footer", "HeaderSlot"), 10: ("picture", "Picture"),
        11: ("note_mark", "NoteMark"), 12: ("comment_info", "CommentInfo"),
        13: ("character_style", "CharacterStyle"),
        14: ("list_definition", "ListDefinition"), 15: ("list", "List"),
        16: ("source", "Source"), 17: ("citation", "Citation"),
        18: ("font_alternate", "FontAlternate"),
        19: ("zotero_code", "ZoteroCode"),
        20: ("word_settings", "WordSettings"), 21: ("control", "Control"),
        22: ("bookmark", "Bookmark"),
    },
    "Control": {
        1: ("number", "uint"), 2: ("word_id", "int"), 3: ("name", "text"),
        4: ("tag", "text"), 5: ("lock", "uint"), 6: ("look", "CharProps"),
    },
    "ControlRange": {1: ("control", "uint"), 2: ("start", "uint"),
                     3: ("end", "uint")},
    "Bookmark": {
        1: ("number", "uint"), 2: ("part", "text"), 3: ("word_id", "text"),
        4: ("name", "text"), 5: ("owner", "uint"), 6: ("note", "text"),
    },
    "BookmarkEdge": {1: ("bookmark", "uint"), 2: ("at", "uint"),
                     3: ("ends", "bool")},
    "WordSettings": {1: ("number", "uint"), 2: ("setting", "WordSetting")},
    "WordSetting": {1: ("name", "text"), 2: ("value", "text")},
    "ZoteroCode": {1: ("number", "uint"), 2: ("code", "text")},
    "FontAlternate": {1: ("name", "text"), 2: ("alternate", "text")},
    "Story": {1: ("paragraph", "Paragraph")},
    "HeaderSlot": {1: ("slot", "uint"), 2: ("story", "Story")},
    "Paragraph": {
        1: ("text", "text"), 2: ("run", "Run"), 3: ("pap", "ParaProps"),
        4: ("mark", MARK), 5: ("mark_chp", "CharProps"), 6: ("row", "Row"),
        7: ("section", "Section"), 8: ("bibliography_entry", "bool"),
        9: ("control_range", "ControlRange"),
        10: ("bookmark_edge", "BookmarkEdge"),
    },
    "Run": {1: ("length", "uint"), 2: ("chp", "CharProps")},
    "CharProps": {
        1: ("font", "uint"), 2: ("size_half_points", "uint"),
        3: ("bold", "bool"), 4: ("italic", "bool"),
        5: ("underline", UNDERLINE), 6: ("strike", "bool"),
        9: ("small_caps", "bool"), 10: ("all_caps", "bool"),
        11: ("hidden", "bool"), 12: ("color", "color"),
        13: ("position", "int"), 14: ("spacing", "int"),
        15: ("object_id", "uint"), 16: ("link", "Link"),
        17: ("revision", "Revision"), 18: ("comment_id", "uint"),
        19: ("character_style", "uint"), 20: ("direct_format", "uint"),
        21: ("script", SCRIPT), 22: ("field_marker", "bool"),
        23: ("zotero", "uint"), 24: ("highlight", "color"),
        25: ("word", "uint"),
    },
    "Link": {1: ("url", "text"), 2: ("new_window", "bool"),
             3: ("hover_color", "color"), 4: ("visited_color", "color")},
    "Revision": {1: ("inserted", "Stamp"), 2: ("deleted", "Stamp"),
                 3: ("formatted_by", "Stamp"), 4: ("old_chp", "CharProps")},
    "Stamp": {1: ("author", "text"), 2: ("date", "text")},
    "ParaProps": {
        1: ("style", "uint"), 2: ("align", ALIGN), 3: ("left", "int"),
        4: ("right", "int"), 5: ("first_line", "int"), 6: ("before", "int"),
        7: ("after", "int"), 8: ("line_spacing", "LineSpacing"),
        9: ("tab", "TabStop"), 10: ("page_break_before", "bool"),
        11: ("keep_with_next", "bool"), 12: ("keep_together", "bool"),
        13: ("suppress_line_numbers", "bool"), 14: ("borders", "Borders"),
        16: ("in_table", "bool"), 17: ("frame", "Frame"),
        18: ("table_nest", "uint"), 19: ("shading_color", "color"),
        20: ("widow_control_off", "bool"), 21: ("list_back_style", "uint"),
        22: ("list_ref", "ListRef"), 23: ("before_is_auto", "bool"),
        24: ("after_is_auto", "bool"), 25: ("contextual_spacing", "bool"),
        26: ("word", "uint"),
    },
    "LineSpacing": {1: ("kind", LINE_KIND), 2: ("value", "int")},
    "TabStop": {1: ("position", "int"), 2: ("align", TAB_ALIGN),
                3: ("leader", TAB_LEADER), 4: ("on", "uint"),
                5: ("fill", "uint")},
    "ListRef": {1: ("list", "uint"), 2: ("level", "uint")},
    "Borders": {
        1: ("top", "BorderLine"), 2: ("bottom", "BorderLine"),
        3: ("left", "BorderLine"), 4: ("right", "BorderLine"),
        5: ("between", "BorderLine"), 6: ("shadow", "bool"),
    },
    "BorderLine": {1: ("style", BORDER_STYLE), 2: ("space", "int"),
                   3: ("color", "color"), 4: ("width_eighths", "uint")},
    "Frame": {
        1: ("h", "FrameH"), 2: ("h_relative_to", FRAME_REL),
        3: ("v", "FrameV"), 4: ("v_relative_to", FRAME_REL),
        5: ("width", "int"), 6: ("from_text", "int"),
        7: ("drop_cap_lines", "uint"), 8: ("drop_cap_in_margin", "bool"),
        9: ("overlay", "bool"), 10: ("avoid_body", "bool"),
    },
    "FrameH": {1: ("kind", FRAME_H), 2: ("offset", "int")},
    "FrameV": {1: ("kind", FRAME_V), 2: ("offset", "int")},
    "Row": {
        1: ("cell", "Cell"), 2: ("column_gap", "int"), 3: ("indent", "int"),
        4: ("height", "RowHeight"), 5: ("align", ALIGN),
        6: ("pad_top", "int"), 7: ("pad_bottom", "int"),
        8: ("space_before", "int"), 9: ("space_after", "int"),
        10: ("repeat_header", "bool"), 11: ("keep_whole", "bool"),
        12: ("alt_title", "text"), 13: ("alt_description", "text"),
        14: ("float", "TableFloat"), 15: ("cell_spacing", "int"),
        16: ("outline", "Borders"), 17: ("word", "uint"),
        18: ("table_word", "uint"),
    },
    "RowHeight": {1: ("kind", ROW_HEIGHT), 2: ("value", "int")},
    "Cell": {
        1: ("width", "int"), 2: ("borders", "Borders"),
        4: ("valign", VALIGN), 5: ("shading_color", "color"),
        6: ("vmerge", VMERGE), 7: ("pad_left", "int"), 8: ("pad_top", "int"),
        9: ("pad_right", "int"), 10: ("pad_bottom", "int"),
        11: ("diagonal_down", "BorderLine"),
        12: ("diagonal_up", "BorderLine"), 13: ("hide_mark", "bool"),
        14: ("word", "uint"),
    },
    "TableFloat": {
        1: ("h", "FrameH"), 2: ("h_relative_to", FRAME_REL),
        3: ("v", "FrameV"), 4: ("v_relative_to", FRAME_REL),
        11: ("from_text_left", "int"), 12: ("from_text_top", "int"),
        13: ("from_text_right", "int"), 14: ("from_text_bottom", "int"),
    },
    "Section": {
        1: ("start", SECTION_START), 2: ("columns", "uint"),
        3: ("column_spacing", "int"), 4: ("header_from_top", "int"),
        5: ("footer_from_bottom", "int"),
        6: ("different_first_page", "bool"),
        7: ("page_number_format", PAGE_NUMBERS),
        8: ("restart_page_numbers", "bool"),
        9: ("margin_page_numbers", "bool"),
        10: ("page_number_from_top", "int"),
        11: ("page_number_from_right", "int"),
        13: ("line_numbers", LINE_NUMBERS), 14: ("line_count_by", "uint"),
        15: ("line_number_from_text", "int"),
        16: ("headers", "SectionHeaders"), 17: ("margins", "Margins"),
        18: ("page_number_start", "uint"),
        19: ("page_borders", "PageBorders"), 20: ("word", "uint"),
    },
    "SectionHeaders": {1: ("header_footer", "HeaderSlot")},
    "Margins": {1: ("left", "int"), 2: ("right", "int"), 3: ("top", "int"),
                4: ("bottom", "int"), 5: ("gutter", "int")},
    "PageBorders": {
        1: ("top", "PageBorderLine"), 2: ("left", "PageBorderLine"),
        3: ("bottom", "PageBorderLine"), 4: ("right", "PageBorderLine"),
        5: ("display", BORDER_DISPLAY), 6: ("from_page_edge", "bool"),
        7: ("behind_text", "bool"),
    },
    "PageBorderLine": {1: ("style", "text"), 2: ("color", "color"),
                       3: ("size", "uint"), 4: ("space", "uint"),
                       5: ("shadow", "bool")},
    "DocumentProps": {
        1: ("page_width", "int"), 2: ("page_height", "int"),
        3: ("margin_left", "int"), 4: ("margin_right", "int"),
        5: ("margin_top", "int"), 6: ("margin_bottom", "int"),
        7: ("top_exact", "bool"), 8: ("bottom_exact", "bool"),
        9: ("gutter", "int"), 10: ("mirror_margins", "bool"),
        11: ("default_tab", "int"), 14: ("even_odd_headers", "bool"),
        15: ("footnote_position", FOOTNOTE_POS),
        16: ("footnote_restart_each_page", "bool"),
        17: ("footnote_start", "uint"), 18: ("track_changes", "bool"),
        19: ("live_toc", "Toc"), 20: ("saved_view", VIEW),
        22: ("citation_style", BIB_STYLE),
        23: ("bibliography", "Bibliography"), 24: ("template", "bool"),
        25: ("window", "Window"), 26: ("zotero_data", "text"),
        27: ("word_mode", "uint"), 28: ("word", "uint"),
    },
    "Toc": {1: ("from_headings", "bool"), 2: ("page_numbers", "bool"),
            3: ("from_level", "uint"), 4: ("to_level", "uint"),
            5: ("from_entries", "bool")},
    "Bibliography": {1: ("title", "text"), 2: ("cited_only", "bool")},
    "Window": {1: ("left", "int"), 2: ("top", "int"), 3: ("width", "uint"),
               4: ("height", "uint"), 5: ("zoom", "uint")},
    "Summary": {1: ("title", "text"), 2: ("subject", "text"),
                3: ("author", "text"), 4: ("version", "text"),
                5: ("keywords", "text")},
    "Style": {
        1: ("name", "text"), 2: ("based_on", "uint"), 3: ("next", "uint"),
        4: ("pap", "ParaProps"), 5: ("chp", "CharProps"),
        6: ("builtin", "bool"), 7: ("linked_character_style", "uint"),
        8: ("own_chp", "CharProps"), 9: ("word", "uint"),
    },
    "CharacterStyle": {1: ("name", "text"), 2: ("mask", "uint"),
                       3: ("chp", "CharProps"), 4: ("word", "uint")},
    "ListDefinition": {
        1: ("name", "text"), 2: ("kind", LIST_KIND), 3: ("nsid", "uint"),
        4: ("template", "uint"), 5: ("style_link", "text"),
        6: ("num_style_link", "text"), 7: ("level", "ListLevel"),
    },
    "ListLevel": {
        1: ("start", "int"), 2: ("format", "text"),
        3: ("custom_format", "text"), 4: ("level_text", "text"),
        5: ("restart", "uint"), 6: ("legal", "bool"),
        7: ("align", LEVEL_ALIGN), 8: ("suffix", LEVEL_SUFFIX),
        9: ("left", "int"), 10: ("hanging", "int"), 11: ("tab", "int"),
        12: ("paragraph_style", "uint"), 13: ("chp_mask", "uint"),
        14: ("chp", "CharProps"),
    },
    "List": {1: ("definition", "uint"), 2: ("override", "LevelOverride")},
    "LevelOverride": {1: ("level", "uint"), 2: ("start", "int"),
                      3: ("replacement", "ListLevel")},
    "Picture": {
        1: ("format", IMAGE_FORMAT), 2: ("pixel_width", "uint"),
        3: ("pixel_height", "uint"), 4: ("natural_width", "int"),
        5: ("natural_height", "int"), 6: ("shown_width", "int"),
        7: ("shown_height", "int"), 8: ("crop_left", "int"),
        9: ("crop_top", "int"), 10: ("crop_right", "int"),
        11: ("crop_bottom", "int"), 12: ("file", "text"),
        13: ("preview_file", "text"), 14: ("preview_pixel_width", "uint"),
        15: ("preview_pixel_height", "uint"), 16: ("description", "text"),
        17: ("caption", "text"), 18: ("link", "text"),
        19: ("decorative", "bool"), 20: ("kept", "KeptObject"),
    },
    "KeptObject": {
        1: ("kind", KEPT_KIND), 2: ("xml", "text"), 3: ("link", "KeptLink"),
        4: ("file", "KeptFile"), 5: ("floating", "bool"),
        6: ("likeness", "bool"),
    },
    "KeptFile": {1: ("file", "text"), 2: ("content_type", "text"),
                 3: ("link", "KeptLink")},
    "KeptLink": {1: ("id", "text"), 2: ("type", "text"),
                 3: ("outside", "text"), 4: ("file_number", "uint")},
    "NoteMark": {1: ("note_id", "uint"), 2: ("mark", "text")},
    "CommentInfo": {
        1: ("comment_id", "uint"), 2: ("initials", "text"),
        3: ("author", "text"), 4: ("date", "text"),
        5: ("parent_id", "uint"), 6: ("resolved", "bool"),
    },
    "Source": {
        1: ("tag", "text"), 2: ("kind", SOURCE_KIND), 3: ("author", "Name"),
        4: ("editor", "Name"), 10: ("title", "text"),
        11: ("container", "text"), 12: ("year", "text"),
        13: ("month", "text"), 14: ("day", "text"), 15: ("volume", "text"),
        16: ("issue", "text"), 17: ("pages", "text"),
        18: ("edition", "text"), 19: ("publisher", "text"),
        20: ("city", "text"), 21: ("url", "text"), 22: ("doi", "text"),
        23: ("accessed", "text"),
    },
    "Name": {1: ("organization", "bool"), 2: ("last_or_org", "text"),
             3: ("first", "text"), 4: ("middle", "text")},
    "Citation": {1: ("citation_id", "uint"), 2: ("entry", "CitationEntry")},
    "CitationEntry": {
        1: ("source_tag", "text"), 2: ("prefix", "text"),
        3: ("suffix", "text"), 4: ("pages", "text"),
        5: ("suppress_bits", "uint"),
    },
}


class Damaged(Exception):
    pass


# ----- field encoding -----

def unleb(b, at):
    """An unsigned LEB128 number at b[at:], and where it ends."""
    value = 0
    for shift in range(0, 64, 7):
        if at >= len(b):
            raise Damaged("number runs off the end")
        byte = b[at]
        at += 1
        value |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return value & 0xFFFFFFFFFFFFFFFF, at
    raise Damaged("number is longer than 10 bytes")


def fields(b, problems=None, where=""):
    """The (tag, body) pairs of a value.

    With a `problems` list, damage is noted there and whatever can still be
    read is returned. Without one it raises Damaged.
    """
    out, at = [], 0
    while at < len(b):
        start = at
        try:
            tag, at = unleb(b, at)
            length, at = unleb(b, at)
        except Damaged as e:
            if problems is None:
                raise
            problems.append(f"{where}: {e} at byte {start}")
            break
        if at + length > len(b):
            if problems is None:
                raise Damaged(f"field {tag} is cut off")
            problems.append(f"{where}: field {tag} wants {length} bytes, "
                            f"{len(b) - at} are left")
            out.append((tag, b[at:]))
            break
        out.append((tag, b[at:at + length]))
        at += length
    return out


def zigzag(v):
    return (v >> 1) ^ -(v & 1)


class Node:
    """One decoded structure: a list of (tag, name, type, value)."""

    def __init__(self, struct_name):
        self.struct = struct_name
        self.items = []

    def all(self, name):
        return [v for _, n, _, v in self.items if n == name]

    def get(self, name, default=None):
        """The last value of a field, which is the one Quill keeps."""
        found = self.all(name)
        return found[-1] if found else default


class Decoder:
    def __init__(self, salvage=False):
        self.salvage = salvage
        self.problems = []
        self.unknown = []

    def decode(self, struct_name, b, path, depth=0):
        node = Node(struct_name)
        table = SCHEMA[struct_name]
        problems = self.problems if self.salvage else None
        for tag, body in fields(b, problems, path):
            if tag not in table:
                self.unknown.append((struct_name, tag, path))
                node.items.append((tag, "UNKNOWN", "raw", body))
                continue
            name, kind = table[tag]
            here = f"{path}.{name}[{len(node.all(name))}]"
            try:
                value = self.value(kind, body, here, depth)
            except Damaged as e:
                if not self.salvage:
                    raise Damaged(f"{here}: {e}") from None
                self.problems.append(f"{here}: {e}")
                continue
            node.items.append((tag, name, kind, value))
        return node

    def value(self, kind, body, path, depth):
        if isinstance(kind, dict) or kind in ("uint", "bool", "color", "int"):
            v, _ = unleb(body, 0)
            if kind == "int":
                return zigzag(v)
            if kind == "bool":
                return v != 0
            return v
        if kind == "text":
            return body.decode("utf-8", errors="replace")
        # A nested structure. Stories can nest through section headers.
        if kind == "Story":
            depth += 1
            if depth > 8:
                raise Damaged("stories nested more than 8 deep")
        return self.decode(kind, body, path, depth)


# ----- the ZIP container -----

def scan_local_headers(data):
    """Entries found by their local headers, for a broken ZIP directory."""
    entries, at = {}, 0
    while True:
        at = data.find(b"PK\x03\x04", at)
        if at < 0 or at + 30 > len(data):
            return entries
        (_, flags, method, _, _, crc, csize, usize, nlen, xlen) = \
            struct.unpack_from("<HHHHHIIIHH", data, at + 4)
        name = data[at + 30:at + 30 + nlen].decode("utf-8", errors="replace")
        start = at + 30 + nlen + xlen
        if method == 8:
            # Deflate marks its own end, so the sizes are not needed.
            stream = zlib.decompressobj(-15)
            try:
                body = stream.decompress(data[start:], MAX_ENTRY_BYTES)
                complete = stream.eof
            except zlib.error:
                body, complete = inflate_prefix(data[start:]), False
        else:
            if flags & 8 or csize == 0:
                end = data.find(b"PK", start)
                csize = (end if end >= 0 else len(data)) - start
            body = data[start:start + csize]
            complete = len(body) == csize
        good = complete and zlib.crc32(body) == crc and len(body) == usize
        entries.setdefault(name.lower(), (name, body, good))
        at += 4


def inflate_prefix(raw):
    """As much of a damaged deflate stream as comes out before the error."""
    stream, out = zlib.decompressobj(-15), bytearray()
    for i in range(0, len(raw), 64):
        saved = stream.copy()
        try:
            out += stream.decompress(raw[i:i + 64])
        except zlib.error:
            for j in range(i, min(i + 64, len(raw))):
                try:
                    out += saved.decompress(raw[j:j + 1])
                except zlib.error:
                    break
            break
        if stream.eof or len(out) > MAX_ENTRY_BYTES:
            break
    return bytes(out)


def read_entries(data, salvage, problems):
    """{lower-case name: (name, bytes)}."""
    entries = {}
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for info in z.infolist():
                try:
                    if info.file_size > MAX_ENTRY_BYTES:
                        raise Damaged("entry is too large")
                    entries.setdefault(info.filename.lower(),
                                       (info.filename, z.read(info)))
                except Exception as e:  # bad CRC, bad deflate, bad header
                    problems.append(f"ZIP entry {info.filename}: {e}")
    except Exception as e:
        problems.append(f"ZIP directory: {e}")
    if salvage:
        for key, (name, body, good) in scan_local_headers(data).items():
            if key not in entries:
                entries[key] = (name, body)
                state = "checks out" if good else "is damaged or incomplete"
                problems.append(f"recovered {name} from its local header: "
                                f"{len(body)} bytes, {state}")
    return entries


def find_document(data, entries, salvage):
    if "document.bin" in entries:
        return entries["document.bin"][1]
    if salvage:
        # A bare document.bin, or one carved out of other bytes.
        at = data.find(MAGIC)
        if at >= 0:
            return data[at:]
    raise Damaged("no document.bin")


# ----- printing -----

def show(node, indent, out):
    pad = "  " * indent
    for tag, name, kind, value in node.items:
        if name == "UNKNOWN":
            out.append(f"{pad}{tag} UNKNOWN ({len(value)} bytes) {value.hex()}")
        elif isinstance(value, Node):
            out.append(f"{pad}{tag} {name}:")
            show(value, indent + 1, out)
        elif isinstance(kind, dict):
            label = kind.get(value, "not a known value")
            out.append(f"{pad}{tag} {name} = {value} ({label})")
        elif kind == "color":
            out.append(f"{pad}{tag} {name} = #{value & 0xFFFFFF:06X}")
        else:
            out.append(f"{pad}{tag} {name} = {value!r}")


SLOTS = ["header", "footer", "first header", "first footer",
         "even header", "even footer"]


def stories(doc, salvage=False):
    """(label, Story node) for every story in the document."""
    for name, label in (("main_story", "main"), ("footnote_story", "footnotes"),
                        ("comment_story", "comments")):
        found = doc.all(name)
        if found:
            # Quill keeps the last. In a damaged file, garbage can look
            # like a second, nearly empty story, so keep the fullest.
            yield label, (max(found, key=lambda s: len(s.all("paragraph")))
                          if salvage else found[-1])

    def slots(prefix, holder):
        for slot in holder.all("header_footer"):
            k = slot.get("slot", -1)
            if 0 <= k < 6 and slot.get("story"):
                yield f"{prefix}{SLOTS[k]}", slot.get("story")

    yield from slots("", doc)
    mains = doc.all("main_story")
    main = max(mains, key=lambda s: len(s.all("paragraph"))) if mains else None
    for i, p in enumerate(main.all("paragraph") if main else []):
        section = p.get("section")
        if section and section.get("headers"):
            yield from slots(f"section break at paragraph {i}, ",
                             section.get("headers"))
    last = doc.get("last_section")
    if last and last.get("headers"):
        yield from slots("last section, ", last.get("headers"))


def load(path, salvage=False):
    """(major, minor, Document node, decoder, ZIP entries)."""
    with open(path, "rb") as f:
        data = f.read()
    decoder = Decoder(salvage)
    entries = read_entries(data, salvage, decoder.problems)
    mime = entries.get("mimetype", (None, None))[1]
    if mime != MIMETYPE:
        decoder.problems.append(f"mimetype is {mime!r}")
        if not salvage:
            raise Damaged("this is not a Quill document")
    binary = find_document(data, entries, salvage)
    if len(binary) < 12 or binary[:8] != MAGIC:
        raise Damaged("document.bin does not start with QUILLDOC and a version")
    major, minor = struct.unpack_from("<HH", binary, 8)
    if major > MAJOR and not salvage:
        raise Damaged(f"format {major}.{minor} is a newer major version")
    if major == MAJOR and minor > MINOR:
        # As Quill does: read what is known, and say the rest may be lost.
        decoder.problems.append(
            f"format {major}.{minor} is newer than {MAJOR}.{MINOR}: "
            "its new fields show as unknown tags")
    return major, minor, decoder.decode("Document", binary[12:], "doc"), \
        decoder, entries


def spec_tables(text):
    """{structure: {tag: (field, type)}} from section 5 of the specification.

    A table belongs to the structure named by the nearest heading
    ("### 5.9 Revision and Stamp" names Revision) or label line ("Stamp:",
    "TabStop (`native.rs:...`):") above it.
    """
    lines = text.split("\n")
    section = lines[lines.index("## 5. Tag tables"):lines.index("## 6. The text")]
    tables, name, in_table, paragraph = {}, None, False, ""
    for line in section:
        # A label may wrap onto more lines, so read it a paragraph at a time.
        paragraph = f"{paragraph} {line}".strip() if line and not line.startswith("|") else ""
        heading = re.match(r"### 5\.\d+ (\w+)", line)
        label = re.match(r"([A-Z]\w+)(:| \(.*:)$", paragraph)
        if heading or label:
            name, in_table = (heading or label).group(1), False
        elif line.startswith("| Tag |"):
            in_table = True
        elif in_table and re.match(r"\| \d+ \|", line):
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            tables.setdefault(name, {})[int(cells[0])] = (cells[1], cells[2])
        elif not line.startswith("|"):
            in_table = False
    return tables


def retired_tags(text):
    """[(structure, tag)] from the table of tags no longer used (5.37)."""
    found = []
    for line in text.split("\n"):
        row = re.match(r"\| (\w+) \| ([\d, ]+) \| .* \| `\w+` \|$", line)
        if row:
            found += [(row.group(1), int(t)) for t in row.group(2).split(",")]
    return found


def spec_type(kind):
    """The word the specification uses for one of SCHEMA's types."""
    if isinstance(kind, dict):
        return "enum"
    return kind


def check_spec(path):
    """Differences between the specification's tag tables and SCHEMA."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    tables = spec_tables(text)
    found = []
    retired = retired_tags(text)
    if not retired:
        found.append("no table of tags no longer used")
    for name, tag in retired:
        if tag in tables.get(name, {}) or tag in SCHEMA.get(name, {}):
            found.append(f"{name} tag {tag}: no longer used, but listed")
    for name in sorted(set(SCHEMA) | set(tables)):
        if name not in tables:
            found.append(f"{name}: no table in the specification")
            continue
        if name not in SCHEMA:
            found.append(f"{name}: a table in the specification, unknown here")
            continue
        ours, theirs = SCHEMA[name], tables[name]
        for tag in sorted(set(ours) | set(theirs)):
            if tag not in theirs:
                found.append(f"{name} tag {tag}: not in the specification")
            elif tag not in ours:
                found.append(f"{name} tag {tag}: in the specification only")
            else:
                want = spec_type(ours[tag][1])
                # The table may add detail: "uint (u16)", "Run (5.6), repeated".
                given = re.split(r"[ ,(]", theirs[tag][1])[0]
                if given != want:
                    found.append(f"{name} tag {tag}: the specification says "
                                 f"{theirs[tag][1]!r}, this decoder {want!r}")
    return found


def main():
    # A document can hold any character, and Windows would otherwise write
    # in its own code page and stop at one that page does not have.
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    args = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    args.add_argument("file")
    args.add_argument("--check-spec", action="store_true",
                      help="compare the tag tables in the specification "
                      "named by FILE with this decoder's")
    args.add_argument("--text", action="store_true",
                      help="print only the text of each story")
    args.add_argument("--salvage", action="store_true",
                      help="keep going past damage")
    opts = args.parse_args()
    if opts.check_spec:
        found = check_spec(opts.file)
        for line in found:
            print(line, file=sys.stderr)
        print(f"differences: {len(found)}", file=sys.stderr)
        return 1 if found else 0
    try:
        major, minor, doc, decoder, entries = load(opts.file, opts.salvage)
    except (Damaged, OSError) as e:
        print(f"cannot read: {e}", file=sys.stderr)
        return 2
    out = []
    if opts.text:
        for label, story in stories(doc, opts.salvage):
            paragraphs = story.all("paragraph")
            out.append(f"== {label}: {len(paragraphs)} paragraphs")
            out += [f"{i:4} {p.get('text', '')!r}"
                    for i, p in enumerate(paragraphs)]
    else:
        for name, body in entries.values():
            out.append(f"ZIP entry {name}: {len(body)} bytes")
        out.append(f"document.bin: format {major}.{minor}")
        show(doc, 0, out)
    print("\n".join(out))
    for p in decoder.problems:
        print(f"problem: {p}", file=sys.stderr)
    for struct_name, tag, path in decoder.unknown:
        print(f"unknown tag {tag} in {struct_name} at {path}", file=sys.stderr)
    print(f"unknown tags: {len(decoder.unknown)}, "
          f"problems: {len(decoder.problems)}", file=sys.stderr)
    return 1 if decoder.problems or decoder.unknown else 0


if __name__ == "__main__":
    sys.exit(main())
