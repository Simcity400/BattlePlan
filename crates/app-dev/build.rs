#[path = "../app-shell/windows_res.rs"]
mod windows_res;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    windows_res::emit("battleplan-dev", "Campaign replays and analytics, development build", true);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=battleplan-dev=/DEBUG:NONE");
        println!("cargo:rustc-link-arg-bin=battleplan-dev=/OPT:NOREF");
        println!("cargo:rustc-link-arg-bin=battleplan-dev=/OPT:NOICF");
    }
}
