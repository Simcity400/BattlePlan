use std::io;

pub(crate) fn language_of(identity: &replay_recording::identity::Identity) -> String {
    let language = &identity.language;
    language.strip_prefix("l_").unwrap_or(language).to_owned()
}

pub use recorded_content::check_verification;

pub(crate) fn check_identities<'a>(
    recording: &replay_recording::identity::Identity,
    sessions: impl IntoIterator<Item = &'a replay_recording::identity::Identity>,
    allow_unverified: bool,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    check_verification("recording", &recording.verification, allow_unverified, warnings)?;
    for session in sessions {
        check_verification("session", &session.verification, allow_unverified, warnings)?;
    }
    Ok(())
}
