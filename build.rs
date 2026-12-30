#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

fn revision() -> Option<String> {
    if !Path::new(".git").exists() {
        return None;
    }
    // Let Git resolve worktree-local HEAD and the shared refs directory.
    let output = Command::new("git")
        .args([
            "rev-parse",
            "--git-path",
            "HEAD",
            "--git-path",
            "refs/heads",
            "--git-path",
            "packed-refs",
            "--short=12",
            "HEAD",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    let mut lines = stdout.lines();
    let revision = lines.next_back()?;
    for path in lines.filter(|path| Path::new(path).exists()) {
        println!("cargo::rerun-if-changed={path}");
    }
    Some(revision.to_owned())
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo::rerun-if-changed=assets/ciel.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/ciel.ico")
            .compile()
            .expect("无法嵌入 Ciel 图标");
    }
    let revision = revision().unwrap_or_else(|| "unknown".into());
    println!("cargo::rustc-env=CIEL_GIT_REVISION={revision}");
}
