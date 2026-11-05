//! Emit an rpath for the CLI binary when `sherpa` is enabled.
//!
//! The native libraries live in a user directory; without an embedded rpath the
//! binary would only start with `LD_LIBRARY_PATH` set.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SHERPA_ONNX_LIB_DIR");
    println!("cargo:rerun-if-env-changed=WRONE_NATIVE_LIB_DIR");
    println!("cargo:rerun-if-env-changed=WRONE_PACKAGE_BUILD");

    if env::var_os("CARGO_FEATURE_SHERPA").is_none() {
        return;
    }
    // `package-deb.sh` supplies the relocatable $ORIGIN/../lib/wrone rpath.
    // Embedding the developer's absolute library path would make the release
    // binary depend on this machine's home directory.
    if env::var_os("WRONE_PACKAGE_BUILD").is_some() {
        return;
    }
    let Some(dir) = resolve_lib_dir() else {
        return;
    };
    let dir = dir.display();
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{dir}");
}

fn resolve_lib_dir() -> Option<PathBuf> {
    for key in ["SHERPA_ONNX_LIB_DIR", "WRONE_NATIVE_LIB_DIR"] {
        if let Some(value) = env::var_os(key) {
            let path = PathBuf::from(value);
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    let home = env::var_os("HOME").map(PathBuf::from)?;
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(home.join(".local/lib"))
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("python3"))
        .map(|entry| entry.path().join("site-packages/sherpa_onnx/lib"))
        .filter(|path| path.join("libsherpa-onnx-c-api.so").is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}
