use std::process::Command;

fn main() {
    for path in [
        "sidecar/oxfmt-html.mjs",
        "../scripts/build-oxfmt.mjs",
        "../bun.lock",
        "binaries",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let built = Command::new("bun")
        .arg("../scripts/build-oxfmt.mjs")
        .status()
        .is_ok_and(|status| status.success());
    assert!(
        built,
        "oxfmt non compilato: installa Bun ed esegui `bun install`"
    );
    tauri_build::build()
}
