use std::collections::HashMap;

use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_data::date::format_date_time;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Art, Direction, Format, Reason, Text, TextValue, Value};
use widget_models::table::{Icon, Kind, TableBuilder, TableModel, TipLine, Who};

use crate::leader_career::{FOUGHT, LEADER_CAREER, LOST, WON};
use crate::leaders::{LEADERS, PARENT, SKILL_PARENT, TRAIT_DATE, TRAIT_GAIN};

pub const DETAIL: &str = crate::detail::leaders::DETAIL;

pub const LEADERS_OPTION: OptionSpec = OptionSpec {
    name: "leaders",
    label: "Leaders",
    kind: OptionKind::Choice { choices: &[("army", "Generals"), ("navy", "Admirals")], default: "army" },
};

const ABSENT: &str = "Not recorded for this commander at this hour";
const MISSING: &str = "Commanders were not recorded";
const NO_TRAITS_NAMED: &str = "The trait has no name in the recording";
const UNRESOLVED_WHY: &str = "The recorded battles won and lost exceed the battles fought";
const NO_CAREER: &str = "The commanders' careers, which hold their battle counts, were not read";
const NOT_IN_CAREER: &str = "This commander's battle counts were not recorded at this hour";
const FOUGHT_LABEL: &str = "Battles Fought";
const UNRESOLVED_LABEL: &str = "Unresolved";
const TRAITS_LABEL: &str = "Traits";
pub const HELD_BEFORE: &str = "Held before";
pub const GAINED: &str = "Gained";
pub const UNDATED: &str = "Date not recorded";

fn unresolved(fought: &Value, won: &Value, lost: &Value) -> Value {
    let (Some(f), Some(w), Some(l)) = (fought.measured(), won.measured(), lost.measured()) else {
        return [fought, won, lost].into_iter().find(|v| v.measured().is_none()).cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)));
    };
    match f.checked_sub(w).and_then(|d| d.checked_sub(l)) {
        Ok(open) if !open.is_negative() => Value::known(open),
        _ => Value::NotRecorded(reason(UNRESOLVED_WHY)),
    }
}

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn withheld(population: &Population) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), 1) => Some(format!("{why} (1 commander).")),
        (Some(why), n) => Some(format!("{why} ({n} commanders).")),
        (None, n) => Some(format!("{n} commanders are not placed.")),
    }
}

fn text(t: &Table, row: usize, column: usize) -> TextValue {
    match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(ABSENT)),
    }
}

fn value(t: &Table, row: usize, column: usize) -> Value {
    t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)))
}

fn tag_of(text: &TextValue) -> Option<&str> {
    text.text().map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag))
}

fn trait_date_cached(
    t: &Table,
    row: usize,
    date: usize,
    gain: usize,
    cache: &mut FastMap<(Option<i32>, Option<i32>), TextValue>,
) -> TextValue {
    let whole = |column: usize| t.cell(row, column).value().and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok());
    let key = (whole(date), whole(gain));
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    let text = match key {
        (Some(hour), Some(0)) => format!("{HELD_BEFORE} {}", format_date_time(hour)),
        (Some(hour), Some(_)) => format!("{GAINED} {}", format_date_time(hour)),
        _ => UNDATED.to_owned(),
    };
    let val = Text::new(text).map_or_else(|_| TextValue::NotRecorded(dataset::rows::label(UNDATED)), TextValue::Known);
    cache.insert(key, val.clone());
    val
}

#[derive(Default)]
struct FnvHasher(u64);

impl std::hash::Hasher for FnvHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf29ce484222325 } else { self.0 };
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Default)]
struct FnvBuild;

impl std::hash::BuildHasher for FnvBuild {
    type Hasher = FnvHasher;
    fn build_hasher(&self) -> Self::Hasher {
        FnvHasher::default()
    }
}

type FastMap<K, V> = HashMap<K, V, FnvBuild>;

type Held<'a> = (FastMap<&'a str, (Vec<Icon>, Vec<TipLine>)>, HashMap<&'a str, Art>);

fn icons<'a>(t: &'a Table, columns: &[usize; 5]) -> Held<'a> {
    let [parent, name, art, date, gain] = *columns;
    let mut by_parent: FastMap<&'a str, (Vec<Icon>, Vec<TipLine>)> = HashMap::with_capacity_and_hasher((t.len() / 6).max(64), FnvBuild);
    let mut skill_sprites: HashMap<&'a str, Art> = HashMap::new();
    let mut date_cache: FastMap<(Option<i32>, Option<i32>), TextValue> = HashMap::with_hasher(FnvBuild);
    let fallback_name = Text::new(NO_TRAITS_NAMED).expect("fixed text");
    for row in 0..t.len() {
        let Cell::Text(TextValue::Known(of)) = t.cell(row, parent) else { continue };
        let Cell::Art(art) = t.cell(row, art) else { continue };
        let parent_str = of.as_str();
        if parent_str == SKILL_PARENT {
            if let Cell::Text(TextValue::Known(key)) = t.cell(row, name) {
                skill_sprites.insert(key.as_str(), art.clone());
            }
            continue;
        }
        let named = match t.cell(row, name) {
            Cell::Text(text) => text.text().cloned().or_else(|| Text::new(&*art.short).ok()),
            _ => None,
        };
        let name = named.unwrap_or_else(|| fallback_name.clone());
        let (icons_vec, lines) = by_parent.entry(parent_str).or_default();
        let line = TipLine::text(name.as_str(), trait_date_cached(t, row, date, gain, &mut date_cache)).indent();
        lines.push(if lines.is_empty() { line.divider() } else { line });
        icons_vec.push(Icon { art: art.clone(), name, count: None });
    }
    (by_parent, skill_sprites)
}

struct Battles<'a> {
    career: Result<(&'a Table, [usize; 3], FastMap<&'a str, usize>), Reason>,
}

impl<'a> Battles<'a> {
    fn of(beside: &'a Beside<'_>) -> Self {
        let career = match beside.of(&LEADER_CAREER) {
            Some(Side::Read(state)) => match &state.missing {
                Some(why) => Err(reason(why)),
                None => {
                    let t = &state.table;
                    [FOUGHT.key, WON.key, LOST.key]
                        .map(|key| t.column(key))
                        .into_iter()
                        .collect::<Option<Vec<usize>>>()
                        .map(|at| {
                            let mut pos = HashMap::with_capacity_and_hasher((t.len() / 8).max(64), FnvBuild);
                            for (row, entry) in t.rows().iter().enumerate() {
                                let key = entry.key.as_str();
                                if !key.as_bytes().contains(&b'/') {
                                    pos.insert(key, row);
                                }
                            }
                            (t, [at[0], at[1], at[2]], pos)
                        })
                        .ok_or_else(|| reason(NO_CAREER))
                }
            },
            Some(Side::Without(why)) => Err(reason(why)),
            None => Err(reason(NO_CAREER)),
        };
        Battles { career }
    }

    fn counts(&self, key: &str) -> [Value; 3] {
        match &self.career {
            Ok((t, columns, pos)) => match pos.get(key) {
                Some(&row) => columns.map(|at| value(t, row, at)),
                None => [(); 3].map(|()| Value::NotRecorded(reason(NOT_IN_CAREER))),
            },
            Err(why) => [(); 3].map(|()| Value::NotRecorded(why.clone())),
        }
    }
}

pub fn commanders(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let t = &state.table;
    let battles = Battles::of(beside);
    let labels = views::series::Labels::of(beside);
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let [parent, name, art, rank, country, flag, traits] = [PARENT.key, "name", "art", "rank", "country", "flag", "traits"].map(at);
    let (parent, name, art, rank, country, flag, traits) = (parent.map_err(views::not_recorded)?, name.map_err(views::not_recorded)?, art.map_err(views::not_recorded)?, rank.map_err(views::not_recorded)?, country.map_err(views::not_recorded)?, flag.map_err(views::not_recorded)?, traits.map_err(views::not_recorded)?);
    let figures = ["skill", "attack", "defense", "third", "fourth"].map(at);
    let (date, gain) = (at(TRAIT_DATE.key).map_err(views::not_recorded)?, at(TRAIT_GAIN.key).map_err(views::not_recorded)?);
    let (mut by_parent, skill_sprites) = icons(t, &[parent, name, art, date, gain]);
    let absent = reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    b.media_rows();
    b.noun("Commander", "Commanders");
    let who = b.who("commander", "Commander").pinned().id();
    let flags = b.flags("country", "Country").id();
    let mut skills = Vec::with_capacity(figures.len());
    for c in figures {
        let c = c.map_err(views::not_recorded)?;
        let spec = &t.columns()[c];
        let mut col = b.figure_as(&spec.key, &spec.label, Format::Integer, Kind::Skill).absent(absent.clone());
        if let Some(sprite) = skill_sprites.get(&*spec.key) {
            col = col.icon(sprite.clone());
        }
        skills.push((c, col.id()));
    }
    let strip = b.icons("traits", "Traits").unsortable().id();
    let won_col = b.figure("won", "Battles Won", Format::Integer).unit("Battles").absent(absent.clone()).id();
    let lost_col = b.figure("lost", "Battles Lost", Format::Integer).unit("Battles").absent(absent.clone()).id();
    let rate = b.win_rate("win-rate", "Win rate").id();
    let fought_col = b.figure("fought", FOUGHT_LABEL, Format::Integer).absent(absent.clone()).hidden().id();
    let unresolved_col = b.figure("unresolved", UNRESOLVED_LABEL, Format::Integer).absent(absent).hidden().id();
    b.sort(skills[0].1, Direction::Descending);
    if let Some(why) = withheld(population) {
        b.warn(&why);
    }
    let chosen = options.countries(COUNTRIES.name);
    let mut label_cache: FastMap<&str, Option<Text>> = HashMap::with_hasher(FnvBuild);
    for row in 0..t.len() {
        if !matches!(t.cell(row, parent), Cell::Empty) {
            continue;
        }
        let owner = match t.cell(row, country) {
            Cell::Text(tv) => tag_of(tv),
            _ => None,
        };
        if !chosen.is_empty() && !owner.is_some_and(|owner| chosen.iter().any(|c| &**c == owner)) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        let mut commander = Who::new(text(t, row, name));
        if let Cell::Art(portrait) = t.cell(row, art) {
            commander = commander.art(portrait.clone());
        }
        if let Cell::Text(tv) = t.cell(row, rank)
            && let Some(rank) = tv.text()
        {
            commander = commander.sub(TextValue::Known(rank.clone()));
        }
        let named = owner.and_then(|o| {
            label_cache
                .entry(o)
                .or_insert_with(|| labels.tag_name(o).and_then(|n| Text::new(n).ok()))
                .clone()
        });
        let mut flagged = Who::new(named.map_or_else(|| text(t, row, country), TextValue::Known));
        if let Cell::Art(a) = t.cell(row, flag) {
            flagged = flagged.art(a.clone());
        }
        let mut r = b.row(key).who(who, commander).flags(flags, vec![flagged]);
        for &(c, id) in &skills {
            r = r.value(id, value(t, row, c));
        }
        let tips = match t.cell(row, traits) {
            Cell::Text(TextValue::NotRecorded(why)) => {
                r = r.icons_missing(strip, why.clone());
                vec![TipLine::text(TRAITS_LABEL, TextValue::NotRecorded(why.clone())).divider()]
            }
            _ => {
                let (icons_vec, lines) = by_parent.remove(key).unwrap_or_default();
                r = r.icons(strip, icons_vec);
                lines
            }
        };
        let [f, w, l] = battles.counts(key);
        let open = unresolved(&f, &w, &l);
        let r = r
            .value(won_col, w.clone())
            .value(lost_col, l.clone())
            .win_rate(rate, w, l)
            .value(fought_col, f)
            .value(unresolved_col, open)
            .tips(tips)
            .detail(DETAIL, "Dossier", key);
        if let Some(owner) = owner {
            r.country(owner);
        }
    }
    b.empty("No Commanders");
    b.build().map_err(views::not_built)
}

fn generals(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    commanders(options, state, population, beside, hour)
}

pub static LAND: View = View {
    kind: "generals",
    view: "default",
    title: "Generals",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &LEADERS, params: &[("force", Param::Option(LEADERS_OPTION.name))] }, Read { dataset: &LEADER_CAREER, params: &[] }, views::series::LABELS],
    options: &[LEADERS_OPTION, COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(generals)),
};

#[cfg(test)]
mod tests {
    use super::*;
    use widget_data::RowKey;
    use widget_data::model::Column;

    #[test]
    fn a_commanders_card_carries_every_dated_trait_for_the_shared_list_folding() {
        let keys = [PARENT.key, "name", "art", "rank", "country", "flag", "traits", "skill", "attack", "defense", "third", "fourth", TRAIT_DATE.key, TRAIT_GAIN.key];
        let mut t = Table::new(keys.map(|key| Column::new(key, key)).to_vec());
        let named = |text: &str| Cell::Text(TextValue::Known(Text::new(text).unwrap()));
        let whole = |n: i64| Cell::Value(Value::known(widget_data::Fixed::from(n)));
        let mut commander = vec![Cell::Empty; keys.len()];
        (commander[1], commander[4]) = (named("Erwin Varo"), named("ARV#1"));
        t.push(RowKey::new("ARV#1"), commander).unwrap();
        let traits = ["Brilliant Strategist", "Trickster", "Winter Expert", "Engineer", "Panzer Leader"];
        for (n, name) in traits.into_iter().enumerate() {
            let n = i64::try_from(n).unwrap();
            let mut row = vec![Cell::Empty; keys.len()];
            (row[0], row[1], row[2], row[12], row[13]) = (named("ARV#1"), named(name), Cell::Art(Art::new(format!("trait:{n}"), name)), whole(24 * n), whole(1));
            t.push(RowKey::new(format!("ARV#1/t{n}")), row).unwrap();
        }
        let model = commanders(&LAND.options([]).unwrap(), &State::new(t), &Population::default(), &Beside::NONE, 0).unwrap();
        let at = model.rows().position(&RowKey::new("ARV#1")).expect("the commander's row");
        let lines = &model.rows().info(at).tips;
        assert_eq!(lines.iter().map(|line| &*line.label).collect::<Vec<_>>(), traits, "every dated trait reaches the card, with no count row of its own");
        let rows = lines.iter().map(widget_models::table::facts::tip_line).collect();
        let shown = widget_data::Tooltip::new("Commander", None, rows, Default::default()).summary(3);
        let printed: Vec<String> = shown.iter().map(|row| format!("{} {}", row.label, row.value.printed().0)).collect();
        assert!(printed.iter().any(|row| row.contains("Engineer") && row.contains("Panzer Leader")) && !printed.iter().any(|row| row.contains("More")), "the shared folding names the traits past its cap: {printed:?}");
    }
}
