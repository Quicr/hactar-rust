use std::process::Command;

fn main() {
    // Rerun when the source or the checked out commit changes.
    for path in ["..", "../../Cargo.toml", "../../.git/logs/HEAD"] {
        println!("cargo:rerun-if-changed={path}");
    }

    let hash = Command::new("git")
        .args(["describe", "--always", "--dirty", "--tags"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_else(|| "unknown".into());

    println!("cargo:rustc-env=GIT_VERSION={}", hash.trim());
}
