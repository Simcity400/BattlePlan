use crate::feed::Release;
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};

pub(crate) const WHOLE_FILE: &str = "its signature signs the whole file rather than its BLAKE2b-512 hash, which this updater refuses";

fn minisign_text(encoded: &str, what: &str) -> Result<String, String> {
    STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .ok_or_else(|| format!("its {what} isn’t base64-wrapped minisign text"))
}

pub(crate) fn package(public_key_b64: &str, release: &Release, package: &[u8]) -> Result<(), String> {
    let key = PublicKey::decode(&minisign_text(public_key_b64, "public key")?)
        .map_err(|error| format!("this build’s updater key isn’t valid: {error}"))?;
    let signature = Signature::decode(&minisign_text(&release.signature, "signature")?)
        .map_err(|error| format!("its signature isn’t valid: {error}"))?;
    let mut stream = key.verify_stream(&signature).map_err(|error| match error {
        minisign_verify::Error::UnsupportedLegacyMode => WHOLE_FILE.to_owned(),
        error => format!("it failed signature verification: {error}"),
    })?;
    if let Some(bytes) = release.bytes.filter(|&bytes| bytes != package.len() as u64) {
        return Err(format!("it is {} bytes, not the {bytes} its feed declares", package.len()));
    }
    if release.sha256.is_some_and(|sha256| Sha256::digest(package).as_slice() != sha256) {
        return Err("its SHA-256 isn’t the one its feed declares".to_owned());
    }
    stream.update(package);
    stream.finalize().map_err(|error| format!("it failed signature verification: {error}"))?;
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
        .ok_or("its signature names no version, which this updater requires")?;
    let bound = semver::Version::parse(signed)
        .is_ok_and(|signed| semver::Version::parse(&release.version).is_ok_and(|offered| offered == signed));
    if !bound {
        return Err(format!(
            "its signature is for version {signed}, not the {} its feed offers",
            release.version
        ));
    }
    Ok(())
}
