# Quill in a web browser

Quill can be built as WebAssembly and run in a browser, with a mouse and
keyboard or by touch on a tablet. It is the same program: the document model,
layout, ribbon and dialogs are the desktop's own code. Nothing is sent to a
server. It is experimental. The released copy is at
[quillwp.com/app](https://quillwp.com/app/).

## Building and trying it

```sh
rustup target add wasm32-wasip1     # once
python3 tools/package.py --web      # build target/release/web
python3 tools/serve_web.py          # then open http://localhost:8017
```

`package.py --web` takes the same choices as the desktop builds:

| Command | Makes |
| --- | --- |
| `package.py --web` | `target/release/web`, to try |
| `package.py --web --debug` | `target/debug/web`: slower and larger, but it stops on arithmetic overflow and its faults name the code |
| `package.py --web --dist` | `dist/web` and `dist/Quill-<version>-web.zip`, to publish |
| `package.py --web --dist --debug` | `dist/web-debug` and `dist/Quill-<version>-web-debug.zip` |

Add `--check` to run the formatting, lint and tests first, with the lint for
the browser too. Each folder holds plain files that any web server can serve,
with `index.html` at the top. It needs no special headers. Turn on compression.

`serve_web.py` builds nothing. It serves the first of these, or another with
`--debug` or `--dist`. `--lan` lets a tablet on the same network open it at this
computer's address. Everyone on that network can then open it, though they see
only their own documents.

Serve it over https for real use. Over plain http, browsers do not let a page
read the clipboard for Paste in Quill's menus, or save back to a file it opened.

## Browsers

Quill needs to stop and wait inside a call while a file dialog is open. That is
WebAssembly's JavaScript Promise Integration (JSPI): Chrome and Edge 137 and
later have it, on Android too, and so does Safari in macOS 27.2 and iOS 27.3. Without it
Quill still runs, but asks its questions in the browser's own plain boxes, and
a file picked with Open arrives as if it had been dropped on the window.

## Where documents are kept

- "In this browser" keeps a document in the browser's own storage (IndexedDB).
  Clearing the site's data deletes it, and a browser may clear it for a site
  not used for a long time, so keep a copy of anything that matters.
- "On this device" saves a file. Chrome and Edge on a computer save again to
  the same file; other browsers download a new copy each time.
- Settings, recent documents and recovery copies are kept in the browser. A
  file opened from the device is not in Open Recent after a reload.
- Quill runs in one tab at a time, so two copies never overwrite each other.

## Touch

| Do this | To |
| --- | --- |
| Tap | Click. In text, it also brings up the on-screen keyboard |
| Tap twice, three times | Select a word, a paragraph |
| Hold | Select a word and open its menu; elsewhere, open the menu |
| Hold, then drag | Select more words |
| Drag the blue ends | Change what is selected |
| Drag | Scroll text, lists, menus and the ribbon |
| Drag a handle, divider, ruler mark or scroll bar | Move it, as with a mouse |
| Pinch | Zoom |

`crates/quill-app/src/app/gestures.rs` turns fingers into gestures and has the
tests; `touch.rs` beside it says what each one does. Dialogs are the desktop's
size, which suits a tablet, not a phone.

## Fonts

A page cannot use the device's fonts, so it brings those in `web/fonts`. See
the README there for what they are and how to add one. The desktop versions do
not include them.

## What is missing

- Spelling, grammar and the dictionary, which use the system's own. Browsers
  do not offer theirs to a page that draws its own text. Check Grammar is left
  out of the menus.
- Chinese, Japanese and Korean fonts, and color emoji. A font added to
  `web/fonts` supplies the characters.
- Screen readers cannot read the document, which is drawn as a picture.
- Zotero, which a page cannot reach. Its ribbon tab and buttons, its menu and
  its setting are left out, and the code that talks to it is not compiled
  (`not(target_os = "wasi")`). A document's Zotero citations show as text and
  are kept when it is saved as .qwp or .docx, so they still work on the
  desktop.
- Reading files a document names on the device.
- Noticing that another program changed a file on the device since it was
  opened. Save writes over it.
- Work done in the background on the desktop, such as writing a recovery copy
  or a PDF, briefly stops the page.

## Keeping it in step with the desktop

AGENTS.md has the rules, under "The desktop and web versions": what a UI change
needs for the browser, and what to check.

## How it fits together

- The target is `wasm32-wasip1`, so Rust's own files, clock and environment
  work. `web/shell/wasi.js` answers those calls from a file system in memory,
  and `files.js` keeps parts of it in the browser.
- `web/crates` holds small stand-ins with the names and shapes of winit,
  softbuffer, rfd and arboard, so the application's code is unchanged. Only a
  WebAssembly build uses them. `host` lists every call to the page.
- `web/shell/quill.js` is the other half: windows are canvases, and events go
  to Quill one at a time, never while it is running or waiting.
- A panic ends the program. The page then offers to reload, and Quill brings
  back its last recovery copy.
- Code for the browser is marked `target_os = "wasi"`.
