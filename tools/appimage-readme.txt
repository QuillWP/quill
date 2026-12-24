Quill VERSION for Linux

Quill is a word processor that opens and saves DOCX, RTF, OpenDocument, HTML
and plain text, and keeps its own .qwp format. It is beta software: keep
copies of important documents.

This folder holds Quill as an AppImage, one file with the whole program in
it. It is for 64-bit desktops with GTK 3, as on Ubuntu 22.04 or later.

Install: move this folder where you want to keep it, such as your home
folder. Then open a terminal in it (in Files, right-click an empty part of
the folder and choose Open in Terminal) and run

    ./install-linux.sh

That adds Quill to your application menu, with its icon. It writes only to
.local/share in your home folder and needs no password. If you move the
folder later, run it again.

You can do the same without a terminal: open the .AppImage file, then choose
Settings > Advanced > Add Icon to App Menu.

You can also use Quill without installing it. Files always shows a plain icon
for the .AppImage file: only the menu and the dock show Quill's own.

If the AppImage does not start, run it in a terminal to see why. If it names
FUSE, install that with: sudo apt install fuse3

Remove: delete this folder and these two files in your home folder:

    .local/share/applications/quill.desktop
    .local/share/icons/hicolor/512x512/apps/quill.png

Report problems, read the known issues and get the source at
https://github.com/QuillWP/quill

Quill is available under the MIT license or the Apache License 2.0, at your
option. The licenses and third-party notices are inside the AppImage; to
read them, run it with --appimage-extract, which unpacks it into a folder
named squashfs-root.
