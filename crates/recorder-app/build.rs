#[path = "../app-update/src/label.rs"]
mod label;

use std::{env, fs, path::PathBuf};

fn quoted(path: &std::path::Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('\\', "\\\\"))
}

fn numbers(version: &str) -> String {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts: Vec<u16> = core.split('.').map(|part| part.parse().unwrap_or(0)).collect();
    parts.resize(4, 0);
    parts.iter().map(u16::to_string).collect::<Vec<_>>().join(",")
}

fn main() {
    println!("cargo:rerun-if-env-changed=BATTLEPLAN_VERSION");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=recorder.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=battleplan-recorder=/DELAYLOAD:opengl32.dll");
        println!("cargo:rustc-link-arg-bin=battleplan-recorder=delayimp.lib");
    }
    let version = env::var("BATTLEPLAN_VERSION").ok().filter(|version| !version.is_empty()).unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let name = format!("BattlePlan Recorder ({})", label::channel_label(&version));
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo names the manifest directory"));
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo names the output directory"));
    let script = format!(
        "1 ICON {icon}\n1 24 {manifest}\n1 VERSIONINFO\nFILEVERSION {numbers}\nPRODUCTVERSION {numbers}\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904b0\"\n    BEGIN\n      VALUE \"FileDescription\", \"{name}\"\n      VALUE \"ProductName\", \"{name}\"\n      VALUE \"FileVersion\", \"{version}\"\n      VALUE \"ProductVersion\", \"{version}\"\n      VALUE \"OriginalFilename\", \"battleplan-recorder.exe\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n",
        icon = quoted(&crate_dir.join("icons").join("icon.ico")),
        manifest = quoted(&crate_dir.join("recorder.manifest")),
        numbers = numbers(&version),
    );
    let path = out.join("recorder.rc");
    fs::write(&path, script).expect("the resource script is written to the build folder");
    if let Err(result) = embed_resource::compile_for(&path, ["battleplan-recorder"], embed_resource::NONE).manifest_required() {
        panic!("the recorder's icon, manifest and version couldn't be compiled into it: {result}");
    }
}
