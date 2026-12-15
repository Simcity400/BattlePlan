use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub(crate) const PUBLIC_KEY: &str = include_str!("../updater.pub");
pub(crate) const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub(crate) key: &'static str,
    pub(crate) named: &'static str,
    pub(crate) digest: bool,
    pub(crate) floor: Option<semver::Version>,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    releases: Vec<ReleaseNotes>,
    platforms: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct Entry {
    url: String,
    signature: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    bytes: Option<u64>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) version: String,
    pub(crate) releases: Vec<ReleaseNotes>,
    pub(crate) unlisted: bool,
    pub(crate) older: bool,
    pub(crate) url: String,
    pub(crate) signature: String,
    pub(crate) sha256: Option<[u8; 32]>,
    pub(crate) bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OfferError {
    NoStableRelease,
    Feed(String),
    Incompatible { version: String, min_native: String },
}

fn offered(version: &semver::Version, current: &semver::Version, switching: bool) -> bool {
    version > current || (switching && version != current)
}

pub(crate) fn allowed_url(url: &str, allow_loopback_http: bool) -> bool {
    url.starts_with("https://")
        || (allow_loopback_http
            && (url.starts_with("http://127.0.0.1:") || url.starts_with("http://[::1]:")))
}

fn listed(
    history: Vec<ReleaseNotes>,
    offered: &semver::Version,
    current: &semver::Version,
) -> (Vec<ReleaseNotes>, bool) {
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
                    semver::Version::parse(since).ok().is_none_or(|since| {
                        since > *current && !kept.iter().any(|(version, _)| *version == since)
                    })
                })
            }));
    (kept.into_iter().map(|(_, notes)| notes).collect(), unlisted)
}

fn hex_digest(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(digest)
}

pub(crate) fn parse_offer(
    body: &[u8],
    package: &Package,
    current: &semver::Version,
    switching: bool,
    allow_loopback_http: bool,
) -> Result<Option<Release>, OfferError> {
    let feed = OfferError::Feed;
    let manifest: Manifest = serde_json::from_slice(body)
        .map_err(|error| feed(format!("it isn’t a release: {error}")))?;
    let version = semver::Version::parse(&manifest.version)
        .map_err(|error| feed(format!("its version {} isn’t valid: {error}", manifest.version)))?;
    if !offered(&version, current, switching) {
        return Ok(None);
    }
    if let Some(floor) = package.floor.as_ref().filter(|&floor| version < *floor) {
        return Err(OfferError::Incompatible {
            version: manifest.version,
            min_native: floor.to_string(),
        });
    }
    let named = package.named;
    let entry = manifest
        .platforms
        .get(package.key)
        .ok_or_else(|| feed(format!("its release {version} has no {named}")))?;
    let entry = Entry::deserialize(entry)
        .map_err(|error| feed(format!("its release {version}’s {named} entry isn’t valid: {error}")))?;
    if !allowed_url(&entry.url, allow_loopback_http) {
        return Err(feed(format!(
            "its release {version} is not offered over HTTPS: {}",
            entry.url
        )));
    }
    let sha256 = entry
        .sha256
        .as_deref()
        .map(|text| {
            hex_digest(text).ok_or_else(|| {
                feed(format!("its release {version}’s {named} SHA-256 {text:?} isn’t 64 hex digits"))
            })
        })
        .transpose()?;
    if entry.bytes == Some(0) {
        return Err(feed(format!("its release {version}’s {named} declares no bytes")));
    }
    if package.digest && (sha256.is_none() || entry.bytes.is_none()) {
        return Err(feed(format!(
            "its release {version}’s {named} doesn’t declare its SHA-256 and size"
        )));
    }
    let (releases, unlisted) = listed(manifest.releases, &version, current);
    Ok(Some(Release {
        older: version < *current,
        version: manifest.version,
        releases,
        unlisted,
        url: entry.url,
        signature: entry.signature,
        sha256,
        bytes: entry.bytes,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{OfferError, Package, ReleaseNotes, listed, offered, parse_offer};

    pub(crate) fn windows() -> Package {
        Package {
            key: "windows-x86_64",
            named: "Windows build",
            digest: false,
            floor: Some(semver::Version::parse("0.1.1-nightly.20261202.0").unwrap()),
        }
    }

    pub(crate) fn appimage() -> Package {
        Package { key: "appimage-x86_64", named: "AppImage", digest: true, floor: None }
    }

    fn version(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    #[test]
    fn a_channel_switch_offers_the_chosen_channels_release_even_when_it_is_older() {
        let nightly = version("0.1.2-nightly.20261123.5");
        let stable = version("0.1.1");
        assert!(!offered(&stable, &nightly, false));
        assert!(offered(&stable, &nightly, true));
        assert!(offered(&nightly, &stable, false));
        assert!(offered(&version("0.1.2"), &nightly, false));
        assert!(!offered(&nightly, &nightly, true));
    }

    #[test]
    fn native_nightly_refuses_legacy_stable_and_accepts_native_stable_downgrade() {
        let package = windows();
        let floor = package.floor.clone().unwrap();
        let native_nightly = version("0.2.0-nightly.20261210.4");
        let feed_json = |ver: &str| {
            format!(
                r#"{{"version":"{ver}","platforms":{{"windows-x86_64":{{"url":"https://example.invalid/battleplan-{ver}-x64-setup.exe","signature":"c2ln"}}}}}}"#
            )
            .into_bytes()
        };
        let legacy_stable = parse_offer(&feed_json("0.1.0"), &package, &native_nightly, true, false);
        assert_eq!(
            legacy_stable.unwrap_err(),
            OfferError::Incompatible { version: "0.1.0".to_owned(), min_native: floor.to_string() }
        );
        let legacy_nightly = parse_offer(&feed_json("0.1.1-nightly.20261128.5145"), &package, &native_nightly, true, false);
        assert!(matches!(legacy_nightly, Err(OfferError::Incompatible { .. })));

        let native_stable = parse_offer(&feed_json("0.1.1"), &package, &native_nightly, true, false).unwrap().unwrap();
        assert_eq!(native_stable.version, "0.1.1");
        assert!(native_stable.older);
        assert_eq!((native_stable.sha256, native_stable.bytes), (None, None), "the Windows feed keeps its shape");

        let insecure = parse_offer(
            br#"{"version":"0.2.0","platforms":{"windows-x86_64":{"url":"http://example.invalid/setup.exe","signature":"c2ln"}}}"#,
            &package,
            &native_nightly,
            false,
            false,
        );
        assert!(matches!(insecure, Err(OfferError::Feed(msg)) if msg.contains("HTTPS")));
    }

    #[test]
    fn each_package_takes_only_its_own_entry_and_a_linux_entry_must_declare_its_digest_and_size() {
        let sha = "ab".repeat(32);
        let feed = |url: &str, sha: &str, bytes: &str| {
            format!(
                r#"{{"version":"0.2.0-nightly.20261202.5","platforms":{{
                    "appimage-x86_64":{{"url":"{url}","signature":"c2ln","sha256":"{sha}","bytes":{bytes}}},
                    "deb-amd64":{{"url":"https://example.invalid/battleplan_amd64.deb","signature":"c2ln","sha256":"{sha}","bytes":4}}}}}}"#
            )
            .into_bytes()
        };
        let current = version("0.1.9");
        let image = parse_offer(&feed("https://example.invalid/x86_64.AppImage", &sha, "4"), &appimage(), &current, false, false).unwrap().unwrap();
        assert_eq!((image.bytes, image.sha256, image.url.as_str()), (Some(4), Some([0xab; 32]), "https://example.invalid/x86_64.AppImage"));
        let refused = |body: Vec<u8>, package: &Package| match parse_offer(&body, package, &current, false, false) {
            Err(OfferError::Feed(why)) => why,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(refused(feed("http://example.invalid/x86_64.AppImage", &sha, "4"), &appimage()).contains("not offered over HTTPS"));
        assert!(refused(feed("https://example.invalid/x86_64.AppImage", "abc", "4"), &appimage()).contains("isn’t 64 hex digits"));
        assert!(refused(feed("https://example.invalid/x86_64.AppImage", &sha, "0"), &appimage()).contains("declares no bytes"));
        assert_eq!(refused(feed("https://example.invalid/x86_64.AppImage", &sha, "4"), &windows()), "its release 0.2.0-nightly.20261202.5 has no Windows build");
        let undeclared = br#"{"version":"0.2.0","platforms":{"appimage-x86_64":{"url":"https://example.invalid/a","signature":"c2ln"}}}"#.to_vec();
        assert!(refused(undeclared, &appimage()).contains("doesn’t declare its SHA-256 and size"));
    }

    #[test]
    fn an_app_several_releases_behind_lists_each_one_newest_first_and_names_a_gap() {
        let notes = |text: &str, since: Option<&str>| ReleaseNotes {
            version: text.into(),
            since: since.map(Into::into),
            date: None,
            changes: 1,
            highlights: None,
            more: None,
            pulls: Vec::new(),
        };
        let history = || {
            vec![
                notes("0.1.2-nightly.20261121.3", Some("0.1.2-nightly.20261120.2")),
                notes("0.1.2-nightly.20261123.5", Some("0.1.2-nightly.20261122.4")),
                notes("0.1.2-nightly.20261122.4", Some("0.1.2-nightly.20261121.3")),
            ]
        };
        let shown = |listed: (Vec<ReleaseNotes>, bool)| {
            let versions: Vec<_> = listed.0.into_iter().map(|notes| notes.version).collect();
            (versions, listed.1)
        };
        let offered = version("0.1.2-nightly.20261123.5");
        assert_eq!(
            shown(listed(history(), &offered, &version("0.1.2-nightly.20261121.3"))),
            (vec!["0.1.2-nightly.20261123.5".to_owned(), "0.1.2-nightly.20261122.4".to_owned()], false)
        );
        let behind = shown(listed(history(), &offered, &version("0.1.2-nightly.20261119.1")));
        assert_eq!((behind.0.len(), behind.1), (3, true));
        let switched = shown(listed(history(), &version("0.1.2-nightly.20261121.3"), &version("0.1.3-nightly.20261201.9")));
        assert_eq!(switched, (vec!["0.1.2-nightly.20261121.3".to_owned()], false));
        let mut skipped = history();
        skipped.retain(|notes| notes.version != "0.1.2-nightly.20261122.4");
        assert!(listed(skipped, &offered, &version("0.1.2-nightly.20261120.2")).1);
        assert!(listed(Vec::new(), &offered, &version("0.1.1")).1);
        assert!(!listed(vec![notes("0.1.2", None)], &version("0.1.2"), &version("0.1.1")).1);
    }
}
