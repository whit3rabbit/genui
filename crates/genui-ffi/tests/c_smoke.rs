//! Compiles tests/c/smoke.c as C against include/genui.h and the static library, then
//! runs it. Needs a C compiler (`cc`, or `CC`); without one the test fails rather than
//! passing silently. `cargo test` refreshes only the rlib, so the test builds the static
//! library itself first: it never links a stale one.

use std::path::{Path, PathBuf};
use std::process::Command;

fn static_lib() -> PathBuf {
    // target/<profile>/deps/c_smoke-<hash> -> target/<profile>/libgenui_ffi.a
    let exe = std::env::current_exe().unwrap();
    let profile_dir = exe.parent().and_then(Path::parent).unwrap();
    let name = if cfg!(windows) {
        "genui_ffi.lib"
    } else {
        "libgenui_ffi.a"
    };
    profile_dir.join(name)
}

#[test]
fn c_program_links_and_runs() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut build = Command::new(env!("CARGO"));
    build.args(["build", "--quiet", "-p", "genui-ffi", "--lib"]);
    if !cfg!(debug_assertions) {
        build.arg("--release");
    }
    assert!(
        build.status().unwrap().success(),
        "cargo build of the static library failed"
    );
    let lib = static_lib();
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
