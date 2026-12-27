# Windows and focus on Linux

Read this before changing how Quill opens, focuses or wakes its windows on
Linux, or before upgrading winit or GTK. Each rule below is here because
breaking it broke Quill on Ubuntu, and none of these faults shows on a Mac, in
`cargo test` or in a `--snapshot` picture.

## How it fits together

Quill asks for X11, which on a Wayland desktop means XWayland. GTK owns the
top-level window, its menu bar and the dialogs. winit draws the document in a
child window inside GTK's, in a `GtkSocket`. So there are two toolkits on one
thread, and each sees only its own events: a click or key in the document goes
to winit, one in the menu bar or a dialog goes to GTK.

`QUILL_BACKEND=wayland` uses a native Wayland window instead. GTK hosts nothing
there, and Quill draws its own menu bar and dialogs.

The code is in `linux_window.rs`, `linux_dialog.rs`, `app/linux_dialogs.rs` and
the Linux parts of `app/event_loop.rs`, in `crates/quill-app/src` except
`linux_dialog.rs`, which is in `crates/quill-widgets/src`.

## Rules

1. **Never let the event loop sleep while GTK has a window open.** winit does
   not wake for GTK's events, so `about_to_wait` calls `linux_window::poll`
   and wakes again within 16 ms while `has_gtk_window` is true. A window that
   is missing from `has_gtk_window` comes up blank or late, and Ubuntu says
   Quill is not responding. That happened to the start window, which slept for
   up to 30 seconds. A new kind of window that can be open by itself must be
   counted there. Any early return from `about_to_wait` needs a short wake
   time of its own.
2. **Never block the main thread.** It answers the desktop's "are you there"
   message as well as drawing. Slow work goes to another thread.
3. **Start GTK before anything can be shown.** `start_gtk` is the first thing
   `resumed` does. The question about reopening documents after a crash is a
   GTK window that comes before any document, and Quill once stopped there, at
   every start.
4. **Ask for the keyboard with the X server's time.** The click or key that
   opens a dialog usually went to winit, so GTK's own idea of the time is old,
   and GNOME ignores a request older than the person's last action. The dialog
   then opens without the keyboard, and typing goes to the document. Use
   `server_time` with `present_with_time`, and `set_user_time` before a new
   window is shown, as `NativeDialog::show` and `raise` do. Plain `present()`
   is not enough for a dialog.
5. **Give the document the keyboard through `focus_window` or
   `focus_editor`.** The window manager does not know the embedded winit
   window, so winit's own `focus_window` does nothing useful for it.
   `focus_embedded` sets the X focus directly. When GTK's window gets the
   keyboard, `LinuxFocus` passes it on to the document, except while a dialog
   must be answered first.
6. **Do not mark a dialog modal, apart from an alert.** GNOME fixes a modal
   window to its parent: dragging the dialog drags the document, and it can
   never be moved off the text. `hold_input` takes a GTK grab instead, and
   `gtk_modal_swallows` holds back the document's own input, which a GTK grab
   does not reach.
7. **Palettes never take the keyboard.** `make_palette` turns that off, so
   typing stays in the document.
8. **Give the document its keyboard back when the last dialog closes**, as
   `linux_dialogs::sync` does.
9. **Keep the program name the same everywhere.** `linux_window::PROGRAM` is
   the window class, which is how the desktop matches a window to its menu
   entry and icon.

## Checking a change

`python3 tools/smoketest.py --launch` on Linux opens the start window and a
document, waits three quiet seconds and sends each the desktop's ping
(`_NET_WM_PING`). This catches rules 1 to 3 for those two windows. The Release
workflow runs it on Ubuntu, Debian, Fedora and Arch.

It cannot catch the focus rules, because its virtual screen has no window
manager. Check those in GNOME on Ubuntu, in person or in a GNOME session on a
virtual screen, with real mouse and key events:

- Start Quill with no document and leave it for a minute. The start window
  stays drawn, answers at once and Ubuntu shows no "not responding" message.
- Open a document and type without clicking first.
- Press Ctrl+F and type at once: the text goes in the Find box. Click the
  document and type: it goes in the document, with Find still open.
- Open Format > Paragraph and drag it by its title bar: the document stays
  where it is. Click the document behind it: the dialog comes forward, and
  typing goes to the dialog.
- Close the dialog and type: the text goes in the document.
- Open a menu from the menu bar, press Escape and type.
- Show the Stylesheets palette and type: the text goes in the document.
- Switch to another program and back, then type.
- Kill Quill with a saved document open and start it again. The question about
  reopening it appears and its buttons work.

If Linux was not built or checked for a change to these files, say so in the
commit message.
