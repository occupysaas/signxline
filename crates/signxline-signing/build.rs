//! Puts the build of the signing app, `apps/signing-ui/dist`, into the library.
//! `make signing-ui` makes it. Without it a debug build has a page that says so,
//! so that nobody needs Node to work on the server; a release build fails.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    let app = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../apps/signing-ui");
    let dist = app.join("dist");
    let table = if dist.join("index.html").is_file() {
        println!("cargo::rerun-if-changed={}", dist.display());
        table(&dist)?
    } else {
        // Of a path that isn't there, cargo thinks that it has always changed, and
        // would build this crate again each time. So it watches the folder around it.
        println!("cargo::rerun-if-changed={}", app.display());
        if env::var("PROFILE").unwrap() == "release" {
            println!(
                "cargo::error=the signing app is not built: run `make signing-ui` first \
                 (it needs Node), then build signxline again"
            );
        }
        "None".to_owned()
    };
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("app.rs");
    fs::write(out, format!("static APP: Option<App> = {table};\n"))
}

/// The page and the files of `assets`, as Rust.
fn table(dist: &Path) -> io::Result<String> {
    let mut files = String::new();
    let mut entries: Vec<_> = fs::read_dir(dist.join("assets"))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path().canonicalize()?;
        let name = entry.file_name().into_string().expect("a name in UTF-8");
        // It comes with the file that it is a copy of.
        if name.ends_with(".gz") {
            continue;
        }
        let packed = path.with_file_name(format!("{name}.gz"));
        let gzip = if packed.is_file() {
            format!("Some(include_bytes!({packed:?}))")
        } else {
            "None".to_owned()
        };
        write!(
            files,
            "File {{ name: {name:?}, plain: include_bytes!({path:?}), gzip: {gzip} }}, "
        )
        .unwrap();
    }
    let page = dist.join("index.html").canonicalize()?;
    Ok(format!(
        "Some(App {{ page: include_str!({page:?}), files: &[{files}] }})"
    ))
}
