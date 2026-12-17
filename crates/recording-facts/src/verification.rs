use std::io;

use replay_data::identity::{Identity, Verification, WITHHELD_LAYER_HASH, same_mod_id};

pub const WITHHELD: &str = "The game content this recording was made with could not be verified, so names and definitions read from it are withheld";

pub fn check_verification(context: &str, state: &Verification, allow_unverified: bool, warnings: &mut Vec<String>) -> io::Result<()> {
    let reason = match state {
        Verification::Verified { .. } => return Ok(()),
        Verification::Partial { reason, .. } => {
            warnings.push(format!("PARTLY VERIFIED CONTENT — {context}: {reason}"));
            return Ok(());
        }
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
    for (context, identity) in std::iter::once(("recording", recording)).chain(sessions.into_iter().map(|session| ("session", session))) {
        if let Some(reason) = identity.verification.whole_stack_reason() {
            warnings.push(format!("UNVERIFIED CONTENT — {context}: {reason}"));
        }
    }
    (!warnings.is_empty()).then(|| format!("{WITHHELD}: {}", warnings.join("; ")))
}

pub fn partly_withheld<'a>(recording: &'a Identity, sessions: impl IntoIterator<Item = &'a Identity>) -> Option<String> {
    let mut names = Vec::new();
    let mut reasons = Vec::new();
    for identity in std::iter::once(recording).chain(sessions) {
        let Verification::Partial { reason, loaded, .. } = &identity.verification else { continue };
        let dlc = loaded.unproven.dlc.iter().map(|id| format!("DLC {id}"));
        let unproven = loaded.unproven.mods.iter().filter_map(|id| identity.mods.iter().find(|layer| same_mod_id(&layer.id, id)));
        let unread = identity.mods.iter().filter(|layer| layer.hash == WITHHELD_LAYER_HASH && !loaded.absent(false, &layer.id));
        let mods = unproven.chain(unread).map(|layer| format!("mod {}", layer.display_name));
        for name in dlc.chain(mods) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if !reasons.contains(reason) {
            reasons.push(reason.clone());
        }
    }
    if reasons.is_empty() {
        return None;
    }
    Some(if names.is_empty() {
        format!("The game's content was checked with notes, and nothing is withheld: {}", reasons.join("; "))
    } else {
        format!("Names and definitions from {} are withheld: {}", names.join(", "), reasons.join("; "))
    })
}
