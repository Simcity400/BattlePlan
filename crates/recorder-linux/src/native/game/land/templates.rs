use super::{Block, Country, DIVISION_TEMPLATE, Game, Result, TableRows, ccountry, template};
use crate::native::game::supply::occupation::{
    DEFAULT_GARRISON, OCCUPATION, OCCUPATION_OWNER, OCCUPATION_STATUS, OCCUPATION_TABLE,
    OCCUPIED_COUNTRY,
};
use engine_native::csub_unit_definition as definition;
use engine_native::{carmy_combat_inputs::EXILE_ORIGIN, cname_group_member};
use engine_native_memory::cpdx_array::Array;
use engine_occupation::{
    ccountry_occupation_data as occupation, ccountry_occupation_status::GARRISON_PRIORITY,
    pdx_robin_hood_table,
};
use engine_sites::{FixedToken, Rva};
use replay_data::rows::{
    CountryTemplateStateRow, DivisionTemplateIconRow, DivisionTemplateRow,
    GarrisonTemplateSelection, Recorded, TemplateCell, TemplateDisplayName, TemplateGrid,
    TemplateGrids, TemplateLayout, TemplateSettings, TemplateSubunit,
};
use std::collections::HashMap;

const DATABASE: Rva = Rva(0x454db38);
const DATABASE_TYPE: Rva = Rva(0x448ab10);
const NULL_DEFINITION: Rva = Rva(0x448ac30);
const DEPLOYMENT: Rva = Rva(0x43b0ac0);
pub(super) const NAME_GROUP: Rva = Rva(0x446e458);
const SUBUNIT_CATEGORY: Rva = Rva(0x448a930);
const DEPLOYMENT_STATUS: usize = 0xf48;
const DEPLOYMENT_OWNER: usize = 0x138;
const NEXT_HQ_ORDER: usize = 0xc8;
const SELECTED_STAFF: usize = 0xcc;
const COUNTRY_GARRISON: usize = 0xc0;
const STATE_GARRISONS: usize = 0xe0;
const REAL: usize = 0xc;
const NAME: usize = 0x10;
pub(super) const WIDTH: usize = 0x50;
const CATEGORY: usize = 0x5a0;
const SPEED_KEY: usize = 0x5c8;
const CATEGORIES: usize = 0x4f8;
const OBSOLETE_DATE: usize = 0x238;
type Template = Block<{ template::EQUIPMENT_NICHE + 1 }>;

fn settings(
    body: &Template,
    roster_ordinal: u32,
    names_group: Option<Vec<u8>>,
    forbidden_equipment: Vec<u32>,
) -> Result<TemplateSettings> {
    let optional = |present, value| {
        (body.field::<u8>(present)? != 0)
            .then(|| body.field::<u32>(value))
            .transpose()
    };
    Ok(TemplateSettings {
        roster_ordinal,
        names_group,
        priority: body.field(template::PRIORITY)?,
        is_army_hq: body.field(template::IS_ARMY_HQ)?,
        locked: body.field(template::LOCKED)?,
        obsolete: body.field(template::OBSOLETE_FLAGS)?,
        obsolete_change_date: body.field(template::OBSOLETE_CHANGE_DATE)?,
        force_allow_recruiting: body.field(template::FORCE_ALLOW_RECRUITING)?,
        allow_new_equipment: body.field(template::ALLOW_NEW_EQUIPMENT)?,
        allow_foreign_equipment: body.field(template::ALLOW_FOREIGN_EQUIPMENT)?,
        parent: body.field(template::PARENT)?,
        creator_country: body.field(template::CREATOR_COUNTRY)?,
        origin_type: body.field(template::ORIGIN_TYPE)?,
        fake_intel: body.field(template::FAKE_INTEL)?,
        division_cap: optional(template::DIVISION_CAP_PRESENT, template::DIVISION_CAP)?
            .map(|cap| cap as i32),
        equipment_niche: body.field(template::EQUIPMENT_NICHE)?,
        role: optional(template::ROLE_PRESENT, template::ROLE)?,
        ai_role: optional(template::AI_ROLE_PRESENT, template::AI_ROLE)?,
        ai_role_fallback: body.field(template::AI_ROLE_FALLBACK)?,
        total_manpower: body.field(template::TOTAL_MANPOWER)?,
        command_power_cost: body.field(template::COMMAND_POWER_COST)?,
        training_time: body.field(template::TRAINING_TIME)?,
        forbidden_equipment: Some(forbidden_equipment),
    })
}

#[derive(Clone, Copy)]
struct Unit {
    token: u32,
    local: u8,
    width: i64,
    category: i32,
}

pub(super) struct Units<'a> {
    game: &'a Game,
    database: Vec<usize>,
    cache: HashMap<usize, Unit>,
}

impl<'a> Units<'a> {
    pub(super) fn new(game: &'a Game) -> Result<Self> {
        let database = game.pointer(game.site(DATABASE)?, 0)?;
        game.check(
            database,
            DATABASE_TYPE,
            "native subunit database type mismatch",
        )?;
        let mut units = Self {
            game,
            database: game.slots(database, definition::DATABASE_VECTOR)?,
            cache: HashMap::new(),
        };
        if units.database.is_empty() || units.unit(units.database[0])?.token != 0 {
            return Err("native subunit database missing null definition");
        }
        Ok(units)
    }

    pub(super) fn template_speed_keys(&mut self, pointer: usize) -> Result<Vec<u32>> {
        self.game.check(
            pointer,
            DIVISION_TEMPLATE,
            "native speed template type mismatch",
        )?;
        let selected = match self.game.pointer(pointer, template::PRIORITY_UNIT)? {
            0 => {
                let grid = self.game.slots(pointer, template::REGIMENT_DATA)?;
                let mut selected = self.database[0];
                for &member in &grid {
                    if member != 0 && self.unit(member)?.token != 0 {
                        selected = grid[0];
                        break;
                    }
                }
                selected
            }
            selected => selected,
        };
        self.unit(selected)?;
        self.speed_keys(selected)
    }

    fn unit(&mut self, pointer: usize) -> Result<Unit> {
        use super::super::air::{SUBUNIT, SUBUNIT_INDEX};
        if let Some(unit) = self.cache.get(&pointer) {
            return Ok(*unit);
        }
        let body = Block::<{ CATEGORY + definition::CATEGORY_LEN }>::read(self.game, pointer)?;
        let index = body.field::<u32>(SUBUNIT_INDEX)? as usize;
        let global = *self
            .database
            .get(index)
            .ok_or("native template subunit index outside database")?;
        let token = body.field::<u32>(definition::TOKEN)?;
        let real = body.field::<u8>(REAL)?;
        let class = body.pointer(0)?;
        let token = match real {
            0 if class == self.game.site(NULL_DEFINITION)?
                && index == 0
                && global == pointer
                && token == engine_sites::proven(FixedToken::NullDefinition)? =>
            {
                0
            }
            1 if class == self.game.site(SUBUNIT)? && index != 0 && token != 0 => {
                if global != pointer {
                    self.game
                        .check(global, SUBUNIT, "native global subunit type mismatch")?;
                    if self.game.field::<u32>(global, definition::TOKEN)? != token {
                        return Err(
                            "native local template subunit differs from its database entry",
                        );
                    }
                }
                token
            }
            _ => return Err("native template subunit identity mismatch"),
        };
        let unit = Unit {
            token,
            local: u8::from(global != pointer),
            width: body.field(WIDTH)?,
            category: definition::category_of(&body.field(CATEGORY)?),
        };
        self.cache.insert(pointer, unit);
        Ok(unit)
    }

    fn grid(
        &mut self,
        body: &Template,
        offset: usize,
    ) -> Result<(TemplateGrid, Vec<TemplateSubunit>)> {
        let array =
            Array::from_header(body.field(offset)?, 8).ok_or("invalid native template grid")?;
        let mut grid = TemplateGrid {
            columns: u32::from(body.field::<u16>(offset - 8)?),
            rows: u32::from(body.field::<u16>(offset - 6)?),
            cells: Vec::new(),
        };
        let mut counts = Vec::new();
        for pointer in self.game.read_slots(array)? {
            let cell = if pointer == 0 {
                TemplateCell::default()
            } else {
                let unit = self.unit(pointer)?;
                TemplateCell {
                    token: unit.token,
                    local: unit.local,
                    occupied: true,
                }
            };
            add_cell(&mut counts, &cell)?;
            grid.cells.push(cell);
        }
        Ok((grid, counts))
    }

    fn composition(&mut self, body: &Template) -> Result<(Vec<TemplateSubunit>, i64)> {
        let array = Array::from_header(
            body.field(template::SUBUNIT_COUNTS)?,
            template::SUBUNIT_COUNT_STRIDE,
        )
        .ok_or("invalid native template composition")?;
        let mut counts = Vec::new();
        let mut width = 0_i64;
        for index in 0..array.count {
            let at = array
                .element(index, template::SUBUNIT_COUNT_STRIDE)
                .ok_or("invalid native template count")?;
            let entry = Block::<{ template::SUBUNIT_COUNT_STRIDE }>::read(self.game, at)?;
            let unit = self.unit(entry.pointer(0)?)?;
            let count = entry.field::<i32>(8)?;
            width = width.wrapping_add(
                i64::from(count)
                    .wrapping_mul(100_000)
                    .wrapping_mul(unit.width)
                    / 100_000,
            );
            counts.push(TemplateSubunit {
                token: unit.token,
                local: unit.local,
                count,
            });
        }
        Ok((counts, width))
    }

    fn speed_keys(&self, selected: usize) -> Result<Vec<u32>> {
        let mut keys = Vec::new();
        let key = self.game.field::<u32>(selected, SPEED_KEY)?;
        if key != 0 {
            keys.push(key);
        }
        for category in self.game.pointers(selected, CATEGORIES)? {
            self.game.check(
                category,
                SUBUNIT_CATEGORY,
                "native subunit category type mismatch",
            )?;
            let key = self
                .game
                .field::<u32>(category, definition::CATEGORY_MODIFIER_KEY)?;
            if key != 0 {
                keys.push(key);
            }
        }
        Ok(keys)
    }

    fn template_settings(&self, body: &Template, ordinal: u32) -> Result<TemplateSettings> {
        let game = self.game;
        if body.pointer(OBSOLETE_DATE)? != game.site(super::super::DATE)? {
            return Err("native template change date type mismatch");
        }
        let names_group = match body.pointer(cname_group_member::TEMPLATE_NAME_GROUP)? {
            0 => None,
            group => {
                game.check(
                    group,
                    NAME_GROUP,
                    "native template name group type mismatch",
                )?;
                Some(game.text(group + cname_group_member::GROUP_KEY)?)
            }
        };
        let forbidden = Array::from_header(body.field(template::FORBIDDEN_EQUIPMENT)?, 8)
            .ok_or("invalid native template forbidden equipment list")?;
        let mut equipment = Vec::new();
        for entry in game.read_slots(forbidden)? {
            game.check(
                entry,
                super::super::equipment::EQUIPMENT_TYPE,
                "native template forbidden equipment type mismatch",
            )?;
            equipment.push(game.field(entry, engine_native::cequipment_type::TOKEN)?);
        }
        settings(body, ordinal, names_group, equipment)
    }

    fn read(
        &mut self,
        at: usize,
        owner: u32,
        ordinal: u32,
    ) -> Result<(DivisionTemplateRow, DivisionTemplateIconRow)> {
        let game = self.game;
        let body = Template::read(game, at)?;
        let handle = body.field::<u64>(template::TYPE)?;
        if body.pointer(0)? != game.site(DIVISION_TEMPLATE)?
            || handle as u32 != template::REFERENCE_TYPE
            || handle >> 32 == 0
        {
            return Err("native division template identity mismatch");
        }
        let (regiments, regiment_counts) = self.grid(&body, template::REGIMENT_DATA)?;
        let (support, support_counts) = self.grid(&body, template::SUPPORT_DATA)?;
        let (regimental_support, extra_counts) =
            self.grid(&body, template::REGIMENTAL_SUPPORT_DATA)?;
        let priority = match body.pointer(template::PRIORITY_UNIT)? {
            0 if regiments.cells.iter().any(|cell| cell.token != 0) => {
                game.pointer(body.pointer(template::REGIMENT_DATA)?, 0)?
            }
            0 => self.database[0],
            selected => selected,
        };
        let selected = self.unit(priority)?;
        let unit_type = match body.field(template::UNIT_TYPE_OVERRIDE)? {
            0 => match body.pointer(template::CATEGORY_UNIT)? {
                0 => selected.category,
                definition => self.unit(definition)?.category,
            },
            kind => kind,
        };
        let representative = match body.pointer(template::VISUAL_REPRESENTATIVE)? {
            0 => selected,
            pointer => self.unit(pointer)?,
        };
        let (subunits, width) = self.composition(&body)?;
        let mut excluded_variants = Vec::new();
        for variant in game.pointers(at, template::EXCLUDED_VARIANT_DATA)? {
            excluded_variants.push(game.variant(variant)?);
        }
        let row = DivisionTemplateRow {
            template: handle,
            owner,
            name: body.text(game, at, template::NAME)?,
            name_key: Recorded::Value(body.text(game, at, template::NAME_KEY)?),
            unit_type,
        };
        let icon = DivisionTemplateIconRow {
            template: handle,
            manpower_exile: Recorded::Value(
                body.field::<i32>(template::ORIGIN_TYPE)? == EXILE_ORIGIN,
            ),
            base_width: Recorded::Value(Some(width)),
            priority_unit: selected.token,
            priority_unit_name: game.text(priority + NAME)?,
            custom_icon: body.field(template::CUSTOM_ICON)?,
            custom_icon_nato: body.field(template::CUSTOM_ICON_NATO)?,
            representative: representative.token,
            representative_local: representative.local,
            subunits,
            country: body.field(template::COUNTRY_OPERAND_289A)?,
            foreign_country: body.field(template::COUNTRY_OPERAND_3ABE)?,
            model_category: (body.field::<u8>(template::MODEL_CATEGORY_PRESENT)? != 0)
                .then(|| body.field(template::MODEL_CATEGORY))
                .transpose()?,
            model_entity: body.text(game, at, template::MODEL_ENTITY)?,
            excluded_variants,
            model_unreadable: 0,
            formation_division_count: Recorded::Value(Some(
                body.field(template::FORMATION_DIVISION_COUNT)?,
            )),
            display_name: Recorded::Value(Some(TemplateDisplayName::default())),
            grids: Recorded::Value(TemplateGrids {
                regiments: regiment_counts,
                support: support_counts,
                regimental_support: extra_counts,
            }),
            layout: Recorded::Value(Some(
                TemplateLayout {
                    regiments,
                    support,
                    regimental_support,
                }
                .into(),
            )),
            settings: Recorded::Value(Some(self.template_settings(&body, ordinal)?.into())),
            speed_keys: Recorded::Value(Some(self.speed_keys(priority)?)),
        };
        Ok((row, icon))
    }
}

fn add_cell(counts: &mut Vec<TemplateSubunit>, cell: &TemplateCell) -> Result<()> {
    if !cell.occupied {
        return Ok(());
    }
    if let Some(unit) = counts
        .iter_mut()
        .find(|unit| unit.token == cell.token && unit.local == cell.local)
    {
        unit.count = unit
            .count
            .checked_add(1)
            .ok_or("native template grid count overflow")?;
    } else {
        counts.push(TemplateSubunit {
            token: cell.token,
            local: cell.local,
            count: 1,
        });
    }
    Ok(())
}

impl Game {
    pub(in crate::native::game) fn garrison_template(&self, pointer: usize) -> Result<Option<u64>> {
        let reference = self.reference(pointer, DIVISION_TEMPLATE, template::REFERENCE_TYPE)?;
        Ok((reference != 0).then_some(reference))
    }

    fn garrisons(&self, status: usize, links: Array) -> Result<Vec<GarrisonTemplateSelection>> {
        let mut rows = vec![GarrisonTemplateSelection {
            occupied: None,
            state: None,
            template: self.garrison_template(self.pointer(status, DEFAULT_GARRISON)?)?,
        }];
        pdx_robin_hood_table::visit(self, status + OCCUPATION_TABLE, |entry| {
            self.check(
                entry.value,
                OCCUPIED_COUNTRY,
                "native occupation data type mismatch",
            )?;
            let occupied = self.field(entry.value, occupation::OCCUPIED_COUNTRY)?;
            let link = links
                .element(occupied, 4)
                .ok_or("native occupied country outside roster")?;
            if self.pointer(entry.value, occupation::PARENT_STATUS)? != status
                || self.field::<u32>(link, 0)? != entry.key
            {
                return Err("native garrison does not match its occupation entry");
            }
            rows.push(GarrisonTemplateSelection {
                occupied: Some(occupied),
                state: None,
                template: self.garrison_template(self.pointer(entry.value, COUNTRY_GARRISON)?)?,
            });
            pdx_robin_hood_table::visit(self, entry.value + STATE_GARRISONS, |state| {
                rows.push(GarrisonTemplateSelection {
                    occupied: Some(occupied),
                    state: Some(state.key),
                    template: self.garrison_template(state.value)?,
                });
                Ok(())
            })
        })?;
        Ok(rows)
    }

    pub(in crate::native::game) fn deployment_manager(&self, country: usize) -> Result<usize> {
        let manager = self.pointer(country, DEPLOYMENT_STATUS)?;
        self.check(
            manager,
            DEPLOYMENT,
            "native deployment manager type mismatch",
        )?;
        if self.pointer(manager, DEPLOYMENT_OWNER)? != country {
            return Err("native deployment country mismatch");
        }
        Ok(manager)
    }

    pub(in crate::native::game) fn template_states(
        &self,
        countries: &[Country],
        links: Array,
    ) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(countries.len());
        for country in countries {
            let manager = self.deployment_manager(country.pointer)?;
            let status = self.pointer(country.pointer, OCCUPATION_STATUS)?;
            self.check(status, OCCUPATION, "native occupation status type mismatch")?;
            if self.pointer(status, OCCUPATION_OWNER)? != country.pointer {
                return Err("native occupation country mismatch");
            }
            rows.push(CountryTemplateStateRow {
                country: country.id,
                selected_staff: self.field(manager, SELECTED_STAFF)?,
                next_hq_order: self.field(manager, NEXT_HQ_ORDER)?,
                lock_all: self.field(country.pointer, ccountry::LOCK_ALL_TEMPLATES)?,
                garrison_priority: Recorded::Value(Some(self.field(status, GARRISON_PRIORITY)?)),
                garrisons: Recorded::Value(Some(self.garrisons(status, links)?.into())),
            });
        }
        Ok(TableRows::CountryTemplateState(rows))
    }

    pub(in crate::native::game) fn templates(
        &self,
        countries: &[Country],
    ) -> Result<[TableRows; 2]> {
        let mut units = Units::new(self)?;
        let mut rows = Vec::new();
        let mut icons = Vec::new();
        for country in countries {
            for (ordinal, at) in self
                .pointers(country.pointer, ccountry::DIVISION_TEMPLATES)?
                .into_iter()
                .enumerate()
            {
                let (row, icon) = units.read(at, country.id, ordinal as u32)?;
                rows.push(row);
                icons.push(icon);
            }
        }
        rows.sort_unstable_by_key(|row| row.template);
        icons.sort_unstable_by_key(|row| row.template);
        if rows
            .windows(2)
            .any(|pair| pair[0].template == pair[1].template)
        {
            return Err("duplicate native division template handle");
        }
        Ok([
            TableRows::DivisionTemplates(rows),
            TableRows::DivisionTemplateIcons(icons),
        ])
    }
}
