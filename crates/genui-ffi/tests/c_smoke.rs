//! Compiles tests/c/smoke.c as C against include/genui.h and the static library, then
//! runs it. Needs a C compiler (`cc`, or `CC`); without one the test fails rather than
//! passing silently. `cargo test` refreshes only the rlib, so the test builds the static
//! library itself first: it never links a stale one.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Builds the static library and returns the path cargo reports for it. Cargo's output
/// layout changed (newer releases put test binaries under `build/<pkg>/<hash>/out`), so
/// the path is read from cargo's artifact messages, never derived from this executable.
fn build_static_lib() -> PathBuf {
    let name = if cfg!(windows) {
        "genui_ffi.lib"
    } else {
        "libgenui_ffi.a"
    };
    let mut build = Command::new(env!("CARGO"));
    build.args([
        "build",
        "--quiet",
        "-p",
        "genui-ffi",
        "--lib",
        "--message-format=json-render-diagnostics",
    ]);
    if !cfg!(debug_assertions) {
        build.arg("--release");
    }
    let out = build.output().unwrap();
    assert!(
        out.status.success(),
        "cargo build of the static library failed"
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| f.file_name().is_some_and(|n| n == name))
        .unwrap_or_else(|| panic!("cargo reported no {name}"))
}

#[test]
fn c_program_links_and_runs() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = build_static_lib();
    assert!(lib.exists(), "{} not built", lib.display());
    let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let exe = out_dir.join("genui_smoke");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut cmd = Command::new(&cc);
    cmd.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&exe)
        .arg("-I")
        .arg(manifest.join("include"))
        .arg(manifest.join("tests/c/smoke.c"))
        .arg(&lib);
    // `cargo rustc -- --print native-static-libs` lists what Rust's std needs.
    if cfg!(target_os = "macos") {
        cmd.args(["-lc", "-lm"]);
    } else if cfg!(target_os = "linux") {
        cmd.args([
            "-lgcc_s",
            "-lutil",
            "-lrt",
            "-lpthread",
            "-lm",
            "-ldl",
            "-lc",
        ]);
    }
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("could not run the C compiler `{cc}`: {e}"));
    assert!(status.success(), "C compile failed");
    let run = Command::new(&exe)
        .arg(manifest.join("../genui-lang/tests/fixtures/1.0/library.json"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "smoke failed:\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "ok");
}
