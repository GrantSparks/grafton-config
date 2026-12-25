//! Records what builds the wheel, so that a program can tell which one it has.

use std::{env, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let rustc = env::var("RUSTC").expect("Cargo says which compiler it uses");
    let output = Command::new(rustc).arg("--version").output();
    let version = String::from_utf8(output.expect("the compiler runs").stdout);
    let version = version.expect("the version is text");
    let target = env::var("TARGET").expect("Cargo says what it builds for");
    println!("cargo::rustc-env=BUILD={} for {target}", version.trim());
}
