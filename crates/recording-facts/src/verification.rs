use std::io;

use replay_data::identity::{Identity, Verification, same_mod_id};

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
        let Verification::Partial { reason, unproven, .. } = &identity.verification else { continue };
        let dlc = unproven.dlc.iter().map(|id| format!("DLC {id}"));
        let mods = unproven.mods.iter().map(|id| {
            let name = identity.mods.iter().find(|layer| same_mod_id(&layer.id, id)).map_or(id.as_str(), |layer| layer.display_name.as_str());
            format!("mod {name}")
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::identity::Roster;

    #[test]
    fn a_partly_verified_session_withholds_only_its_named_layers() {
        let mut first = replay_identity::test_fixtures::identity();
        first.verification = Verification::Verified { launcher: first.roster(), memory: first.roster() };
        let mut second = first.clone();
        let unproven = Roster { dlc: Vec::new(), mods: vec![second.mods[0].id.clone()] };
        second.verification = Verification::Partial {
            reason: "the mod was mounted out of its expected priority order".into(),
            launcher: second.roster(),
            memory: second.roster(),
            unproven,
        };
        let mut warnings = Vec::new();
        check_verification("session 2", &second.verification, false, &mut warnings).unwrap();
        assert!(warnings[0].contains("session 2: the mod was mounted out of"), "{warnings:?}");
        assert_eq!(unverified(&first, [&first, &second]), None, "a partly verified session keeps the recording's names");
        let notice = partly_withheld(&first, [&first, &second]).unwrap();
        assert!(notice.contains(&format!("mod {}", second.mods[0].display_name)), "{notice}");
        assert!(notice.contains("out of its expected priority order"), "{notice}");
        let merged = second.with_sessions_unproven([&first, &second, &second]);
        let Verification::Partial { reason, .. } = &merged.verification else { unreachable!() };
        assert_eq!(reason, "the mod was mounted out of its expected priority order", "a session's reason is kept once");
        let merged = first.with_sessions_unproven([&first, &second]);
        assert_eq!(merged.verification.unproven().map(|roster| roster.mods.clone()), Some(vec![second.mods[0].id.clone()]));
        merged.validate().unwrap();
        second.verification = Verification::Unchecked;
        assert!(unverified(&first, [&first, &second]).is_some());
    }
}
