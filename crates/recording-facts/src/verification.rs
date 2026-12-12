use std::io;

use replay_data::identity::{Identity, Verification};

pub const WITHHELD: &str = "The game content this recording was made with could not be verified, so names and definitions read from it are withheld";

pub fn check_verification(context: &str, state: &Verification, allow_unverified: bool, warnings: &mut Vec<String>) -> io::Result<()> {
    let reason = match state {
        Verification::Verified { .. } => return Ok(()),
        Verification::Unverified { reason, .. } => reason.as_str(),
        Verification::Unchecked => "the collector did not verify the loaded content roster",
    };
    if !allow_unverified {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} has unverified content: {reason}; --allow-unverified-content permits viewing with a persistent warning"),
        ));
    }
    warnings.push(format!("UNVERIFIED CONTENT — {context}: {reason}"));
    Ok(())
}

pub fn unverified<'a>(recording: &Identity, sessions: impl IntoIterator<Item = &'a Identity>) -> Option<String> {
    let mut warnings = Vec::new();
    let _ = check_verification("recording", &recording.verification, true, &mut warnings);
    for session in sessions {
        let _ = check_verification("session", &session.verification, true, &mut warnings);
    }
    (!warnings.is_empty()).then(|| format!("{WITHHELD}: {}", warnings.join("; ")))
}
