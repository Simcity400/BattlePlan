use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::Arc;

use playback_frames::{Framed, Frames};
use recording::{Choices, Limits, Reader};
use replay_data::rows::{TableId, tables};
use viewer_counter_kit::combat_markers::{Held, LandCombatDefines, TintHeld, marker_tint};
use viewer_engagements::land_combat_math::{ScoreDefines, ScoreGap, combat_rows, conditions, member_values, side_scores};
use viewer_foundation::tables::rows;
use viewer_unit_reads::counter_status::{SupplyFrame, SupplyRatio, SupplyThresholds, supply_frame_for};

const K: u64 = 0x9e37_79b9_7f4a_7c15;

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn told(id: u64, value: u64) -> u64 {
    mix(mix(id.wrapping_add(K)) ^ value)
}

const TABLES: [TableId; 11] = [TableId::NavalCombats, TableId::NavalCombatParticipants, TableId::TaskForces, TableId::LandCombats, TableId::LandCombatDetails, TableId::LandCombatDivisions, TableId::Divisions, TableId::DivisionPanelStats, TableId::DivisionStatus, TableId::DivisionMovement, TableId::NavalCombatDetails];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize| args[at].parse::<i64>().expect("a number");
    let reader = Reader::open(Arc::new(std::fs::File::open(&args[0]).expect("the recording opens")), Limits::ASSIGNED).unwrap_or_else(|why| panic!("{why}"));
    let choices = Choices::default();
    let latest = reader.branches().runs.iter().filter(|run| run.first <= run.last).map(|run| run.id).max();
    let mut lines = Vec::new();
    for branch in &reader.branches().tips(&choices) {
        let line = reader.line(branch.id, &choices).unwrap_or_else(|why| panic!("{why}"));
        if !line.stretches.is_empty() {
            lines.push((branch.id, line));
        }
    }
    let other = args.get(10).map(|run| run.parse::<u32>().expect("a run"));
    let (main, line) = lines.iter().find(|(_, line)| line.stretches.iter().max_by_key(|held| held.last).map(|held| held.run).is_some_and(|run| other.map_or(Some(run) == latest, |asked| run.0 == asked))).or(lines.first()).expect("a history");
    let (first, last) = (line.stretches.iter().filter(|held| other.is_none_or(|run| held.run.0 == run)).map(|held| held.first).min().expect("hours"), line.stretches.iter().map(|held| held.last).max().expect("hours"));
    let part = i64::from(last - first + 1);
    let (from, to) = (first + (part * number(1) / number(2)) as i32, first + (part * (number(1) + 1) / number(2)) as i32 - 1);
    let scores = ScoreDefines { avoid_with_defence: number(3), avoid_without_defence: number(4), organisation_die: number(5) as i32 };
    let colors = [[0.0, 1.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [1.0, 1.0, 0.0, 1.0]];
    let defines = LandCombatDefines { colors, scores };
    let limits = SupplyThresholds { very_low: number(6), low: number(7), show: number(8) };
    let shown = args.get(9).map(|hour| hour.parse::<i32>().expect("an hour")).filter(|&hour| hour > 0);
    let frames = Frames::new(&reader, choices.clone());
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut told_by_app = 0_u64;
    let mut hour = shown.unwrap_or(from);
    let end = shown.unwrap_or(to);
    while hour <= end {
        let through = (hour + 23).min(end);
        for (at, framed) in frames.hours(*main, hour..=through, &TABLES, None) {
            let frame = match framed {
                Framed::Frame(frame) => frame,
                Framed::Gap(why) => {
                    writeln!(out, "{at} gap {why}").expect("written");
                    continue;
                }
                other => panic!("{at}: {other:?}"),
            };
            let mut looks: [BTreeMap<u64, u64>; 4] = Default::default();
            let details: BTreeMap<u64, _> = rows::<tables::LandCombatDetails>(&frame).expect("rows").rows().iter().map(|row| (row.combat, row)).collect();
            let members = rows::<tables::LandCombatDivisions>(&frame).expect("rows").rows();
            let values = member_values(&frame, members).expect("values");
            let held = conditions(&frame).expect("conditions");
            for combat in rows::<tables::LandCombats>(&frame).expect("rows").rows() {
                let own = combat_rows(members, combat.id);
                let start = if own.is_empty() { 0 } else { (own.as_ptr() as usize - members.as_ptr() as usize) / std::mem::size_of_val(&members[0]) };
                let tint = |defending: bool| {
                    let scores = details.get(&combat.id).map(|detail| side_scores(detail, replay_data::rows::land_combat_members(own, &values[start..start + own.len()]), &held, [&combat.attackers, &combat.defenders], defines.scores));
                    let whole = Held::Complete;
                    match marker_tint(scores, defending, &defines, TintHeld { details: whole, divisions: whole, panels: whole, members: whole }).0 {
                        None => 3,
                        Some(color) => colors.iter().position(|held| *held == color).expect("one of three") as u64,
                    }
                };
                // What is missing stands above the two colours, as `record.looks.ColourGap.number` has it.
                let scores = details.get(&combat.id).map(|detail| side_scores(detail, replay_data::rows::land_combat_members(own, &values[start..start + own.len()]), &held, [&combat.attackers, &combat.defenders], defines.scores));
                let gap = match scores {
                    None | Some(Ok(_)) => 0,
                    Some(Err(ScoreGap::Division(id))) => 1 << 4 | id << 8,
                    Some(Err(ScoreGap::MaximumStrength(id))) => 2 << 4 | id << 8,
                    Some(Err(ScoreGap::Member { side, division })) => 3 << 4 | u64::from(side) << 7 | division << 8,
                    Some(Err(ScoreGap::Numbers { side, division })) => 4 << 4 | u64::from(side) << 7 | division << 8,
                };
                looks[0].insert(combat.id, gap | tint(true) << 2 | tint(false));
            }
            for row in rows::<tables::DivisionStatus>(&frame).expect("rows").rows() {
                let crate_ = row.recorded_supply_ratio_bounds().map_or(5, |bounds| match supply_frame_for(SupplyRatio::from_bounds(bounds), limits) {
                    SupplyFrame::Frame(frame) => u64::from(2 - frame),
                    SupplyFrame::Hidden => 3,
                    SupplyFrame::Uncertain => 4,
                });
                looks[1].insert(row.division, crate_);
                looks[2].insert(row.division, u64::from(row.has_attrition()));
            }
            let fighting = engagement_fold::sides::naval_sides(&*frame).expect("sides").sides;
            for row in rows::<tables::NavalCombatDetails>(&frame).expect("rows").rows() {
                let lists = [0, 1].map(|side| fighting.get(&(row.combat, side)).and_then(|own| own.lists.as_ref()).map_or(&row.sides[usize::from(side)].summary.countries, |lists| &lists.0));
                told_by_app += u64::from(fighting.contains_key(&(row.combat, 0)));
                let folded = std::iter::once(lists[0].len() as u64).chain(lists[0].iter().chain(lists[1].iter()).map(|&country| u64::from(country))).fold(K, |sum, word| mix(sum.wrapping_mul(K) ^ word));
                looks[3].insert(row.combat, folded);
            }
            for (name, look) in ["colour", "crate", "over", "countries"].iter().zip(&looks) {
                let sum = look.iter().fold(0_u64, |sum, (&id, &value)| sum.wrapping_add(told(id, value)));
                writeln!(out, "{at} {name} {} {sum:016x}", look.len()).expect("written");
                if shown.is_some() {
                    for (id, value) in look {
                        writeln!(out, "  {id} {value}").expect("written");
                    }
                }
            }
        }
        reader.release_inactive_caches();
        hour = through + 1;
    }
    eprintln!("{told_by_app} naval battle hours whose lists engagement_fold tells");
}
