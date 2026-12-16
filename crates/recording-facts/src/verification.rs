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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::identity::{Loaded, Roster};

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
            loaded: Loaded { unproven, ..Loaded::default() },
        };
        let mut warnings = Vec::new();
        check_verification("session 2", &second.verification, false, &mut warnings).unwrap();
        assert!(warnings[0].contains("session 2: the mod was mounted out of"), "{warnings:?}");
        assert_eq!(unverified(&first, [&first, &second]), None, "a partly verified session keeps the recording's names");
        let notice = partly_withheld(&first, [&first, &second]).unwrap();
        assert!(notice.contains(&format!("mod {}", second.mods[0].display_name)), "{notice}");
        assert!(notice.contains("out of its expected priority order"), "{notice}");
        let merged = second.with_sessions_loaded([&first, &second, &second]);
        let Verification::Partial { reason, .. } = &merged.verification else { unreachable!() };
        assert_eq!(reason, "the mod was mounted out of its expected priority order", "a session's reason is kept once");
        let merged = first.with_sessions_loaded([&first, &second]);
        assert_eq!(merged.verification.unproven().map(|roster| roster.mods.clone()), Some(vec![second.mods[0].id.clone()]));
        merged.validate().unwrap();
        let mut left_out = first.clone();
        left_out.verification = Verification::Partial {
            reason: "the game did not load a mod".into(),
            launcher: left_out.roster(),
            memory: left_out.roster(),
            loaded: Loaded { absent: Roster { dlc: Vec::new(), mods: vec![first.mods[0].id.clone()] }, ..Loaded::default() },
        };
        let agreed = left_out.with_sessions_loaded([&left_out, &left_out]);
        assert_eq!(agreed.verification.loaded().map(|loaded| (loaded.absent.mods.clone(), loaded.unproven.mods.is_empty())), Some((vec![first.mods[0].id.clone()], true)), "sessions that agree the game left a mod out follow the game");
        let split = first.with_sessions_loaded([&first, &left_out]);
        let Verification::Partial { reason, loaded, .. } = &split.verification else { panic!("{:?}", split.verification) };
        assert_eq!((loaded.unproven.mods.clone(), loaded.absent.mods.is_empty()), (vec![first.mods[0].id.clone()], true), "a mod only some sessions loaded is withheld across the recording");
        assert!(reason.contains(&format!("sessions of this recording loaded mod {} differently", first.mods[0].id)), "{reason}");
        assert_eq!(loaded.shadowed.mods, [first.mods[0].id.clone()], "the pack was written while the first session had the mod proven, so its dropped copies are unknown");
        split.validate().unwrap();
        let mut reordered = first.clone();
        let ids: Vec<String> = first.mods.iter().map(|layer| layer.id.clone()).collect();
        reordered.verification = Verification::Partial {
            reason: "the game left a mod out and mounted the rest in its own order".into(),
            launcher: reordered.roster(),
            memory: reordered.roster(),
            loaded: Loaded {
                absent: Roster { dlc: Vec::new(), mods: vec![ids[0].clone()] },
                order: Roster { dlc: Vec::new(), mods: ids[1..].iter().rev().cloned().collect() },
                ..Loaded::default()
            },
        };
        reordered.validate().unwrap();
        let resumed = reordered.with_sessions_loaded([&reordered, &first]);
        resumed.validate().expect("a mod a later session loaded rejoins the game's order, so the recording still opens");
        assert!(resumed.verification.unproven().is_some_and(|roster| roster.mods.contains(&ids[0])));
        assert!(resumed.verification.loaded().is_some_and(|loaded| loaded.shadowed.mods.is_empty()), "a mod the first session left out was packed whole, so nothing it replaced was dropped");
        let mut swapped = first.clone();
        swapped.verification = Verification::Partial {
            reason: "the game mounted the mods in its own order".into(),
            launcher: swapped.roster(),
            memory: swapped.roster(),
            loaded: Loaded { order: Roster { dlc: Vec::new(), mods: ids.iter().rev().cloned().collect() }, ..Loaded::default() },
        };
        let mut left_out = reordered;
        let Verification::Partial { loaded, .. } = &mut left_out.verification else { unreachable!() };
        loaded.order.mods = Vec::new();
        let merged = left_out.with_sessions_loaded([&left_out, &swapped, &swapped]);
        merged.validate().unwrap();
        assert_eq!(merged.verification.unproven().map(|roster| roster.mods.clone()), Some(vec![ids[0].clone()]), "a returning mod takes the place the session that mounted it gave it, so identical later sessions agree");
        let mut unread = first.clone();
        unread.mods[1].hash = WITHHELD_LAYER_HASH;
        unread.verification = Verification::Partial {
            reason: format!("mod {} is recorded without its game facts: its folder links outside itself", unread.mods[1].display_name),
            launcher: unread.roster(),
            memory: unread.roster(),
            loaded: Loaded::default(),
        };
        let notice = partly_withheld(&unread, [&unread]).unwrap();
        assert!(notice.starts_with(&format!("Names and definitions from mod {} are withheld", unread.mods[1].display_name)), "a mounted mod recorded without its facts is named as withheld: {notice}");
        unread.verification = Verification::Partial {
            reason: "the game did not load a mod".into(),
            launcher: unread.roster(),
            memory: unread.roster(),
            loaded: Loaded { absent: Roster { dlc: Vec::new(), mods: vec![unread.mods[1].id.clone()] }, ..Loaded::default() },
        };
        let notice = partly_withheld(&unread, [&unread]).unwrap();
        assert!(notice.contains("nothing is withheld"), "a mod the game left out withholds nothing: {notice}");
        second.verification = Verification::Unchecked;
        assert!(unverified(&first, [&first, &second]).is_some());
    }
}
