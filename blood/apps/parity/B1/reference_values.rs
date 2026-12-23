use crate::p::{Draws, p};
use engine_reference_values::{fixed_tokens::FixedToken, modifier_keys, native_values as native};
use game_base::{country_keys, designer_panels as panels, equipment_names, fixed5, lexicon, modifiers, movement, naval_orders, naval_supremacy, place_names, raids, railways};
use game_values::{building_damage, calendar, equipment_destruction, naval_modifier_trees as trees, player_name::PlayerName, production, strategic_action as action, war_participation::Scores};
use std::collections::HashMap;
use std::fmt::Write as _;

macro_rules! l { ($o:expr, $name:literal $(, $x:expr)*) => { { $o.push_str($name); $( $o.push(' '); $o.push_str(&p(&$x)); )* $o.push('\n'); } } }
pub(crate) use l;

fn date(date: calendar::GameDate) -> (i32, u32, u32) {
    (date.year, u32::from(date.month), u32::from(date.day) * 100 + u32::from(date.hour))
}

pub fn time(r: &mut Draws, o: &mut String) {
    // Every hour of 1936 to 1950.
    for hour in 60_759_360..60_759_360 + 15 * 8760 {
        let at = calendar::game_date(hour).unwrap();
        l!(o, "hour", hour, date(at), calendar::engine_hour(at), calendar::month_index(hour), calendar::month_bucket(hour), calendar::month_zero_based(hour), game_model::naval_losses::dotted_date(hour), game_model::naval_losses::month_start(hour), weather_period::period_date(hour));
    }
    for _ in 0..4000 {
        let hour = r.int();
        l!(o, "any", hour, calendar::game_date(hour).map(date), calendar::month_index(hour), calendar::month_bucket(hour), calendar::month_zero_based(hour), calendar::month_first_hour(hour), calendar::month_last_hour(hour), calendar::month_year(hour), calendar::year_months(hour), calendar::year_in_century(hour));
        let made = calendar::GameDate { year: if r.one_in(3) { r.int() } else { r.below(2000) as i32 }, month: r.below(15) as u8, day: r.below(34) as u8, hour: r.below(27) as u8 };
        l!(o, "made", date(made), calendar::engine_hour(made), calendar::first_hour_of_month(made.year, made.month));
    }
    for index in 0..30_000 {
        l!(o, "month", index, calendar::month_first_hour(index), calendar::month_last_hour(index), calendar::month_year(index));
    }
    for month in 0..=255u8 {
        l!(o, "name", month, calendar::month_name(month), calendar::month_abbreviation(month));
    }
    l!(o, "constants", calendar::MONTH_LENGTHS, calendar::MONTH_NAMES, calendar::HOUR_EPOCH, calendar::DAYS_PER_WEEK, calendar::MONTHS_PER_QUARTER, calendar::QUARTERS_PER_YEAR, weather_period::PERIOD_DEFAULT_DATE, weather_period::PERIOD_DEFAULT_TEMPERATURE);

    for _ in 0..4000 {
        let (a, b, c) = (r.int(), r.int(), r.int());
        let (day, month) = (r.below(40) as i32 - 4, r.below(17) as i32 - 2);
        l!(o, "period", a, day, month, weather_period::normalize_to_year_one(a), weather_period::set_month_zero_based(a, month), weather_period::set_day_of_month_zero_based(a, day), weather_period::apply_bound(a, day, month), weather_period::apply_bound(a, b, c), weather_period::period_date(a));
        l!(o, "span", a, b, c, timeline::Span::new(a, b).map(|span| (span.first(), span.last(), span.contains(c))));
        let hour = r.hour();
        let first = weather_period::period_date(hour);
        let periods: Vec<_> = r.many(6, |r| { let start = first + r.below(4000) as i32 - 3000; weather_period::Period { start, end: start + r.below(2000) as i32, minimum: 0, maximum: 1 } });
        l!(o, "find", hour, weather_period::find_period(&periods, hour).map(|found| periods.iter().position(|period| std::ptr::eq(period, found)).unwrap()));
    }

    use playback_clock::{Clock, Extent, Sample, outside};
    let show = |sample: Option<Sample>| sample.map(|s| ((s.branch, s.position, s.playing), (s.hours_per_second, s.generation, s.hour())));
    let place = |r: &mut Draws, extent: Extent| match r.below(9) {
        0 => f64::NAN,
        1 => f64::INFINITY,
        2 => f64::from(extent.first) - 0.25,
        3 => f64::from(extent.last) + 1e-3,
        4 => f64::from(extent.last),
        5 => f64::from(extent.first),
        6 => r.int() as f64 * 1e10,
        _ => f64::from(extent.first) + r.below(100_000) as f64 / 777.0,
    };
    for _ in 0..600 {
        let speed = [1.0, 0.0, -1.0, 24.0, 1e-7, f64::NAN, f64::INFINITY, 7.5, 1e300, 168.0, 1.0 / 3.0][r.below(11) as usize];
        let clock = Clock::new(speed);
        l!(o, "clock", speed, clock.as_ref().map(|clock| clock.hours_per_second()).map_err(|refused| refused.0.clone()));
        let Ok(mut clock) = clock else { continue };
        for _ in 0..14 {
            let first = r.hour();
            let extent = Extent { first, last: first + r.below(200) as i32 - 5 };
            let (step, branch) = (r.below(10), r.below(3));
            let position = place(r, clock.extent().unwrap_or(extent));
            let answer = match step {
                0 | 1 => clock.open(branch, extent, place(r, extent)),
                2 => clock.extend(branch, extent),
                3 => { let own = clock.extent().unwrap_or(extent); clock.extend(branch, Extent { first: own.first, last: own.last + r.below(50) as i32 }) }
                4 => clock.seek(position),
                5 => { clock.pause(); Ok(()) }
                6 | 7 => { clock.play(); Ok(()) }
                8 => clock.set_speed(position / 1e6),
                _ => { clock.advance(if r.one_in(6) { [0.0, -1.0, f64::NAN, f64::INFINITY, 1e308][r.below(5) as usize] } else { r.below(100_000) as f64 / 997.0 }); Ok(()) }
            };
            l!(o, "step", step, answer.map_err(|refused| refused.0), show(clock.sample()), clock.extent().map(|extent| (extent.first, extent.last)));
        }
        let extent = clock.extent().unwrap_or(Extent { first: 5, last: 9 });
        let position = place(r, extent);
        l!(o, "outside", position, outside(7, extent, position).map(|refused| refused.0), extent.holds(position));
    }
}

fn operands(r: &mut Draws) -> modifiers::Operands {
    modifiers::Operands { flags: r.below(512) as u32, selector: r.below(4) as u32, eligibility_flags: r.below(4) as u32 }
}

pub fn values(r: &mut Draws, o: &mut String) {
    l!(o, "keys", modifier_keys::ALL_INDICES);
    l!(o, "named keys", modifier_keys::REGION_AIR_DETECTION, modifier_keys::OUT_OF_POWER_IMPACT_FACTOR, modifier_keys::DIVISION_BRIGADE_HEIGHT, modifier_keys::CANNOT_RETREAT_WHILE_ATTACKING, modifier_keys::REFIT_SPEED);
    l!(o, "native", native::equipment_variant::STAT_COUNT, native::equipment_type::PLANE_MASK, native::equipment_type::SHIP_MASK, native::reference_registry::HASH_MULTIPLIER, native::dlc_feature::ARMS_AGAINST_TYRANNY, native::land_combat::SKILL_HOVER_KEYS, native::resistance::HOVER_KEYS, native::air_loss::FAMILY_BASES, native::air_history::WINDOW_SUM_LIMIT);
    l!(o, "native keys", native::country::AIR_MODIFIER_KEYS, native::country::AIR_COMBAT_MODIFIER_KEYS, native::country::RECRUITMENT_MODIFIER_KEYS, native::naval_missions::COUNTRY_KEYS, native::army_attrition::KEYS, native::production_modifiers::KEYS, native::naval_modifiers::KEYS);
    for &token in FixedToken::ALL {
        l!(o, "token", token.id(), token.label(), token.mismatch(), token.unproven(), token.spells(b"else"), token.spells(b"if"), token.verify(token.label().as_bytes()));
    }
    for id in 0..0x5000u32 {
        if FixedToken::row(id).is_some() || id % 97 == 0 { l!(o, "token of", id, FixedToken::row(id).map(FixedToken::id)); }
    }

    for _ in 0..3000 {
        let (a, b) = (r.long(), r.long());
        let small = r.below(2_000_000) as i64;
        let exponent = r.below(500) as i64 * 1000;
        l!(o, "fixed5", a, b, fixed5::fraction(a, b), fixed5::log(a >> 20), fixed5::log(small));
        l!(o, "power", small, exponent, fixed5::exp(small - 1_000_000), fixed5::power(small - 500_000, exponent));
        let (trim, precision) = (r.one_in(2), r.below(9) as i32 - 2);
        l!(o, "text", a, trim, precision, fixed5::format_fixed5(a, trim, precision.max(0) as u8), fixed5::fixed5_to_string(b, precision), fixed5::fixed5_percent(a, precision, trim), fixed5::format_fixed5(small, trim, precision.max(0) as u8));
        let flags = r.below(512) as u32;
        let held = operands(r);
        l!(o, "modifier", flags, a, modifiers::clamped(flags, a), modifiers::applied(None, a), modifiers::applied(Some(flags), a), modifiers::listed(flags, a), modifiers::listed(flags, 0), held.enabled(), held.effective(b));
        for value in [a, small, -small, 0] {
            let (plus, invert) = (r.one_in(2), r.one_in(2));
            let shown = match modifiers::shown(flags, r.below(7) as i32 - 1, precision, value, plus, invert) {
                modifiers::Shown::Number { text, tone } => (text, tone as u8),
                modifiers::Shown::YesNo { yes, tone } => (yes.to_string(), tone as u8),
            };
            l!(o, "shown", flags, value, plus, invert, shown);
        }
    }

    for _ in 0..3000 {
        let (a, b, c) = (r.long(), r.long(), r.long());
        let (x, y, z) = (r.amount(), r.amount(), r.amount());
        let defense = r.below(5_000_000) as i64;
        l!(o, "movement", defense, y, movement::air_defense_value(defense, y, z), movement::army::MovementSpeedInputs::Scaled { speed: a, scale: b }.evaluate(), movement::unit::eta_ratio(a, b), movement::unit::eta_ratio(x, y), movement::unit::eta_hours(a), movement::unit::eta_hours(x));
        let edge = movement::army::NormalEdgeOperands { additive: x, river: r.maybe(|r| (r.amount(), r.amount(), r.amount())) };
        let speed = movement::army::PreparedNormalSpeed { modifier: z, base_speed: y, organisation: r.maybe(Draws::amount), fuel: r.maybe(Draws::amount), outer_scale: r.long() };
        l!(o, "speed", speed.evaluate(edge));
        let legs = r.many(5, |r| movement::unit::EtaLeg { distance: r.long(), speed: if r.one_in(6) { 0 } else { r.amount() }.into() });
        let input = movement::unit::EtaInputs { division: 1, next: r.below(3) as u32, destination: r.below(9) as u32, path_total: r.below(8) as u32, leg_start: r.below(3) as usize, leg_len: r.below(5) as usize, next_leg_count: r.below(3) as usize, numerator: r.amount(), current_speed: r.amount().into(), normal: None };
        l!(o, "eta", movement::unit::eta_remaining(&input, &legs));

        l!(o, "supremacy", a, b, c, naval_supremacy::dominance_value(a, b), naval_supremacy::dominance_value(x, r.below(200_000) as i64), naval_supremacy::quotient(a, b), naval_supremacy::share(a, b), naval_supremacy::control(a, b, c, x), naval_supremacy::activity(a, b), naval_supremacy::is_idle(a, b));
        let (friendly, enemy) = (r.below(1 << 30) as i64, r.below(1 << 30) as i64);
        l!(o, "control", friendly, enemy, naval_supremacy::share(friendly, enemy), naval_supremacy::control(friendly, enemy, r.below(1 << 30) as i64, r.below(300_000) as i64));
        let ships: HashMap<u64, i32> = r.many(6, |r| (r.below(8), r.int())).into_iter().collect();
        let forces = r.many(6, |r| r.below(8));
        l!(o, "ledger", forces, naval_supremacy::mission_ships_for_ledger(&forces, &ships));
        let mut roster = r.many(5, |r| (r.below(6) as u32, r.next() as u32));
        if r.one_in(2) { for (at, entry) in roster.iter_mut().enumerate() { entry.0 = at as u32 } roster.reverse(); }
        l!(o, "roster", naval_supremacy::check_roster_ordinals(&mut roster));

        let health = railways::RailwayBuildingHealth { level: r.below(8) as i16 - 1, healthy: r.below(8) as i16 - 1, partial: r.maybe(Draws::long) };
        let state = if r.one_in(4) { None } else { Some(railways::RailwayBuildingState { building: r.maybe(|_| health) }) };
        l!(o, "railway", railways::level_efficiency(r.next() as i16, r.next() as i16, a), railways::building_efficiency(health), railways::directed_percentage(r.below(3) as i32 - 1, r.maybe(|r| r.below(9) as i32 - 1), state, r.below(6) as i32), railways::road_or_rail_speed(a, b, [c, x, y, z]), railways::road_or_rail_speed(x, y, [z, 7, 9, 100_000]));
    }

    for key in ["GER", "SOV"] {
        l!(o, "country key", country_keys::qualified(key, "x"), country_keys::chosen(key, "army", |own| own == "GER_army").into_owned());
    }
    for at in 0..=14u32 {
        l!(o, "mission", at, naval_orders::mission_name(at));
        l!(o, "from u8", trees::Kind::from_u8(at as u8 * 2).map(|kind| (kind as u8, kind.carried())), trees::SideSource::from_ordinal(at as u16).map(|source| source as u8));
        l!(o, "raid", at, raids::instance::known_phase_key(at as i32 - 2), raids::instance::phase_key(at as i32 - 2), raids::instance::known_outcome_key(at as i32 - 2), raids::instance::outcome_key(at as i32 - 2));
        l!(o, "raid name", raids::operands::NameReadError::from_code(-(at as i64)).map(|error| (error.code(), error.reason())), raids::operands::wing_name_error(-(at as i64)), raids::operands::definition_key(at * 1000));
    }
    l!(o, "raid operands", raids::operands::SOURCE_CACHED_NAME, raids::operands::SOURCE_AIR_BASE_KIND, raids::operands::WING_STATS_RECORDED, raids::operands::NAME_MEMBER_PROGRAMMATIC, raids::operands::LOOKUP, raids::source::KIND_BUILDING);
    l!(o, "causes", building_damage::Cause::AbortDismantle as u32, building_damage::Cause::default() as u32, equipment_destruction::Cause::ScriptedStockpileFraction as u32, equipment_destruction::Cause::DivisionDestroyed as u32);
    for _ in 0..800 {
        let rule = r.int();
        l!(o, "engagement", naval_orders::engagement_name(rule));
        let (creator, origin) = (r.int() as u32, r.int() as u32);
        l!(o, "naming", match equipment_names::naming_country(creator, origin) { equipment_names::NamingCountry::Origin(link) => (0u8, link), equipment_names::NamingCountry::Creator(link) => (1, link) });
        let (first, second) = (r.word(), r.word());
        l!(o, "suffix", equipment_names::variant_suffix(r.one_in(2), first), equipment_names::with_suffix(first, second));
        l!(o, "places", place_names::victory_point_keys(creator, r.maybe(|r| r.word())));
        let owner = trees::ship_owner(r.below(20) as u8, 5, 6, 7, 8, 9, 10, 11, 12, 13);
        l!(o, "ship tree", owner.map(|(kind, id, part)| (kind as u8, id, part)));
        let source = trees::SideSource::from_ordinal(r.below(5) as u16).unwrap();
        l!(o, "side tree", trees::side_owner(source, 3, r.maybe(|r| r.below(9) as u32), r.below(2) * 4, r.below(2) * 5).map(|(kind, id, part)| (kind as u8, id, part)));
        l!(o, "efficiency", production::efficiency_average(r.next(), r.int()), production::efficiency_average(r.below(1 << 40), r.below(150) as i32));
        let bytes: Vec<u8> = if r.one_in(3) { r.many(6, |r| r.next() as u8) } else { r.word().bytes().collect() };
        let name = PlayerName::of(&bytes);
        l!(o, "player", name.label(rule));
        let inputs = action::StrategicRedeploymentInputs { country_modifier: r.below(2) as i64, state_modifier: r.maybe(|r| r.below(2) as i64), friendly_state_modifier: r.maybe(|r| r.below(2) as i64) };
        l!(o, "blocked", inputs.blocked());
        let score = |r: &mut Draws| Scores { first: 1, second: 2, equipment_damage: r.long(), province_capture: r.long(), air_damage: r.long(), strategic_bombing: r.long(), sunk_ships: r.long(), sunk_convoys: r.long(), casualties: r.long(), unknown_casualties: r.long(), lend_lease_sent: r.long(), lend_lease_received: r.long() };
        let (mut own, other) = (score(r), score(r));
        l!(o, "scores", own.total(false), own.total(true));
        own.add(other);
        l!(o, "scores added", [own.equipment_damage, own.province_capture, own.air_damage, own.strategic_bombing, own.sunk_ships, own.sunk_convoys, own.casualties, own.unknown_casualties, own.lend_lease_sent, own.lend_lease_received]);
        let rows: Vec<(u32, &[u8])> = (0..r.below(8)).map(|at| (at as u32, r.word().as_bytes())).collect();
        let held = lexicon::spellings(rows);
        l!(o, "lexicon", ["ger", "GER", "bismarck", " ", "none"].map(|name| lexicon::token_of(&held, name.as_bytes())));
    }
    use action::StrategicActionFailure::*;
    l!(o, "failures", [Owner, CountryModifier, CurrentState, StateModifier, Friendly, FriendlyStateModifier].map(|failure| failure.reason()));

    for panel in panels::Panel::ALL { l!(o, "panel", panel as u8, panel.title_key()); }
    let mut labels = vec!["STAT_COMMON_BUILD_COST_IC", "nothing"];
    for line in &panels::DIVISION {
        l!(o, "division", line.key, line.label_key, line.panel as u8, line.source as u8, line.percent, line.listed(), line.designer(), panels::division_percent(line.key));
        labels.push(line.label_key);
    }
    labels.extend(["STAT_AIR_RANGE", "STAT_COMMON_THRUST", "STAT_NAVY_RANGE", "STAT_AIR_BOMBING", "STAT_NAVY_SUB_ATTACK", "STAT_NAVY_ANTI_AIR_ATTACK", "STAT_COMMON_NIGHT_PENALTY", "STAT_NAVY_HIT_PROFILE", "STAT_AIR_SUPERIORITY", "STAT_NAVY_MINES_SWEEPING"]);
    for label in labels { l!(o, "equipment panel", label, { let (panel, at) = panels::equipment_panel(label); (panel as u8, at) }); }
    for word in ["reliability", "hardness", "night_penalty", "x_factor", "factor", "speed"] { l!(o, "percent", panels::percent(word), panels::division_percent(word)); }

    keys(r, o);
    unheld(r, o);
}

fn keys(r: &mut Draws, o: &mut String) {
    use egui::{Event, Key, Modifiers};
    use map_keys::{Chord, Keys};
    let all: Vec<Key> = {
        // The order in which the Blood side lists them.
        let text = include_str!(concat!(env!("EGUI_KEYS")));
        text.lines().map(|name| *Key::ALL.iter().find(|key| format!("{key:?}") == name).unwrap_or_else(|| panic!("{name}"))).collect()
    };
    assert_eq!(all.len(), Key::ALL.len());
    for &key in &all { l!(o, "key", key.name()); }
    let number = |key: Key| all.iter().position(|other| *other == key).unwrap();
    let ids = [map_keys::WALK_IDS.to_vec(), map_keys::FLY_FREE_IDS.to_vec(), map_keys::FLY_IDS.to_vec(), vec![map_keys::PAN_UP, map_keys::PAN_DOWN, map_keys::PAN_LEFT, map_keys::PAN_RIGHT, map_keys::ZOOM_IN, map_keys::ZOOM_OUT, map_keys::CAMERA_NEXT, map_keys::FIND, map_keys::MINIMAP, map_keys::ALL_MODES]].concat();
    let few = [Key::Plus, Key::Equals, Key::W, Key::A, Key::S, Key::ArrowUp, Key::F34, Key::F35, Key::V, Key::Num0, Key::PageUp];
    let default = Keys::default();
    for id in &ids {
        l!(o, "ours", id, default.chords(id).iter().map(|chord| number(chord.key)).collect::<Vec<_>>(), default.given(id).is_some(), default.shortcut_text(id, Some("x".into())));
    }
    for ids in [&map_keys::WALK_IDS[..], &map_keys::FLY_FREE_IDS, &map_keys::FLY_IDS] {
        l!(o, "camera", { let mut keys: Vec<_> = default.camera_keys(ids).into_iter().map(number).collect(); keys.sort_unstable(); keys });
    }
    for name in ["day_night_toggle", "player_counters_toggle", "button_counters_color_mode", "button_allied_plans", "button_fog", "button_radar", "other"] { l!(o, "toggle", map_keys::toggle_id(name)); }
    l!(o, "slot", map_keys::slot_id(0), map_keys::slot_id(11), map_keys::SLOT_MODE);
    let chord = |r: &mut Draws| Chord { ctrl: r.one_in(3), shift: r.one_in(3), alt: r.one_in(3), key: few[r.below(11) as usize], game: r.word().to_owned() };
    for _ in 0..3000 {
        let mut keys = Keys::default();
        let id = ids[r.below(ids.len() as u64) as usize];
        if r.one_in(2) { keys.set(id, r.many(3, chord)); }
        let modifiers = |r: &mut Draws| Modifiers { alt: r.one_in(3), ctrl: r.one_in(3), shift: r.one_in(3), mac_cmd: r.one_in(6), command: false };
        let presses: Vec<Event> = r.many(4, |r| {
            let (key, physical_key) = (few[r.below(11) as usize], r.maybe(|r| few[r.below(11) as usize]));
            Event::Key { key, physical_key, pressed: !r.one_in(5), repeat: r.one_in(4), modifiers: modifiers(r) }
        });
        let authored = r.maybe(chord);
        let held = r.many(4, |r| few[r.below(11) as usize]).into_iter().collect();
        let with = modifiers(r);
        l!(o, "pressed", keys.pressed(id, &presses), keys.pressed_or_repeat(id, &presses), presses.first().map(|press| keys.pressed_or_authored(id, authored.as_ref(), press)), keys.held(id, &held, with), keys.shortcut_text(id, authored.map(|chord| chord.game)));
    }
}

fn unheld(r: &mut Draws, o: &mut String) {
    use unheld::{Cause, Unheld};
    for _ in 0..400 {
        let held = Unheld::default();
        for _ in 0..r.below(12) {
            let cause = match r.below(9) {
                0 => Some(Cause::CaptureMode),
                1 => Some(Cause::OlderFormat),
                2 => Some(Cause::FormatChanged),
                3 => Some(Cause::Mod { name: r.word().into() }),
                4 => Some(Cause::Dlc { name: r.word().into() }),
                5 => Some(Cause::GameBuild { version: r.word().into() }),
                6 => Some(Cause::Damage),
                _ => None,
            };
            let (data, reason) = (r.word(), r.word());
            held.met(data, reason, cause, r.maybe(Draws::int));
        }
        let mut line = String::new();
        for group in held.groups() {
            let cause = match &group.cause {
                None => "-".to_owned(),
                Some(Cause::CaptureMode) => "capture".into(),
                Some(Cause::OlderFormat) => "older".into(),
                Some(Cause::FormatChanged) => "changed".into(),
                Some(Cause::Mod { name }) => format!("mod {name}"),
                Some(Cause::Dlc { name }) => format!("dlc {name}"),
                Some(Cause::GameBuild { version }) => format!("build {version}"),
                Some(Cause::Damage) => "damage".into(),
            };
            write!(line, " {} {} {}", p(&cause), p(&group.reason), p(&group.data)).unwrap();
        }
        writeln!(o, "unheld {}{line}", held.len()).unwrap();
    }
}

pub fn land(r: &mut Draws, o: &mut String) {
    use game_land::acclimatization as own;
    for _ in 0..4000 {
        let entries = r.many(5, |r| (r.below(4) as u32, if r.one_in(2) { r.long() } else { r.below(100_000) as i64 }));
        let (maximum, show_at) = (if r.one_in(3) { r.long() } else { r.below(200_000) as i64 }, r.below(100_000) as i64);
        let (weight, factor) = (r.long(), if r.one_in(2) { r.long() } else { r.below(100_000) as i64 - 50_000 });
        l!(o, "worn", entries, maximum, show_at, own::camouflage(entries.iter().copied(), maximum, show_at), own::shows(weight, maximum, show_at), own::movement_factor(weight, maximum, factor), own::movement_factor(r.below(200_000) as i64, maximum, factor));
        let mut strongest = own::Strongest::new();
        for &(category, weight) in &entries { strongest.offer(category, weight); }
        l!(o, "strongest", strongest.winner());
    }
}

pub fn fuel(r: &mut Draws, o: &mut String) {
    use game_fuel::{AirInputs, Weather};
    use game_values::fuel_demand::Modifier;
    for round in 0..4000 {
        let calm = round % 2 == 0;
        let any = |r: &mut Draws| if calm { r.below(200_000) as i64 } else { r.long() };
        let modifier = |r: &mut Draws| Modifier { raw: None, present: true, effective: if calm { r.below(60_000) as i64 - 30_000 } else { r.long() } };
        let mut input = AirInputs { reached: !r.one_in(9), mission_selected: r.below(2) as u32, planes: r.below(200) as i32, active_count: r.below(200) as i32, base_fuel: any(r), country_modifier: modifier(r), ace_alive: r.below(2) as u8, ace_assigned_planes: r.maybe(|r| r.below(4) as i32 - 1), ace_count: any(r), ace_cap: any(r), ace_modifier: modifier(r), ace_country_modifier: modifier(r), air_weight: any(r), mission_cost: any(r), period: r.below(3) as u8, region: r.maybe(|r| r.below(200) as u32), ..Default::default() };
        let mut weather = Vec::new();
        for slot in 0..24 {
            input.context_counts[slot] = r.below(4) as i32 - 1;
            input.context_thresholds[slot] = any(r);
            for _ in 0..input.context_counts[slot].max(0) {
                weather.push(Weather { slot: slot as u8, selector: 0, coefficients: [any(r), any(r), any(r)], cell: [any(r), any(r), any(r)], subtract: any(r), scale: any(r) });
            }
        }
        match r.below(8) {
            0 => { weather.pop(); }
            1 => weather.clear(),
            2 => if let Some(&last) = weather.last() { weather.push(last) },
            _ => {}
        }
        let sums = game_fuel::context_sums(&input.context_counts, &weather);
        l!(o, "wing", weather.len(), game_fuel::wing_rate(&input, &weather), sums, game_fuel::wing_rate_with_context(&input, None), game_fuel::wing_rate_with_context(&input, Some(&input.context_thresholds)));
        l!(o, "gate", game_fuel::capacity_gate(r.int(), r.below(7) as i32 - 2, any(r)), game_fuel::capacity_gate(r.below(300) as i32, r.below(9) as i32, any(r)), game_fuel::daily_required(any(r)));
    }
}

pub fn folders(_: &mut Draws, o: &mut String) {
    use platform::{Folder, Folders, Layout};
    let paths = ["", "C:\\Users\\x", "C:/x/", "C:x", "\\x", "\\\\server\\share", "\\\\server", "\\\\?\\C:\\x", "//a/b", "/home/x", "/", "relative", "c:\\"];
    for layout in [Layout::Windows, Layout::Xdg] {
        // `Path` follows the system it runs on, so each layout is only asked on its own.
        if layout != Layout::CURRENT { continue }
        for folder in [Folder::Config, Folder::Data, Folder::Cache] {
            for first in paths {
                for home in ["", "/home/me", "C:\\me"] {
                    let env = |name: &str| match name { "HOME" => Some(home.into()), "XDG_CACHE_HOME" | "LOCALAPPDATA" => Some(first.into()), "APPDATA" if first != "/" => Some(first.into()), "XDG_CONFIG_HOME" => Some(first.into()), _ => None };
                    l!(o, "folder", first, home, layout.locate(folder, env).map(|path| path.to_str().unwrap().to_owned()).map_err(|error| error.to_string()));
                }
            }
        }
    }
    for path in paths {
        let path = std::path::Path::new(path);
        let held = Folders::under(path, std::path::Path::new("C:\\local"));
        l!(o, "under", held.config().map(|path| path.to_str().unwrap().to_owned()).map_err(|error| error.to_string()), held.captures().map(|path| path.to_str().unwrap().to_owned()).map_err(|error| error.to_string()), held.with_cache(path).cache().map(|path| path.to_str().unwrap().to_owned()).map_err(|error| error.to_string()));
    }
    for (name, path) in platform::redirect("a".as_ref(), "b".as_ref()) { l!(o, "redirect", name, path.to_str().unwrap()); }
}
