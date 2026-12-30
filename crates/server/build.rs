//! Puts the files of the web app, if it has been built, into the program.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(web_app)");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let dist = manifest.join("../../web/dist");
    let mut files = Vec::new();
    // A watch on a folder that does not exist would build again every time.
    if dist.is_dir() {
        println!("cargo::rerun-if-changed={}", dist.display());
        if dist.join("index.html").is_file() {
            println!("cargo::rustc-cfg=web_app");
            collect(&dist, String::new(), &mut files)?;
        }
    }
    files.sort();

    let mut table = String::from(
        "/// The address, content type and bytes of each file of the web app; empty\n\
         /// if it was not built.\n\
         static FILES: &[(&str, &str, &[u8])] = &[\n",
    );
    for (address, file) in &files {
        let file = file.to_str().expect("a path in UTF-8");
        let kind = content_type(address);
        writeln!(table, "({address:?}, {kind:?}, include_bytes!({file:?})),")
            .expect("writing to a string");
    }
    table.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    fs::write(out.join("app.rs"), table)
}

/// Adds the files under `folder`, whose address is `at`, but not those with names that begin with a
/// dot.
fn collect(folder: &Path, at: String, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.expect("a name in UTF-8");
        if name.starts_with('.') {
            continue;
        }
        let address = format!("{at}/{name}");
        if path.is_dir() {
            collect(&path, address, files)?;
        } else {
            files.push((address, path));
        }
    }
    Ok(())
}

fn content_type(address: &str) -> &'static str {
    match address.rsplit_once('.').map_or("", |(_, ending)| ending) {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
