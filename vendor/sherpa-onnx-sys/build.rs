//! Build script for the vendored `sherpa-onnx-sys` crate.
//!
//! The upstream crate downloads a release archive at build time through
//! `ureq`/`zip`/`bzip2`. Wrone must build on offline machines, so this
//! vendored copy does no I/O: it links against native libraries that are
//! already on disk. Point `SHERPA_ONNX_LIB_DIR` at a directory that contains
//! the sherpa-onnx C API library (for example the `lib/` directory shipped by
//! the `sherpa_onnx` Python wheel) and the script emits the matching link
//! directives.
//!
//! `SHERPA_ONNX_LIB_DIR` is resolved in this order:
//!
//! 1. the environment variable itself;
//! 2. `$WRONE_NATIVE_LIB_DIR` (set by the packaging scripts);
//! 3. `$HOME/.local/lib/python*/site-packages/sherpa_onnx/lib` for the first
//!    Python installation that has the shared library.
//!
//! A missing directory is a hard error: the project never silently disables
//! speech recognition (F-02).

use std::env;
use std::path::{Path, PathBuf};

/// Static libraries needed when linking `sherpa-onnx` without shared objects.
const SHERPA_ONNX_STATIC_LIBS: &[&str] = &[
    "sherpa-onnx-c-api",
    "sherpa-onnx-core",
    "kaldi-decoder-core",
    "sherpa-onnx-kaldifst-core",
    "sherpa-onnx-fstfar",
    "sherpa-onnx-fst",
    "kaldi-native-fbank-core",
    "kissfft-float",
    "onnxruntime",
    "ssentencepiece_core",
    "utf8proc",
];

fn main() {
    println!("cargo:rerun-if-env-changed=SHERPA_ONNX_LIB_DIR");
    println!("cargo:rerun-if-env-changed=WRONE_NATIVE_LIB_DIR");
    println!("cargo:rerun-if-env-changed=WRONE_PACKAGE_BUILD");

    if env::var_os("DOCS_RS").is_some() {
        // docs.rs has no native artifacts; `cargo doc` still needs to typecheck.
        return;
    }

    let lib_dir = resolve_lib_dir().unwrap_or_else(|| {
        panic!(
            "sherpa-onnx native libraries not found.\n\
             Set SHERPA_ONNX_LIB_DIR to a directory containing \
             libsherpa-onnx-c-api and libonnxruntime, for example:\n\
             \x20 SHERPA_ONNX_LIB_DIR=\"$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib\"\n\
             The build is offline by design and never downloads binaries."
        )
    });

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    // Only affects this crate's own test/doc targets; downstream binaries get
    // their rpath through `crates/wrone-cli/build.rs` or LD_LIBRARY_PATH.
    // Release packages bundle the shared objects and supply a relocatable
    // $ORIGIN rpath, so never embed the build host's path there.
    if env::var_os("WRONE_PACKAGE_BUILD").is_none() {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if link_mode_is_shared() {
        require_library(&lib_dir, "sherpa-onnx-c-api");
        println!("cargo:rustc-link-lib=dylib=sherpa-onnx-c-api");
        // iOS bundles onnxruntime statically into the sherpa-onnx dylib.
        if target_os != "ios" {
            require_library(&lib_dir, "onnxruntime");
            println!("cargo:rustc-link-lib=dylib=onnxruntime");
        }
    } else {
        for lib in SHERPA_ONNX_STATIC_LIBS {
            println!("cargo:rustc-link-lib=static={lib}");
        }
        link_platform_runtime(&target_os);
    }
}

fn link_mode_is_shared() -> bool {
    let shared = env::var_os("CARGO_FEATURE_SHARED").is_some();
    let stat = env::var_os("CARGO_FEATURE_STATIC").is_some();
    shared && !stat
}

fn link_platform_runtime(target_os: &str) {
    match target_os {
        "linux" | "android" => {
            for lib in ["stdc++", "m", "pthread", "dl"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        "macos" | "ios" => {
            println!("cargo:rustc-link-lib=dylib=c++");
            println!("cargo:rustc-link-lib=framework=Foundation");
        }
        _ => {}
    }
}

fn resolve_lib_dir() -> Option<PathBuf> {
    for key in ["SHERPA_ONNX_LIB_DIR", "WRONE_NATIVE_LIB_DIR"] {
        if let Some(value) = env::var_os(key) {
            let path = PathBuf::from(value);
            if path.is_dir() {
                return Some(path);
            }
            panic!("{key} is set to {} but it is not a directory", path.display());
        }
    }
    probe_python_wheel()
}

/// Locate `.../site-packages/sherpa_onnx/lib` for a user-installed wheel.
fn probe_python_wheel() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from)?;
    let lib_root = home.join(".local/lib");
    let entries = std::fs::read_dir(&lib_root).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("python3")
        })
        .map(|entry| entry.path().join("site-packages/sherpa_onnx/lib"))
        .filter(|path| has_shared_library(path))
        .collect();
    candidates.sort();
    candidates.pop()
}

fn has_shared_library(dir: &Path) -> bool {
    ["sherpa-onnx-c-api", "onnxruntime"]
        .iter()
        .all(|lib| library_candidates(dir, lib).iter().any(|path| path.is_file()))
}

fn require_library(dir: &Path, name: &str) {
    if !library_candidates(dir, name).iter().any(|path| path.is_file()) {
        panic!(
            "missing native library `{name}` in {} (set SHERPA_ONNX_LIB_DIR to the directory that \
             contains the sherpa-onnx shared objects)",
            dir.display()
        );
    }
}

fn library_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target.as_str() {
        "windows" => vec![dir.join(format!("{name}.dll")), dir.join(format!("{name}.lib"))],
        "macos" | "ios" => vec![
            dir.join(format!("lib{name}.dylib")),
            dir.join(format!("lib{name}.a")),
        ],
        _ => vec![
            dir.join(format!("lib{name}.so")),
            dir.join(format!("lib{name}.a")),
        ],
    }
}
