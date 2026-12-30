# Releasing Quill

A checklist for each release. Work down it in order; every box is a thing
to check by hand. The checks below are run on the maintainer's own machines;
the workflows in `.github/workflows` do not stand in for any of them.

On macOS, run the tests with access to the desktop's native services. A restricted
runner can deny the spelling service and substitute printer paper dimensions;
those host checks must also pass in a normal desktop session. Editing tests use
a private clipboard so they do not replace the person's copied content.

## Before tagging

Use Python 3.11+ and run `python3 tools/package.py --dist --check --with-source`
on macOS. Packages are written to `dist/`: the macOS `.dmg` (plus `Quill.app`)
and one portable source `.zip`. Other packages in `dist/` are retained. The source archive
contains current working-tree files, artwork, test images and language data;
build caches, generated fuzz corpora and compiled packages are excluded.
The fuzz targets and their tools stay in the development repository:
`.gitattributes` marks them `export-ignore`, so copy a release tag into the
production repository with `git archive` and they are left out.
`tools/package.sh` remains a compatibility wrapper for existing commands.

The Release workflow builds the Windows and Linux packages in the development
repository for each version tag, on a draft release there. Look at both results
after tagging. From 0.41.0 the public release carries the Linux files too, taken
from that draft: the `.tar.gz` and the AppImage's own `.tar.gz`. It does not run in the production repository, and
releases are built and published by hand from the maintainer's Mac.

Linux gets a `.tar.gz`, an AppImage, and the AppImage in a `.tar.gz` of its own
with a README and `install-linux.sh`, which adds the menu entry and icon.
All are built on Ubuntu 22.04, need glibc 2.35 or later and use the system's
GTK 3. The workflow runs the smoke test on the AppImage on Ubuntu, Debian,
Fedora and Arch. To make one on a Linux machine, install `squashfs-tools`,
download the launcher named beside `APPIMAGE_RUNTIMES` in `tools/package.py`
and run `python3 tools/package.py --dist --appimage FILE`.

- [ ] `python3 tools/package.py --check` passes on the Mac (format, clippy with
      `--all-targets -D warnings`, and the whole test suite).
- [ ] `python3 tools/footprint.py --check` passes: binary
      under 10 MB, package under 10 MB, no measure more than 10% over the
      baseline in docs/footprint.json. Record a new baseline with
      `--record` only when the growth is understood and worth it.
- [ ] `python3 tools/smoketest.py` passes on the built app. It includes the
      Zotero commands, against the stand-in in `tools/fake_zotero.py`.
- [ ] When the Zotero commands, their dialogs or the protocol code changed:
      the ten steps at the top of `tools/fake_zotero.py` pass in a real window
      (`python3 tools/fake_zotero.py --open`), and once with Zotero itself.
- [ ] The latest overnight run (`tests/overnight/runs/latest.txt`) is on the
      commit being released, and its report shows nothing worse and no
      failures, or each is understood.
- [ ] `web/` is in the copy being released, even when the browser version is not
      published: Cargo reads its manifests in every desktop build.
- [ ] `python3 tools/package.py --web --check` passes, and the page it builds
      opens, types and saves. `--dist` does not make the browser version:
      `--web --dist` does, when it is to be published.
- [ ] The version in the workspace Cargo.toml is the one being released.
- [ ] The README's status line says what works.
- [ ] Sizes: measure the Apple Silicon release app and disk image in `dist/`
      (decimal MB). Update the "Small on purpose" table and the "about X MB to
      download" descriptions on the website, and the "less than 10 MB" claim in
      the README, so they match the published build. The table rows (program,
      thesaurus data, icons, licences and notices) must add up to the whole
      app.
- [ ] License files: the crates say "MIT OR Apache-2.0"; LICENSE-MIT and
      LICENSE-APACHE must be in the repository and in each package.
- [ ] data/README.md still matches the hyphenation and thesaurus data
      (sources, licenses);
      the files in data/licenses ship with every package (they do, as part
      of data/).
- [ ] No artwork copied from the original product, such as pixel copies of
      its toolbar icons, is in the repository; the icons are clearly Quill's
      own.
- [ ] The bundle identifier in tools/Info.plist (com.quillwp.Quill) is the one
      to keep: changing it later loses users' settings on the Mac.
- [ ] For a public macOS build, import the Developer ID Application
      certificate and set `MACOS_SIGN_IDENTITY` to its full identity name.
      Store notarization credentials with `xcrun notarytool store-credentials`,
      then set `MACOS_NOTARY_PROFILE` to that keychain profile. The packaging
      script signs the app, submits the DMG, and staples the accepted ticket.
      Without those variables it produces a completely ad-hoc-signed local
      build, suitable for testing but not for distribution through Gatekeeper.

## Each package

Debug builds are not published from 0.41.0 on. `python3 tools/package.py --debug`
still makes one, for testing and for tracking down a crash.

- [ ] macOS (.dmg): double-clicking a .docx in the Finder opens it in
      Quill, whether Quill is running or not. Check the window that opens:
      QUILL_OPEN_LOG works only in debug builds, which claim no document
      types.
- [ ] macOS (.dmg): the app opens from /Applications, finds its language
      data (Tools > Spelling works), opens and saves .docx, .rtf and .txt,
      prints. The release package runs in the App Sandbox (a debug build does
      not; its settings are in `~/Library/Preferences`): `codesign -d --entitlements -
      Quill.app` shows `com.apple.security.app-sandbox`, and its settings
      appear under `~/Library/Containers/com.quillwp.Quill`. Saving makes a
      `.qwp-backup` beside the document when backups are on, and a Markdown
      file with pictures asks once for its folder. Confirm `codesign --verify --deep --strict Quill.app`,
      `spctl --assess --type execute Quill.app`, and `xcrun stapler validate`
      all succeed for the public package.
- [ ] The Mac package opens a .docx made by current Microsoft Word, and Word opens
      what Quill saves.

## Publishing several tags at once

When quill-review has tags that have not reached the public repository,
publish them oldest first, one commit per tag, built from the tag's own tree
(`git archive vX.Y.Z`), never from the working tree.

For each tag:

- Set the workspace version and the README status line to that version.
- Add its section to `VERSION-HISTORY.md`, headed with the date of the tag
  commit in quill-review.
- Run the checks above.
- Build the release packages (`--dist` makes an Apple Silicon and an Intel disk
  image) and keep all the disk images
  of every version in `dist/`.
- Check the Apple Silicon app is under the 10 MB cap and say whether the
  README's "less than 10 MB" claim still holds. Refresh the sizes on the
  website and in the README.
- Commit and tag.

Review all the commits together before pushing, then push, and make one GitHub
release per tag with all the disk images and that version's history section.
State in the release which packages were built, that the Intel ones were not
tested on Intel hardware, and that they are ad hoc signed unless the signing
variables were set.

## Tagging

- [ ] Tag the release (`git tag vX.Y.Z && git push --tags`) and create the
      GitHub release by hand, attaching the Mac disk images, the Windows ZIP,
      the two Linux `.tar.gz` files and the source ZIP.
- [ ] Write the release notes (what is new, known gaps, and that the builds
      are not signed yet, with the links in the README), check
      the attached packages download and open, then publish the draft.

## Changes for the next release

Add each user-visible change here as it lands, and move the list into
VERSION-HISTORY.md at release.

(None yet since 0.43.0.)
