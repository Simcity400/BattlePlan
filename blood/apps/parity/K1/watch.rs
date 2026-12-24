use crate::Draws;
use collector_hooks::{dirty_set::DirtySet, watch_registry::WatchRegistry};
use std::{collections::{BTreeSet, HashMap}, error::Error, fmt::Write as _};

pub const FEW: u64 = 60;

fn put(out: &mut Vec<u8>, words: &[u32]) { words.iter().for_each(|word| out.extend_from_slice(&word.to_le_bytes())); }

fn summed(ids: &BTreeSet<u32>) -> String {
    let bytes: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
    format!("{}:{:08x}", ids.len(), crc32fast::hash(&bytes))
}

struct Look { touched: Vec<u32>, all: bool }

fn truth(looks: &[Look], window: usize) -> String {
    let Some(from) = looks.len().checked_sub(window) else { return "*".into() };
    let looks = &looks[from..];
    if looks.iter().any(|look| look.all) { return "*".into() }
    let crowded = if looks.iter().any(|look| look.touched.len() as u64 > FEW) { "~" } else { "" };
    format!("{crowded}{}", summed(&looks.iter().flat_map(|look| look.touched.iter().copied()).collect()))
}

pub fn run(seeds: u32, looks: u32, case: &str, out: &str) -> Result<(), Box<dyn Error>> {
    let (mut cases, mut text) = (Vec::new(), String::new());
    put(&mut cases, &[seeds, looks]);
    for seed in 0..seeds {
        let mut draws = Draws(u64::from(seed) * 7919 + 5);
        let by_key = seed % 3 != 0;
        let calm = seed % 4 == 3;
        let nearby = 1 + draws.below(if by_key { 6000 } else { 3000 }) as u32;
        let drift = if by_key && calm { 1 + draws.below(40) as u32 } else { 0 };
        let universe = nearby + drift * looks;
        let address = |one: u32| 0x1_4000_0000_usize + one as usize * 0x90;
        let registry = match seed % 3 { 1 => WatchRegistry::new(), _ => WatchRegistry::marking() };
        let set = DirtySet::new();
        registry.offer(universe as usize / 8);
        set.offer(universe as usize / 2);
        registry.boundary(false);
        set.boundary(false);
        registry.set_enabled(true);
        set.set_enabled(true);
        put(&mut cases, &[u32::from(by_key), universe]);
        let mut held: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut list_epoch = None;
        let mut touched_since: HashMap<u32, bool> = HashMap::new();
        let mut past: Vec<Look> = Vec::new();
        for look in 0..looks {
            let base = look * drift;
            let most = if draws.below(40) == 0 { u64::from(nearby) } else { FEW };
            let touches: Vec<u32> = (0..draws.below(most)).map(|_| base + draws.below(u64::from(nearby)) as u32).collect();
            let every = draws.below(25) == 0 && !calm;
            let lost = draws.below(30) == 0 && !calm;
            for &one in &touches {
                if by_key { drop(registry.notify(address(one))) } else { drop(set.notify(one as usize)) }
                touched_since.insert(one, true);
            }
            if every { if by_key { drop(registry.notify_every()) } else { drop(set.notify_every()) } }
            let window = 1 + if draws.below(4) == 0 { draws.below(200) } else { draws.below(40) } as usize;
            put(&mut cases, &[u32::from(every || lost), window as u32, touches.len() as u32]);
            put(&mut cases, &touches);
            past.push(Look { touched: touches, all: every || lost });
            registry.boundary(lost);
            set.boundary(lost);
            let from = draws.below(u64::from(nearby)) as u32;
            let asked: Vec<u32> = (0..(draws.below(400) as u32).min(nearby)).map(|nth| base + (from + nth) % nearby).collect();
            put(&mut cases, &[asked.len() as u32]);
            put(&mut cases, &asked);
            let mut dirty: BTreeSet<u32> = BTreeSet::new();
            let epoch = if by_key { registry.take(|at| { dirty.insert(((at - address(0)) / 0x90) as u32); }) } else { set.take(|id| { dirty.insert(id as u32); }) };
            let vouched = epoch.is_some() && epoch == list_epoch;
            if !by_key {
                if !vouched { held.clear() }
                for one in &dirty { held.remove(one); }
            }
            for &one in &asked {
                let truth = touched_since.get(&one).is_some_and(|touched| !touched) && !every && !lost;
                let carried = if by_key {
                    let now = registry.sequence(address(one));
                    let carried = now.is_some() && held.get(&one).copied() == now;
                    match now { Some(now) => held.insert(one, now), None => held.remove(&one) };
                    carried
                } else {
                    let carried = epoch.is_some() && held.contains_key(&one);
                    if epoch.is_some() { held.insert(one, (0, 0)); }
                    carried
                };
                text.push(match (truth, carried) { (true, true) => 's', (true, false) => 'r', (false, false) => 't', (false, true) => '!' });
            }
            if every || lost { touched_since.clear(); }
            for one in asked { touched_since.insert(one, false); }
            let last = past.last().unwrap();
            let strange = dirty.iter().filter(|one| !last.touched.contains(one)).count();
            write!(text, " | {} | {} | ", truth(&past, 1), truth(&past, window))?;
            if vouched { write!(text, "{} {strange}", dirty.len())? } else { text.push('-') }
            list_epoch = epoch;
            text.push('\n');
            registry.offer(registry.registered());
            set.offer(universe as usize);
            registry.collect();
            set.collect();
        }
    }
    std::fs::write(case, cases)?;
    std::fs::write(out, text)?;
    Ok(())
}
