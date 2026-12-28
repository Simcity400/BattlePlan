use crate::{Case, Draws};
use collector_metadata::roster::{MountLayer, OrderNote, parity::{Sampled, roster}};
use replay_identity::{Dlc, Identity, Mod, Verification};
use std::{error::Error, fmt::Write as _};

fn texts(case: &mut Case, rows: &[Vec<u8>]) { case.word(rows.len() as u32); rows.iter().for_each(|row| case.bytes(row)); }
fn names(case: &mut Case, rows: &[String]) { case.word(rows.len() as u32); rows.iter().for_each(|row| case.bytes(row.as_bytes())); }

pub fn put_verification(text: &mut String, found: &Verification) {
    let list = |ids: &[String]| ids.join(",");
    match found {
        Verification::Unchecked => text.push_str("unchecked"),
        Verification::Verified { memory, .. } => write!(text, "verified {} {}", list(&memory.dlc), list(&memory.mods)).unwrap(),
        Verification::Unverified { reason, memory, .. } => write!(text, "unverified {reason} [{}] [{}]", list(&memory.dlc), list(&memory.mods)).unwrap(),
        Verification::Partial { reason, memory, loaded, .. } => {
            write!(text, "partial {reason} [{}] [{}]", list(&memory.dlc), list(&memory.mods)).unwrap();
            for roster in [&loaded.unproven, &loaded.absent, &loaded.order] { write!(text, " {} / {};", list(&roster.dlc), list(&roster.mods)).unwrap(); }
        }
    }
}
pub fn identity(dlc: &[String], mods: &[String]) -> Identity {
    Identity {
        game_version: "test".into(), exe_hash: [0; 32], exe_size: 1, vanilla_hash: [0; 32],
        dlc: dlc.iter().map(|id| Dlc { id: id.clone(), hash: [0; 32], declared_checksum: None }).collect(),
        mods: mods.iter().map(|id| Mod { id: id.clone(), display_name: id.clone(), declared_version: String::new(), hash: [0; 32] }).collect(),
        coverage_policy: 1, language: "english".into(), recorder_version: "test".into(), collector_hash: [0; 32], verification: Verification::Unchecked,
    }
}

pub fn run(seeds: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    let (mut case, mut text) = (Case::default(), String::new());
    case.word(seeds as u32);
    for seed in 0..seeds {
        let mut draws = Draws(seed * 131 + 17);
        let calm = draws.one_in(3);
        let odd = |draws: &mut Draws, n: u64| !calm && draws.one_in(n);
        let mut stack: Vec<(String, Option<MountLayer>)> = Vec::new();
        for at in 0..draws.below(5) { stack.push((format!("C:/mods/m{at}"), Some(MountLayer::Mod(format!("m{at}"))))); }
        for at in 0..draws.below(5) { stack.push((format!("F:/game/dlc/dlc{at}_x"), Some(MountLayer::Dlc(format!("dlc{at}_x"))))); }
        if odd(&mut draws, 4) { stack.push(("C:/windows/system32/../system32".into(), Some(MountLayer::Mod("real".into())))); }
        stack.push(("F:/game".into(), None));
        let ids = |dlc: bool| stack.iter().rev().filter_map(|(_, layer)| match layer { Some(MountLayer::Dlc(id)) if dlc => Some(id.clone()), Some(MountLayer::Mod(id)) if !dlc => Some(id.clone()), _ => None }).collect::<Vec<_>>();
        let (mut dlc, mut mods) = (ids(true), ids(false));
        let mut files: Vec<String> = mods.iter().map(|id| format!("{id}.mod")).collect();
        let mut descriptors = [dlc.iter().map(|id| format!("dlc/{id}/{id}.dlc")).collect::<Vec<_>>(), files.iter().map(|file| format!("mod/{file}")).collect()];
        let mut mounts: Vec<String> = stack.iter().map(|(path, _)| path.replace("/system32/../system32", "/system32")).collect();
        let mut expected: Vec<String> = stack.iter().map(|(path, _)| path.clone()).collect();
        let mut layers: Vec<Option<MountLayer>> = stack.iter().map(|(_, layer)| layer.clone()).collect();
        for _ in 0..if calm { draws.below(2) } else { draws.below(4) } {
            let (at, other) = (draws.below(mounts.len() as u64) as usize, draws.below(mounts.len() as u64) as usize);
            match draws.below(12) {
                0 | 1 => mounts.swap(at, other),
                2 => { mounts.remove(at); if mounts.is_empty() { mounts.push("F:/game".into()); } }
                3 => mounts.insert(at, "D:/unknown".into()),
                4 => { let one = mounts[at].clone(); mounts.insert(other, one) }
                5 => mounts[at] = mounts[at].replace('/', "\\").to_uppercase(),
                6 => mounts[at] = format!("//?/{}", mounts[at]),
                7 => { let place = at.min(expected.len() - 1); expected[place] = format!("{}.zip\n{}", expected[place], expected[place]); }
                8 => { let (a, b) = (at.min(expected.len() - 1), other.min(expected.len() - 1)); expected[a] = expected[b].clone(); }
                9 => { let (a, b) = (at.min(expected.len() - 1), other.min(expected.len() - 1)); expected.swap(a, b); layers.swap(a, b); }
                10 => { let place = at.min(expected.len() - 1); expected[place].clear(); }
                _ => { let place = at.min(expected.len() - 1); let extra = expected[other.min(expected.len() - 1)].clone(); expected[place] = format!("{}\n{extra}", expected[place]); }
            }
        }
        if odd(&mut draws, 12) { layers.pop(); }
        if odd(&mut draws, 20) { expected.clear(); layers.clear(); }
        if odd(&mut draws, 12) { files.pop(); }
        if odd(&mut draws, 12) { files.push("other.mod".into()); mods.push("other".into()); }
        if odd(&mut draws, 14) && !dlc.is_empty() { let one = dlc[0].clone(); dlc.push(one); }
        if odd(&mut draws, 14) { dlc.push("dlc9_y".into()); }
        for kind in 0..2 {
            if odd(&mut draws, 12) { descriptors[kind].pop(); }
            if odd(&mut draws, 14) { let one = ["C:/game/dlc/a/a.dlc", "dlc/../a.dlc", "mod/a\u{1}.mod", "mod/a", "", "dlc//a.dlc", "dlc\\dlc7_z\\a.dlc", "mod/\u{85}.mod"][draws.below(8) as usize]; descriptors[kind].push(one.into()); }
            if odd(&mut draws, 14) && !descriptors[kind].is_empty() { let one = descriptors[kind][0].clone(); descriptors[kind].push(one); }
        }
        let mut rows = descriptors.map(|kind| kind.into_iter().map(|descriptor| (b"name \"\xff\"".to_vec(), descriptor.into_bytes(), !odd(&mut draws, 10))).collect::<Vec<_>>());
        if odd(&mut draws, 20) { rows[0].push((b"n".to_vec(), b"dlc/a\xff/a.dlc".to_vec(), true)); }
        let filters: Vec<Vec<u8>> = rows[0].iter().filter(|_| odd(&mut draws, 6)).map(|row| row.1.clone()).collect();
        let mut given = Sampled {
            sampled: !odd(&mut draws, 25), hour: if odd(&mut draws, 20) { None } else { Some(draws.below(99999) as i32) },
            texts: [filters, vec![b"mod/x.mod".to_vec()], mounts.iter().map(|mount| mount.clone().into_bytes()).collect()], rows,
            outcomes: std::array::from_fn(|_| if odd(&mut draws, 30) { 1 + draws.below(2) as u32 } else { 0 }),
        };
        if odd(&mut draws, 25) { given.texts[2].push(b"C:/\xfe".to_vec()); }
        if !given.sampled { given.hour = None; }
        for (at, outcome) in given.outcomes.iter().enumerate() { if *outcome == 2 { match at { 0 | 1 => given.texts[at].clear(), 4 => given.texts[2].clear(), _ => given.rows[at - 2].clear() } } }
        let notes: Vec<OrderNote> = (0..if odd(&mut draws, 4) { 1 + draws.below(2) } else { 0 }).map(|_| OrderNote { text: "an odd descriptor".into(), whole: draws.one_in(3), ..OrderNote::default() }).collect();

        case.word(u32::from(given.sampled));
        case.word(u32::from(given.hour.is_some()));
        case.word(given.hour.unwrap_or(0) as u32);
        given.texts.iter().for_each(|rows| texts(&mut case, rows));
        for rows in &given.rows { case.word(rows.len() as u32); for (name, descriptor, active) in rows { case.bytes(name); case.bytes(descriptor); case.word(u32::from(*active)); } }
        given.outcomes.iter().for_each(|outcome| case.word(*outcome));
        for list in [&dlc, &mods, &expected, &files] { names(&mut case, list); }
        case.word(layers.len() as u32);
        for layer in &layers { let (kind, id) = match layer { None => (0, ""), Some(MountLayer::Dlc(id)) => (1, id.as_str()), Some(MountLayer::Mod(id)) => (2, id.as_str()) }; case.word(kind); case.bytes(id.as_bytes()); }
        case.word(notes.len() as u32);
        for note in &notes { case.bytes(note.text.as_bytes()); case.word(u32::from(note.whole)); }

        let sample = roster(&given);
        let mut identity = identity(&dlc, &mods);
        let _ = sample.verify(&mut identity, &expected, &layers, &files, &notes);
        write!(text, "{seed} ")?;
        put_verification(&mut text, &identity.verification);
        writeln!(text, " {}", serde_json::to_string(&sample.diagnostics(&expected, &identity.verification))?)?;
    }
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
