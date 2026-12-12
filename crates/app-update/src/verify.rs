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

#[cfg(test)]
mod tests {
    use super::{WHOLE_FILE, package};
    use crate::{feed::Release, test_signer::EphemeralKey};
    use sha2::{Digest, Sha256};

    fn release(signature: String, version: &str, declared: Option<&[u8]>) -> Release {
        Release {
            version: version.to_owned(),
            releases: Vec::new(),
            unlisted: false,
            older: false,
            url: "https://example.invalid/package".to_owned(),
            signature,
            sha256: declared.map(|bytes| Sha256::digest(bytes).into()),
            bytes: declared.map(|bytes| bytes.len() as u64),
        }
    }

    #[test]
    fn a_package_is_held_to_its_signature_its_bound_version_and_any_size_and_digest_its_feed_declares() {
        let signer = EphemeralKey::from_seed([0x42; 32], [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
        let other = EphemeralKey::from_seed([0x99; 32], [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
        let key = signer.public_key_b64();
        let payload = b"synthetic-battleplan-package";
        let signed = |comment: &str| signer.sign_prehashed(payload, comment);
        let good = signed("timestamp:1733120000\tversion:0.2.0");
        for declared in [None, Some(&payload[..])] {
            assert_eq!(package(&key, &release(good.clone(), "0.2.0", declared), payload), Ok(()));
            assert!(package(&key, &release(good.clone(), "0.2.0", declared), b"tampered-battleplan-package!").is_err());
            assert!(package(&other.public_key_b64(), &release(good.clone(), "0.2.0", declared), payload).is_err());
            let wrong_version = package(&key, &release(good.clone(), "0.2.1", declared), payload).unwrap_err();
            assert!(wrong_version.contains("0.2.0") && wrong_version.contains("0.2.1"), "{wrong_version}");
            let whole_file = signer.sign_whole_file(payload, "timestamp:1733120000\tversion:0.2.0");
            assert_eq!(package(&key, &release(whole_file, "0.2.0", declared), payload), Err(WHOLE_FILE.to_owned()), "a whole-file signature is refused by name, even when it is genuine");
            let unversioned = package(&key, &release(signed("timestamp:1733120000\tfile:setup.exe"), "0.2.0", declared), payload).unwrap_err();
            assert!(unversioned.contains("names no version"), "{unversioned}");
            assert!(package(&key, &release("bm90LWEtc2ln".to_owned(), "0.2.0", declared), payload).unwrap_err().contains("its signature isn’t valid"));
        }
        let longer = package(&key, &release(good.clone(), "0.2.0", Some(b"short")), payload).unwrap_err();
        assert_eq!(longer, format!("it is {} bytes, not the 5 its feed declares", payload.len()));
        let mut same_size = payload.to_vec();
        same_size[0] ^= 1;
        assert_eq!(package(&key, &release(good, "0.2.0", Some(&same_size)), payload), Err("its SHA-256 isn’t the one its feed declares".to_owned()));
    }
}
