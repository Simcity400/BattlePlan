use crate::{Case, Draws};
use collector_certificates::slicing::{Changed, SliceFingerprints, SliceSelection, select_changed};
use std::{error::Error, fmt::Write as _};

const OWNERS: u32 = 48;

pub fn run(seeds: u64, hours: u64, case_path: &str, out: &str) -> Result<(), Box<dyn Error>> {
    let (mut case, mut text) = (Case::default(), String::new());
    case.word(seeds as u32);
    for seed in 0..seeds {
        let mut draws = Draws(seed * 977 + 5);
        writeln!(text, "seed {seed}")?;
        case.word(hours as u32);
        let mut prints = SliceFingerprints::new();
        let mut selection = SliceSelection::new();
        let mut changed = Changed::default();
        let mut hour = draws.below(1000) as i32 - 100;
        let mut held: Vec<Option<u64>> = (0..OWNERS).map(|_| Some(draws.below(3))).collect();
        let mut here: Vec<bool> = (0..OWNERS).map(|_| !draws.one_in(3)).collect();
        for _ in 0..hours {
            hour += if draws.one_in(12) { draws.below(40) as i32 } else { 1 };
            let kind = if draws.one_in(9) { draws.below(3) } else { seed % 3 };
            let force = draws.one_in(25);
            case.word(hour as u32);
            case.word(kind as u32);
            case.word(u32::from(force));
            let forgets = draws.one_in(40);
            case.word(u32::from(forgets));
            if forgets { prints.forget(); }
            match kind { 0 => selection.reset(hour, force), 1 => selection.reset_daily(hour, force), _ => selection.reset_hooked(hour, force) }
            let marks = if draws.one_in(3) { draws.below(4) } else { 0 };
            let mut ids: Vec<u32> = (0..marks).map(|_| draws.below(OWNERS.into()) as u32).collect();
            let epoch = match draws.below(8) { 0 => None, 1 => Some(draws.below(5)), _ => Some(9) };
            let asks = kind == 2 && !draws.one_in(4);
            case.word(u32::from(asks));
            if asks {
                select_changed(&mut selection, &mut prints, &mut changed, |push| { ids.iter().for_each(|&id| push(id as usize)); epoch }, draws.below(8) / 7);
                case.word(u32::from(changed.certified));
                case.word(ids.len() as u32);
                ids.iter().for_each(|&id| case.word(id));
            } else { ids.clear(); }
            let mut steps = Vec::new();
            for owner in 0..OWNERS {
                if draws.one_in(30) { here[owner as usize] ^= true; }
                if draws.one_in(20) { held[owner as usize] = if draws.one_in(6) { None } else { Some(draws.below(3)) }; }
                if draws.one_in(60) { steps.push((3, owner, None, false)); }
                if here[owner as usize] { steps.push(((seed / 3 % 3) as u32, owner, held[owner as usize], draws.one_in(5))); }
                if draws.one_in(70) { steps.push((4, owner, None, false)); }
            }
            case.word(steps.len() as u32);
            for &(step, owner, print, drifts) in &steps {
                case.word(step);
                case.word(owner);
                case.word(u32::from(print.is_some()));
                case.long(print.unwrap_or(0));
                case.word(u32::from(drifts));
                match step {
                    0 => selection.scan(&mut prints, owner, print),
                    1 => selection.scan_marking(&mut prints, owner, print),
                    2 => selection.scan_lazily(&mut prints, owner, || drifts),
                    3 => selection.mark(owner),
                    _ => { selection.select(owner); }
                }
            }
            let complete = !draws.one_in(15);
            case.word(u32::from(complete));
            selection.finish_pass(&mut prints, complete);
            let bits = |keep: &dyn Fn(u32) -> bool| (0..OWNERS).map(|owner| if keep(owner) { '1' } else { '.' }).collect::<String>();
            write!(text, "{hour} {} {} {}", bits(&|owner| selection.contains(owner)), bits(&|owner| selection.live(owner)), bits(&|owner| asks && changed.carries(owner)))?;
            write!(text, " {} {} {} {} {}", u8::from(selection.reads_any()), selection.carried(), selection.early_count, selection.marked_count, selection.marked_early())?;
            let tracks = draws.one_in(2);
            case.word(u32::from(tracks));
            if tracks {
                selection.track_reads();
                for owner in 0..OWNERS {
                    let read = selection.contains(owner) && !draws.one_in(6);
                    case.word(u32::from(read));
                    if read { selection.mark_read(owner); }
                }
            }
            writeln!(text, " {} {}", bits(&|owner| selection.reads(owner)), selection.read_owners().map(|owner| owner.to_string()).collect::<Vec<_>>().join(","))?;
            let extends = draws.one_in(6);
            case.word(u32::from(extends));
            if extends {
                let mut more = SliceSelection::new();
                more.extend_reads(&selection, |owner| owner % 7 == 3);
                writeln!(text, "more {} {} {}", bits(&|owner| more.contains(owner)), more.early_count, more.marked_count)?;
            }
        }
    }
    std::fs::write(case_path, case.0)?;
    std::fs::write(out, text)?;
    Ok(())
}
