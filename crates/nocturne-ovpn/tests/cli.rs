//! The shipped binary, run as a program.

use std::process::Command;

#[test]
fn the_binary_completes_a_self_test() {
    let out = Command::new(env!("CARGO_BIN_EXE_nocturne"))
        .arg("self-test")
        .output()
        .expect("run nocturne");

    assert!(
        out.status.success(),
        "self-test failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("ok:"));
}

#[test]
fn the_binary_reports_its_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_nocturne"))
        .arg("--version")
        .output()
        .expect("run nocturne");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("nocturne "));
}
