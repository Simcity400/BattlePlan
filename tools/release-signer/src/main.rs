use std::ffi::OsString;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

const KEY: &str = "TAURI_SIGNING_PRIVATE_KEY";
const PASSWORD: &str = "TAURI_SIGNING_PRIVATE_KEY_PASSWORD";
const USAGE: &str = "usage: battleplan-release-signer --version SEMVER --file PACKAGE --output SIGNATURE";
const UNTRUSTED: &str = "signature from the BattlePlan release signer";
const MINISIGN_SECRET_KEY_BYTES: usize = 158;

#[derive(Debug, PartialEq, Eq)]
struct Request {
    version: String,
    file: PathBuf,
    output: PathBuf,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("battleplan-release-signer: {reason}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let request = parse(std::env::args_os().skip(1))?;
    let key = std::env::var(KEY).map_err(|_| format!("{KEY} is not set"))?;
    let password = std::env::var(PASSWORD).unwrap_or_default();
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("the clock is before 1970: {error}"))?
        .as_secs();
    let signature = sign_file(&key, password, &request.file, &request.version, timestamp)?;
    std::fs::write(&request.output, signature)
        .map_err(|error| format!("{} could not be written: {error}", request.output.display()))
}

fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Request, String> {
    let (mut version, mut file, mut output) = (None, None, None);
    let mut arguments = arguments.into_iter();
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or_else(|| format!("{} needs a value; {USAGE}", flag.to_string_lossy()))?;
        match flag.to_str() {
            Some("--version") => {
                version = Some(value.into_string().map_err(|_| format!("the version is not text; {USAGE}"))?);
            }
            Some("--file") => file = Some(PathBuf::from(value)),
            Some("--output") => output = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown argument {}; {USAGE}", flag.to_string_lossy())),
        }
    }
    match (version, file, output) {
        (Some(version), Some(file), Some(output)) => Ok(Request { version, file, output }),
        _ => Err(USAGE.to_owned()),
    }
}

fn sign_file(key: &str, password: String, file: &Path, version: &str, timestamp: u64) -> Result<String, String> {
    if version.is_empty() || version.chars().any(|character| character.is_whitespace() || character.is_control()) {
        return Err(format!("{version:?} is not a release version"));
    }
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.chars().any(char::is_control))
        .ok_or_else(|| format!("{} has no file name a trusted comment can carry", file.display()))?;
    let text = STANDARD
        .decode(key.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| format!("{KEY} is not base64-wrapped minisign text"))?;
    let holds_secret_key = text
        .lines()
        .nth(1)
        .and_then(|line| STANDARD.decode(line.trim()).ok())
        .is_some_and(|bytes| bytes.len() == MINISIGN_SECRET_KEY_BYTES);
    if !holds_secret_key {
        return Err(format!("{KEY} does not hold a minisign secret key"));
    }
    let secret = minisign::SecretKeyBox::from_string(&text)
        .map_err(|_| format!("{KEY} does not hold a minisign secret key"))?
        .into_secret_key(Some(password))
        .map_err(|error| {
            if error.to_string().to_lowercase().contains("password") {
                format!("the updater key's password, {PASSWORD}, is wrong")
            } else {
                format!("the updater key could not be opened: {error}")
            }
        })?;
    let trusted = format!("timestamp:{timestamp}\tfile:{name}\tversion:{version}");
    let reader = BufReader::new(File::open(file).map_err(|error| format!("{} could not be read: {error}", file.display()))?);
    let signature = minisign::sign(None, &secret, reader, Some(&trusted), Some(UNTRUSTED))
        .map_err(|error| format!("{} could not be signed: {error}", file.display()))?;
    Ok(STANDARD.encode(signature.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{Request, STANDARD, parse, sign_file};
    use base64::Engine;
    use std::ffi::OsString;
    use std::path::PathBuf;

    const FIXTURE_PASSWORD: &str = "fixture password";

    struct Fixture {
        folder: PathBuf,
        secret: String,
        public: minisign_verify::PublicKey,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let pair = minisign::KeyPair::generate_encrypted_keypair(Some(FIXTURE_PASSWORD.to_owned())).unwrap();
            let secret = STANDARD.encode(pair.sk.to_box(None).unwrap().to_string());
            let public = minisign_verify::PublicKey::from_base64(&pair.pk.to_base64()).unwrap();
            let folder = std::env::temp_dir().join(format!("battleplan-release-signer-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self { folder, secret, public }
        }

        fn package(&self, bytes: &[u8]) -> PathBuf {
            let path = self.folder.join("battleplan_1.4.3_amd64.deb");
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn decoded(signature: &str) -> minisign_verify::Signature {
        let text = String::from_utf8(STANDARD.decode(signature).unwrap()).unwrap();
        minisign_verify::Signature::decode(&text).unwrap()
    }

    #[test]
    fn a_package_signed_with_an_encrypted_key_verifies_as_the_apps_verify_it_and_binds_its_version() {
        let fixture = Fixture::new("verifies");
        let package = fixture.package(b"package bytes");
        let signature = sign_file(&fixture.secret, FIXTURE_PASSWORD.to_owned(), &package, "1.4.3", 1_733_120_000).unwrap();
        let signature = decoded(&signature);
        fixture.public.verify(b"package bytes", &signature, false).unwrap();
        assert_eq!(
            signature.trusted_comment(),
            "timestamp:1733120000\tfile:battleplan_1.4.3_amd64.deb\tversion:1.4.3"
        );
        assert!(fixture.public.verify(b"other bytes", &signature, true).is_err());
    }

    #[test]
    fn a_wrong_password_a_public_key_or_a_bad_version_is_named() {
        let fixture = Fixture::new("refusals");
        let package = fixture.package(b"package bytes");
        let wrong = sign_file(&fixture.secret, "not it".to_owned(), &package, "1.4.3", 1).unwrap_err();
        assert!(wrong.contains("password"), "{wrong}");
        let public = STANDARD.encode("untrusted comment: minisign public key\nRWQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n");
        let refused = sign_file(&public, FIXTURE_PASSWORD.to_owned(), &package, "1.4.3", 1).unwrap_err();
        assert!(refused.contains("does not hold a minisign secret key"), "{refused}");
        let tabbed = sign_file(&fixture.secret, FIXTURE_PASSWORD.to_owned(), &package, "1.4.3\tversion:9.9.9", 1).unwrap_err();
        assert!(tabbed.contains("is not a release version"), "{tabbed}");
    }

    #[test]
    fn the_key_never_comes_from_the_command_line() {
        let parsed = parse(["--version", "1.4.3", "--file", "a.deb", "--output", "a.deb.sig"].map(OsString::from)).unwrap();
        assert_eq!(
            parsed,
            Request { version: "1.4.3".to_owned(), file: PathBuf::from("a.deb"), output: PathBuf::from("a.deb.sig") }
        );
        assert!(parse(["--key", "secret"].map(OsString::from)).unwrap_err().contains("unknown argument --key"));
        assert!(parse(["--version", "1.4.3"].map(OsString::from)).is_err());
    }
}
