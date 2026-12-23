use content_reader_defines::defines::for_layers;
use content_reader_key_names::terrain::TerrainDefinitions;
use content_reader_key_names::unit_leader::Component;
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::{self, Argument, Localisation};
use content_reader_naval_combat_defines::naval_combat_defines::{self, Defines};
use content_reader_politics::static_modifiers;
use content_reader_script::modifiers::Modifiers;
use naval_setup::SCALE;
use naval_setup::catalogue::Catalogue;
use naval_setup::report::{ClassReport, Origin, Report, SideReport, Sighting, Standing, Term, Watch};
use naval_setup::setup::{Setup, Side};
use replay_data::rows::{ModifierDefinitionRow, NavalCombatAirWingKill, NavalCombatHit, NavalCombatPlane, NavalCombatSideDetails, NavalDamageSource};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use viewer_combat::modifier_text::NameIndex;
use viewer_combat::naval_hovers::{self as texts, Block, Census, Commanders, Definitions, EscapeParts, Member, Screening, Seas, Terms};
use viewer_foundation::tooltip_text::{TextIcons, builtin, country_localised, token, wing_short_name};
use viewer_window_host::naval_battle::Hover;

const STATICS: [&str; 9] = [
    "screening_bonus",
    "capital_screening_bonus",
    "night",
    "weather_rain_light",
    "weather_rain_heavy",
    "weather_snow",
    "weather_blizzard",
    "weather_sandstorm",
    "weather_arctic_water",
];
const NIGHT: usize = 2;
const POSITIONING: &str = "positioning";
const FIRST_ATTACK: &str = "naval_enemy_positioning_in_initial_attack";
const RETREAT: [&str; 2] = ["naval_retreat_speed", "naval_retreat_speed_after_initial_combat"];
const SUBMARINE_RETREAT: &str = "sub_retreat_speed";
const CONVOY_RETREAT: &str = "convoy_retreat_speed";
const SORTIES: [&str; 2] = ["sortie_efficiency", "fighter_sortie_efficiency"];
const TRAFFIC: &str = "carrier_traffic";
const NIGHT_TRAFFIC: &str = "carrier_night_traffic";
const CREW: [&str; 2] = ["carrier_experience_malus_min", "carrier_experience_bonus_max"];
const FROM_CARRIER: u8 = 3;

struct AnyIcon;

impl TextIcons for AnyIcon {
    fn icon(&self, _: &str) -> Option<(u32, i64)> {
        Some((1, 0))
    }
}

pub struct Phrases {
    loc: Localisation,
    rows: Vec<ModifierDefinitionRow>,
    names: Arc<NameIndex>,
    statics: Vec<Modifiers>,
    defines: Defines,
    seas: Seas,
    commanders: Commanders,
}

type Said = Result<String, String>;

pub struct Told<'a> {
    phrases: &'a Phrases,
    catalogue: &'a Catalogue,
    definitions: Definitions<'a>,
    setup: &'a Setup,
    report: &'a Report,
    side: usize,
    watch: &'a Watch,
    commanders: [&'a str; 2],
    tag: &'a str,
    hour: i32,
    weather: Option<&'static str>,
}

fn definition_rows() -> io::Result<(Vec<ModifierDefinitionRow>, NameIndex)> {
    let (mut rows, mut names) = (Vec::new(), BTreeMap::new());
    for (index, name) in engine_executable::modifier_keys::names()?.iter().enumerate() {
        let name = name.to_ascii_lowercase();
        let Some((_, key, flags, precision)) = naval_lab::formats::MODIFIERS.iter().find(|(held, ..)| *held == name) else { continue };
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        rows.push(ModifierDefinitionRow { index, name_key: key.as_bytes().to_vec(), flags: *flags, category_mask: 1, precision: *precision, ..ModifierDefinitionRow::default() });
        names.insert(name.into_bytes(), Some(index));
    }
    Ok((rows, Ok(names)))
}

fn scaled(value: i64, by: i64) -> i64 {
    value * by / SCALE
}

fn hover(text: Said, delayed: Said) -> Hover {
    let [text, delayed] = [text, delayed].map(|said| said.unwrap_or_else(|why| why));
    Hover { text, delayed }
}

fn plain(text: Said) -> Hover {
    hover(text, Ok(String::new()))
}

impl Phrases {
    pub fn read(layers: &ResolvedLayers, language: &str) -> io::Result<Self> {
        let (rows, names) = definition_rows()?;
        let names = Arc::new(names);
        let blocks = static_modifiers::read_blocks(layers, &STATICS)?;
        let statics = blocks.blocks.into_iter().map(|block| block.unwrap_or_default()).collect();
        let terrain: Arc<TerrainDefinitions> = Arc::new(content_reader_map::terrain::read_definitions(layers)?);
        let seas = Seas::load(layers, &for_layers(layers)?, terrain)?;
        let commanders = Commanders::read(layers, &Definitions::listed(&rows, Arc::clone(&names)))?;
        Ok(Self { loc: localisation::read(layers, language)?, defines: naval_combat_defines::read(layers)?, seas, commanders, rows, names, statics })
    }

    fn block(&self, definitions: &Definitions<'_>, at: usize, share: i64) -> Result<Block, String> {
        let (mut block, _) = Block::build(definitions, &self.statics[at]).map_err(|why| why.to_string())?;
        for value in block.values.values_mut() {
            *value = scaled(*value, share);
        }
        Ok(block)
    }

    pub fn unknown(&self) -> Hover {
        plain(builtin(&AnyIcon, &self.loc, "NAVAL_COMBAT_INCOMING_UNKNOWN", &[]))
    }

    pub fn fleeing(&self) -> Hover {
        plain(builtin(&AnyIcon, &self.loc, "DISENGAGE_FROM_COMBAT_DONE", &[]))
    }

    pub fn pride(&self) -> Hover {
        plain(builtin(&AnyIcon, &self.loc, "NAVY_CONTAINS_PRIDE_OF_FLEET_WITHOUT_NAME", &[]))
    }
}

impl<'a> Told<'a> {
    pub fn new((phrases, catalogue): (&'a Phrases, &'a Catalogue), setup: &'a Setup, report: &'a Report, hour: usize, side: usize) -> Option<Self> {
        let held = report.hours.get(hour)?;
        let commander = |at: usize| held.sides[at].watch.commander.and_then(|commander| setup.sides[at].commanders().get(commander)?.title()).unwrap_or_default();
        Some(Self {
            commanders: [commander(side), commander(1 - side)],
            definitions: Definitions::listed(&phrases.rows, Arc::clone(&phrases.names)),
            tag: setup.sides[side].nations.first().map_or("", |nation| nation.tag.as_str()),
            watch: &held.sides[side].watch,
            hour: held.hour,
            weather: setup.conditions.weather_at(held.hour).modifier(),
            phrases,
            catalogue,
            setup,
            report,
            side,
        })
    }

    fn own(&self) -> &'a SideReport {
        &self.report.sides[self.side]
    }

    fn held(&self) -> &'a Side {
        &self.setup.sides[self.side]
    }

    fn say(&self, key: &str, arguments: &[(&str, Argument<'_>)]) -> Said {
        builtin(&AnyIcon, &self.phrases.loc, key, arguments)
    }

    fn row(&self, factor: &str) -> Option<&'a ModifierDefinitionRow> {
        let index = self.phrases.names.as_ref().as_ref().ok()?.get(factor.as_bytes()).copied().flatten()?;
        self.phrases.rows.iter().find(|row| row.index == index)
    }

    fn line(&self, name: &str, factor: &str, value: i64, prefix: &str) -> Said {
        let Some(row) = self.row(factor).filter(|_| value != 0) else { return Ok(String::new()) };
        let value = texts::value_text(row, value, 2, false, false, &AnyIcon, &self.phrases.loc).map_err(|why| why.to_string())?;
        Ok(format!("{prefix}{name}: {value}\n"))
    }

    fn fixed(&self, at: usize, factor: &str) -> i64 {
        self.phrases.statics[at].values.iter().filter(|held| held.name.eq_ignore_ascii_case(factor)).map(|held| held.value).sum()
    }

    fn named(&self, key: &str) -> Said {
        match self.catalogue.named(key) {
            name if name == key => token(&AnyIcon, &self.phrases.loc, key.as_bytes()),
            name => Ok(name.to_owned()),
        }
    }

    fn bonuses(&self, terms: &[Term], lead: &[(&str, i64)], factor: &str, prefix: &str, crew: bool) -> Said {
        let mut text = String::new();
        let sources = terms.iter().find(|term| term.key == factor).map_or(&[][..], |term| &term.sources);
        for (origin, key, value) in sources {
            let name = match origin {
                Origin::Research => format!("\u{13}tech_mod {}", self.named(key)?),
                Origin::GrandDoctrine | Origin::Subdoctrine => format!("\u{13}doctrine_mod {}", self.named(key)?),
                Origin::Spirit | Origin::Medal | Origin::Mines | Origin::Pride | Origin::Edited | Origin::Headquarters => self.named(key)?,
                Origin::Experience if crew => self.named(CREW[usize::from(*value > 0)])?,
                Origin::Experience | Origin::Terrain | Origin::Weather | Origin::AdmiralSkill | Origin::AdmiralTrait => continue,
            };
            text.push_str(&self.line(&name, factor, *value, prefix)?);
        }
        if let Some(weather) = self.weather
            && let Some(at) = STATICS.iter().position(|name| *name == weather)
        {
            text.push_str(&self.line(&self.named(weather)?, factor, self.fixed(at, factor), prefix)?);
        }
        text.push_str(&self.line(&self.named(STATICS[NIGHT])?, factor, scaled(self.fixed(NIGHT, factor), self.watch.darkness), prefix)?);
        for (_, key, value) in sources.iter().filter(|(origin, ..)| *origin == Origin::Terrain) {
            text.push_str(&self.line(&self.named(key)?, factor, *value, prefix)?);
        }
        let leader = lead.iter().find(|(name, _)| *name == factor).map_or(0, |&(_, value)| value);
        text.push_str(&self.line(self.commanders[0], factor, leader, prefix)?);
        Ok(text)
    }

    pub fn header(&self) -> Vec<(String, Hover)> {
        let (who, wnd) = [("attacker", "left"), ("defender", "right")][self.side];
        let loc = &self.phrases.loc;
        let mut out = Vec::new();
        let head = |name: String| format!("header_container/{name}");
        if !self.commanders[0].is_empty() {
            out.push((head(format!("leader_{who}")), plain(self.phrases.commanders.portrait(self.commanders[0], &AnyIcon, loc))));
        }
        let skills = self.report.hours.iter().find(|held| held.hour == self.hour).map_or([0; 4], |held| held.sides[self.side].skills);
        for ((component, stat), level) in [(Component::Attack, "attack"), (Component::Defense, "defense"), (Component::Maneuvering, "maneuvering"), (Component::Coordination, "coordination")].into_iter().zip(skills) {
            let text = plain(self.phrases.commanders.skill(component, level, &self.definitions, &AnyIcon, loc));
            for kind in ["icon", "text"] {
                out.push((head(format!("{who}_stats/leader_stat_{stat}_{kind}")), text.clone()));
            }
        }
        out.push((head(format!("flag_{who}")), hover(self.country(), self.dealt())));
        out.push((head(format!("carrier_penalty_{who}")), plain(texts::carrier_penalty_text(&AnyIcon, loc, self.watch.room[0], i32::try_from(self.watch.room[1]).unwrap_or(i32::MAX), self.phrases.defines.summary_integer[2]))));
        for (weapon, (name, key)) in [("stat_light_gun", "combat_stat_light_guns_info"), ("stat_heavy_gun", "combat_stat_heavy_guns_info"), ("stat_torpedo", "combat_stat_torpedoes_info"), ("stat_depth_charges", "combat_stat_depth_charges_info")].into_iter().enumerate() {
            let [own, foe] = self.details();
            let text = hover(self.say(key, &[]), texts::weapon_description(&own, &foe, weapon, Some(&self.phrases.defines), &AnyIcon, loc));
            out.extend([name.to_owned(), format!("{name}_bg")].map(|name| (head(format!("{wnd}_wnd/{name}")), text.clone())));
        }
        for (name, text) in [("stat_anti_air", plain(self.say("combat_stat_anti_air", &[]))), ("stat_positioning", plain(self.positioning()))] {
            out.extend([name.to_owned(), format!("{name}_bg")].map(|name| (head(format!("{wnd}_wnd/{name}")), text.clone())));
        }
        for (rear, name) in [(false, "capital"), (true, "carrier")] {
            out.push((format!("{wnd}_wnd_{name}_screening_efficiency"), hover(self.say("screening_efficiency_info", &[]), self.screening(rear))));
        }
        if self.side == 0 {
            out.push((head("progress_attacker".into()), hover(texts::outlook(&AnyIcon, loc, [0; 2], [false; 2]), self.say("COMBAT_PROGRESS_DESC", &[]))));
        }
        out
    }

    fn country(&self) -> Said {
        let tag = self.setup.sides[0].nations.first().map_or("", |nation| nation.tag.as_str());
        let known = self.catalogue.countries.iter().find(|country| country.tag == tag);
        let name = known.map_or_else(|| country_localised(&self.phrases.loc, Ok(tag), tag), |country| Ok(country.name.clone()))?;
        Ok(format!("\u{11}H{name}\u{11}!"))
    }

    fn details(&self) -> [NavalCombatSideDetails; 2] {
        let hour = self.report.hours.iter().find(|held| held.hour == self.hour);
        let health = |side: usize| hour.map_or(0, |held| held.sides[1 - side].watch.enemy_health);
        let own = NavalCombatSideDetails {
            damage_history: self.watch.history,
            total_damage: self.watch.history.iter().flatten().sum(),
            damage_by_type: self.watch.by_unit.iter().zip(0..).map(|((_, damage), token)| NavalDamageSource { token, damage: *damage }).collect(),
            original_health: health(self.side),
            ..NavalCombatSideDetails::default()
        };
        [own, NavalCombatSideDetails { original_health: health(1 - self.side), ..NavalCombatSideDetails::default() }]
    }

    fn dealt(&self) -> Said {
        let [own, foe] = self.details();
        let named = |at: u32| self.watch.by_unit.get(at as usize).map_or_else(|| Ok(String::new()), |(unit, _)| country_localised(&self.phrases.loc, Ok(self.tag), unit));
        texts::flag_description(&own, &foe, &named, &AnyIcon, &self.phrases.loc)
    }

    fn positioning(&self) -> Said {
        let [value, base, _, first, escort, detection, ship_ratio, carrier_ratio, recent_join] = self.watch.position;
        let terms = Terms { value, base, escort, detection, ship_ratio, carrier_ratio, recent_join, early_defender: first != 0 };
        let sources = |text: &mut String| {
            text.push_str(&self.bonuses(&self.own().command, &self.watch.command, POSITIONING, "", false)?);
            text.push_str(&self.line(self.commanders[1], FIRST_ATTACK, first, "")?);
            Ok(())
        };
        texts::positioning_description(terms, sources, &self.phrases.defines, &AnyIcon, &self.phrases.loc)
    }

    fn screening(&self, rear: bool) -> Said {
        let [screens, capitals, carriers, convoys, eligible_submarines] = self.watch.census.map(i64::from);
        let census = Census { capitals, screens, carriers, convoys, eligible_submarines };
        let [capital, carrier] = self.watch.cover;
        let screening = Screening { capital, carrier, country_bonus_applied: false };
        let bonus = Ok(&self.phrases.statics[usize::from(rear)]);
        texts::screening_description(rear, &census, &screening, &self.phrases.defines, "", bonus, Ok(&self.definitions), &AnyIcon, &self.phrases.loc).map(|(text, _)| text)
    }

    pub fn terrain(&self, weathers: &[String]) -> Hover {
        plain(self.sky(weathers))
    }

    pub fn weather(&self, name: &str) -> Hover {
        plain(self.badge(name))
    }

    pub fn group(&self, ships: &[usize]) -> Hover {
        plain(self.ships(ships))
    }

    pub fn wings(&self, line: usize) -> Hover {
        plain(self.planes(line))
    }

    fn sky(&self, weathers: &[String]) -> Said {
        let mut dropped = Vec::new();
        let terrain = &self.setup.conditions.terrain;
        let prefix = self.phrases.seas.prefix(terrain.as_bytes(), &self.definitions, &AnyIcon, &self.phrases.loc, Ok(self.tag), &mut dropped)?;
        let mut weather = Block::default();
        for at in weathers.iter().filter_map(|name| STATICS.iter().position(|held| held == name)) {
            for (key, value) in self.phrases.block(&self.definitions, at, SCALE)?.values {
                *weather.values.entry(key).or_default() += value;
            }
        }
        let night = if self.watch.darkness > 0 { self.phrases.block(&self.definitions, NIGHT, self.watch.darkness)? } else { Block::default() };
        let active: Vec<&str> = weathers.iter().map(String::as_str).collect();
        texts::sky_text(prefix, [&weather, &night], &active, &self.definitions, &AnyIcon, &self.phrases.loc)
    }

    fn badge(&self, name: &str) -> Said {
        let at = STATICS.iter().position(|held| *held == name).ok_or("an unlisted weather")?;
        texts::weather_tooltip(name, &self.phrases.block(&self.definitions, at, SCALE)?, &self.definitions, &AnyIcon, &self.phrases.loc)
    }

    pub fn leader_trait(&self, token: &str) -> Hover {
        let made = self.phrases.commanders.trait_hover(token, self.tag, self.watch.level, &self.definitions, &AnyIcon, &self.phrases.loc);
        made.map_or_else(|why| plain(Err(why)), |[text, delayed]| Hover { text, delayed })
    }

    fn class(&self, ship: usize) -> Option<(&'a ClassReport, &'a [(&'static str, i64)])> {
        let class = self.own().roll.ships.get(ship)?.class?;
        Some((self.own().classes.get(class)?, self.watch.leads.get(class)?))
    }

    fn ships(&self, ships: &[usize]) -> Said {
        let hidden = ships.first().and_then(|&at| self.watch.ships.get(at)).is_some_and(|sight| sight.hidden && sight.standing != Some(Standing::Sunk));
        texts::group_text(hidden, ships.iter().map(|&at| self.ship(at)), &AnyIcon, &self.phrases.loc).map_err(|why| why.join("; "))
    }

    fn ship(&self, at: usize) -> Said {
        let (Some(sight), Some(vessel)) = (self.watch.ships.get(at), self.own().roll.ships.get(at)) else { return Err("a ship outside the roll".into()) };
        let tag = self.held().nations.get(vessel.nation).map_or(self.tag, |nation| nation.tag.as_str());
        let kind = self.named(&vessel.hull)?;
        let sunk = sight.standing == Some(Standing::Sunk);
        let foes = &self.report.sides[1 - self.side].roll;
        let shot_down = sight.shot_down.iter().map(|&(wing, count)| (count, foes.squadrons.get(wing).map_or_else(String::new, |kite| kite.name.clone()))).collect();
        let escape = if sight.standing == Some(Standing::Escaping) { self.escape(at, sight)? } else { String::new() };
        let member = Member {
            tag,
            name: &vessel.name,
            kind: &kind,
            state: match sight.standing {
                None => 0,
                Some(Standing::Waiting) => 1,
                Some(Standing::Engaged) => 2,
                Some(Standing::Arriving) => 4,
                Some(Standing::Escaping) => 8,
                Some(Standing::Escaped) => 16,
                Some(Standing::Sunk) => 32,
            },
            gone: sunk,
            strength: sight.strength,
            organisation: sight.organisation,
            arrival_hours: sight.arrives,
            escape: &escape,
            sunk_by: sight.sunk_by.filter(|_| sunk).and_then(|by| foes.ships.get(by)).map_or("", |ship| ship.name.as_str()),
            criticals: i32::try_from(sight.criticals).unwrap_or(i32::MAX),
            received: sight.received,
            evacuation: "",
            shot_down: &[shot_down],
        };
        texts::member_text(&member, &AnyIcon, &self.phrases.loc)
    }

    fn escape(&self, at: usize, sight: &Sighting) -> Said {
        use naval_setup::catalogue::Role;
        let [base, duration, ship_speed, detection, total] = sight.escapes;
        let class = self.class(at);
        let (terms, lead) = class.map_or((&self.own().command[..], &self.watch.command[..]), |(class, lead)| (&class.terms[..], lead));
        let role = class.map_or(Role::Convoy, |(class, _)| class.role);
        let factors: &[&str] = match role {
            Role::Convoy => &[CONVOY_RETREAT],
            Role::Submarine => &[SUBMARINE_RETREAT],
            _ if self.watch.settled => &RETREAT,
            _ => &RETREAT[..1],
        };
        let [front, rear] = self.watch.cover;
        let mut modifiers = String::new();
        for factor in factors {
            modifiers.push_str(&self.bonuses(terms, lead, factor, "  ", true)?);
            let mut screened = match role {
                Role::Capital | Role::Support | Role::Carrier | Role::Convoy => scaled(self.fixed(0, factor), front),
                Role::Screen | Role::Submarine => 0,
            };
            if matches!(role, Role::Carrier | Role::Convoy) {
                screened += scaled(self.fixed(1, factor), SCALE - scaled(SCALE - rear, SCALE - front));
            }
            modifiers.push_str(&texts::screening_line(screened, &self.phrases.loc, &AnyIcon)?);
        }
        let parts = EscapeParts { base, duration, modifiers: 0, ship_speed, detection, total };
        texts::escape_lines(sight.escape, &parts, &modifiers, (role == Role::Submarine).then_some(sight.hidden), &AnyIcon, &self.phrases.loc)
    }

    fn planes(&self, line: usize) -> Said {
        let (roll, foes) = (&self.own().roll, &self.report.sides[1 - self.side].roll);
        let (mut planes, mut names, mut suffixes, mut prefix) = (Vec::new(), Vec::new(), Vec::new(), None);
        for flight in &roll.flights {
            let wings: Vec<_> = flight.iter().filter_map(|&wing| Some((roll.squadrons.get(wing)?, self.watch.wings.get(wing)?))).collect();
            let Some(&(kite, lead)) = wings.first().filter(|(kite, lead)| kite.line == line && lead.aloft) else { continue };
            let [base, _, _, crowding, weather, night, organisation, flown] = lead.sortie;
            let tag = self.held().nations.get(kite.nation).map_or(self.tag, |nation| nation.tag.as_str());
            let mut plane = NavalCombatPlane {
                initial_planes: wings.iter().map(|(kite, _)| kite.planes).sum(),
                current_planes: wings.iter().map(|(_, held)| held.now).sum(),
                casualties: wings.iter().map(|(_, held)| held.lost).sum(),
                flags: [0, u8::from(!kite.carried)],
                date: lead.joined.unwrap_or(0),
                wings: [vec![1; if kite.fighter { 0 } else { wings.len() }], vec![1; wings.len()]],
                kills: wings.iter().flat_map(|(_, held)| &held.kills).map(|&(wing, count)| NavalCombatAirWingKill { category: foes.squadrons.get(wing).map_or(0, |kite| kite.category), count, ..NavalCombatAirWingKill::default() }).collect(),
                naval_hits: wings.iter().flat_map(|(_, held)| &held.hits).map(|&(ship, damage, last)| NavalCombatHit { target_name: foes.ships.get(ship).map_or_else(Vec::new, |held| held.name.clone().into_bytes()), damage, denominator: SCALE, last_hit: u8::from(last), ..NavalCombatHit::default() }).collect(),
                ..NavalCombatPlane::default()
            };
            if kite.carried {
                plane.efficiency.source = FROM_CARRIER;
                plane.efficiency.container_present = 1;
                plane.efficiency.base_crowding = crowding;
                let sources = self.own().command.iter().filter(|term| term.key == NIGHT_TRAFFIC).flat_map(|term| &term.sources);
                let country: i64 = sources.filter(|(origin, ..)| !matches!(origin, Origin::Terrain | Origin::AdmiralSkill | Origin::AdmiralTrait)).map(|(.., value)| value).sum();
                let dark = scaled(self.fixed(NIGHT, TRAFFIC), self.watch.darkness);
                for (slot, raw) in [(0, country), (1, weather - SCALE), (2, if night == SCALE { 0 } else { dark })] {
                    plane.efficiency.modifiers[slot].raw = raw;
                    plane.efficiency.modifiers[slot].present = u8::from(raw != 0);
                }
                plane.efficiency.night = self.watch.darkness;
                if prefix.is_none() {
                    prefix = Some(texts::efficiency_prefix(&plane, flown, base, &self.sorties(kite.from, kite.fighter)?, &self.phrases.loc, &AnyIcon)?);
                }
                suffixes.push(texts::carrier_org_suffix(scaled(organisation, flown), organisation, &self.phrases.loc, &AnyIcon)?);
            } else {
                suffixes.push(String::new());
            }
            let from = kite.from.and_then(|ship| roll.ships.get(ship)).map_or_else(String::new, |ship| ship.name.clone());
            let mut units: Vec<String> = Vec::new();
            for (kite, _) in &wings {
                let short = wing_short_name(&self.phrases.loc, tag, &kite.unit)?;
                if !units.contains(&short) {
                    units.push(short);
                }
            }
            names.push((from, units.join(", ")));
            planes.push(plane);
        }
        let planes: Vec<&NavalCombatPlane> = planes.iter().collect();
        texts::group_hover(&planes, &names, &suffixes, &prefix.unwrap_or_default(), self.hour, self.watch.room[0], &self.phrases.loc.language, &self.phrases.loc, &AnyIcon)
    }

    fn sorties(&self, ship: Option<usize>, fighter: bool) -> Said {
        let Some((class, lead)) = ship.and_then(|ship| self.class(ship)) else { return Ok(String::new()) };
        let [front, rear] = self.watch.cover;
        let mut text = String::new();
        for factor in SORTIES.into_iter().take(1 + usize::from(fighter)) {
            text.push_str(&self.bonuses(&class.terms, lead, factor, "  ", true)?);
            let screened = scaled(self.fixed(0, factor), front) + scaled(self.fixed(1, factor), SCALE - scaled(SCALE - rear, SCALE - front));
            text.push_str(&texts::screening_line(screened, &self.phrases.loc, &AnyIcon)?);
        }
        Ok(text)
    }
}
