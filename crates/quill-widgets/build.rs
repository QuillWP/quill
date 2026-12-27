/// The Windows controls need version 6 of the system's common controls,
/// which a program asks for in its manifest. Quill has one of its own; this
/// gives the same one to this crate's test program.
fn main() {
    let manifest = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("../quill-app/windows.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    if std::env::var("TARGET").is_ok_and(|t| t.ends_with("windows-msvc")) {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
}
