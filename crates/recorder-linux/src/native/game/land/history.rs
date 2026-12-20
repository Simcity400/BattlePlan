use super::{Army, Array, Block, Game, Land, Result, Rva, unit_history_layout as history};
use crate::native::game::{DATE, PERSISTENT_DATE};
use replay_data::rows::{DivisionHistoryRow, SharedDivisionHistoryRow};
use std::sync::Arc;

const HISTORY: Rva = Rva(0x43ec908);
const MEDAL_STORE: Rva = Rva(0x43ec8a8);
const HISTORY_ENTRY: Rva = Rva(0x43eac88);
const MEDAL: Rva = Rva(0x43ec848);
const NULL_MEDAL: Rva = Rva(0x43ecb28);
const AWARD_AMOUNT: usize = 0x230;
const MEDAL_TOKEN: usize = 0x08;
const MEDAL_ENABLED: usize = 0x0c;
const MEDAL_ORDINAL: usize = 0x3f0;
const NAME: usize = 0x08;
const CUSTOM_NAME: usize = 0x28;
const KIND: usize = 0x48;
const TARGET_COUNTRY: usize = 0x4c;
const ENTRY_DATE: usize = 0x50;
const ENTRY_MEDAL: usize = 0x68;
const MEDAL_COUNT: usize = 0x70;
const INHERIT: usize = 0x71;
const HAS_SUNK_SHIP: usize = 0x72;
const SUNK_SHIP: usize = 0x78;
const PROVINCES: usize = 0x120;
const MULTIPLIER: usize = 0x138;
const ORDERS: usize = 0x140;

impl Land {
    pub(super) fn capture_history(
        &mut self,
        game: &Game,
        army: usize,
        division: u64,
        body: &Army,
        provinces: Array,
    ) {
        let start = self.history.len();
        if let Err(reason) = self.division_history(game, army, division, body, provinces) {
            self.history.truncate(start);
            self.history.push(Arc::new(DivisionHistoryRow {
                division,
                reason: reason.as_bytes().to_vec(),
                ..Default::default()
            }));
        }
    }

    fn division_history(
        &mut self,
        game: &Game,
        army: usize,
        division: u64,
        body: &Army,
        provinces: Array,
    ) -> Result<()> {
        let base = history::DIVISION_HISTORY;
        if body.pointer(base)? != game.site(HISTORY)?
            || body.pointer(base + history::UNIT_BACKLINK)? != army
        {
            return Err("native unit history does not belong to division");
        }
        let store = body.pointer(base + history::MEDAL_STORE)?;
        game.check(store, MEDAL_STORE, "native medal store type mismatch")?;
        self.history.push(Arc::new(DivisionHistoryRow {
            division,
            available: 1,
            amount: game.field(store, AWARD_AMOUNT)?,
            ..Default::default()
        }));
        for (list, root, offset) in [
            (
                DivisionHistoryRow::CAREER,
                army + base,
                history::HISTORY_ENTRIES,
            ),
            (DivisionHistoryRow::AWARDS, store, history::AWARD_ENTRIES),
        ] {
            let entries = game.array(root, offset, 8)?;
            for (ordinal, pointer) in game.read_slots(entries)?.into_iter().enumerate() {
                self.history.push(game.history_entry(
                    pointer,
                    division,
                    list,
                    ordinal as u32,
                    provinces,
                )?);
            }
            if game.array(root, offset, 8)? != entries {
                return Err("native division history changed during capture");
            }
        }
        Ok(())
    }
}

impl Game {
    fn history_entry(
        &self,
        pointer: usize,
        division: u64,
        list: u8,
        ordinal: u32,
        provinces: Array,
    ) -> Result<SharedDivisionHistoryRow> {
        let body = Block::<{ ORDERS + size_of::<i32>() }>::read(self, pointer)?;
        if body.pointer(0)? != self.site(HISTORY_ENTRY)?
            || body.pointer(ENTRY_DATE)? != self.site(DATE)?
            || body.pointer(ENTRY_DATE + 16)? != self.site(PERSISTENT_DATE)?
        {
            return Err("native unit history entry or date type mismatch");
        }
        let medal = body.pointer(ENTRY_MEDAL)?;
        let (medal_token, medal_definition, medal_enabled) = if medal == 0 {
            (None, None, 0)
        } else {
            let class = self.pointer(medal, 0)?;
            if class != self.site(MEDAL)? && class != self.site(NULL_MEDAL)? {
                return Err("native medal definition type mismatch");
            }
            (
                Some(self.field(medal, MEDAL_TOKEN)?),
                Some(self.field(medal, MEDAL_ORDINAL)?),
                self.field(medal, MEDAL_ENABLED)?,
            )
        };
        let locations = Array::from_header(body.field(PROVINCES)?, 8)
            .ok_or("invalid native history province list")?;
        let provinces = self
            .read_slots(locations)?
            .into_iter()
            .map(|location| self.province_id(location, provinces))
            .collect::<Result<Vec<_>>>()?;
        let sunk_ship = match body.field::<u8>(HAS_SUNK_SHIP)? {
            0 => None,
            1 => Some(self.sunk_ship(pointer + SUNK_SHIP)?),
            _ => return Err("invalid native history ship flag"),
        };
        Ok(Arc::new(DivisionHistoryRow {
            division,
            list,
            ordinal,
            available: 1,
            name: body.text(self, pointer, NAME)?,
            custom_name: body.text(self, pointer, CUSTOM_NAME)?,
            kind: body.field(KIND)?,
            target_country: body.field(TARGET_COUNTRY)?,
            hour: body.field(ENTRY_DATE + 8)?,
            medal_token,
            medal_definition,
            medal_enabled,
            medal_count: body.field(MEDAL_COUNT)?,
            inherit: body.field(INHERIT)?,
            multiplier: body.field(MULTIPLIER)?,
            orders: body.field(ORDERS)?,
            provinces,
            sunk_ship,
            ..Default::default()
        }))
    }
}
