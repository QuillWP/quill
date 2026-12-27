# Fonts for the browser version

A web page cannot read the fonts on a person's device, so the browser version
of Quill brings its own. `tools/package.py --web` copies every font in this
folder into the page. The Mac, Windows and Linux versions never use them.

| Font | Same widths as | License |
| --- | --- | --- |
| Carlito | Calibri | OFL 1.1 |
| Caladea | Cambria | OFL 1.1 |
| Arimo | Arial, Helvetica | OFL 1.1 |
| Tinos | Times New Roman | OFL 1.1 |
| Cousine | Courier New | OFL 1.1 |
| Gelasio | Georgia | OFL 1.1 |
| DejaVu Sans | (symbols the others lack) | Bitstream Vera license |

A document that asks for a font in the middle column is drawn with
its match, so its lines and pages break in the same places. The document
keeps the name it asked for.

To add a font, make a folder here with its `.ttf` or `.otf` files and its
license as a `.txt` file, and run `tools/package.py --web` again. The license is
added to Quill's notices. Everyone who opens the page downloads every font, so
each one makes the first visit slower. If the font stands in for another, add it to
`same_widths` in `crates/quill-layout/src/fonts.rs`.

Add only fonts whose license allows them to be given to other people. Many
that come free with a program or a system, Aptos and Calibri among them, may
not be put on a web site.
