//! `rust-verifier verify PUBLIC_KEY_FILE VERSION PACKAGE SIGNATURE_FILE` says TRUSTED, or UNTRUSTED and why: the updater's own
//! `app_update::verify::package`, on what a feed would say of the package.
#[path = "../../app-update/src/verify.rs"]
mod verify;

mod feed {
    pub struct Release {
        pub version: String,
        pub signature: String,
        pub bytes: Option<u64>,
        pub sha256: Option<[u8; 32]>,
    }
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [mode, key, version, package, signature] = words.as_slice() else { panic!("verify PUBLIC_KEY_FILE VERSION PACKAGE SIGNATURE_FILE") };
    assert_eq!(mode, "verify");
    let text = |path: &str| std::fs::read_to_string(path).expect(path);
    let release = feed::Release { version: version.clone(), signature: text(signature), bytes: None, sha256: None };
    match verify::package(&text(key), &release, &std::fs::read(package).expect(package)) {
        Ok(()) => println!("TRUSTED"),
        Err(why) => {
            println!("UNTRUSTED: {why}");
            std::process::exit(1);
        }
    }
}
