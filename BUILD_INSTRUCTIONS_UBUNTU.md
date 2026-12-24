# Building Quill on Ubuntu

These steps build Quill from its source code and add it to your applications
menu, with its icon. They also suit other systems based on Ubuntu or Debian.

## What you need

- Ubuntu 24.04 or later. On Ubuntu 22.04 the one difference is Python: see
  step 3.
- Several gigabytes of free disk space for the tools and the build.
- An internet connection the first time, to download the tools and the code
  libraries Quill uses.

Every command below is typed in Terminal (press Ctrl+Alt+T). Copy one line at
a time, press Enter, and wait for it to finish. A command that starts with
`sudo` asks for your password, and shows nothing while you type it.

## 1. Install the compiler and libraries

    sudo apt update
    sudo apt install build-essential ca-certificates curl git libgtk-3-dev pkg-config

`build-essential` is the C compiler and linker that Rust needs.
`libgtk-3-dev` is GTK 3, which draws Quill's menus and dialogs; it brings the
other libraries Quill needs, such as GLib and ATK, with it.

## 2. Install Rust

Rust is the language Quill is written in. Install it with rustup, the official
installer. The one from `apt` can be too old.

    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

Press Enter to accept the default installation. When it finishes, make Rust
available in this Terminal window and check it worked:

    . "$HOME/.cargo/env"
    rustc --version

It should print a version of 1.88 or newer. If you already had Rust, bring it
up to date with `rustup update`.

## 3. Check Python

Quill's build script is written in Python and needs 3.11 or newer. Ubuntu
24.04 comes with 3.12:

    python3 --version

Ubuntu 22.04 comes with 3.10, which is too old. There, run
`sudo apt install python3.11`, and type `python3.11` in place of `python3` in
the steps below.

## 4. Get the source code

    git clone https://github.com/QuillWP/quill.git
    cd quill

You can instead download a release's "Source code (zip)" from
https://github.com/QuillWP/quill/releases, unzip it, and `cd` into its folder.

## 5. Try it

    python3 tools/package.py

The first build downloads the code libraries and takes several minutes; later
builds are faster. When it finishes, the last line names the program it made.
Start it with:

    target/release/quill

This copy uses files in the source folder, and the dock shows a plain icon for
it. To install Quill in a place of its own, go on to the next step.

## 6. Install it, with its icon

Make the package:

    python3 tools/package.py --dist

The last line names it: `dist/quill-<version>-linux-<processor>.tar.gz`. Quit
Quill if it is open, unpack that into a folder of its own, and run the install
script in it:

    mkdir -p ~/.local/opt/quill
    tar -xzf dist/quill-*-linux-*.tar.gz --strip-components=1 -C ~/.local/opt/quill
    ~/.local/opt/quill/install-linux.sh

If `dist` holds packages of more than one version, name the one you want in
the `tar` command.

Quill is now in your applications menu. Open it from there, and right-click
its icon in the dock to pin it. If the icon does not appear, log out and back
in.

A Linux program file cannot hold an icon the way a Mac app does, so the `quill`
file itself always has a plain one in Files. The script tells the desktop which
icon goes with Quill. It writes two files, both in your home folder, and needs
no password:

    ~/.local/share/applications/quill.desktop
    ~/.local/share/icons/hicolor/512x512/apps/quill.png

Settings > Advanced > Add Icon to App Menu, inside Quill, does the same as the
script. The menu entry points at the program where it is now. If you move the
folder, add it again either way.

## Updating later

If you used Git, get the newest code:

    git pull
    rm -f dist/quill-*-linux-*.tar.gz

The second line clears out the old package. Then repeat step 6.

If you downloaded a zip, download the new one and repeat steps 4 to 6.

## Removing it

    rm -r ~/.local/opt/quill
    rm ~/.local/share/applications/quill.desktop
    rm ~/.local/share/icons/hicolor/512x512/apps/quill.png

Your settings stay in `~/.config`.

## If something goes wrong

- **"cargo: command not found":** run `. "$HOME/.cargo/env"`, or close
  Terminal and open it again.
- **"linker `cc` not found":** `build-essential` is missing; run step 1 again.
- **"The system library `gtk+-3.0` was not found"** (or `glib-2.0`, `atk` or
  `gdk-3.0`): `libgtk-3-dev` is missing; run step 1 again.
- **"No module named 'tomllib'":** Python is older than 3.11; see step 3.
- **The build stops with an error:** run `rustup update`, then try again. If it
  still fails, [open an issue](https://github.com/QuillWP/quill/issues) and
  paste the last 30 or so lines Terminal printed.

## A debug build

For reporting a crash, a debug build gives more detail about where Quill
stopped, at the cost of running much more slowly:

    python3 tools/package.py --debug

It is made at `target/debug/quill-debug`. It is a separate program, so it does
not take the place of an installed Quill, and the script does not install it.

## An AppImage

An AppImage is one file with the whole program in it, to pass on to someone
who will not build Quill. Making one needs one more tool, and the small
launcher that goes at the front of the file:

    sudo apt install squashfs-tools
    curl -fL -o /tmp/appimage-runtime "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$(uname -m)"
    python3 tools/package.py --dist --appimage /tmp/appimage-runtime

This makes two more files in `dist`: the AppImage alone, and
`Quill-<version>-linux-<processor>-AppImage.tar.gz`, which holds the AppImage
with a README and the install script that adds the menu entry and icon. The
second is the one to give to people. The AppImage runs on systems as new as the
one it was made on, or newer.
