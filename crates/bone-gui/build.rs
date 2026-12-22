use std::path::{Path, PathBuf};
use std::{env, fs, process::Command};

const LIBRARIES: [(&str, &str); 3] = [
    ("libxkbcommon.so", "libxkbcommon.so.0"),
    ("libxkbcommon-x11.so", "libxkbcommon-x11.so.0"),
    ("libxcb.so", "libxcb.so.1"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && env::var("TARGET") == env::var("HOST")
    {
        link_runtime_libraries();
    }
}

fn link_runtime_libraries() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    for (development, runtime) in LIBRARIES {
        let script = out.join(development);
        let _ = fs::remove_file(&script);
        let library = find_library(development).or_else(|| {
            let library = find_library(runtime)?;
            fs::write(&script, format!("INPUT(\"{}\")\n", library.display()))
                .expect("cannot write a linker script to OUT_DIR");
            Some(library)
        });
        let watched = library.unwrap_or_else(|| development.into());
        println!("cargo:rerun-if-changed={}", watched.display());
    }
    println!("cargo:rustc-link-search=native={}", out.display());
}

fn find_library(name: &str) -> Option<PathBuf> {
    let output = Command::new("cc")
        .arg(format!("-print-file-name={name}"))
        .output()
        .ok()?;
    let path = String::from_utf8(output.stdout).ok()?;
    let path = Path::new(path.trim());
    (path.is_absolute() && path.exists()).then(|| path.to_path_buf())
}
