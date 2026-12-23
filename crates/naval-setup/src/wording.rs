use crate::SCALE;
use crate::catalogue::{Catalogue, Role};
use crate::report::{Cause, Origin, Reason, Report, Standing};
use crate::search::{Goal, Score};
use crate::setup::{Attacker, Convoys, Nation, Side, Weather};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

const fn span(low: f64, high: f64, step: f64) -> Span {
    Span { low, high, step }
}

pub const PERCENT: Span = span(0.0, 100.0, 5.0);
pub const LEAD: Span = span(-100.0, 100.0, 5.0);
pub const SHIPS: Span = span(0.0, 200.0, 1.0);
pub const CONVOYS: Span = span(0.0, 1_000.0, 10.0);
pub const PLANES: Span = span(0.0, 2_000.0, 10.0);
pub const SIDE_ADMIRAL: &str = "This Side’s Admiral";
pub const RECORDED: &str = "As Recorded";
pub const GAME_RULES: &str = "By The Game’s Rules";
pub const FIRST_CHANCE: &str = "As Soon As It Can";
pub const HOURS_AWAY: Span = span(0.0, 240.0, 1.0);
pub const CLOCK: Span = span(0.0, 23.0, 1.0);
pub const SEARCH_DAYS: Span = span(1.0, 365.0, 5.0);
pub const LEVEL: Span = span(1.0, 10.0, 1.0);
pub const SKILL: Span = span(1.0, 20.0, 1.0);
pub const TASK_FORCES: Span = span(0.0, 30.0, 1.0);
pub const REST: Span = span(0.0, 360.0, 24.0);
pub const ADMIRAL_EXPERIENCE: Span = span(0.0, 30_000.0, 50.0);
pub const DAMAGE: Span = span(0.0, 10.0, 1.0);
pub const PRODUCTION: Span = span(0.0, 2_000_000.0, 1_000.0);
pub const EXPERIENCE: Span = span(0.0, 5_000.0, 10.0);
pub const FLEETS: Span = span(100.0, 10_000.0, 100.0);
pub const PLANE_STAT: Span = span(0.0, 1_000.0, 1.0);
pub const YEAR_STEP: f64 = 1.0;

pub const EASILY_READ: usize = 6;
pub const SHORT_NOTE: usize = 2;
pub const USUAL_BONUS: f64 = 5.0;
pub const STANCES: [&str; 5] = ["All Defence", "Mostly Defence", "Balanced", "Mostly Attack", "All Attack"];

pub fn usual(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_unstable_by(f64::total_cmp);
    values.get(values.len() * 19 / 20).copied().unwrap_or(1.0)
}

pub fn shares(value: i64) -> f64 {
    value as f64 * 100.0 / SCALE as f64
}

pub fn of_shares(value: f64) -> i64 {
    (value * SCALE as f64 / 100.0).round() as i64
}

pub fn whole(value: i64) -> f64 {
    value as f64 / SCALE as f64
}

pub fn of_whole(value: f64) -> i64 {
    (value * SCALE as f64).round() as i64
}

fn grouped(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn number(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value.abs());
    let (whole, rest) = text.split_once('.').map_or((text.as_str(), ""), |(whole, rest)| (whole, rest.trim_end_matches('0')));
    let zero = whole.chars().all(|digit| digit == '0') && rest.is_empty();
    let sign = if value < 0.0 && !zero { "−" } else { "" };
    let point = if rest.is_empty() { "" } else { "." };
    format!("{sign}{}{point}{rest}", grouped(whole))
}

pub fn amount(value: f64) -> String {
    number(value, usize::from(value.abs() < 10.0))
}

pub fn count(value: u32) -> String {
    grouped(&value.to_string())
}

pub fn fixed(value: i64) -> String {
    number(whole(value), 5)
}

pub fn parsed(text: &str) -> Option<i64> {
    let plain: String = text.trim().replace(',', "").replace('−', "-");
    plain.parse::<f64>().ok().filter(|value| value.is_finite()).map(of_whole)
}

pub fn percent(share: f64) -> String {
    let shown = share * 100.0;
    let close = (shown > 0.0 && shown < 10.0) || (shown > 90.0 && shown < 100.0);
    format!("{}%", number(shown, usize::from(close)))
}

pub fn signed_percent(share: f64) -> String {
    let text = percent(share);
    if share > 0.0 { format!("+{text}") } else { text }
}

pub(crate) fn typed_percent(value: f64) -> String {
    format!("{}%", number(value, 1))
}

pub fn typed(value: f64) -> String {
    number(value, 1)
}

pub fn signed(value: i64) -> String {
    let text = fixed(value);
    if value > 0 { format!("+{text}") } else { text }
}

pub fn clock(hour: f64) -> String {
    format!("{:02}:00", hour.rem_euclid(24.0) as u32)
}

pub const AXIS_STEPS: u8 = 4;

pub fn rounded_up(value: f64) -> f64 {
    let size = 10_f64.powf(value.max(1.0).log10().floor());
    [1.0, 2.0, 4.0, 5.0, 8.0, 10.0].into_iter().map(|step| step * size).find(|most| *most >= value).unwrap_or(value)
}

pub fn ticks(last: usize) -> impl Iterator<Item = usize> {
    let step = [6, 12, 24, 48, 96, 240].into_iter().find(|step| last / step <= 7).unwrap_or(480);
    (0..=last).step_by(step)
}

pub fn lasting(hours: f64) -> String {
    let hours = hours.round() as i64;
    match (hours / 24, hours % 24) {
        (0, hours) => format!("{hours} h"),
        (days, 0) => format!("{days} d"),
        (days, hours) => format!("{days} d {hours} h"),
    }
}

pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

impl Weather {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::LightRain => "Light Rain",
            Self::HeavyRain => "Heavy Rain",
            Self::Snow => "Snow",
            Self::Blizzard => "Blizzard",
            Self::Sandstorm => "Sandstorm",
        }
    }
}

impl Cause {
    pub const fn name(self) -> &'static str {
        match self {
            Self::HeavyGuns => "Heavy Guns",
            Self::LightGuns => "Light Guns",
            Self::Torpedoes => "Torpedoes",
            Self::DepthCharges => "Depth Charges",
            Self::Aircraft => "Aircraft",
            Self::Damage => "Earlier Damage",
        }
    }

    const fn plain(self) -> &'static str {
        match self {
            Self::HeavyGuns => "heavy guns",
            Self::LightGuns => "light guns",
            Self::Torpedoes => "torpedoes",
            Self::DepthCharges => "depth charges",
            Self::Aircraft => "aircraft",
            Self::Damage => "earlier damage",
        }
    }
}

impl Role {
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Carrier => "Carriers",
            Self::Capital => "Capital Ships",
            Self::Screen => "Screens",
            Self::Submarine => "Submarines",
            Self::Support => "Support Ships",
            Self::Convoy => "Convoys",
        }
    }
}

impl Standing {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Arriving => "Arriving",
            Self::Waiting => "Closing In",
            Self::Engaged => "Fighting",
            Self::Escaping => "Escaping",
            Self::Escaped => "Escaped",
            Self::Sunk => "Sunk",
        }
    }
}

impl Origin {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Research => "Research",
            Self::GrandDoctrine => "Grand Doctrine",
            Self::Subdoctrine => "Doctrine",
            Self::Spirit => "National Spirit",
            Self::AdmiralSkill => "Admiral Skill",
            Self::AdmiralTrait => "Admiral Trait",
            Self::Headquarters => "Naval Headquarters",
            Self::Medal => "Medal",
            Self::Terrain => "Sea",
            Self::Weather => "Weather",
            Self::Mines => "Mines",
            Self::Experience => "Crew Experience",
            Self::Pride => "Pride Of The Fleet",
            Self::Edited => "Your Change",
        }
    }
}

impl Goal {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Trade => "Best Production Trade",
            Self::WinChance => "Highest Win Chance",
            Self::FewestLosses => "Fewest Losses",
            Self::CapitalsSunk => "Most Capital Ships Sunk",
            Self::ConvoysSunk => "Most Convoys Sunk",
            Self::CheapestWin => "Cheapest Fleet That Wins",
        }
    }

    pub fn figure(self, score: &Score) -> String {
        match self {
            Self::Trade => trade(score.trade()),
            Self::WinChance => percent(score.win),
            Self::FewestLosses => format!("{} lost", amount(score.lost)),
            Self::CapitalsSunk => format!("{} sunk", number(score.capitals_sunk, 1)),
            Self::ConvoysSunk => format!("{} sunk", number(score.convoys_sunk, 1)),
            Self::CheapestWin => amount(score.cost),
        }
    }
}

pub fn steadiness(battles: u32, margin: f64) -> String {
    let points = margin * PERCENT.high;
    if points < 0.05 {
        format!("{} battles", count(battles))
    } else {
        format!("{} battles, give or take {}", count(battles), percent(margin))
    }
}

pub fn trade(value: Option<f64>) -> String {
    value.map_or_else(|| "No Losses".to_owned(), |value| format!("{} : 1", number(value, 1 + usize::from(value < 10.0))))
}

pub fn attacker(attacker: Attacker, names: [&str; 2]) -> String {
    match attacker {
        Attacker::Either => "Either Side".to_owned(),
        Attacker::Own => names[0].to_owned(),
        Attacker::Enemy => names[1].to_owned(),
    }
}

pub fn part(name: &str) -> &'static str {
    match name {
        "base" => "Starting Value",
        "command" => "Admiral, Doctrine, Sea And Weather",
        "initial_defence" => "Enemy Admiral’s Opening",
        "escort" => "Escorting In Your Waters",
        "detection" => "Better Detection",
        "larger_fleet" => "Larger Fleet",
        "carrier_air" => "Fewer Carrier Planes",
        "late_arrivals" => "Late Arrivals",
        _ => "Other",
    }
}

pub fn spotting(name: &str) -> &'static str {
    match name {
        "base" => "Starting Chance",
        "control" => "Controls The Region",
        "ships" => "Ship Detection",
        "air" => "Planes",
        "radar" => "Radar",
        "decryption" => "Codebreaking",
        "total" => "Spotted At First",
        "hourly" => "Added Each Hour",
        _ => "Other",
    }
}

fn because(name: &str) -> &'static str {
    match name {
        "command" => ", mostly from its admiral, research and doctrine",
        "initial_defence" => ", because the enemy admiral set up the opening",
        "escort" => ", because it escorted in waters it controls",
        "detection" => ", because it saw the enemy better",
        "larger_fleet" => ", because the other fleet was larger and harder to handle",
        "carrier_air" => ", because it had more carrier planes in the air",
        "late_arrivals" => ", because the other side’s ships arrived late",
        _ => "",
    }
}

pub const fn wing(carrier: bool, patrol: bool, fighter: bool) -> &'static str {
    match (carrier, patrol, fighter) {
        (true, _, true) => "Carrier Fighters",
        (true, _, false) => "Carrier Bombers",
        (false, true, _) => "Naval Patrol",
        (false, false, true) => "Land-Based Fighters",
        (false, false, false) => "Land-Based Naval Strike",
    }
}

pub fn country<'a>(tag: &'a str, catalogue: &'a Catalogue) -> &'a str {
    catalogue.countries.iter().find(|country| country.tag == tag).map_or(tag, |country| country.name.as_str())
}

pub fn convoys(held: &Convoys) -> String {
    if held.arrives == 0 { "Convoys".to_owned() } else { format!("Convoys After {} Hours", held.arrives) }
}

pub fn side_name(side: &Side, catalogue: Option<&Catalogue>) -> String {
    let name = |nation: &Nation| catalogue.map_or(nation.tag.as_str(), |catalogue| country(&nation.tag, catalogue)).to_owned();
    match side.nations.as_slice() {
        [] => "No Country".to_owned(),
        [only] => name(only),
        [first, rest @ ..] => format!("{} +{}", name(first), rest.len()),
    }
}

pub fn reason(reason: &Reason, names: [&str; 2], report: &Report) -> String {
    let named = |side: u8| names[usize::from(side.min(1))];
    let share = |value: i64| percent(whole(value));
    match reason {
        Reason::MainWeapon { side, cause, share: part } => {
            format!("{} did {} of its damage with {}.", named(*side), share(*part), cause.plain())
        }
        Reason::ThinScreens { side, least } => {
            format!("{}’s large ships were screened only {} at the worst moment, so torpedoes reached them.", named(*side), share(*least))
        }
        Reason::Positioning { better, share: values, part } => {
            let (own, other) = (usize::from(*better), 1 - usize::from(*better));
            format!("{} was better positioned, {} against {}{}.", names[own], share(values[own]), share(values[other]), because(part))
        }
        Reason::CannotPierce { side, piercing, armour } => {
            format!("{}’s heavy guns pierce {}, below the {} armour they faced.", named(*side), fixed(*piercing), fixed(*armour))
        }
        Reason::HeaviestLoss { side, class, sunk, of } => {
            let ship = report.sides[usize::from(*side)].classes.get(*class).map_or("", |class| class.name.as_str());
            format!("{}’s costliest losses were {ship}: {} of {of} sunk.", named(*side), number(whole(*sunk), 1))
        }
        Reason::PlanesLost { side, planes } => format!("{} lost {} planes.", named(*side), amount(whole(*planes))),
        Reason::GotAway { side, share: part } => format!("{} of {}’s ships got away.", share(*part), named(*side)),
        Reason::Declined { side, share: part } => {
            format!("{} saw the enemy and declined to attack in {} of hunts. Raise its engagement risk to change that.", named(*side), share(*part))
        }
    }
}

pub fn source(key: &str) -> &str {
    match key {
        "attack_skill" => "Attack",
        "defense_skill" => "Defence",
        "maneuvering_skill" => "Maneuvering",
        "coordination_skill" => "Coordination",
        "experience" => "Crew",
        "naval_mines_effect" => "Enemy Mines",
        "weather_rain_light" => "Light Rain",
        "weather_rain_heavy" => "Heavy Rain",
        "weather_snow" => "Snow",
        "weather_blizzard" => "Blizzard",
        "weather_sandstorm" => "Sandstorm",
        _ => key,
    }
}

pub fn setting(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for word in key.split('_').filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut letters = word.chars();
        out.extend(letters.next().map(|letter| letter.to_ascii_uppercase()));
        out.extend(letters.map(|letter| letter.to_ascii_lowercase()));
    }
    out
}
