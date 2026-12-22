mod windows_res;

fn main() {
    windows_res::emit("battleplan", "BattlePlan", false);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=battleplan=/DELAYLOAD:opengl32.dll");
        println!("cargo:rustc-link-arg-bin=battleplan=delayimp.lib");
    }
    println!("cargo:rerun-if-env-changed=BATTLEPLAN_LOCAL_RELEASE");
    if std::env::var("BATTLEPLAN_LOCAL_RELEASE").as_deref() == Ok("1")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var("DEBUG").as_deref() == Ok("false")
    {
        println!("cargo:rerun-if-changed=../../tools/local/link-release.cmd");
        println!("cargo:rerun-if-changed=../../tools/local/link_release.py");
        println!("cargo:rustc-link-arg-bin=battleplan=/DEBUG:NONE");
    }
}
