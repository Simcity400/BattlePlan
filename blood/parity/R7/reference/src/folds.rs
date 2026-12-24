use crate::tell::{Tell, answer, bit, list, maybe, word_behind};
use crate::{TABLES, asked_hours};
use engagement_fold::fold::{ICON_KINDS, KINDS, Recording, icon_hour, sides_of};
use engagement_fold::engaged::{Added, Engaged};
use engagement_fold::form::AtHour;
use engagement_fold::naval_icons::{admitted, censuses, convoy_variant};
use engagement_fold::sides::{recorded_bytes, settle};
use replay::campaign::recorded::{Recorded, Which};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

pub fn folds(path: &str, hours: &str, options: &[String]) -> String {
    let recorded = Recorded::open_as(std::path::Path::new(path), Which::Newest).expect("the recording opens");
    let steps: i32 = word_behind(options, "--steps").map_or(30, |word| word.parse().expect("a number"));
    let mut tell = Tell::new(options);
    for asked in asked_hours(hours, options) {
        let span = *recorded.index.iter().find(|span| span.run.0 == asked.run && span.first_hour <= asked.hour && asked.hour <= span.last_hour).expect("the hour is recorded");
        let mut fold = Recording::new(asked.hour % 2 == 0);
        for step in 0..steps {
            let hour = asked.hour + step;
            if hour > span.last_hour {
                break;
            }
            let frame = recorded.frame(&span, hour, TABLES).expect("a frame");
            let at = format!("{} {}+{step}", asked.run, asked.hour);
            if step % 13 == 11 {
                fold.hour(hour, None, false, false);
            } else if step % 19 == 17 {
                fold.advance_steady(hour);
            } else {
                fold.hour(hour, Some(&frame), step % 17 == 9, step % 23 == 14);
            }
            tell.topic(&at, "marks", |out| {
                let held = AtHour::of(&fold);
                let rows = held.rows();
                out.say(format!("{} {}", maybe(fold.player()), bit(fold.borrowed())));
                for (key, value) in &rows {
                    out.say(format!("{key:032x} {value}"));
                }
                out.say(bit(AtHour::read(rows).expect("rows that are read back") == held));
            });
            if step == 0 {
                hour_of(&mut tell, &at, &frame);
            }
        }
    }
    tell.out
}

fn engaged(held: Engaged) -> String {
    format!("{}", held.code())
}

fn hour_of(tell: &mut Tell, at: &str, frame: &DecodedFrame) {
    tell.topic(at, "sides", |out| {
        for kind in 0..KINDS {
            match sides_of(kind, frame) {
                Err(why) => out.say(format!("{kind} !{why}")),
                Ok(held) => {
                    out.say(format!("{kind} {} {}", bit(held.complete), bit(held.removal == engagement_fold::engaged::Removal::BothSides)));
                    for ((combat, side), one) in &held.sides {
                        let units = one.units.as_ref().map(list);
                        let added = match &one.added {
                            Added::NoTrigger => "none".to_owned(),
                            Added::Unavailable => "unknown".to_owned(),
                            Added::Observed(ids) => list(ids),
                        };
                        let lists = |held: &Option<(Vec<u32>, Vec<u32>)>| maybe(held.as_ref().map(|(a, b)| format!("{}/{}", list(a), list(b))));
                        out.say(format!("{combat} {side} {} | {added} | {} | {}", maybe(units), lists(&one.lists), lists(&one.unit_lists)));
                    }
                }
            }
        }
    });
    tell.topic(at, "icons", |out| {
        for kind in 0..ICON_KINDS {
            match icon_hour(kind, frame, &|combat| [Engaged::Yes, Engaged::No, Engaged::Unknown][(combat % 3) as usize]) {
                Err(why) => out.say(format!("{kind} !{why}")),
                Ok(held) => {
                    out.say(format!("{kind} {}", bit(held.complete)));
                    for (combat, one) in &held.combats {
                        out.say(format!("{combat} {} {} {}", maybe(one.alive), maybe(one.seen), maybe(one.frame)));
                    }
                }
            }
        }
        match recorded_bytes(frame) {
            Err(why) => out.say(format!("!{why}")),
            Ok(held) => {
                for (combat, bytes) in &held {
                    out.say(format!("{combat} {} {}", list(bytes), list([Engaged::Yes, Engaged::No, Engaged::Unknown].map(|flag| engaged(settle(flag, Some(bytes)))))));
                }
            }
        }
    });
    tell.topic(at, "censuses", |out| {
        if let Ok(rows) = frame.complete::<tables::NavalCombatShips>() {
            for (combat, held) in censuses(rows) {
                out.say(format!("{combat} {}", answer(&held.map(|sides| format!("{} {}", list(sides.map(|side| format!("{}/{}/{}", side.other, side.submarines, side.convoys))), bit(convoy_variant(sides)))))));
            }
        }
        if let Ok(rows) = frame.complete::<tables::NavalCombatDetails>() {
            for row in rows {
                out.say(format!("{} {}", row.combat, maybe(admitted(Some(row)))));
            }
        }
    });
}
