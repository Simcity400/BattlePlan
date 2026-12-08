#[cfg(unix)]
pub mod appimage;
pub mod flow;
pub mod transport;

pub use semver::Version;

use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;

const RELEASE_KEY: &str = include_str!("../../app-update/updater.pub");
const CHUNK: usize = 1 << 20;
pub const WHOLE_FILE: &str = "signature signs the whole file rather than its BLAKE2b-512 hash, which this updater refuses";
const RELEASES: Option<&str> = option_env!("BATTLEPLAN_RELEASES");
const VERSION: &str = match option_env!("BATTLEPLAN_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};

pub fn current_version() -> &'static str {
    VERSION
}

pub fn releases_base() -> Option<&'static str> {
    RELEASES.filter(|url| !url.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Nightly,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    pub fn feed_url(self, releases: &str) -> Result<String, String> {
        let base = releases.trim_end_matches('/');
        if !base.starts_with("https://") {
            return Err(format!("the update feed base {releases} is not HTTPS"));
        }
        Ok(format!("{base}/download/{}/latest-linux.json", self.name()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    Stable,
    Nightly,
    Preview,
    Development,
}

impl Build {
    pub fn current() -> Self {
        Self::from_env(VERSION, releases_base())
    }

    pub fn from_env(version: &str, releases: Option<&str>) -> Self {
        if version.contains("-preview.") {
            Self::Preview
        } else if releases.is_none_or(str::is_empty) {
            Self::Development
        } else if version.contains("-nightly.") {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    pub fn disabled(self) -> Option<&'static str> {
        match self {
            Self::Preview => Some("Preview builds test the release pipeline and are never updated."),
            Self::Development => Some("Updates are off in builds made outside the release pipeline."),
            Self::Stable | Self::Nightly => None,
        }
    }

    pub fn channel(self) -> Channel {
        if self == Self::Nightly { Channel::Nightly } else { Channel::Stable }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    AppImage,
    Deb,
}

impl Package {
    fn feed_key(self) -> &'static str {
        match self {
            Self::AppImage => "appimage-x86_64",
            Self::Deb => "deb-amd64",
        }
    }

    fn named(self) -> &'static str {
        match self {
            Self::AppImage => "AppImage",
            Self::Deb => "Debian package",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Highlight {
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ReleaseNotes {
    pub version: String,
    pub since: Option<String>,
    pub date: Option<String>,
    pub changes: u32,
    pub highlights: Option<Vec<Highlight>>,
    pub more: Option<u32>,
    pub pulls: Vec<Pull>,
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    #[serde(default)]
    releases: Vec<ReleaseNotes>,
    platforms: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct Asset {
    url: String,
    signature: String,
    sha256: String,
    bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub package: Package,
    pub version: semver::Version,
    pub url: String,
    pub bytes: u64,
    pub older: bool,
    pub releases: Vec<ReleaseNotes>,
    pub unlisted: bool,
    sha256: [u8; 32],
    signature: String,
}

impl Offer {
    pub fn sha256_hex(&self) -> String {
        self.sha256.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

fn listed(history: Vec<ReleaseNotes>, offered: &semver::Version, current: &semver::Version) -> (Vec<ReleaseNotes>, bool) {
    let mut kept: Vec<_> = history
        .into_iter()
        .filter_map(|notes| {
            let version = semver::Version::parse(&notes.version).ok()?;
            let wanted = if offered < current {
                version == *offered
            } else {
                version > *current && version <= *offered
            };
            wanted.then_some((version, notes))
        })
        .collect();
    kept.sort_by(|(left, _), (right, _)| right.cmp(left));
    let unlisted = kept.is_empty()
        || (offered > current
            && kept.iter().any(|(_, notes)| {
                notes.since.as_deref().is_some_and(|since| {
                    semver::Version::parse(since)
                        .ok()
                        .is_none_or(|since| since > *current && !kept.iter().any(|(version, _)| *version == since))
                })
            }));
    (kept.into_iter().map(|(_, notes)| notes).collect(), unlisted)
}

pub fn offer(feed: &[u8], package: Package, current: &semver::Version, switching: bool) -> Result<Option<Offer>, String> {
    let feed: Feed = serde_json::from_slice(feed).map_err(|error| format!("the Linux feed isn’t a release: {error}"))?;
    let version = semver::Version::parse(&feed.version).map_err(|error| format!("the Linux feed’s version {} isn’t valid: {error}", feed.version))?;
    if !(version > *current || (switching && version != *current)) {
        return Ok(None);
    }
    let entry = feed.platforms.get(package.feed_key()).ok_or_else(|| format!("release {version} has no {}", package.named()))?;
    let asset = Asset::deserialize(entry).map_err(|error| format!("release {version}’s {} entry isn’t valid: {error}", package.named()))?;
    if !asset.url.starts_with("https://") {
        return Err(format!("release {version}’s {} is not offered over HTTPS: {}", package.named(), asset.url));
    }
    if asset.bytes == 0 {
        return Err(format!("release {version}’s {} declares no bytes", package.named()));
    }
    let sha256 = hex_digest(&asset.sha256).ok_or_else(|| format!("release {version}’s {} SHA-256 {:?} isn’t 64 hex digits", package.named(), asset.sha256))?;
    let (releases, unlisted) = listed(feed.releases, &version, current);
    let older = version < *current;
    Ok(Some(Offer { package, version, url: asset.url, bytes: asset.bytes, older, releases, unlisted, sha256, signature: asset.signature }))
}

pub fn debian_manual_guidance(offer: &Offer) -> String {
    let file = offer.url.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or("battleplan.deb");
    format!(
        "BattlePlan {} is installed from a Debian package, so it does not replace itself. \
         Close BattlePlan, download {} (SHA-256 {}), verify its detached .sig with minisign, \
         and install it with: sudo apt install ./{file}",
        offer.version,
        offer.url,
        offer.sha256_hex(),
    )
}

fn hex_digest(text: &str) -> Option<[u8; 32]> {
    let mut digest = [0; 32];
    if text.len() != 64 {
        return None;
    }
    for (byte, pair) in digest.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(digest)
}

#[derive(Clone)]
pub struct Key(PublicKey);

impl Key {
    pub fn release() -> Result<Self, String> {
        Self::decode(RELEASE_KEY)
    }

    pub fn decode(encoded: &str) -> Result<Self, String> {
        PublicKey::decode(&minisign_text(encoded, "updater key")?).map(Self).map_err(|error| format!("the updater key isn’t valid: {error}"))
    }
}

fn minisign_text(encoded: &str, what: &str) -> Result<String, String> {
    STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .ok_or_else(|| format!("the {what} isn’t base64-wrapped minisign text"))
}

pub fn verify(key: &Key, offer: &Offer, mut payload: impl Read) -> Result<(), String> {
    let what = offer.package.named();
    let signature = Signature::decode(&minisign_text(&offer.signature, "signature")?).map_err(|error| format!("the {what}’s signature isn’t valid: {error}"))?;
    let mut stream = key.0.verify_stream(&signature).map_err(|error| match error {
        minisign_verify::Error::UnsupportedLegacyMode => format!("the {what}’s {WHOLE_FILE}"),
        error => format!("the {what} failed signature verification: {error}"),
    })?;
    let (mut digest, mut count, mut chunk) = (Sha256::new(), 0_u64, vec![0; CHUNK]);
    loop {
        let read = payload.read(&mut chunk).map_err(|error| format!("the downloaded {what} couldn’t be read: {error}"))?;
        if read == 0 {
            break;
        }
        count += read as u64;
        if count > offer.bytes {
            return Err(format!("the downloaded {what} is larger than the {} bytes its feed declares", offer.bytes));
        }
        digest.update(&chunk[..read]);
        stream.update(&chunk[..read]);
    }
    if count != offer.bytes {
        return Err(format!("the downloaded {what} is {count} bytes, not the {} its feed declares", offer.bytes));
    }
    if digest.finalize().as_slice() != offer.sha256 {
        return Err(format!("the downloaded {what}’s SHA-256 isn’t the one its feed declares"));
    }
    stream.finalize().map_err(|error| format!("the {what} failed signature verification: {error}"))?;
    bound(signature.trusted_comment(), &offer.version).map_err(|why| format!("the {what}’s {why}"))
}

fn bound(trusted_comment: &str, version: &semver::Version) -> Result<(), String> {
    let signed = trusted_comment
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
        .ok_or("signature names no version, which this updater requires")?;
    if semver::Version::parse(signed).ok().as_ref() != Some(version) {
        return Err(format!("signature is for version {signed}, not the {version} its feed offers"));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_vectors {
    pub const KEY: &str = "untrusted comment: minisign public key 134FA37B7FCBCD64\nRWRkzct/e6NPE6Mgfz93epV5bAMp7tOZ4oAAp7NO2mv6LC3nLG6tU3Ti\n";
    pub const PAYLOAD: &[u8] = b"\x7fELF\x02\x01\x01\x00AI\x02\x00\x00\x00\x00\x00\x02\x00\x3e\x00new";
    pub const VERSION: &str = "0.2.0-nightly.20261202.5";
    pub const SIG_VALID: &str = "untrusted comment: signature from minisign secret key\nRURkzct/e6NPEx87Q4wYDFBjL7Bv2YXHs+VVB0bfFkZEfcWDPCfCMyfiDvrTRYvVElflIhDH+tOUZnH5fnAdp5FNgQZou7cIQQM=\ntrusted comment: timestamp:1764633600\tversion:0.2.0-nightly.20261202.5\nAoFoIe3iwjCPFJKk3fckde87U2G8//lvtcsU/ZbTROQV8goXY/kTRdOIeqRH2mC3rej2B9nrP+s/1acekJVaCQ==\n";
    pub const SIG_OTHER_VERSION: &str = "untrusted comment: signature from minisign secret key\nRURkzct/e6NPEx87Q4wYDFBjL7Bv2YXHs+VVB0bfFkZEfcWDPCfCMyfiDvrTRYvVElflIhDH+tOUZnH5fnAdp5FNgQZou7cIQQM=\ntrusted comment: timestamp:1764633600\tversion:0.2.1\nf3L/AoSS1PvGT10T787WNeJfjPevb18MYO6xudxz1IsesgA/ARQPXLDNdMgjsHsmvuzwAZ/Tjlpwks+qIi3vAg==\n";
}

#[cfg(test)]
mod tests {
    use super::{Build, Channel, Key, Offer, Package, WHOLE_FILE, bound, debian_manual_guidance, offer, test_vectors, verify};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};

    const VECTOR_KEY: &str = "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n";
    const PREHASHED: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==\n";
    const WHOLE_FILE_SIGNATURE: &str = "untrusted comment: signature from minisign secret key\nRWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=\ntrusted comment: timestamp:1555779966\tfile:test\nQtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==\n";

    fn version(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn feed(url: &str, sha: &str) -> Vec<u8> {
        format!(
            r#"{{"version":"0.2.0-nightly.20261202.5","platforms":{{
                "appimage-x86_64":{{"url":"{url}","signature":"c2ln","sha256":"{sha}","bytes":4}},
                "deb-amd64":{{"url":"https://example.invalid/battleplan_0.2.0~nightly.20261202.5_amd64.deb","signature":"c2ln","sha256":"{sha}","bytes":4}},
                "windows-x86_64":{{"url":"https://example.invalid/setup.exe","signature":"c2ln"}}}}}}"#
        )
        .into_bytes()
    }

    fn signed(signature: &str, payload: &[u8], offered: &str) -> Offer {
        let digest = Sha256::digest(payload);
        Offer {
            package: Package::AppImage,
            version: version(offered),
            url: "https://example.invalid/battleplan.AppImage".into(),
            bytes: payload.len() as u64,
            older: false,
            releases: Vec::new(),
            unlisted: false,
            sha256: digest.into(),
            signature: STANDARD.encode(signature),
        }
    }

    #[test]
    fn each_package_takes_only_its_own_entry_from_the_linux_feed() {
        let feed = feed("https://example.invalid/battleplan-0.2.0-nightly.20261202.5-x86_64.AppImage", &hex(b"test"));
        let current = version("0.1.9");
        let image = offer(&feed, Package::AppImage, &current, false).unwrap().unwrap();
        assert_eq!((image.package, image.version.to_string(), image.bytes, image.older), (Package::AppImage, "0.2.0-nightly.20261202.5".to_owned(), 4, false));
        assert!(image.url.ends_with("x86_64.AppImage"));
        let deb = offer(&feed, Package::Deb, &current, false).unwrap().unwrap();
        assert!(deb.url.ends_with("_amd64.deb"));
        assert!(debian_manual_guidance(&deb).contains("sudo apt install ./battleplan_0.2.0~nightly.20261202.5_amd64.deb"));
        assert_eq!(offer(&feed, Package::AppImage, &version("0.2.0"), false), Ok(None));
        let downgrade = offer(&feed, Package::AppImage, &version("0.2.0"), true).unwrap().unwrap();
        assert!(downgrade.older);
    }

    #[test]
    fn an_insecure_or_malformed_feed_entry_is_refused_by_name() {
        let current = version("0.1.9");
        let plain = feed("http://example.invalid/battleplan.AppImage", &hex(b"test"));
        assert!(offer(&plain, Package::AppImage, &current, false).unwrap_err().contains("not offered over HTTPS"));
        let short = feed("https://example.invalid/battleplan.AppImage", "abc");
        assert!(offer(&short, Package::AppImage, &current, false).unwrap_err().contains("isn’t 64 hex digits"));
        let windows_only = br#"{"version":"0.2.0","platforms":{"windows-x86_64":{"url":"https://x","signature":"s","sha256":"","bytes":1}}}"#;
        assert_eq!(offer(windows_only, Package::Deb, &current, false), Err("release 0.2.0 has no Debian package".to_owned()));
        assert!(Channel::Stable.feed_url("http://example.invalid").unwrap_err().contains("not HTTPS"));
        assert_eq!(Channel::Nightly.feed_url("https://example.invalid/releases/").unwrap(), "https://example.invalid/releases/download/nightly/latest-linux.json");
    }

    #[test]
    fn build_classification_disables_preview_and_development_builds() {
        assert_eq!(Build::from_env("0.2.0-preview.1", Some("https://example.invalid")), Build::Preview);
        assert!(Build::Preview.disabled().unwrap().contains("Preview"));
        assert_eq!(Build::from_env("0.2.0", None), Build::Development);
        assert!(Build::Development.disabled().unwrap().contains("outside the release pipeline"));
        assert_eq!(Build::from_env("0.2.0-nightly.20261202.5", Some("https://example.invalid")), Build::Nightly);
        assert_eq!(Build::Nightly.channel(), Channel::Nightly);
        assert_eq!(Build::Nightly.disabled(), None);
        assert_eq!(Build::from_env("0.2.0", Some("https://example.invalid")), Build::Stable);
        assert_eq!(Build::Stable.channel(), Channel::Stable);
    }

    #[test]
    fn a_payload_is_held_to_its_feed_bytes_digest_and_signature_before_its_version() {
        let valid_key = Key::decode(&STANDARD.encode(test_vectors::KEY)).unwrap();
        let valid_offer = signed(test_vectors::SIG_VALID, test_vectors::PAYLOAD, test_vectors::VERSION);
        assert_eq!(verify(&valid_key, &valid_offer, test_vectors::PAYLOAD), Ok(()));
        let wrong_version_offer = signed(test_vectors::SIG_OTHER_VERSION, test_vectors::PAYLOAD, test_vectors::VERSION);
        assert!(verify(&valid_key, &wrong_version_offer, test_vectors::PAYLOAD).unwrap_err().contains("is for version 0.2.1"));

        let key = Key::decode(&STANDARD.encode(VECTOR_KEY)).unwrap();
        let offer = signed(PREHASHED, b"test", "0.2.0");
        assert_eq!(verify(&key, &offer, &b"test"[..]), Err("the AppImage’s signature names no version, which this updater requires".to_owned()));
        assert!(verify(&key, &offer, &b"tests"[..]).unwrap_err().contains("larger than the 4 bytes"));
        assert!(verify(&key, &offer, &b"tes"[..]).unwrap_err().contains("is 3 bytes, not the 4"));
        assert!(verify(&key, &offer, &b"Test"[..]).unwrap_err().contains("SHA-256 isn’t the one"));
        let forged = signed(PREHASHED, b"Test", "0.2.0");
        assert!(verify(&key, &forged, &b"Test"[..]).unwrap_err().contains("failed signature verification"));
        let whole_file = signed(WHOLE_FILE_SIGNATURE, b"test", "0.2.0");
        assert_eq!(verify(&key, &whole_file, &b"test"[..]), Err(format!("the AppImage’s {WHOLE_FILE}")), "a genuine whole-file signature is refused by name before the download is read");
        let release = Key::release().unwrap();
        assert!(verify(&release, &valid_offer, test_vectors::PAYLOAD).unwrap_err().contains("failed signature verification"));
    }

    #[test]
    fn a_signature_binds_exactly_the_offered_version() {
        assert_eq!(bound("timestamp:1\tversion:0.2.0-nightly.20261202.5", &version("0.2.0-nightly.20261202.5")), Ok(()));
        assert!(bound("timestamp:1\tversion:0.2.0", &version("0.2.1")).unwrap_err().contains("is for version 0.2.0, not the 0.2.1"));
        assert!(bound("timestamp:1", &version("0.2.0")).is_err());
    }
}
