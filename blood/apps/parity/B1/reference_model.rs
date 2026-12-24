use crate::p::{Draws, P, p};
use crate::values::l;
use game_model::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

const TAGS: [&str; 12] = ["AST", "BEL", "CAN", "CHI", "ENG", "FRA", "GER", "ITA", "JAP", "POL", "SOV", "USA"];

pub fn air(r: &mut Draws, o: &mut String) {
    use game_air::{assignment::*, compose::*, *};
    for _ in 0..4000 {
        let (a, b) = (r.long(), r.long());
        let (x, y) = (r.below(1000) as i64, r.below(1000) as i64);
        let state = |a, b| superiority_state(a, b).map(|state| (state as u8, state.label()));
        l!(o, "share", a, b, view_share(a, b), state(a, b), view_lead_and_total(a, b));
        l!(o, "share", x, y, view_share(x, y), state(x, y), view_lead_and_total(x, y));
        let scores = r.many(5, Draws::long);
        l!(o, "lead", scores, sides_lead_and_total(scores.iter().copied()));
    }
    let side = |side: &AssignedSide| format!("{} {} {} {} {} {} {}", p(&side.key), p(&side.faction), p(&side.colour_faction), p(&side.factions), p(&side.leader), p(&side.members), side.co_belligerents);
    for _ in 0..4000 {
        let countries: BTreeSet<String> = TAGS.iter().filter(|_| !r.one_in(6)).map(|tag| tag.to_string()).collect();
        let mut members = BTreeMap::<u64, BTreeSet<String>>::new();
        let mut leaders = BTreeMap::new();
        let mut free: Vec<&str> = TAGS.to_vec();
        for id in 0..r.below(5) {
            let id = id * 7 + 3;
            let mut own = BTreeSet::new();
            for _ in 0..r.below(4) {
                if free.is_empty() { break }
                let at = r.below(free.len() as u64) as usize;
                own.insert(if r.one_in(60) { free[at] } else { free.remove(at) }.to_owned());
            }
            if own.is_empty() { continue }
            let at = r.below(12) as usize;
            if r.one_in(3) { leaders.insert(id, (0, TAGS[at])); } else { leaders.insert(id, (0, TAGS[TAGS.iter().position(|tag| own.first().unwrap() == tag).unwrap()])); }
            members.insert(id, own);
        }
        let wars: Vec<(String, String)> = r.many(14, |r| (TAGS[r.below(12) as usize].to_owned(), TAGS[r.below(12) as usize].to_owned()));
        let sides = roster(members, &leaders, wars, &countries);
        match &sides { None => l!(o, "no roster"), Some(sides) => for one in sides { writeln!(o, "side {}", side(one)).unwrap() } }
        let Some(sides) = sides else { continue };

        let mut groups = Groups::default();
        for (at, tag) in TAGS.iter().enumerate() {
            let mut from = r.below(3) as i32 * 10;
            let mut runs = Vec::new();
            for run in 0..r.below(3) + 1 {
                let last_hour = from + r.below(30) as i32 + 5;
                runs.push(Identity { first_hour: from, last_hour, slot: at as u32, country_id: at as u32 * 100 + run as u32 });
                from = last_hour + 1 + r.below(2) as i32;
            }
            if !r.one_in(40) { groups.identities.insert(tag.to_string(), runs); }
        }
        let mut anchors = SideAnchors::default();
        for at in 0..12u32 {
            let key = format!("{at}:{}", at * 100);
            if r.one_in(2) { let other = r.below(4) as u32; anchors.countries.insert(key.clone(), format!("{other}:{}", other * 100)); }
            if r.one_in(2) { anchors.country_reads.insert(key, ("x".into(), r.below(3) as i32)); }
        }
        for id in 0..5u64 {
            if r.one_in(2) { anchors.factions.insert(id * 7 + 3, r.below(3) * 7 + 3); }
            if r.one_in(2) { anchors.faction_hours.insert(id * 7 + 3, r.below(3) as i32); }
        }
        let keyed = keyed(&groups, r.below(50) as i32, sides.clone(), &anchors);
        match &keyed { None => l!(o, "no keys"), Some(sides) => for one in sides { l!(o, "keyed", one.key, one.faction); } }

        let held = Roster::owned(sides);
        for _ in 0..3 {
            let mut operands: Operands = Operands { identity_known: !r.one_in(12), complete: !r.one_in(4), unresolved: r.one_in(8), ..Default::default() };
            let mut present = BTreeSet::new();
            for tag in TAGS {
                if !r.one_in(5) { present.insert(tag.to_owned()); }
                if !r.one_in(3) { operands.witnessed.insert(tag.to_owned()); }
                if r.one_in(20) { operands.invalid.insert(tag.to_owned()); }
            }
            operands.present = present.into();
            let areas: Vec<Vec<Pair>> = r.many(3, |r| TAGS.iter().enumerate().filter_map(|(at, tag)| {
                let own = Pair { tag: tag.to_string(), raw: at as u32 + 50, friendly: r.below(4) as i64 * 100 - 100, enemy: r.below(300) as i64 };
                r.one_in(3).then_some(own)
            }).collect());
            let place = r.below(held.sides().len().max(1) as u64) as u32;
            let country = TAGS[r.below(12) as usize];
            let view = match r.below(6) { 0 => View::Side(None), 1 | 2 if !held.sides().is_empty() => View::Side(Some(place)), 3 => View::Country(country), _ => View::Sides };
            let compose = Compose::new(if r.one_in(15) { None } else { Some(&held) }, &operands, view);
            l!(o, "excluded", compose.excluded(), compose.uses(areas.iter().map(Vec::as_slice)));
            for area in areas.iter().map(|area| Some(area.as_slice())).chain([None]) {
                let mut scores = Vec::new();
                compose.scores(area.unwrap_or_default(), |place, score| scores.push((place, score)));
                let cell = match compose.cell(area) {
                    Cell::Reason(why) => p(why),
                    Cell::View { side, leader, row } => format!("view {} {} {}", p(&side), p(&leader), p(&row)),
                    Cell::Sides(cell) => format!("{} {} {} {} {} {}", p(&cell.parts), p(&cell.viewpoints), p(&cell.unknown), p(&cell.no_air_object), p(&cell.filtered), cell.excluded),
                };
                writeln!(o, "cell {cell} {} {}", p(&scores), p(&compose.activity(area.unwrap_or_default()))).unwrap();
            }
        }
    }
}

pub fn model(r: &mut Draws, o: &mut String) {
    for _ in 0..3000 {
        let (a, b, c) = (r.long(), r.long(), r.long());
        let (x, y, hour, small) = (r.int(), r.int(), r.hour(), r.below(500) as i32);
        l!(o, "autonomy", a, b, c, autonomy::progress_milli(a, b, c), autonomy::progress_milli(small as i64, 100, 400), autonomy::is_active_subject(x, y, r.below(2) as u8, hour));
        l!(o, "markers", chart_markers::bop_range_side(a, b), chart_markers::bop_interior_thresholds(&r.many(4, |r| (r.below(200) as i64 - 100, r.below(200) as i64 - 100)), r.below(100) as i64 - 80, r.below(100) as i64), chart_markers::format_threat_group(r.word(), r.maybe(Draws::long), r.below(4) as usize));

        let mut minutes = apm::Minutes::default();
        for _ in 0..r.below(4) {
            let other = minutes;
            let (ticks, frequency) = (if r.one_in(4) { u128::from(r.next()) << r.below(60) } else { u128::from(r.below(1 << 40)) }, [0, 1, 1000, 10_000_000, u64::MAX, 3_579_545][r.below(6) as usize]);
            let added = minutes.add_ticks(ticks, frequency);
            l!(o, "minutes", ticks, frequency, added, minutes.num, minutes.den, minutes.is_positive(), minutes.as_f64(), minutes.rate_units(r.below(100_000), r.below(6) as u8), minutes.seconds_units(r.below(6) as u8), minutes.combine(other, u128::checked_sub).map(|left| (left.num, left.den)), other.combine(minutes, u128::checked_sub).map(|left| (left.num, left.den)));
        }

        let key = casualties::Lifetime { a: (r.below(1 << 24) as u32, r.below(1 << 24) as u32), b: (r.next() as u32, r.below(9) as u32), start: x };
        let back = casualties::Lifetime::of(key.key());
        let sorted = casualties::Lifetime::canonical(key.b, key.a, y);
        l!(o, "lifetime", key.key(), back.a, back.b, back.start, sorted.a, sorted.b, sorted.start);
        let grouping = casualties::Grouping { first: 1, last: 2, war: r.maybe(|r| r.word()), ambiguous: r.one_in(2) };
        l!(o, "attribution", match grouping.attribution() { casualties::Attribution::One(_) => 0u8, casualties::Attribution::Ambiguous => 1, casualties::Attribution::None => 2 });
        let who = |r: &mut Draws| (r.below(4) as u32, r.below(2) as u32);
        let counters = r.many(8, |r| casualties::Counter { a: who(r), b: who(r), taken: r.maybe(|r| (r.long(), r.long())) });
        let sums = casualties::fold_pairs(&counters, |who| who != (3, 1), |who| who == (2, 0));
        l!(o, "pairs", sums.into_iter().map(|((by, to), sum)| ((by, to), sum.dealt, sum.incomplete)).collect::<Vec<_>>());
        let labels: Vec<(String, Option<&str>)> = r.many(6, |r| (["Spain", "Spain (to 1939)", "France"][r.below(3) as usize].to_owned(), r.maybe(|_| "1939")));
        let suffixes: Vec<String> = (0..6).map(|at| (at / 2).to_string()).collect();
        let items: Vec<_> = labels.iter().zip(&suffixes).map(|((label, date), suffix)| casualties::LabelEntry { label, departed_date: *date, fallback_suffix: suffix }).collect();
        l!(o, "labels", casualties::disambiguate_labels(&items));

        let listings = r.many(8, |r| { let first = r.below(40) as i32; civil_wars::Listing { a: r.below(6) as u32, b: r.below(6) as u32 + 3, first, last: first + r.below(6) as i32 } });
        for group in civil_wars::group_episodes(listings) {
            let spans = civil_wars::side_spans(&group);
            l!(o, "civil war", group.iter().map(|one| ((one.a, one.b), one.first, one.last)).collect::<Vec<_>>(), spans.iter().map(|(who, (first, last))| (*who, *first, *last)).collect::<Vec<_>>(), civil_wars::side_order(&spans), civil_wars::episode_id(group[0].first, group[0].a));
        }
        l!(o, "at war", civil_wars::is_at_war(r.maybe(|r| r.below(3) as i64 - 1), r.maybe(|r| r.below(3) as i64 - 1)));

        lifecycle(r, o);

        let token = if r.one_in(3) { r.below(0x5000) as u32 } else { diplomacy::RELATIONS[r.below(17) as usize].id() };
        l!(o, "relation", token, diplomacy::shown_title_key(token), diplomacy::relation_title_key(token, "word"), diplomacy::pact_kind_words(token), diplomacy::is_mutual_pact(token), diplomacy::incoming_first_pact(token), diplomacy::canonical_pact_kind(token), diplomacy::normalize_pact(token, r.below(3) as u32, r.below(3) as u32), diplomacy::pact_kind_order(token));

        l!(o, "career", division_career::enemy_killed_men(a), division_career::manpower_sum([x, y, small]), division_career::normalized_experience(a, small), division_career::normalized_experience(b, x), division_career::experience_level(&r.many(4, |r| r.below(900) as i64), r.below(1000) as i64), division_career::experience_level_key(small), division_career::unidentified_awards(small - 100, r.below(300) as u32));
        let history = u128::from(r.next()) << 64 | u128::from(r.next());
        l!(o, "history", history, division_career::history_division(history), division_career::history_list(history), division_career::history_ordinal(history), division_career::history_status(r.one_in(3), r.below(30) as i32), division_career::history_event_key(r.below(30) as i32 - 2, b"own").map(|key| String::from_utf8_lossy(key).into_owned()), division_career::single_side_country(&r.many(3, |r| r.below(2) as u32), &r.many(2, |r| r.below(2) as u32)));

        let steps: Vec<Result<i64, String>> = r.many(5, |r| if r.one_in(9) { Err(r.word().to_owned()) } else if r.one_in(9) { Ok(r.long()) } else { Ok(r.below(1000) as i64) });
        let sums = doctrines::cumulative_thresholds(&steps);
        l!(o, "doctrine", sums, sums.as_ref().ok().and_then(|sums| doctrines::track_ceiling(sums)));

        let last = match r.below(5) { 0 => 43_808_760, 1 => elections::RESET_LAST_ELECTION, 2 => x, _ => hour };
        l!(o, "election", last, elections::needs_election_cache(last), elections::last_election(last), elections::next_election(last, r.maybe(|r| if r.one_in(5) { r.int() } else { r.below(120) as i32 - 24 }), r.maybe(|r| r.maybe(Draws::hour))));

        let factions: HashSet<u64> = [1, 2, 3].into();
        let list = |r: &mut Draws| r.many(8, |r| (r.below(6) as u32, r.below(5)));
        let (before, now) = (factions::active_membership(list(r), &factions), factions::active_membership(list(r), &factions));
        l!(o, "factions", before.iter().map(|(who, id)| (*who, *id)).collect::<Vec<_>>(), factions::membership_changes(&before, &now).iter().map(|change| (change.country, change.faction, change.joined)).collect::<Vec<_>>());

        let total = if r.one_in(4) { r.long() } else { r.below(20_000_000) as i64 };
        let figures = focus::progress_figures_fixed5(r.maybe(|r| (if r.one_in(4) { r.long() } else { r.below(20_000_000) as i64 }, r.maybe(|r| if r.one_in(4) { r.long() } else { r.below(200_000) as i64 }))), r.maybe(|_| total), r.one_in(4));
        l!(o, "focus", total, (figures.elapsed_days, figures.permyriad, figures.days_left), figures.missing, focus::current_day(r.next() as u32, total), focus::current_day(small as u32, total), focus::format_days_fixed5(total));
        let end = |r: &mut Draws| [r.maybe(|r| r.below(2)), r.maybe(|r| r.below(2))];
        let read = end(r);
        l!(o, "guarantee", guarantees::guarantee_date(x, r.maybe(|_| y), &read, &if r.one_in(2) { read } else { end(r) }));

        leaders(r, o);

        l!(o, "naval month", naval_losses::month_start(x), naval_losses::month_index(x), naval_losses::month_index(hour), naval_losses::dotted_date(x), naval_losses::counting_from(r.one_in(2), r.maybe(|_| y), hour), naval_losses::month_opening(y, x), naval_losses::month_delta(a, r.maybe(|_| b), y, hour));
        l!(o, "naval notes", naval_losses::partial_note(r.below(2) as u8, r.maybe(|_| hour), r.below(4) as i64 - 1), naval_losses::month_partial_note(r.below(2) as u8, r.maybe(|r| if r.one_in(4) { r.long() } else { r.hour() as i64 }), hour, r.one_in(2), r.below(4) as i64, r.below(3) as i64));
        l!(o, "repair", naval_management::composition_chosen(token, 5), naval_management::rejoins(r.below(3), |id| id == 2), naval_management::ships_by_task_force(r.many(9, |r| r.below(4))).into_iter().collect::<Vec<_>>(), naval_management::position(x as u32));
        l!(o, "yard", naval_yards::ship_maximum(a), naval_yards::finite(a), naval_yards::refit_cost(a), naval_yards::share_hundredths(a, b), naval_yards::share_hundredths(small as i64, 400));
        l!(o, "small", nuclear_strikes::building_damage_raw(vec![a, b, c]), nukes::type_token(small as u32 % 4).map(|token| token.id()), nukes::stockpile_total([x, y]), occupation::mean(a, r.below(5) as i64 - 1), raids::finite(a), raids::launched(r.below(6) as i32, r.maybe(Draws::long)), raids::successful(r.below(7) as i32), raids::succeeded(5, r.below(7) as i32));
        l!(o, "operative", operatives::capture_progress(x, y, small), operatives::capture_progress(hour, hour + small, 30), operatives::cooldown_remaining(r.below(3) as u32, x, y), operatives::cooldown_remaining(1, hour + small, hour), operatives::skill_progress(a, x), operatives::skill_progress(small as i64 * 1000, r.below(4) as i32 - 1), operatives::terminal(small as u32 % 7));
        l!(o, "operative at work", operatives::working(r.below(2) as u8, r.below(6) as u32, r.maybe(|r| r.below(2) as u32), r.maybe(|r| r.below(2))), operatives::mission_key(small as u32 % 11), operatives::cooldown_key(small as u32 % 5));
        l!(o, "goal", wargoals::goal_state(r.maybe(|r| r.one_in(2)), r.one_in(2), r.maybe(Draws::hour), hour) as u8, wargoals::justification_paused(r.one_in(4), r.below(3) as i64 - 1, r.maybe(|r| r.below(4) as i64 - 2)));
        l!(o, "icon", power_spending::category_icon(["advisors", "ideas", "laws", "decisions", "diplomacy", "dailyCosts", "organisationUpkeep", "scriptEffects", "autonomy", "scientists", "traits", "promotions", "tactics", "raids", "ideas:x", "other"][r.below(16) as usize]));

        production(r, o);
        economy(r, o);
    }
    l!(o, "words", decisions::NO_SELECTION_COST, division_career::KILLS_UNKNOWN, chart_markers::POWER_SPEND_MARKERS, diplomacy::PACT_TOKENS, operatives::NULL_CAPTURE_HOUR, leader_career::LAND_SKILL_ICONS, leader_career::NAVY_SKILL_ICONS);
}

fn show_lifecycle(state: decisions::Lifecycle) -> String {
    use decisions::Lifecycle::*;
    match state {
        Active => "active".into(),
        Available => "available".into(),
        Completed => "completed".into(),
        Failed { observed_hour } => format!("failed {observed_hour}"),
        Aborted => "aborted".into(),
        ReEnableCooldown => "cooldown".into(),
        Unsupported { raw } => format!("unsupported {raw}"),
        NotApplicable { reason } => format!("no {reason}"),
        NotRecorded { reason } => format!("unknown {reason}"),
    }
}

fn lifecycle(r: &mut Draws, o: &mut String) {
    use decisions::*;
    let (container, valid, expects) = (r.maybe(|r| r.below(8) as u8), !r.one_in(5), r.one_in(2));
    let instance = r.maybe(|r| r.below(2) as u32);
    let script_instance = if r.one_in(3) { r.maybe(|r| r.below(2) as u32) } else { instance };
    let state = r.maybe(|r| r.below(7) as i32);
    let script_state = if r.one_in(3) { r.maybe(|r| r.below(7) as i32) } else { state };
    let resolved = resolve_lifecycle_change(container, valid, expects, instance, script_instance, state, script_state, 77);
    l!(o, "lifecycle", show_lifecycle(resolved), resolved.is_applicable());
    let end = r.maybe(|r| [EndKind::Completed, EndKind::Cancelled, EndKind::TimedOut, EndKind::Removed][r.below(4) as usize]);
    let held = r.maybe(|r| [Lifecycle::Active, Lifecycle::Available, Lifecycle::Completed, Lifecycle::Failed { observed_hour: 3 }, Lifecycle::Aborted, Lifecycle::ReEnableCooldown, Lifecycle::Unsupported { raw: 9 }][r.below(7) as usize]);
    let status = resolve_card_status(end, r.one_in(2), r.one_in(2), r.one_in(2), held);
    use CardStatus::*;
    l!(o, "card", match status { Active => 0, Available => 1, Taken => 2, Completed => 3, Failed => 4, Aborted => 5, Cancelled => 6, TimedOut => 7, Removed => 8, Unsupported(raw) => 100 + raw });
    let mut costs = CostAccumulator::default();
    for _ in 0..r.below(5) {
        let price = |r: &mut Draws| r.maybe(|r| r.maybe(|r| if r.one_in(3) { 0 } else { r.long() }));
        costs.push(CostReading { chargeable: r.one_in(2), partial_read: r.one_in(6), political: price(r), command: price(r) });
    }
    let show = |cost: CurrencyCost| match cost {
        CurrencyCost::NoSelectionCost => "free".to_owned(),
        CurrencyCost::NotApplicable(why) => format!("no {why}"),
        CurrencyCost::NotRecorded(why) => format!("unknown {why}"),
        CurrencyCost::Known(spent) => format!("spent {spent}"),
        CurrencyCost::Partial { spent_raw, reason } => format!("at least {spent_raw} {reason}"),
    };
    l!(o, "costs", show(costs.political()), show(costs.command()));
}

fn leaders(r: &mut Draws, o: &mut String) {
    use leader_career::*;
    let show = |start: ServiceStart| match start { ServiceStart::Since { hour } => format!("since {hour}"), ServiceStart::Before { hour } => format!("before {hour}"), ServiceStart::Unknown { reason } => reason.to_owned() };
    let prior = [PriorLeaders::BranchStart, PriorLeaders::Gap, PriorLeaders::Withheld, PriorLeaders::Complete, PriorLeaders::Truncated, PriorLeaders::Unavailable, PriorLeaders::NotRecorded][r.below(7) as usize];
    let first = classify_service_start(5, prior);
    l!(o, "service", show(first), show(step_service_start(6, prior, r.maybe(|_| first))), show(step_service_start(7, PriorLeaders::Complete, Some(first))));
    let (raw, required) = (r.long(), r.long());
    l!(o, "experience", trait_experience_kind(r.below(3) as u8) == TraitExperienceKind::Factor, required_experience_raw(r.int()), experience_whole(raw), experience_progress(raw, required), experience_points_text(raw), experience_points_text(r.below(3_000_000) as i64 - 1_500_000), portrait_category(r.below(4) as u8));
    let top = r.below(8) as i32;
    l!(o, "skill", maximum_skill(r.below(9) as i32 - 1, |level| if level > 6 { None } else { Some((level < top).then_some(level)) }), fold_trait_date(r.maybe(|r| (r.int(), r.below(3) as u8)), 9, r.below(3) as u8));
    let one = |r: &mut Draws| LeaderRank { skill: r.maybe(|r| r.below(2) as i32), won: r.below(2), fought: r.below(2), components_sum: r.below(2) as i64, name: r.maybe(|r| ["Ada", "Bo"][r.below(2) as usize]), handle: r.below(3) };
    let (a, b) = (one(r), one(r));
    l!(o, "rank", leader_rank_cmp(a, b) as i8, components_sum([r.int(), r.int(), r.int(), r.int()]));
}

fn production(r: &mut Draws, o: &mut String) {
    use production_detail::*;
    let show = |amount: Amount| match amount { Amount::Known(value) => value.to_string(), Amount::Unknown(why) => why.reason_text().to_owned() };
    let row = |r: &mut Draws| RocketRow { units: r.long(), units_exact: !r.one_in(4), spent: r.long() };
    let (a, b) = (row(r), row(r));
    for count in [ProducedCount::Units, ProducedCount::Ic] { l!(o, "produced", show(a.amount(count)), show(a.amount(count).plus(b.amount(count))), show(a.amount(count).minus(b.amount(count)))); }
    let far = Amount::Known(i128::MAX - r.below(3) as i128);
    l!(o, "produced far", show(far.plus(a.amount(ProducedCount::Ic))), show(Amount::Known(i128::MIN).minus(b.amount(ProducedCount::Ic))));
    let coverage = ProductionCoverage { observation: None, units_unknown_from: r.maybe(|r| r.below(9) as i32), spending_unknown_from: r.maybe(|r| r.below(9) as i32), reason: r.below(9) as u8 };
    l!(o, "coverage", coverage.unknown(ProducedCount::Units, 4).map(ProducedUnknown::reason_text), coverage.unknown(ProducedCount::Ic, 4).map(ProducedUnknown::reason_text));
    let rows = r.many(4, |r| DesignRow { purpose: r.below(9) as u8, units: r.long(), inexact_rows: r.long(), spent: r.maybe(Draws::long), spent_reason: r.below(9) as u8 });
    let show_rows = |rows: Vec<DesignRow>| rows.iter().map(|row| ((row.purpose, row.units), (row.inexact_rows, row.spent), row.spent_reason)).collect::<Vec<_>>();
    let mut text = encode_design_rows(&rows);
    l!(o, "design rows", text, decode_design_rows(&text).map(show_rows));
    text = damaged(r, text);
    l!(o, "design rows damaged", text, decode_design_rows(&text).map(show_rows));
    let text = encode_rocket_row(a);
    let show_row = |row: RocketRow| (row.units, row.units_exact, row.spent);
    l!(o, "rocket", text, decode_rocket_row(&text).map(show_row));
    let text = damaged(r, text);
    l!(o, "rocket damaged", text, decode_rocket_row(&text).map(show_row));
}
fn damaged(r: &mut Draws, text: String) -> String {
    let mut bytes = text.into_bytes();
    if bytes.is_empty() { return ":".into() }
    let at = r.below(bytes.len() as u64) as usize;
    match r.below(3) {
        0 => { bytes.remove(at); }
        1 => { let own = bytes[at]; bytes.insert(at, own); }
        _ => bytes[at] = b":;|,-+0%x@."[r.below(11) as usize],
    }
    String::from_utf8(bytes).unwrap()
}

fn economy(r: &mut Draws, o: &mut String) {
    let years = [1936, 1940, 2000, -5, i32::MAX];
    let year = years[r.below(5) as usize];
    let calm = r.one_in(2);
    let any = |r: &mut Draws| if calm { r.below(400_000) as i64 - 100_000 } else { r.long() };
    let hour = r.hour();
    let rate = research::rate_at_hour(year, any(r), any(r), any(r), any(r), hour);
    l!(o, "rate", year, hour, rate.map(|rate| ((rate.rate_raw, rate.penalty_raw), rate.ahead_days, rate.floored)));
    let row = resources::ResourceRow { produced: any(r), adjustment: any(r), imported: any(r), used: any(r), special_total: any(r), production_demand: any(r), to_export: any(r) };
    let total = i128::from(r.below(3)) - 1;
    let screen = resources::screen(row, total);
    l!(o, "screen", total, [screen.produced, screen.imported, screen.exported, screen.special_projects, screen.production, screen.net], screen.inflow(), screen.outflow());
    let (a, b) = (r.long(), r.long());
    l!(o, "whole", a, resources::whole(i128::from(a)), resources::whole(i128::from(a) * i128::from(b)));
    let balance = |net: Option<i64>, at| { let (group, amount, at) = resources::balance_order(net.map(i128::from), at); (group, amount, at) };
    l!(o, "balance", balance(r.maybe(|r| r.amount()), 4));

    use special_projects::*;
    let mut seen = HashSet::new();
    for _ in 0..3 {
        let entries: Vec<HistoryEntry> = (0..r.below(4) as u32).map(|ordinal| { let marker = if r.one_in(3) { 1 } else { 9 }; HistoryEntry { ordinal, reward: marker, option: if r.one_in(5) { 1 } else { marker }, date: r.below(20) as i32 } }).collect();
        let done = collect_completions(&mut seen, 5, 15, r.below(2) as u32, 3, &entries, r.maybe(|r| (7, r.below(20) as i32)), 9);
        l!(o, "projects", done.iter().map(|done| ((done.date, done.owner), (done.local, done.ordinal), done.definition)).collect::<Vec<_>>());
    }
    l!(o, "project", is_project_completed(if r.one_in(2) { PHASE_COMPLETED } else { 1 }, r.below(2) as u8), read_is_current(r.below(40) as i32, 30));

    let mut seen = HashSet::new();
    for hour in [10, 20] {
        let relations = r.many(6, |r| subjects::SubjectRelation { overlord: r.below(3) as u32, subject: r.below(4) as u32, start_hour: r.below(20) as i32, end_hour: r.below(30) as i32, cancel: u8::from(r.one_in(6)) });
        l!(o, "subjects", subjects::subject_starts(&mut seen, 4, hour, relations).iter().map(|start| (start.hour, start.subject, start.overlord)).collect::<Vec<_>>());
    }
}

mod battle {
    use super::*;
    use battle_link::*;

    pub fn span(span: HourSpan) -> (i32, i32) { (span.first, span.last) }
    pub fn result(result: ResultRef) -> (u64, i32, i32) { (result.id, result.from_hour, result.result_hour) }
    pub fn spans(r: &mut Draws, most: u64) -> Vec<HourSpan> {
        let mut at = r.below(20) as i32;
        r.many(most, |r| { let first = at; let last = first + r.below(8) as i32; at = last + 1 + r.below(5) as i32; HourSpan { first, last } })
    }
    pub fn texts(r: &mut Draws, o: &mut String) {
        let any = r.many(6, |r| { let first = r.below(40) as i32; HourSpan { first, last: first + r.below(8) as i32 - 1 } });
        l!(o, "merge", merge_spans(any.iter().copied()).into_iter().map(span).collect::<Vec<_>>(), clamp_open_span(r.below(30) as i32, r.below(40) as i32, &spans(r, 3)).map(span));
        l!(o, "far spans", merge_spans([HourSpan { first: i32::MIN, last: i32::MAX }, HourSpan { first: r.int(), last: i32::MAX }]).into_iter().map(span).collect::<Vec<_>>());
        let sources = r.many(3, |r| SourceSpan { combat: r.next(), start_hour: r.int(), end_hour: r.int() });
        let written = [encode_spans(&any), encode_source_spans(&sources), LandBattleKey { combat: r.next(), start_hour: r.int(), result_only_hour: r.maybe(Draws::int) }.encode(), NavalBattleKey::Live { combat: r.next(), first_hour: r.int() }.encode(), NavalBattleKey::Result { id: r.next() }.encode(), NavalCombatRef(r.below(3)).encode(), ResultRef { id: r.next(), from_hour: r.int(), result_hour: r.int() }.encode(), naval_battle::encode_sinking_subject(r.int(), OccurrenceId { born: r.int(), id: r.next() }), r.word().to_owned()];
        for text in written {
            let broken = if r.one_in(3) { damaged(r, text) } else { text };
            let naval = NavalBattleKey::parse(&broken).map(|key| match key { NavalBattleKey::Live { combat, first_hour } => (combat, Some(first_hour)), NavalBattleKey::Result { id } => (id, None) });
            l!(o, "parse", broken, parse_spans(&broken).map(|spans| spans.into_iter().map(span).collect::<Vec<_>>()), parse_source_spans(&broken).map(|spans| spans.into_iter().map(|span| (span.combat, span.start_hour, span.end_hour)).collect::<Vec<_>>()), LandBattleKey::parse(&broken).map(|key| (key.combat, key.start_hour, key.result_only_hour)), naval, NavalCombatRef::parse(&broken).map(|key| key.0), ResultRef::parse(&broken).map(result), naval_battle::parse_sinking_subject(&broken).map(|(hour, row)| (hour, row.born, row.id)));
        }
    }
    pub fn sinkings(r: &mut Draws, o: &mut String) {
        let live = r.many(3, |r| { let first_hour = r.below(20) as i32; let last_hour = first_hour + r.below(12) as i32; LiveIncarnation { first_hour, last_hour, deletion_hour: r.maybe(|_| last_hour + 1) } });
        let results = r.many(3, |r| { let start_hour = r.below(20) as i32; ResultSourceLink { result_id: r.below(2), result_hour: r.below(30) as i32, from_hour: r.below(30) as i32, start_hour, end_hour: start_hour + r.below(12) as i32 } });
        let show = |matched: SinkingMatch| match matched { SinkingMatch::Linked { combat, live_first_hour, result: held } => Ok((combat, live_first_hour, held.map(result))), SinkingMatch::Unlinked(why) => Err(why.message()) };
        let matched = resolve_sinking(r.below(9), r.below(30) as i32, &live, &results);
        let (gated, later) = gate_sinking_at_hour(matched, r.below(30) as i32);
        l!(o, "sinking", show(matched), show(gated), later, proven_deletion_hour(r.one_in(2), if r.one_in(9) { i32::MAX } else { r.below(30) as i32 }, 20, !r.one_in(5), !r.one_in(5), r.one_in(5)));
    }
    pub fn links(r: &mut Draws, o: &mut String) {
        let kind = if r.one_in(2) { BattleKind::Land } else { BattleKind::Naval };
        let link = BattleLink {
            scope: Scope::new(r.word(), r.below(3)),
            occurrence: OccurrenceId { born: 1, id: 2 },
            kind,
            combat: r.maybe(|r| r.below(9)),
            live_spans: spans(r, 3),
            province: r.maybe(|r| r.below(9) as u32),
            lead_slot: r.maybe(|r| r.below(9) as u32),
            lead_tag: r.maybe(|r| r.word().to_owned()),
            lead_missing: r.maybe(|r| r.word().to_owned()),
            result: r.maybe(|r| ResultRef { id: r.below(9), from_hour: r.below(50) as i32, result_hour: r.below(50) as i32 }),
            start_hour: r.below(30) as i32,
            end_hour: r.maybe(|r| r.below(50) as i32),
            end_seen: r.one_in(2),
            within_hour: r.one_in(2),
        };
        let first = r.below(20) as i32;
        let branch = HourSpan { first, last: first + r.below(50) as i32 };
        let at = r.below(60) as i32;
        let selected = link.at_hour(at, branch, r.maybe(|r| r.below(60) as i32));
        let observer = |who: Result<Observer, &str>| who.map(|who| (who.slot, who.tag)).map_err(str::to_owned);
        l!(o, "observer", observer(link.observer()));
        match selected {
            Err(why) => l!(o, "no battle", why),
            Ok(held) => {
                l!(o, "battle", held.live_spans.iter().copied().map(span).collect::<Vec<_>>(), held.result.map(result), held.end_hour, held.end_seen, held.as_of_hour, held.playback_span.map(span), held.initial_hour, held.within_hour, held.scope.revision, held.province);
                for _ in 0..3 {
                    let hour = r.below(60) as i32;
                    let chosen = held.selection_at(hour).map(|chosen| match chosen { CombatSelection::Land(id) => (0u8, id), CombatSelection::Naval(id) => (1, id), CombatSelection::NavalResult(id) => (2, id) });
                    l!(o, "selection", hour, chosen, held.battle_tab_refusal(hour));
                }
                l!(o, "observer", observer(held.observer()));
            }
        }
    }
}

fn figure<T: P>(figure: &land_battle::Figure<T>) -> String {
    match figure { land_battle::Figure::Known { value, so_far } => format!("{} {}", p(value), p(so_far)), land_battle::Figure::Missing(why) => p(why) }
}
fn chart(runs: &[land_battle::ChartRun]) -> Vec<((i32, i32), i64, bool)> {
    runs.iter().map(|run| ((run.first_hour, run.last_hour), run.value, run.break_before)).collect()
}
fn countries(sides: &[land_battle::SideCountries; 2]) -> String {
    sides.iter().map(|side| format!("{} {}", p(&side.slots), p(&side.missing_reason))).collect::<Vec<_>>().join(" ")
}

pub fn battles(r: &mut Draws, o: &mut String) {
    for _ in 0..4000 {
        battle::texts(r, o);
        battle::sinkings(r, o);
        battle::links(r, o);
        land(r, o);
        naval(r, o);
        let (a, b) = (r.long(), r.long());
        l!(o, "scale", a, land_battle::nice_ceiling(a), land_battle::nice_ceiling(r.below(1_000_000) as i64), land_battle::design_ic_fixed5(a, b), land_battle::design_ic_fixed5(r.amount(), r.amount()), land_battle::total_ic_fixed5(&r.many(4, |r| (r.amount(), r.maybe(Draws::amount)))));
    }
}

fn land(r: &mut Draws, o: &mut String) {
    use land_battle::*;
    let result = [BattleResult::Ongoing, BattleResult::AttackerWon, BattleResult::DefenderWon, BattleResult::Unknown][r.below(4) as usize];
    let number = |r: &mut Draws| if r.one_in(4) { Err(r.word().to_owned()) } else { Ok(r.below(9000) as i64) };
    let slots = |r: &mut Draws| r.many(2, |r| r.below(9) as u32);
    let runs: Vec<CourseRun> = battle::spans(r, 4).into_iter().map(|span| CourseRun { first_hour: span.first, last_hour: span.last, divisions: [r.maybe(|r| r.below(30) as u32), r.maybe(|r| r.below(30) as u32)], men: [number(r), number(r)], countries: [slots(r), slots(r)], countries_unknown: [r.one_in(4), r.one_in(4)] }).collect();
    let entries = |r: &mut Draws| if r.one_in(5) { Err(r.word().to_owned()) } else { Ok(r.many(5, |r| EquipmentEntry { variant: r.below(4), name: r.maybe(|r| r.word().to_owned()), name_missing: r.maybe(|r| r.word().to_owned()), amount_raw: if r.one_in(3) { 0 } else { r.below(9) as i64 }, ic_fixed5: r.maybe(|r| if r.one_in(5) { i64::MAX } else { r.below(100) as i64 }) })) };
    let mut hour = r.below(20) as i32;
    let reads: Vec<LossRead> = r.many(5, |r| { hour += 1 + r.below(8) as i32; LossRead { hour, terminal: r.one_in(5), manpower: [number(r), number(r)], ic_fixed5: [number(r), number(r)], equipment: [entries(r), entries(r)] } });
    let course = LandBattleCourse {
        key: battle_link::LandBattleKey { combat: 1, start_hour: 2, result_only_hour: r.maybe(|_| 3) },
        start_hour: 2, start_exact: true, end_hour: r.maybe(|r| r.below(50) as i32), end_seen: r.one_in(2), end_missing: None, province: None, place: None, place_missing: None, terrain: None, terrain_missing: None,
        result, result_missing: r.maybe(|r| r.word().to_owned()), final_countries: [slots(r), slots(r)], final_countries_unknown: [r.one_in(4), r.one_in(4)], peak_divisions: [r.maybe(|_| 5), r.maybe(|_| 6)],
        men_missing: r.maybe(|r| r.word().to_owned()), ic_missing: r.maybe(|r| r.word().to_owned()), runs, reads, progress: vec![], gaps: vec![],
    };
    for _ in 0..2 {
        let (hour, as_of) = (r.below(60) as i32, r.below(60) as i32);
        let span = r.maybe(|r| battle_link::HourSpan { first: 0, last: r.below(60) as i32 });
        for settled in [false, true] {
            let sides = course.figures_at(hour, settled, as_of, |hour| format!("<{hour}>"));
            for side in &sides { writeln!(o, "land side {} {} {} {}", figure(&side.divisions), figure(&side.men), figure(&side.casualties), figure(&side.ic_fixed5)).unwrap(); }
            let ended = match course.result_at(hour, settled) { ResultAt::Ongoing => "ongoing".to_owned(), ResultAt::UnderWay => "under way".into(), ResultAt::AttackerWon => "attacker".into(), ResultAt::DefenderWon => "defender".into(), ResultAt::Unknown { reason } => format!("unknown {reason}"), ResultAt::Gap { reason } => format!("gap {reason}") };
            l!(o, "land", hour, as_of, settled, ended, course.gated_end_hour(as_of), course.settled(hour, span, as_of), countries(&course.countries_at(hour, settled)));
            let better = |variant: u64| (variant == 2).then(|| "Better".to_owned());
            if let Some(at) = course.equipment_at(hour, settled, as_of, &better) {
                let side = |rows: &Result<Vec<MergedDesignLoss>, String>| rows.clone().map(|rows| rows.into_iter().map(|row| ((row.name, row.name_missing), (row.amount_raw, row.ic_fixed5), row.designs)).collect::<Vec<_>>());
                l!(o, "equipment", at.hour, at.terminal, side(&at.sides[0]), side(&at.sides[1]), at.zero_counts);
            }
        }
        let (losses, divisions) = (course.casualty_series(as_of), course.division_series(as_of));
        l!(o, "series", chart(&losses[0]), chart(&losses[1]), chart(&divisions[0]), chart(&divisions[1]));
    }
    let show = |rows: Vec<EquipmentEntry>| rows.into_iter().map(|row| ((row.variant, row.name), (row.name_missing, row.amount_raw), row.ic_fixed5)).collect::<Vec<_>>();
    if let Ok(rows) = entries(r) {
        let text = encode_equipment_entries(&rows);
        l!(o, "equipment text", text, decode_equipment_entries(&text).map(show));
        let text = damaged(r, text);
        l!(o, "equipment text damaged", text, decode_equipment_entries(&text).map(show));
    }
}

fn naval(r: &mut Draws, o: &mut String) {
    use naval_battle::*;
    let status = |r: &mut Draws| [NavalBattleStatus::Ongoing, NavalBattleStatus::AttackerWon, NavalBattleStatus::DefenderWon, NavalBattleStatus::Unknown][r.below(4) as usize];
    let count = |r: &mut Draws| [r.maybe(|r| r.below(30) as u32), r.maybe(|r| r.below(30) as u32)];
    let slots = |r: &mut Draws| r.many(2, |r| r.below(9) as u32);
    let why = |r: &mut Draws| r.maybe(|r| r.word().to_owned());
    let mut hour = r.below(10) as i32;
    let reads: Vec<NavalCourseRead> = r.many(5, |r| { hour += 1 + r.below(8) as i32; NavalCourseRead { hour, status: status(r), resulted: r.one_in(3), ships: count(r), convoys: count(r), ships_sunk: count(r), convoys_sunk: count(r), ic_fixed5: [r.maybe(Draws::amount), r.maybe(Draws::amount)], countries: [slots(r), slots(r)], countries_missing: [why(r), why(r)] } });
    let fleet = |r: &mut Draws| NavalFleetSide { names: r.many(3, |r| r.word().to_owned()), unknown: why(r) };
    let mut hour = r.below(10) as i32;
    let fleet_reads = r.many(3, |r| { hour += 1 + r.below(9) as i32; NavalFleetRead { hour, sides: [fleet(r), fleet(r)] } });
    let named_ships = r.many(5, |r| NavalNamedShip { sink_hour: r.below(4) as i32, known_at: r.below(40) as i32, name: why(r), class_name: None, cause: None, cause_missing: None });
    let detail = NavalBattleDetail {
        key: battle_link::NavalBattleKey::Result { id: 1 }, start_hour: 1, end_hour: r.maybe(|r| r.below(50) as i32), end_seen: r.one_in(2), province: None, port_strike: false, place: None, place_missing: None,
        status: status(r), result_hour: r.maybe(|r| r.below(50) as i32), final_countries: [slots(r), slots(r)], final_countries_missing: [why(r), why(r)], reads, fleet_reads, named_ships, ship_read: r.maybe(|r| r.below(40) as i32),
        gaps: battle::spans(r, 2), unavailable: None,
    };
    let show_fleet = |side: &NavalFleetSide| (side.names.clone(), side.unknown.clone());
    for _ in 0..2 {
        let (hour, as_of) = (r.below(50) as i32, r.below(50) as i32);
        let span = r.maybe(|r| battle_link::HourSpan { first: 0, last: r.below(60) as i32 });
        for settled in [false, true] {
            for side in &detail.figures_at(hour, settled, as_of) { writeln!(o, "naval side {} {} {} {} {}", figure(&side.ships), figure(&side.convoys), figure(&side.ships_sunk), figure(&side.convoys_sunk), figure(&side.ic_fixed5)).unwrap(); }
            let ended = match detail.result_at(hour, settled, as_of) { NavalResultAt::Ongoing => "ongoing".to_owned(), NavalResultAt::UnderWay => "under way".into(), NavalResultAt::AttackerWon => "attacker".into(), NavalResultAt::DefenderWon => "defender".into(), NavalResultAt::Unknown { reason } => format!("unknown {reason}"), NavalResultAt::Gap { reason } => format!("gap {reason}") };
            let (fleet_hour, fleets) = detail.fleets_at(hour, settled, as_of);
            let (ship_hour, ships) = detail.named_ships_at(hour, settled, as_of);
            let ships: Vec<usize> = ships.iter().map(|ship| detail.named_ships.iter().position(|own| std::ptr::eq(own, *ship)).unwrap()).collect();
            l!(o, "naval", hour, as_of, settled, ended, detail.gated_end_hour(as_of), detail.in_gap(hour), detail.settled(hour, span, as_of), detail.read_at(hour, settled, as_of).map(|read| detail.reads.iter().position(|own| std::ptr::eq(own, read)).unwrap()), countries(&detail.countries_at(hour, settled, as_of)), fleet_hour, show_fleet(&fleets[0]), show_fleet(&fleets[1]), ship_hour, ships);
        }
    }
    l!(o, "status", detail.status.as_str(), NavalBattleStatus::parse(detail.status.as_str()) as u8, NavalBattleStatus::parse(r.word()) as u8);
    let text = encode_fleet_side(&fleet(r));
    l!(o, "fleet text", text, decode_fleet_side(&text).as_ref().map(show_fleet));
    let text = damaged(r, text);
    l!(o, "fleet text damaged", text, decode_fleet_side(&text).as_ref().map(show_fleet));
    let text = encode_country_side(&slots(r), r.maybe(|r| r.word()));
    l!(o, "country text", text, decode_country_side(&text));
    let text = damaged(r, text);
    l!(o, "country text damaged", text, decode_country_side(&text));
}

fn world_of(r: &mut Draws) -> (u32, war_overview::World) {
    use war_overview::*;
    let count = 3 + r.below(6) as u32;
    let mut world = World::default();
    for a in 0..count {
        for b in a + 1..count {
            let listed = r.one_in(2);
            let active = listed && !r.one_in(5);
            if listed { world.owned.entry(a).or_default().push(b); world.owned.entry(b).or_default().push(a); }
            if listed && r.one_in(20) { world.owned.entry(a).or_default().push(b); }
            if active {
                world.adjacent.entry(a).or_default().push(b);
                world.adjacent.entry(b).or_default().push(a);
                world.relations.insert((a, b), if r.one_in(2) { Relation { first_country: a, second_country: b, start_hour: r.below(4) as i32, first_was_instigator: r.below(2) as u8 } } else { Relation { first_country: b, second_country: a, start_hour: r.below(4) as i32, first_was_instigator: r.below(2) as u8 } });
            }
        }
        if !r.one_in(3) { world.factions.insert(a, r.below(3)); }
        if !r.one_in(40) { world.scores.insert(a, Score { major: if r.one_in(60) { 2 } else { r.below(2) as u8 }, divisions: r.below(4) as i32, factories: r.below(3) as i32, view_subject: r.below(2) as u8, score_available: u8::from(!r.one_in(30)) }); }
    }
    (count, world)
}

fn torn(r: &mut Draws, o: &mut String) {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let (count, mut world) = world_of(r);
    for a in 0..count {
        for b in a + 1..count {
            if r.one_in(6) { world.relations.remove(&(a, b)); }
        }
    }
    for view in 0..count.min(4) {
        for (blob, pairs) in world.grouping(view).blobs {
            let mut blob = blob;
            match r.below(6) { 0 => drop(blob.first.remove(0)), 1 => drop(blob.second.pop()), _ => () }
            let mut orders = Vec::new();
            let named = catch_unwind(AssertUnwindSafe(|| world.representative(&blob, &pairs, &mut orders))).unwrap_or_else(|_| Err("stops".to_owned()));
            l!(o, "torn", blob.first, blob.second, pairs, named, orders.iter().map(|order| (order.first, order.second, order.order as i8)).collect::<Vec<_>>());
        }
    }
}

pub fn wars(r: &mut Draws, o: &mut String) {
    use war_overview::*;
    for round in 0..6000 {
        let (count, world) = world_of(r);
        for view in 0..count.min(4) {
            let group = world.grouping(view);
            let mut countries: Vec<u32> = group.countries.iter().copied().collect();
            countries.sort_unstable();
            l!(o, "grouping", group.view, countries);
            for (blob, pairs) in &group.blobs {
                let mut orders = Vec::new();
                let named = world.representative(blob, pairs, &mut orders);
                l!(o, "blob", blob.first, blob.second, pairs, named, orders.iter().map(|order| (order.first, order.second, order.order as i8)).collect::<Vec<_>>());
            }
            l!(o, "allied", world.allied(view, r.maybe(|_| view), r.below(count as u64) as u32), world.same_faction(view, 1), world.score(view));
        }

        struct Open(usize, Vec<u32>);
        impl OpenWar for Open { type Key = u32; fn id(&self) -> usize { self.0 } fn relations(&self) -> impl Iterator<Item = &u32> { self.1.iter() } }
        struct Seen(Vec<u32>, Option<u32>);
        impl SeenGroup for Seen { type Key = u32; fn relations(&self) -> impl Iterator<Item = &u32> { self.0.iter() } fn representative(&self) -> Option<&u32> { self.1.as_ref() } }
        let open: Vec<Open> = (0..r.below(4) as usize).map(|id| Open(id, r.many(4, |r| r.below(8) as u32))).collect();
        let current: Vec<Seen> = r.many(5, |r| Seen(r.many(4, |r| r.below(8) as u32), r.maybe(|r| r.below(8) as u32)));
        l!(o, "assignment", assignment(open.len(), &open, &current));

        let sides: Vec<(Vec<u32>, Vec<u32>)> = r.many(3, |r| (r.many(3, |r| r.below(5) as u32), r.many(3, |r| r.below(5) as u32)));
        let borrowed: Vec<(&[u32], &[u32])> = sides.iter().map(|(a, b)| (a.as_slice(), b.as_slice())).collect();
        let merged = merge_sides(&borrowed);
        l!(o, "merged", merged.0, merged.1, contribution_group((&merged.0, &merged.1), borrowed.iter().copied()));
        let best = main_war(r.many(4, |r| Candidate { active: r.one_in(2), participants: r.below(3) as usize, last: r.below(3) as i32, id: r.below(9) }));
        l!(o, "main war", best.map(|war| (war.id, war.participants, war.last)));

        let relation = Relation { first_country: 4, second_country: 5, start_hour: 0, first_was_instigator: r.below(2) as u8 };
        let keys = NameKeys::new("WAR", r.maybe(|r| r.word()), "GER", "POL");
        l!(o, "naming", relation.instigator(), naming_sides(&relation), goal_count(7, 8, r.below(2) as u32), goal_key(r.next() as u32, r.next() as u32, r.next() as u32), keys.chosen(true, true), keys.chosen(false, true), keys.chosen(false, false), extra_name(r.one_in(2), |who| if who == 1 { Err(who) } else { Ok(who == 2) }, r.below(4) as u32, r.below(4) as u32));
        let goal = WarGoal { resolved: r.below(2) as u8, type_token: 1, state_count: r.below(2) as u32, first_state: 9, country_count: r.below(2) as u32, first_country: r.below(2) as u32 };
        l!(o, "goal", goal.names(), goal.state(), goal.country().map(|country| match country { GoalCountry::Reserved => 0, GoalCountry::Raw(raw) => raw + 1 }));
        let names = NameArguments { first: "a", second: "b", first_country: "c", second_country: "d", state: r.maybe(|_| "e"), country: r.maybe(|_| ("f", "g")) };
        l!(o, "arguments", names.pairs());

        let mut held = Capitulations::<u32>::default();
        for hour in 0..5 {
            match r.below(4) { 0 => held.forget_identities(), _ => held.identities(r.many(4, |r| (r.below(4) as u32, r.below(3) as u32)), hour * 10, r.one_in(6)) }
            for _ in 0..3 {
                let seen = held.see(r.below(4) as u32, r.below(50) as i32, hour * 10 + 5);
                l!(o, "capitulated", match seen { Capitulated::New(who, hour) => (0u8, who, hour), Capitulated::Again => (1, 0, 0), Capitulated::Unobserved => (2, 0, 0), Capitulated::Unknown => (3, 0, 0) });
            }
        }
        let members = r.many(4, |r| (r.below(5) as u32, r.below(3) as i32));
        l!(o, "lead", side_lead(&members, r.maybe(|r| r.below(5) as u32), &r.many(2, |r| r.below(5) as u32)), capitulated_during(3, 5, r.below(8) as i32));
        let gave_up = r.many(3, |r| (r.below(4) as u32, r.below(9) as i32));
        let sides = [(r.maybe(|r| r.below(4) as u32), r.one_in(2)), (r.maybe(|r| r.below(4) as u32), r.one_in(2))];
        l!(o, "ending", match ending(r.one_in(6), r.one_in(6), sides, &gave_up) { Ending::Ongoing => (0u8, 0, 0), Ending::LastRecorded => (1, 0, 0), Ending::Ended => (2, 0, 0), Ending::Capitulated { side, lead, hour } => (3 + side as u8, lead, hour) });

        let (own, opponents) = (r.many(4, |r| r.below(6) as u32), r.many(3, |r| r.below(6) as u32));
        let missing = r.below(12) as u32;
        let scored = score_side(&own, &opponents, |a, b| (a + b) % 3 != 0, |a, b| if a * 2 + b == missing { Ledger::Missing } else if a + b * 2 == missing + 5 { Ledger::Ambiguous } else { Ledger::One(war_participation::Scores { casualties: i64::from(a * 10 + b), ..Default::default() }) }, |a, b| war_participation::DeliveryHistory { fuel_sent: i64::from(a * 100 + b), ..Default::default() }, |against, sent| war_participation::Scores { casualties: against.iter().map(|one| one.casualties).sum(), lend_lease_sent: sent.iter().map(|one| one.fuel_sent).sum(), first: against.len() as u32, second: sent.len() as u32, ..Default::default() });
        l!(o, "scored", scored.map(|scores| scores.iter().map(|own| ((own.first, own.second), own.casualties, own.lend_lease_sent)).collect::<Vec<_>>()).map_err(|gap| gap as u8));

        let values = r.many(5, |r| (r.next() as u32, if round % 2 == 0 { r.long() } else { r.below(1000) as i64 - 300 }, r.below(2) as i64));
        let all = magnitude(values.iter().map(|value| value.1));
        let participation = r.one_in(3);
        let total = war_total(!r.one_in(4), participation, all, i128::from(r.below(5000)));
        let side = measure_side(values, participation, total);
        l!(o, "measured", all, total, side.total, side.share_of_war, side.partial, side.members.iter().map(|one| ((one.who, one.value), (one.share_of_side, one.share_of_war), one.partial)).collect::<Vec<_>>(), permyriad(i128::from(r.long()), i128::from(r.long())));

        transitions(r, o);
    }
    for _ in 0..3000 { torn(r, o); }
}

fn transitions(r: &mut Draws, o: &mut String) {
    use war_transitions::*;
    let mut seen = HashSet::new();
    let mut told = HashSet::new();
    for _ in 0..2 {
        let relations = r.many(5, |r| WarRelation { first_country: r.below(3) as u32, second_country: r.below(3) as u32, start_hour: r.below(9) as i32, end_hour: 0, first_was_instigator: r.below(2) as u8 });
        l!(o, "starts", war_starts(&mut seen, 3, relations).iter().map(|start| (start.hour, start.attacking, start.defending)).collect::<Vec<_>>());
        let rows = r.many(5, |r| CapitulationReading { country: r.below(3) as u32, capitulated: r.below(3) as u8, capitulated_hour: r.below(9) as i32 });
        l!(o, "gave up", capitulations(&mut told, 3, rows).iter().map(|event| (event.hour, event.country)).collect::<Vec<_>>());
    }
    l!(o, "missing", war_start_missing(&r.maybe(|_| 1), &r.maybe(|_| 1)), relation_ongoing(r.below(9) as i32, r.below(9) as i32, 5), country_for_slot(&r.many(3, |r| r.below(3) as u32), 1));
    let party = |raw: u32, world: u64| resolve_war_party(raw, |raw| ((u64::from(raw) + world) % 5 != 0).then_some(raw * 10), |slot, raw| ((u64::from(slot) + world) % 7 != 0).then_some(raw / 2));
    let show = |party: WarParty| ((party.raw, party.id), party.slot, party.missing.map(|why| why as u8));
    let (before, now) = (r.below(9), r.below(9));
    let (candidates, active) = (r.many(5, |r| (r.below(9) as u32, r.below(9) as u32)), r.many(4, |r| (r.below(9) as u32, r.below(9) as u32)));
    let step = war_ends(50, &candidates, &active, |raw| party(raw, before), |raw| party(raw, now), |party| party.slot.filter(|slot| slot % 3 != 0));
    let native = r.many(5, |r| { let one = |r: &mut Draws| NativeParty { reference: r.below(9) as u32, id: r.maybe(|r| r.below(5) as u32), slot: r.maybe(|r| r.below(9) as u32 * 10) }; NativeWarEnd { hour: 48 + r.below(3) as i32, observed: r.below(90) as i32, actor: one(r), target: one(r) } });
    l!(o, "ends", step.ambiguous);
    for end in &step.ends { l!(o, "end", end.hour, show(end.parties[0]), show(end.parties[1]), end.slots_at_end, superseded_by_native(end, &native), native.iter().map(|native| war_end_matches_native(end, native)).collect::<Vec<_>>()); }
}

struct Tables(HashMap<(u32, u32), (String, i32)>, HashMap<u32, peace::PeaceGovernment>, HashMap<(u32, u32), (i32, Option<String>)>);
impl peace::Joins for Tables {
    fn tag_at(&self, identity: (u32, u32), hour: i32) -> Option<&str> { self.0.get(&identity).filter(|held| held.1 <= hour).map(|held| held.0.as_str()) }
    fn raw(&self, raw: u32, hour: i32) -> Option<((u32, u32), &str)> { let identity = (raw, raw + 1); self.tag_at(identity, hour).map(|tag| (identity, tag)) }
    fn subject(&self, overlord: (u32, u32), subject: (u32, u32), _: i32) -> Option<&(i32, Option<String>)> { self.2.get(&(overlord.0, subject.0)) }
    fn government(&self, country: (u32, u32), hour: i32) -> Option<&peace::PeaceGovernment> { self.1.get(&(country.0 * 2 + (hour % 2) as u32)) }
}

pub fn peace(r: &mut Draws, o: &mut String) {
    use peace::*;
    for _ in 0..4000 {
        let mut joins = Tables(HashMap::new(), HashMap::new(), HashMap::new());
        for slot in 0..6u32 {
            if !r.one_in(8) { joins.0.insert((slot, slot + 1), (TAGS[slot as usize].to_owned(), r.below(12) as i32)); }
            for half in 0..2 { if !r.one_in(4) { joins.1.insert(slot * 2 + half, PeaceGovernment { ruling_party: r.maybe(|r| r.below(3) as u32), party_token: r.maybe(|r| r.word().to_owned()), leader_ideology: None }); } }
            for other in 0..6 { if r.one_in(2) { joins.2.insert((slot, other), (r.below(9) as i32, r.maybe(|r| r.word().to_owned()))); } }
        }
        let country = |r: &mut Draws| { let slot = r.below(6) as u32; (slot, slot + 1) };
        let rows = r.many(6, |r| { let first = r.below(3) as i32 * 10; ConferenceSpan { conference: r.below(3), hour: r.below(4) as i32, first_observed_hour: first, last_observed_hour: first + r.below(6) as i32, first_finalized_hour: r.maybe(|r| r.below(40) as i32), first_absent_hour: r.maybe(|r| first + 1 + r.below(6) as i32), comparison: r.below(5) as u8, compared_hour: r.maybe(|r| 10 + r.below(4) as i32 * 5) } });
        let spans = listings(rows);
        l!(o, "listings", spans.iter().map(|span| (span.conference, span.first_observed_hour, span.hour)).collect::<Vec<_>>());
        let outcomes = r.many(12, |r| { let after = 10 + r.below(4) as i32 * 5; Outcome { after, ordinal: 0, observation: r.below(3) as u8, conference: r.maybe(|r| r.below(3)), before: after - 1 - (after / 15 % 2), change: r.below(5) as u8, group: r.below(2) as u32, state: r.below(6) as u32, from: country(r), to: country(r), victory_points: r.maybe(|r| r.below(30) as i64) } });
        let raw = |r: &mut Draws| r.below(7) as u32;
        let settled = r.many(4, |r| Settlement {
            publication_hour: 10 + r.below(4) as i32 * 5, sequence: r.below(6), conference: r.maybe(|r| r.below(4)), hour: if r.one_in(5) { None } else { Some(8 + r.below(20) as i32) }, winners: r.many(3, raw), losers: r.many(3, raw),
            actions: r.many(5, |r| SettledAction { country: raw(r), turn: 1, ordinal: 2, taker: raw(r), giver: raw(r), form: 3, state: r.maybe(|r| r.below(7) as i32 - 1), country_operand: r.maybe(raw), ship: r.maybe(Draws::next) }),
            transfers: r.many(5, |r| SettledTransfer { state: r.below(7) as i32 - 1, taker: raw(r), automatic: r.one_in(5) }), subjects: r.many(2, |r| SettledSubject { overlord: raw(r), subject: raw(r) }),
            failure: if r.one_in(6) { Some(r.word().as_bytes().to_vec()) } else { None }, omitted: if r.one_in(8) { 3 } else { 0 },
        });
        let (deals, warnings) = fold(&spans, &outcomes, &settled, &joins);
        for warning in &warnings { l!(o, "warning", warning.hour, warning.text); }
        for deal in &deals { deal_lines(o, deal); }
        let moves = moves(&deals);
        l!(o, "moves", moves.iter().map(|step| (step.shown, (step.to.tag.clone(), step.from.tag.clone()), step.worth)).collect::<Vec<_>>());
        for tally in tallies(&moves) {
            l!(o, "tally", tally.identity, tally.names, tally.steps.iter().map(|step| ((step.hour, step.gained), step.lost, step.named)).collect::<Vec<_>>(), tally.reads.iter().map(|read| (read.hour, read.points)).collect::<Vec<_>>());
            for hour in [5, 12, 18, 25, 40] { l!(o, "counted", tally.at(hour).map(|own| ((own.identity, own.tag.to_owned()), (own.hour, own.gained, own.lost), (own.net, own.net_victory_points)))); }
        }
    }
}

fn place(country: &peace::PeaceTransferCountry) -> ((u32, u32), String, i32) { ((country.slot, country.country_id), country.tag.clone(), country.hour) }

fn deal_lines(o: &mut String, deal: &peace::PeaceDeal) {
    use peace::PeaceChange::*;
    l!(o, "deal", deal.id, deal.derived, deal.observation as u8, deal.conference_id, deal.first_observed_hour, deal.last_observed_hour, deal.first_finalized_hour, deal.end_hour, deal.end_is_by, deal.first_absent_hour, deal.winners, deal.losers, deal.capture_unavailable, deal.capture_observed_hour, deal.capture_unavailable_hour, deal.limitations);
    for item in &deal.items {
        let government = |held: &peace::PeaceGovernment| (held.ruling_party, held.party_token.clone(), held.leader_ideology.clone());
        let change = match &item.change {
            StateTransfer { state, from_country, to_country, victory_points, victory_points_read_hour, .. } => format!("state {state} {} {} {} {}", p(&place(from_country)), p(&place(to_country)), p(victory_points), p(victory_points_read_hour)),
            NewSubject { overlord, subject, autonomy_state, start_hour } => format!("subject {} {} {} {start_hour}", p(overlord), p(subject), p(autonomy_state)),
            GovernmentChange { country, before, after } => format!("government {} {} {}", p(country), p(&government(before)), p(&government(after))),
            CountryReleased { from, to_country, transfers, .. } => format!("released {} {} {}", p(from), p(&place(to_country)), p(&transfers.iter().map(|one| ((one.state, place(&one.from_country)), one.victory_points.clone(), one.victory_points_read_hour)).collect::<Vec<_>>())),
        };
        writeln!(o, "item {} {} {} {} {change}", p(&item.derived), item.dates.before_hour, item.dates.after_hour, p(&item.winner)).unwrap();
    }
    for moved in &deal.transfers { l!(o, "moved", moved.state, place(&moved.from_country), place(&moved.to_country), moved.dates.before_hour, moved.dates.after_hour, moved.victory_points, moved.victory_points_read_hour); }
    if let Some(told) = &deal.captured {
        l!(o, "told", told.hour, told.publication_hour, told.winners, told.losers, told.subjects.iter().map(|one| (one.subject, one.overlord_tag.clone(), one.subject_tag.clone())).collect::<Vec<_>>());
        for act in &told.actions { l!(o, "action", act.country, act.turn, act.ordinal, act.giver, act.taker_tag, act.giver_tag, act.form, act.state, act.country_operand, act.country_operand_tag, act.ship); }
        for moved in &told.transfers { l!(o, "told state", moved.state, moved.to, moved.from, moved.from_country.as_ref().map(place), moved.to_country.as_ref().map(place)); }
    }
}
