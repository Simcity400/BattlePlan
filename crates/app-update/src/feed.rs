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
