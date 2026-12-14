use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::definitions::{self, Definitions, LeaderSkillValues, LeaderTraitValues, StatAdjuster};
use dataset::fold::{Dataset, Fold, Hour, In, Seed, Stored};
use dataset::modifier_values::{self, Line, ModifierBook, Tone, fixed5, known};
use dataset::rows::{Population, reason};
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, TextValue, Value};

pub const ROW_TRAIT: &str = "trait";
pub const ROW_VALUE: &str = "value";

pub const GROUP_MODIFIER: &str = "modifier";
pub const GROUP_NON_SHARED: &str = "non-shared-modifier";
pub const GROUP_FIELD_MARSHAL: &str = "field-marshal-modifier";
pub const GROUP_CORPS_COMMANDER: &str = "corps-commander-modifier";
pub const GROUP_TERRAIN: &str = "terrain";
pub const GROUP_SUB_UNIT: &str = "sub-unit";
pub const GROUP_SKILL: &str = "skill";
pub const GROUP_PROXIMITY: &str = "proximity";
pub const GROUP_EXPERIENCE: &str = "experience";
pub const GROUP_TOOLTIP: &str = "tooltip";

const BLOCK_GROUPS: [&str; 4] = [GROUP_MODIFIER, GROUP_NON_SHARED, GROUP_FIELD_MARSHAL, GROUP_CORPS_COMMANDER];

pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a trait row; the trait's token on its value rows");
pub const ROW_KIND: ColumnSpec = ColumnSpec::new("row-kind", CellKind::Text, "trait, or value");
pub const TRAIT: ColumnSpec = ColumnSpec::new("trait", CellKind::Text, "The trait's token, as UnitLeaderTraits.token and the trait rows of land.leader-career spell it");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The trait's name on a trait row; on a value row, the modifier's name or the game's whole line where the game writes the value into it").label("Name");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "The trait's sprite on a trait row");
pub const TRAIT_TYPE: ColumnSpec = ColumnSpec::new("trait-type", CellKind::Text, "On a trait row, the trait_type its definition gives (personality_trait, status_trait, basic_terrain_trait, assignable_trait and the rest), not applicable where it gives none").label("Type");
pub const GROUP: ColumnSpec = ColumnSpec::new("group", CellKind::Text, "On a value row, where the trait's definition gives it: modifier, non-shared-modifier, field-marshal-modifier, corps-commander-modifier, terrain, sub-unit, skill, proximity, experience or tooltip");
pub const SCOPE: ColumnSpec = ColumnSpec::new("scope", CellKind::Text, "On a terrain or sub-unit value row, the terrain, combat condition or sub-unit it applies to").label("Applies To");
pub const STATUS: ColumnSpec = ColumnSpec::new("status", CellKind::Text, "Empty on a trait row whose values are all known; otherwise why they are not");

pub const ORDER: ColumnSpec = ColumnSpec::new("order", CellKind::Value, "The value row's place in the game's tooltip, from 0");

pub const TRAIT_COLUMNS: [ColumnSpec; 13] = [PARENT, ROW_KIND, TRAIT, NAME, ART, TRAIT_TYPE, GROUP, SCOPE, modifier_values::VALUE, modifier_values::TEXT, modifier_values::TONE, STATUS, ORDER];

pub static TRAIT_VALUES: Descriptor = Descriptor {
    name: "land.leader-trait-values",
    version: 1,
    title: "Commander trait values",
    shape: Shape::Table,
    key: "One trait row per unit leader trait the recording's content defines, keyed by its token, and its value rows keyed <token>/<order> in the order the game's trait tooltip lists them",
    columns: &TRAIT_COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while the recording's leader trait definitions cannot be read; a trait whose definition the reader cannot follow is a trait row naming why with no value rows; a modifier without a recorded definition, or one whose listing depends on game features that were not recorded, is not recorded, naming why",
};

pub static TRAIT_DATASET: Dataset = Dataset {
    descriptor: &TRAIT_VALUES,
    inputs: &[modifier_values::DEFINITIONS, definitions::LEXICON, modifier_values::FEATURES],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(ValuesFold::new(Kind::Traits, Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub const CATEGORY: ColumnSpec = ColumnSpec::new("category", CellKind::Value, "The leader category the level belongs to, as UnitLeaders.category and land.leader-career's category: 0 field marshal, 1 corps commander, 2 navy, 3 operative");
pub const SKILL: ColumnSpec = ColumnSpec::new("skill", CellKind::Text, "attack, defense, planning, logistics, maneuvering or coordination").label("Skill");
pub const LEVEL: ColumnSpec = ColumnSpec::new("level", CellKind::Value, "The skill level").label("Level");

pub const SKILL_COLUMNS: [ColumnSpec; 8] = [CATEGORY, SKILL, LEVEL, modifier_values::NAME, modifier_values::VALUE, modifier_values::TEXT, modifier_values::TONE, ORDER];

pub static SKILL_VALUES: Descriptor = Descriptor {
    name: "land.leader-skill-values",
    version: 1,
    title: "Commander skill values",
    shape: Shape::Table,
    key: "One row per modifier a skill level gives, keyed <category>/<skill>/<level>/<order>, from the recording's leader skill tables",
    columns: &SKILL_COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while the recording's leader skill tables cannot be read or the game's modifier definitions are not known; a modifier without a recorded definition is not recorded, naming why",
};

pub static SKILL_DATASET: Dataset = Dataset {
    descriptor: &SKILL_VALUES,
    inputs: &[modifier_values::DEFINITIONS, definitions::LEXICON, modifier_values::FEATURES],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(ValuesFold::new(Kind::Skills, Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Traits,
    Skills,
}

enum Content {
    Unread,
    Traits(Vec<LeaderTraitValues>),
    Skills(Vec<LeaderSkillValues>),
    Refused(String),
}

pub struct ValuesFold {
    kind: Kind,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    content: Content,
    book: ModifierBook,
    shown: Shown<(u32, u32)>,
}

fn integer(value: i64) -> Value {
    Value::known(Fixed::integer(i128::from(value)))
}

fn tone(value: i64) -> Tone {
    match value.signum() {
        1 => Tone::Good,
        -1 => Tone::Bad,
        _ => Tone::Neutral,
    }
}

fn skill_line(names: &Names, order: u32, key: &str, value: i32) -> Line {
    Line::written(order, names.text_with(key, &[("VAL", Arg::Int(value))]), integer(i64::from(value)), tone(i64::from(value)))
}

fn adjuster_lines(names: &Names, adjuster: &StatAdjuster, order: &mut u32) -> Vec<Line> {
    let mut lines = Vec::new();
    for (stat, value) in [("MOVEMENT", adjuster.movement), ("ATTACK", adjuster.attack), ("DEFENCE", adjuster.defence)] {
        if value == 0 {
            continue;
        }
        let key = format!("STAT_ADJUSTER_{stat}");
        lines.push(Line {
            order: *order,
            name: names.text(&key),
            value: fixed5(value),
            text: names.text_with(&format!("{key}_DIFF"), &[("VALUE", Arg::Fixed5(value))]),
            tone: modifier_values::tone_text(tone(value)),
        });
        *order += 1;
    }
    lines
}

struct Placed {
    group: &'static str,
    scope: Option<TextValue>,
    line: Line,
}

fn proximity_line(names: &Names, definitions: &Definitions, offset: i32, order: u32) -> Line {
    let integer_define = |name| definitions.define_i32("NMilitary", name);
    let title = (|| {
        let distance = offset.wrapping_add(integer_define("GENERAL_PROXIMITY_DEFAULT")?);
        Ok::<_, String>(if distance < 1 {
            "LEADER_PROXIMITY_FRONTLINE_TITLE"
        } else if distance <= integer_define("GENERAL_PROXIMITY_CLOSE")? {
            "LEADER_PROXIMITY_CLOSE_TITLE"
        } else if distance <= integer_define("GENERAL_PROXIMITY_MEDIUM")? {
            "LEADER_PROXIMITY_MEDIUM_TITLE"
        } else {
            "LEADER_PROXIMITY_FAR_TITLE"
        })
    })();
    let name = match title {
        Ok(title) => names.text_with("trait_bonus_leader_default_proximity_offset", &[("NAME", Arg::Text(&names.label(title)))]),
        Err(_) => TextValue::NotRecorded(reason("Where the commander stands could not be read from the recording's game content")),
    };
    Line::written(order, name, integer(i64::from(offset)), Tone::Neutral)
}

fn trait_lines(names: &Names, definitions: &Definitions, book: &mut ModifierBook, tokens: &In<'_>, values: &LeaderTraitValues) -> Vec<Placed> {
    let mut placed = Vec::new();
    let mut order = 0_u32;
    let mut push = |placed: &mut Vec<Placed>, group, scope: Option<TextValue>, mut lines: Vec<Line>| {
        for line in &mut lines {
            line.order = order;
            order += 1;
        }
        placed.extend(lines.into_iter().map(|line| Placed { group, scope: scope.clone(), line }));
    };
    if !values.override_tooltips.is_empty() {
        let lines = values.override_tooltips.iter().map(|key| Line { order: 0, name: names.text(key), value: Value::NotApplicable(reason("A tooltip line carries no value")), text: TextValue::NotApplicable(reason("A tooltip line carries no value")), tone: "neutral" }).collect();
        push(&mut placed, GROUP_TOOLTIP, None, lines);
        return placed;
    }
    for (group, block) in BLOCK_GROUPS.into_iter().zip(&values.blocks) {
        let lines = book.block(names, tokens, block);
        push(&mut placed, group, None, lines);
    }
    for adjuster in &values.adjusters {
        let mut scratch = 0;
        let lines = adjuster_lines(names, adjuster, &mut scratch);
        push(&mut placed, GROUP_TERRAIN, Some(names.text(&adjuster.key)), lines);
    }
    let mut seen = BTreeSet::new();
    for entry in &values.sub_units {
        match definitions.sub_unit(&entry.adjuster.key) {
            Ok(None) => continue,
            Ok(Some(_)) | Err(_) if !seen.insert(entry.adjuster.key.to_ascii_lowercase()) => continue,
            Ok(Some(_)) => {}
            Err(why) => {
                let why = format!("Whether the game lists the sub-unit {} is not known: {why}", entry.adjuster.key);
                let line = Line { order: 0, name: TextValue::NotRecorded(reason(&why)), value: Value::NotRecorded(reason(&why)), text: TextValue::NotRecorded(reason(&why)), tone: "neutral" };
                push(&mut placed, GROUP_SUB_UNIT, Some(names.text(&entry.adjuster.key)), vec![line]);
                continue;
            }
        }
        let mut scratch = 0;
        let mut lines = adjuster_lines(names, &entry.adjuster, &mut scratch);
        lines.extend(book.block(names, tokens, &entry.block));
        push(&mut placed, GROUP_SUB_UNIT, Some(names.text(&entry.adjuster.key)), lines);
    }
    let skill = |name: &str| values.skills.iter().find(|(skill, _)| *skill == name).map_or(0, |&(_, value)| value);
    let attack = skill("attack");
    let all = attack != 0 && attack == skill("defense") && ((attack == skill("logistics") && attack == skill("planning")) || (attack == skill("maneuvering") && attack == skill("coordination")));
    let lines = if all {
        vec![skill_line(names, 0, "trait_bonus_all", attack)]
    } else {
        values.skills.iter().filter(|(_, value)| *value != 0).map(|&(name, value)| skill_line(names, 0, &format!("trait_bonus_{name}"), value)).collect()
    };
    push(&mut placed, GROUP_SKILL, None, lines);
    if values.proximity_offset != 0 {
        push(&mut placed, GROUP_PROXIMITY, None, vec![proximity_line(names, definitions, values.proximity_offset, 0)]);
    }
    let lines = values
        .experience_factors
        .iter()
        .map(|factor| Line {
            order: 0,
            name: names.text_with("trait_xp_factor", &[("NAME", Arg::Text(&names.label(&factor.name))), ("VAL", Arg::Fixed5(factor.value))]),
            value: fixed5(factor.value),
            text: TextValue::NotApplicable(reason("The game writes this value into the line's name")),
            tone: modifier_values::tone_text(tone(factor.value)),
        })
        .collect();
    push(&mut placed, GROUP_EXPERIENCE, None, lines);
    placed
}

fn category_index(category: i32) -> u32 {
    u32::try_from(category).unwrap_or(u32::MAX)
}

impl ValuesFold {
    fn new(kind: Kind, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let specs: &[ColumnSpec] = match kind {
            Kind::Traits => &TRAIT_COLUMNS,
            Kind::Skills => &SKILL_COLUMNS,
        };
        let columns = specs
            .iter()
            .map(|c| match c.kind {
                CellKind::Value if c.key == ORDER.key || c.key == CATEGORY.key || c.key == LEVEL.key => Column::new(c.key, c.label).format(Format::Integer),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self { kind, names, definitions, content: Content::Unread, book: ModifierBook::default(), shown: Shown::new(columns) }
    }

    fn read_content(&mut self) {
        if !matches!(self.content, Content::Unread) {
            return;
        }
        self.content = match self.kind {
            Kind::Traits => self.definitions.leader_trait_values().map_or_else(Content::Refused, Content::Traits),
            Kind::Skills => self.definitions.leader_skill_values().map_or_else(Content::Refused, Content::Skills),
        };
    }

    fn write_traits(&mut self, traits: &[LeaderTraitValues], tokens: &In<'_>) {
        for (index, values) in (0_u32..).zip(traits) {
            let status = match &values.refused {
                Some(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
                None => Cell::Empty,
            };
            let trait_type = values.trait_type.as_deref().map_or_else(|| TextValue::NotApplicable(reason("This trait's definition gives it no type")), known);
            let mut row = vec![Cell::Empty; TRAIT_COLUMNS.len()];
            row[1] = Cell::Text(known(ROW_TRAIT));
            row[2] = Cell::Text(known(&values.token));
            row[3] = Cell::Text(self.names.text(&values.token));
            row[4] = Cell::Art(dataset::art::leader_trait(&values.token));
            row[5] = Cell::Text(trait_type);
            row[11] = status;
            self.shown.set((index, 0), RowKey::new(values.token.clone()), row);
            if values.refused.is_some() {
                continue;
            }
            for placed in trait_lines(&self.names, &self.definitions, &mut self.book, tokens, values) {
                let [name, value, text, tone] = placed.line.cells();
                let mut row = vec![Cell::Empty; TRAIT_COLUMNS.len()];
                row[0] = Cell::Text(known(&values.token));
                row[1] = Cell::Text(known(ROW_VALUE));
                row[2] = Cell::Text(known(&values.token));
                row[3] = name;
                row[6] = Cell::Text(known(placed.group));
                row[7] = placed.scope.map_or(Cell::Empty, Cell::Text);
                row[8] = value;
                row[9] = text;
                row[10] = tone;
                row[12] = Cell::Value(integer(i64::from(placed.line.order)));
                let key = RowKey::new(format!("{}/{}", values.token, placed.line.order));
                self.shown.set((index, placed.line.order + 1), key, row);
            }
        }
    }

    fn write_skills(&mut self, skills: &[LeaderSkillValues], tokens: &In<'_>) {
        for (index, level) in (0_u32..).zip(skills) {
            for (order, line) in (0_u32..).zip(self.book.block(&self.names, tokens, &level.block)) {
                let [name, value, text, tone] = line.cells();
                let row = vec![Cell::Value(integer(i64::from(level.category))), Cell::Text(known(level.skill)), Cell::Value(integer(i64::from(level.level))), name, value, text, tone, Cell::Value(integer(i64::from(order)))];
                let key = RowKey::new(format!("{}/{}/{}/{order}", category_index(level.category), level.skill, level.level));
                self.shown.set((index, order), key, row);
            }
        }
    }
}

impl Fold for ValuesFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let (definitions, tokens, features) = (at.input(0), at.input(1), at.input(2));
        if !self.book.hour(&definitions, &tokens, &features) {
            self.shown.populate(Population::default());
            return;
        }
        self.read_content();
        self.shown.clear();
        let why = match &self.content {
            Content::Refused(why) => Some(why.clone()),
            _ => self.book.refusal().map(str::to_owned),
        };
        if let Some(why) = why {
            self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
            self.shown.populate(Population::default());
            return;
        }
        self.shown.refuse(None);
        match std::mem::replace(&mut self.content, Content::Unread) {
            Content::Traits(traits) => {
                self.write_traits(&traits, &tokens);
                self.content = Content::Traits(traits);
            }
            Content::Skills(skills) => {
                self.write_skills(&skills, &tokens);
                self.content = Content::Skills(skills);
            }
            other => self.content = other,
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.book.forget();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}

