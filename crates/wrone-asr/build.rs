//! Emit an rpath for this crate's test binaries when `sherpa` is enabled.
//!
//! Cargo only forwards `rustc-link-arg` to the emitting package's own targets,
//! so the `sherpa-onnx-sys` rpath never reaches this crate's tests. Without
//! this the tests would need `LD_LIBRARY_PATH` at run time.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SHERPA_ONNX_LIB_DIR");
    println!("cargo:rerun-if-env-changed=WRONE_NATIVE_LIB_DIR");

    if env::var_os("CARGO_FEATURE_SHERPA").is_none() {
        return;
    }
    let Some(dir) = resolve_lib_dir() else {
        // The `sherpa-onnx-sys` build script reports the actionable error.
        return;
    };
    let dir = dir.display();
    println!("cargo:rustc-link-arg-tests=-Wl,-rpath,{dir}");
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
