//! Tells the program which commit it is of, and what compiled it.

use std::process::Command;

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok().filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    let commit = run("git", &["log", "-1", "--format=%h, %cs"]).unwrap_or_default();
    let compiler = std::env::var("RUSTC").ok().and_then(|rustc| run(&rustc, &["--version"])).unwrap_or_default();
    println!("cargo:rustc-env=NN_COMMIT={commit}");
    println!("cargo:rustc-env=NN_COMPILER={compiler}");
    println!("cargo:rustc-env=NN_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rerun-if-changed=build.rs");
    // it gets a line with each commit
    if let Some(log) = run("git", &["rev-parse", "--path-format=absolute", "--git-path", "logs/HEAD"]) {
        println!("cargo:rerun-if-changed={log}");
    }
}
