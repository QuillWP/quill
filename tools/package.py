#!/usr/bin/env python3
"""Build Quill to run while developing, native packages to publish, or a small
source ZIP for any build host.

By default the app is built inside the build folder (target/release/Quill.app,
or target/debug/Quill Debug.app with --debug; on Linux target/release/quill or
target/debug/quill-debug). These run outside the App Sandbox, so tests can
give them their own HOME. --sandbox makes the Mac's App Sandbox test build
instead, Quill Sandbox.app or Quill Debug Sandbox.app in the same folder.
--dist makes the packages in dist/; on a Mac the release package runs in the App Sandbox
(the debug package does not). On a Mac,
--dist builds both Apple Silicon and Intel; everything else builds only for
the Mac it runs on.

On Linux, --appimage RUNTIME also makes an AppImage, one file that runs on
most 64-bit desktops, and a tar.gz of it with a README and an install script.
RUNTIME is the downloaded launcher that goes in front.

--web builds the browser version instead, on any system: a folder of files for
a web server, in target/release/web, or target/debug/web with --debug. With
--dist it goes in dist/web (dist/web-debug with --debug), beside a ZIP of it.
tools/serve_web.py serves any of them to try.

Python 3.11+, standard library only. Run --help for options.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent.parent
SOURCE_DIRS = (".github", "assets", "crates", "data", "docs", "tests", "tools", "vendor", "web")
SOURCE_FILES = (
    "Cargo.toml", "Cargo.lock", ".gitignore", "README.md",
    "BUILD_INSTRUCTIONS_MAC.md", "BUILD_INSTRUCTIONS_UBUNTU.md", "CONTRIBUTING.md", "KNOWN-ISSUES.md",
    "SECURITY.md", "VERSION-HISTORY.md",
    "LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY-NOTICES.txt",
)
# The notices a package carries, for the crates its own platform builds with.
# The THIRD-PARTY-NOTICES.txt in the source tree covers every platform.
PACKAGE_NOTICES = ROOT / "target/notices/THIRD-PARTY-NOTICES.txt"
EXCLUDED_DIRS = {"target", "dist", ".git", "__pycache__", "Quill.app", "drafts"}
WEB_TARGET = "wasm32-wasip1"
FONT_FILES = {".ttf", ".otf", ".ttc"}
# The launcher an AppImage starts with, by architecture: runtime-<arch> from
# https://github.com/AppImage/type2-runtime/releases/tag/20251108. A new release
# needs its checksums here and its licenses in tools/appimage-licenses.txt.
APPIMAGE_RUNTIMES = {
    "x86_64": "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    "aarch64": "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
}
# Folders that hold this machine's results, not source: the overnight test's
# reports name local paths and can hold copies of the documents that failed.
EXCLUDED_PATHS = {Path("tests/overnight/runs"), Path("tests/overnight/interop")}


def run(*command: str, capture: bool = False, env: dict | None = None) -> str:
    print("+ " + " ".join(command), flush=True)
    result = subprocess.run(command, cwd=ROOT, check=True, text=True, env=env,
                            stdout=subprocess.PIPE if capture else None)
    return result.stdout or ""


def source_files(root: Path):
    """Walk only source directories; never visit the large build trees."""
    for name in SOURCE_FILES:
        path = root / name
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"Required source file is missing or a symlink: {path}")
        yield path
    directories = [root / name for name in SOURCE_DIRS]
    # Keep the developer fuzz harness, but not generated corpora/crash artifacts.
    # It is only in the development repository.
    if (root / "fuzz").is_dir():
        for name in ("Cargo.toml", "Cargo.lock", "README.md", "VALIDATION.md", ".gitignore"):
            path = root / "fuzz" / name
            if path.is_file() and not path.is_symlink():
                yield path
        directories.append(root / "fuzz" / "fuzz_targets")
    for directory in directories:
        if not directory.exists():
            continue
        if directory.is_symlink():
            raise ValueError(f"Source directory is a symlink: {directory}")
        for base, dirs, files in os.walk(directory):
            dirs[:] = sorted(name for name in dirs
                             if name not in EXCLUDED_DIRS
                             and (Path(base) / name).relative_to(root) not in EXCLUDED_PATHS
                             and not (Path(base) / name).is_symlink())
            for name in sorted(files):
                path = Path(base) / name
                if name == ".DS_Store" or name.endswith((".pyc", ".pyo")):
                    continue
                if path.is_symlink():
                    raise ValueError(f"Source file is a symlink: {path}")
                yield path


def source_package(root: Path, output: Path, version: str) -> Path:
    destination = output / f"quill-{version}-source.zip"
    count = 0
    with tempfile.TemporaryDirectory(prefix=".qwp-source-", dir=output) as tmp:
        archive = Path(tmp) / destination.name
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
            for path in source_files(root):
                if output != root and path.is_relative_to(output):
                    continue
                bundle.write(path, Path("Quill") / path.relative_to(root))
                count += 1
        archive.replace(destination)
    print(f"Source: {destination} ({count} files, {destination.stat().st_size / 1024**2:.2f} MiB)")
    return destination


def native_target() -> tuple[str, str]:
    host = next(line.removeprefix("host: ") for line in run("rustc", "-vV", capture=True).splitlines()
                if line.startswith("host: "))
    target = os.environ.get("CARGO_BUILD_TARGET", host)
    system = {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}.get(platform.system())
    expected = {"macos": "apple-darwin", "linux": "linux", "windows": "windows-msvc"}
    if system not in expected or expected[system] not in target:
        raise ValueError(f"Build the app package on its matching OS; {platform.system()} cannot package {target}.")
    return system, target


def dist_targets(system: str, target: str) -> list[str]:
    """What --dist builds. On a Mac that is the native arch, then the other
    one, cross-compiled (no Rosetta needed). Setting CARGO_BUILD_TARGET builds
    only that target. The other arch's Rust target is checked up front so a
    missing one fails before any long build."""
    if system != "macos" or "CARGO_BUILD_TARGET" in os.environ:
        return [target]
    other = "x86_64-apple-darwin" if target.startswith("aarch64") else "aarch64-apple-darwin"
    need_target(other, "--dist also builds")
    return [target, other]


def need_target(target: str, why: str) -> None:
    installed = run("rustup", "target", "list", "--installed", capture=True).split()
    if target not in installed:
        raise ValueError(f"{why} {target}. Install it once with: rustup target add {target}")


def remapped_environment() -> dict:
    """The environment for building, with source paths shortened so the binary
    does not carry the builder's home folder (panic messages keep the crate,
    file and line)."""
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    remaps = [f"--remap-path-prefix={ROOT}=quill"]
    registry = cargo_home / "registry" / "src"
    if registry.is_dir():
        for index in sorted(registry.iterdir()):
            remaps.append(f"--remap-path-prefix={index}=crates.io")
    env = dict(os.environ)
    # RUSTFLAGS is split on spaces, so a path with one is left unmapped.
    remaps = [r for r in remaps if " " not in r]
    env["RUSTFLAGS"] = " ".join(filter(None, [env.get("RUSTFLAGS"), *remaps]))
    return env


def build(check: bool, debug: bool, target: str | None = None) -> Path:
    if check:
        run("cargo", "fmt", "--all", "--check")
        run("cargo", "clippy", "--workspace", "--all-targets",
            "--locked", "--", "-D", "warnings")
        if target == WEB_TARGET:
            run("cargo", "clippy", "--target", target, "--package", "quill-app",
                "--locked", "--", "-D", "warnings")
        run("cargo", "test", "--workspace", "--locked")
        # The tools' own tests: packaging, without building anything.
        run(sys.executable, "-I", "-m", "unittest", "discover", "-s", "tools", "-p", "test_*.py")
    # Cargo reports the actual executable path, respecting CARGO_TARGET_DIR.
    # A debug build keeps its symbols and overflow checks, so a crash report
    # names the functions involved; it runs more slowly.
    # A target is given only to cross-compile; the native build stays in
    # target/<profile>/.
    profile = [] if debug else ["--release"]
    cross = ["--target", target] if target else []
    messages = run("cargo", "build", *profile, *cross, "--locked",
                   "--package", "quill-app", "--bin", "quill",
                   "--message-format=json-render-diagnostics", capture=True,
                   env=remapped_environment())
    for line in reversed(messages.splitlines()):
        message = json.loads(line)
        if (message.get("reason") == "compiler-artifact"
                and message.get("target", {}).get("name") == "quill"
                and message.get("executable")):
            return Path(message["executable"])
    raise ValueError("Cargo did not report a Quill executable.")


def copy_common(destination: Path, mac: bool = False) -> None:
    # macOS supplies hyphenation and thesaurus lookup.
    if not mac:
        shutil.copytree(ROOT / "data", destination / "data",
                        ignore=shutil.ignore_patterns(".DS_Store"))
    # The Mac app leaves the README out (its pictures would not travel with
    # it); the disk image carries a plain README beside the app instead.
    for name in ("LICENSE-MIT", "LICENSE-APACHE") + (() if mac else ("README.md",)):
        shutil.copy2(ROOT / name, destination / name)
    notices = PACKAGE_NOTICES if PACKAGE_NOTICES.exists() else ROOT / "THIRD-PARTY-NOTICES.txt"
    shutil.copy2(notices, destination / "THIRD-PARTY-NOTICES.txt")


def unix_modes(info: tarfile.TarInfo) -> tarfile.TarInfo:
    """Set the permissions a tar.gz unpacks with, rather than taking them
    from the disk: a package built on Windows has no execute bits to copy."""
    name = info.name.rsplit("/", 1)[-1]
    executable = name in ("quill", "quill-debug", "install-linux.sh") or name.endswith(".AppImage")
    info.mode = 0o755 if info.isdir() or executable else 0o644
    return info


def portable_package(executable: Path, output: Path, version: str,
                     system: str, arch: str, label: str = "", debug: bool = False) -> Path:
    name = f"quill-{version}-{system}-{arch}{label}"
    suffix = ".zip" if system == "windows" else ".tar.gz"
    destination = output / (name + suffix)
    with tempfile.TemporaryDirectory(prefix=".qwp-package-", dir=output) as tmp:
        stage = Path(tmp) / name
        stage.mkdir()
        shutil.copy2(executable, stage / program_name(system, debug))
        copy_common(stage)
        # The Windows program embeds its icons and About artwork, so its
        # package carries only the program, the language data, the licenses
        # and the README. The loose icons and the file-type registration are
        # for installing on Linux.
        if system != "windows":
            shutil.copy2(ROOT / "assets/quill.png", stage / "quill.png")
            for asset in ("quill.ico", "quill-document.png", "quill-document.ico", "quill-mime.xml", "quill-about.jpg"):
                # A debug package must not register itself as Quill for .qwp.
                if debug and asset == "quill-mime.xml":
                    continue
                source = ROOT / ("tools" if asset.endswith(".xml") else "assets") / asset
                if source.is_file():
                    shutil.copy2(source, stage / asset)
        if system == "linux" and not debug:
            shutil.copy2(ROOT / "tools/quill.desktop", stage / "quill.desktop")
            shutil.copy2(ROOT / "tools/install-linux.sh", stage / "install-linux.sh")
        archive = Path(tmp) / destination.name
        if system == "windows":
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
                for path in sorted(stage.rglob("*")):
                    if path.is_file():
                        bundle.write(path, path.relative_to(stage))
        else:
            with tarfile.open(archive, "w:gz") as bundle:
                bundle.add(stage, arcname=name, filter=unix_modes)
        archive.replace(destination)
    return destination


def appimage_runtime(runtime: Path, arch: str) -> bytes:
    """The launcher in `runtime`, once it is known to be the one we expect."""
    data = runtime.read_bytes()
    if hashlib.sha256(data).hexdigest() != APPIMAGE_RUNTIMES.get(arch):
        raise ValueError(f"{runtime} is not the AppImage runtime package.py expects for {arch}.")
    return data


def appimage_folder(executable: Path, folder: Path, debug: bool = False) -> None:
    """Lay out what an AppImage holds. The program finds its data and license
    files beside itself, so everything is at the top."""
    folder.mkdir()
    name = program_name("linux", debug)
    shutil.copy2(executable, folder / name)
    (folder / name).chmod(0o755)
    (folder / "AppRun").symlink_to(name)
    copy_common(folder)
    shutil.copy2(ROOT / "tools/appimage-licenses.txt", folder / "APPIMAGE-LICENSES.txt")
    shutil.copy2(ROOT / "assets/quill.png", folder / "quill.png")
    (folder / ".DirIcon").symlink_to("quill.png")
    entry = (ROOT / "tools/quill.desktop").read_text()
    if debug:
        # A separate program, which must not offer itself for documents.
        entry = "".join(line for line in entry.splitlines(keepends=True)
                        if not line.startswith("MimeType="))
        entry = (entry.replace("Name=Quill\n", "Name=Quill Debug\n")
                 .replace("Exec=quill ", f"Exec={name} ")
                 .replace("StartupWMClass=quill\n", f"StartupWMClass={name}\n"))
    (folder / f"{name}.desktop").write_text(entry)


def appimage(executable: Path, output: Path, version: str, arch: str, runtime: Path,
             label: str = "", debug: bool = False) -> Path:
    """One runnable file: the launcher, then a compressed image of the folder.
    GTK and the other desktop libraries come from the system."""
    launcher = appimage_runtime(runtime, arch)
    destination = output / f"Quill-{version}-linux-{arch}{label}.AppImage"
    with tempfile.TemporaryDirectory(prefix=".qwp-package-", dir=output) as tmp:
        folder = Path(tmp) / "Quill.AppDir"
        appimage_folder(executable, folder, debug)
        image = Path(tmp) / "image"
        run("mksquashfs", str(folder), str(image), "-all-root", "-noappend",
            "-no-progress", "-quiet", "-comp", "zstd")
        staged = Path(tmp) / destination.name
        staged.write_bytes(launcher + image.read_bytes())
        staged.chmod(0o755)
        staged.replace(destination)
    return destination


def appimage_bundle(image: Path, version: str) -> Path:
    """The AppImage in a folder with a README and the script that adds it to
    the application menu. The desktop shows no icon for an AppImage alone.
    An archive also keeps the file marked as a program when downloaded."""
    name = f"{image.stem}-AppImage"
    destination = image.with_name(f"{name}.tar.gz")
    with tempfile.TemporaryDirectory(prefix=".qwp-package-", dir=image.parent) as tmp:
        stage = Path(tmp) / name
        stage.mkdir()
        shutil.copy2(image, stage / image.name)
        shutil.copy2(ROOT / "assets/quill.png", stage / "quill.png")
        for tool in ("quill.desktop", "install-linux.sh"):
            shutil.copy2(ROOT / "tools" / tool, stage / tool)
        text = (ROOT / "tools/appimage-readme.txt").read_text()
        (stage / "README.txt").write_text(text.replace("VERSION", version, 1))
        archive = Path(tmp) / destination.name
        with tarfile.open(archive, "w:gz") as bundle:
            bundle.add(stage, arcname=name, filter=unix_modes)
        archive.replace(destination)
    return destination


def claim_nothing(info: dict) -> None:
    """Leave a test build no claim on any document type, so the installed
    Quill keeps opening the files. It still declares every type, with the
    rank None (never the default app for it): the App Sandbox lets Quill
    write a backup beside a document only when the app declares both the
    document's type and the backup's. Quill's own types are imported, since
    the real Quill declares them."""
    info["CFBundleDocumentTypes"] = [
        {**kind, "LSHandlerRank": "None"} for kind in info.get("CFBundleDocumentTypes", [])
    ]
    imported = info.pop("UTExportedTypeDeclarations", [])
    if imported:
        info["UTImportedTypeDeclarations"] = imported


def mac_app(executable: Path, app: Path, version: str, identity: str | None, debug: bool = False,
            sandbox: bool = False, test_app: bool = False) -> None:
    """Make the Mac app bundle. With `sandbox` it is signed with the App
    Sandbox entitlements, as the packages people download are. With
    `test_app` too it is a separate test app (Quill Sandbox), with its own
    name and bundle id and so its own container."""
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    resources = contents / "Resources"
    resources.mkdir()
    shutil.copy2(executable, contents / "MacOS/quill")
    copy_common(resources, mac=True)
    icon = "quill-debug.icns" if debug else "quill.icns"
    shutil.copy2(ROOT / "assets" / icon, resources / "Quill.icns")
    shutil.copy2(ROOT / "assets/quill-document.icns", resources / "QuillDocument.icns")
    shutil.copy2(ROOT / "assets/quill-template.icns", resources / "QuillTemplate.icns")
    info = plistlib.loads((ROOT / "tools/Info.plist").read_bytes())
    info["CFBundleVersion"] = info["CFBundleShortVersionString"] = version
    if debug:
        # A different app to macOS: its own name, its own bundle id (so its
        # defaults are separate) and no claim on any document type, so the
        # installed Quill keeps opening the files.
        info["CFBundleName"] = "Quill Debug"
        info["CFBundleDisplayName"] = "Quill Debug"
        info["CFBundleIdentifier"] = "com.quillwp.Quill.debug"
        claim_nothing(info)
    entitlements = []
    if sandbox:
        entitlements = ["--entitlements", str(ROOT / "tools/Quill.entitlements")]
    if sandbox and test_app:
        # The App Sandbox test build: another app again, with its own bundle
        # id, so macOS gives it its own container and it never shares files
        # with Quill or Quill Debug.
        name = info["CFBundleName"] + " Sandbox"
        info["CFBundleName"] = info["CFBundleDisplayName"] = name
        info["CFBundleIdentifier"] += ".sandbox"
        claim_nothing(info)
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    if identity:
        run("codesign", "--force", "--options", "runtime", "--timestamp", *entitlements,
            "--sign", identity, str(app))
    else:
        run("codesign", "--force", *entitlements, "--sign", "-", str(app))
    run("codesign", "--verify", "--deep", "--strict", str(app))


def replace_app(staged: Path, app: Path) -> None:
    if app.is_symlink():
        raise ValueError(f"Refusing to replace symlink: {app}")
    if app.exists():
        shutil.rmtree(app)
    shutil.move(str(staged), str(app))


def program_name(system: str, debug: bool) -> str:
    """The program's file name in a portable package or beside the build.
    The Linux debug build is quill-debug, a separate program from Quill, as
    the Mac's debug build is the separate Quill Debug app."""
    if system == "windows":
        return "quill.exe"
    return "quill-debug" if debug and system == "linux" else "quill"


def app_name(debug: bool, sandbox: bool = False) -> str:
    """The Mac app's bundle name for a build beside the source."""
    return ("Quill Debug" if debug else "Quill") + (" Sandbox" if sandbox else "") + ".app"


def dev_app(executable: Path, version: str, system: str, debug: bool = False,
            sandbox: bool = False) -> Path:
    """Put a runnable app beside the build, in target/<profile>/."""
    if system != "macos":
        # Off the Mac the bare program finds its data in the source tree.
        # Cargo always names it quill, so copy the debug build to its own
        # name. Replacing the file, rather than writing into it, leaves a
        # copy that is running untouched.
        name = program_name(system, debug)
        if name == executable.name:
            return executable
        program = executable.parent / name
        staged = executable.parent / f".{name}.new"
        shutil.copy2(executable, staged)
        os.replace(staged, program)
        return program
    name = app_name(debug, sandbox)
    app = executable.parent / name
    # Replacing the app under a running copy would pull it out from under
    # him. lsof finds the program however it was started.
    binary = app / "Contents/MacOS/quill"
    if binary.exists():
        running = subprocess.run(["lsof", "-t", str(binary)], capture_output=True, text=True)
        if running.stdout.strip():
            raise ValueError(f"Quit Quill first: it is running from {app}")
    with tempfile.TemporaryDirectory(prefix=".qwp-app-", dir=executable.parent) as tmp:
        staged = Path(tmp) / name
        mac_app(executable, staged, version, os.environ.get("MACOS_SIGN_IDENTITY"), debug,
                sandbox=sandbox, test_app=sandbox)
        replace_app(staged, app)
    return app


def mac_package(executable: Path, output: Path, version: str, arch: str, label: str = "",
                debug: bool = False, publish_app: bool = True) -> Path:
    identity = os.environ.get("MACOS_SIGN_IDENTITY")
    notary = os.environ.get("MACOS_NOTARY_PROFILE")
    destination = output / f"Quill-{version}-macos-{arch}{label}.dmg"
    with tempfile.TemporaryDirectory(prefix=".qwp-package-", dir=output) as tmp:
        root = Path(tmp)
        image_root = root / "image"
        # A debug package is a different app: its own name, bundle id and
        # disk image, so it never replaces or passes for the real one.
        name = "Quill Debug" if debug else "Quill"
        app = image_root / f"{name}.app"
        # The release package people download runs in the App Sandbox. The
        # debug package does not, so testers can reach its files and logs
        # and the bug reports they send are not limited by the sandbox. Builds
        # beside the source do not run in it either, so tests can give them
        # their own HOME.
        mac_app(executable, app, version, identity, debug, sandbox=not debug)
        (image_root / "Applications").symlink_to("/Applications")
        text = (ROOT / "tools/dmg-readme.txt").read_text()
        (image_root / "README.txt").write_text(text.replace("VERSION", version, 1))
        image = root / destination.name
        run("hdiutil", "create", "-quiet", "-volname", name, "-srcfolder", str(image_root),
            "-ov", "-format", "UDZO", str(image))
        run("hdiutil", "verify", "-quiet", str(image))
        if notary:
            run("codesign", "--force", "--timestamp", "--sign", identity, str(image))
            run("xcrun", "notarytool", "submit", str(image), "--keychain-profile", notary, "--wait")
            run("xcrun", "stapler", "staple", str(app))
            run("xcrun", "stapler", "staple", str(image))
            run("xcrun", "stapler", "validate", str(image))
        # Publish only after staging/signing succeeds; preserve other packages.
        # The loose app beside the disk images is the native build's only, so
        # an Intel build never replaces the app that gets smoke tested.
        if publish_app:
            replace_app(app, output / f"{name}.app")
        image.replace(destination)
    return destination


def target_folder() -> Path:
    """Where Cargo builds."""
    return Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target").resolve()


def web_folder(target: Path, debug: bool) -> Path:
    """The browser version to try, beside the desktop builds."""
    return target / ("debug" if debug else "release") / "web"


def web_name(debug: bool) -> str:
    """The browser version's folder in dist."""
    return "web-debug" if debug else "web"


def web_site(wasm: Path, site: Path) -> None:
    """Put the page, the program, its data and the fonts in `site`."""
    shutil.copytree(ROOT / "web/shell", site, ignore=shutil.ignore_patterns(".DS_Store"))
    shutil.copy2(wasm, site / "quill.wasm")
    shutil.copy2(ROOT / "assets/quill.png", site / "quill.png")
    # Each file the page puts in Quill's file system: where it is served,
    # and the path Quill finds it at.
    files = []

    def add(source: Path, served: str, path: str) -> None:
        to = site / served
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, to)
        files.append([served, path])

    folder = ROOT / "web/fonts"
    fonts = [p for p in sorted(folder.rglob("*")) if p.suffix.lower() in FONT_FILES]
    if not fonts:
        raise ValueError("web/fonts holds no fonts, and a page cannot use the device's own.")
    for font in fonts:
        name = font.relative_to(folder).as_posix()
        add(font, f"fonts/{name}", f"/usr/share/fonts/{name}")
    # Each font's license travels with it.
    for license_file in sorted(folder.rglob("*.txt")):
        shutil.copy2(license_file, site / "fonts" / license_file.relative_to(folder))
    for name in ("hyph_en_US.pat", "th_en_US.dat"):
        add(ROOT / "data" / name, f"data/{name}", f"/usr/share/quill/{name}")
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        add(ROOT / name, f"licenses/{name}.txt", f"/usr/share/quill/{name}")
    web_notices(site / "licenses/THIRD-PARTY-NOTICES.txt")
    files.append(["licenses/THIRD-PARTY-NOTICES.txt", "/usr/share/quill/THIRD-PARTY-NOTICES.txt"])
    (site / "files.json").write_text(json.dumps({"files": files}, indent=1) + "\n")


def web_notices(path: Path) -> None:
    """The libraries' notices, then the license of every bundled font."""
    run(sys.executable, str(ROOT / "tools/generate-notices.py"),
        "--target", WEB_TARGET, "--output", str(path))
    parts = [path.read_text()]
    # The page's stand-in for winit compiles winit's own list of key names.
    parts.append(f"\n\nwinit (key names)\n=================\n\n{(ROOT / 'vendor/winit/LICENSE').read_text()}")
    for license_file in sorted((ROOT / "web/fonts").rglob("*.txt")):
        name = license_file.parent.name.title()
        parts.append(f"\n\nFont: {name}\n{'=' * (6 + len(name))}\n\n{license_file.read_text()}")
    path.write_text("".join(parts))


def web_package(wasm: Path, site: Path, archive: Path | None = None) -> None:
    """Make the browser version in `site`, and a ZIP of it in `archive`. The
    last one is replaced only once the new one is whole."""
    site.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".qwp-web-", dir=site.parent) as tmp:
        staged = Path(tmp) / "web"
        web_site(wasm, staged)
        if archive:
            zipped = Path(tmp) / archive.name
            with zipfile.ZipFile(zipped, "w", zipfile.ZIP_DEFLATED) as bundle:
                for path in sorted(staged.rglob("*")):
                    if path.is_file():
                        bundle.write(path, path.relative_to(staged))
            zipped.replace(archive)
        if site.exists():
            shutil.rmtree(site)
        staged.replace(site)


def build_web(args: argparse.Namespace, output: Path, version: str) -> None:
    need_target(WEB_TARGET, "--web builds")
    wasm = build(args.check, args.debug, WEB_TARGET)
    if not args.dist:
        site = web_folder(target_folder(), args.debug)
        web_package(wasm, site)
        print(f"Web: {site}")
        return
    site = output / web_name(args.debug)
    archive = output / f"Quill-{version}-web{'-debug' if args.debug else ''}.zip"
    web_package(wasm, site, archive)
    print(f"Web: {site}")
    print(f"Package: {archive} ({archive.stat().st_size / 1024**2:.2f} MiB)")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", action="store_true", help="create only a source ZIP; no Rust toolchain needed")
    parser.add_argument("--with-source", action="store_true", help="also create a source ZIP alongside the native package")
    parser.add_argument("--check", action="store_true", help="run formatting, strict lint, and tests before building")
    parser.add_argument("--debug", action="store_true", help="build the debug version (slower, but crash reports name the code)")
    parser.add_argument("--dist", action="store_true", help="make the packages to publish (DMG, tar.gz, zip) in --output; on a Mac, for Apple Silicon and Intel")
    parser.add_argument("--sandbox", action="store_true", help="on a Mac, build Quill Sandbox.app (or Quill Debug Sandbox.app): the App Sandbox test build")
    parser.add_argument("--web", action="store_true", help="build the browser version instead of the desktop app; works with --debug, --dist and --check")
    parser.add_argument("--output", type=Path, default=ROOT / "dist", help="where --dist and --source write (default: dist)")
    parser.add_argument("--appimage", type=Path, metavar="RUNTIME", help="on Linux with --dist, also make an AppImage with this launcher")
    args = parser.parse_args()
    if args.appimage and (not args.dist or platform.system() != "Linux"):
        parser.error("--appimage needs --dist, on Linux")
    if args.web and (args.source or args.with_source or args.sandbox or args.appimage):
        parser.error("--web cannot be combined with --source, --with-source, --sandbox or --appimage")
    if args.source and (args.with_source or args.check or args.debug or args.dist):
        parser.error("--source cannot be combined with --with-source, --check, --debug or --dist")
    if args.sandbox and (args.source or args.dist):
        parser.error("--sandbox makes a test app beside the build; it cannot be combined with --source or --dist")
    if os.environ.get("MACOS_NOTARY_PROFILE") and not (args.dist or args.source or args.web):
        parser.error("notarizing needs --dist")
    if args.debug and not args.web and os.environ.get("MACOS_NOTARY_PROFILE"):
        parser.error("--debug builds are for testing here; do not notarize them")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    output = args.output.resolve()
    if any(output.is_relative_to(ROOT / name) for name in SOURCE_DIRS):
        parser.error("Choose an output directory outside the source directories (for example dist).")
    if args.source or args.dist or args.with_source:
        output.mkdir(parents=True, exist_ok=True)
    if args.source:
        source_package(ROOT, output, version)
        return 0
    if args.web:
        build_web(args, output, version)
        return 0
    if os.environ.get("MACOS_NOTARY_PROFILE") and not os.environ.get("MACOS_SIGN_IDENTITY"):
        raise ValueError("MACOS_NOTARY_PROFILE requires MACOS_SIGN_IDENTITY.")
    system, target = native_target()
    targets = dist_targets(system, target) if args.dist else [target]
    label = "-debug" if args.debug else ""
    for index, build_target in enumerate(targets):
        first = index == 0
        executable = build(args.check and first, args.debug, None if first else build_target)
        run(sys.executable, str(ROOT / "tools/generate-notices.py"),
            "--target", build_target, "--output", str(PACKAGE_NOTICES))
        if not args.dist:
            if args.sandbox and system != "macos":
                raise ValueError("--sandbox is for the Mac only")
            print(f"App: {dev_app(executable, version, system, args.debug, args.sandbox)}")
            break
        arch = build_target.split("-")[0]
        if system == "macos":
            package = mac_package(executable, output, version, arch, label, args.debug,
                                  publish_app=first)
        else:
            package = portable_package(executable, output, version, system, arch, label, args.debug)
        packages = [package]
        if args.appimage:
            image = appimage(executable, output, version, arch, args.appimage, label, args.debug)
            packages.append(image)
            # A debug build is not installed as Quill.
            if not args.debug:
                packages.append(appimage_bundle(image, version))
        for package in packages:
            print(f"Package: {package} ({package.stat().st_size / 1024**2:.2f} MiB)")
    if args.with_source:
        source_package(ROOT, output, version)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"package.py: {error}", file=sys.stderr)
        raise SystemExit(1)
