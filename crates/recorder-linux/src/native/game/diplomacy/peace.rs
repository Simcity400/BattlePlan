use super::super::{STATE, cores::words, naval::SHIP, ordered};
use super::{Block, Game, Result, Rva, TableRows};
use engine_native_parts::peace_conference_layout::REFERENCE;
use replay_data::rows::{
    PeaceConferenceRow, PeaceSettlementRow, SettledPeaceAction, SettledPeaceSubject,
    SettledPeaceTransfer,
};

const MANAGER: Rva = Rva(0x43ab220);
const CONFERENCE: Rva = Rva(0x43aad68);
const BIDDING_TURN: Rva = Rva(0x449a3e0);
const TAKE_STATE: Rva = Rva(0x43aa700);
const LIBERATE: Rva = Rva(0x43aa848);
const PUPPET: Rva = Rva(0x43aa990);
const GOVERNMENT: Rva = Rva(0x43aaac0);
const TAKE_NAVY: Rva = Rva(0x43aabf0);
const WINNER: Rva = Rva(0x4499fc0);
const LIBERATED: Rva = Rva(0x449a0b8);
const SUBJECT: Rva = Rva(0x449a150);
const FORCED_GOVERNMENT: Rva = Rva(0x449a1f0);

const CONFERENCES: usize = 0x4d8;
const ROSTER: usize = 0x08;
const WINNERS: usize = 0x58;
const LOSERS: usize = 0x70;
const CURRENT_TURN: usize = 0xd0;
const FINALIZED: usize = 0xd5;
const HISTORY_HEADER: usize = 0x298;
const HISTORY_COUNTRY: usize = 0x20;
const TURNS: usize = 0x28;
const TURN_COUNTRY: usize = 0x08;
const ACTIONS: usize = 0x10;
const TOKEN: usize = 0x08;
const CACHED_NAME: usize = 0x10;
const TAKER: usize = 0x30;
const GIVER: usize = 0x34;
const NEGOTIATOR: usize = 0x38;
const STATUS: usize = 0x3c;
const COST: usize = 0x40;
const STATE_OPERAND: usize = 0x44;
const FLAGS: usize = 0x48;
const COUNTRY_OPERAND: usize = 0x4c;
const PUPPET_AUXILIARY: usize = 0x50;
const SELECTED_SHIP: usize = 0x48;
const SHIP_RATIO: usize = 0x50;
const SHIP_REFERENCE: usize = 8;
const PARTICIPANTS: [(usize, Rva); 4] = [
    (0xf0, WINNER),
    (0x120, LIBERATED),
    (0x138, SUBJECT),
    (0x150, FORCED_GOVERNMENT),
];
const COUNTRY: usize = 0x08;
const STATES: usize = 0x18;
const STATE_ID: usize = 0x48;
const OVERLORD: usize = 0x98;
const RESULT_COUNTRY: usize = 0xa0;
const AUTOMATIC_STATES: usize = 0x188;

impl Game {
    fn conference_roster(&self, state: usize) -> Result<Vec<usize>> {
        let manager = state + CONFERENCES;
        self.check(
            manager,
            MANAGER,
            "native peace conference manager type mismatch",
        )?;
        self.pointers(manager, ROSTER)
    }

    pub(in crate::native::game) fn conference_identity(&self, pointer: usize) -> Result<u64> {
        self.check(pointer, CONFERENCE, "native peace conference type mismatch")?;
        let id = self.field(pointer, REFERENCE)?;
        if id == 0 {
            return Err("missing native peace conference identity");
        }
        Ok(id)
    }

    pub(super) fn peace_conferences(&self, state: usize) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (ordinal, pointer) in self.conference_roster(state)?.into_iter().enumerate() {
            rows.push(PeaceConferenceRow {
                id: self.conference_identity(pointer)?,
                ordinal: ordinal as u32,
                current_turn: self.field(pointer, CURRENT_TURN)?,
                finalized: self.field(pointer, FINALIZED)?,
            });
        }
        rows.sort_unstable_by_key(|row| row.id);
        if rows.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("duplicate native peace conference identity");
        }
        Ok(TableRows::PeaceConferences(rows))
    }

    pub(super) fn peace_bids(&self, state: usize, hour: i32) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (sequence, conference) in self.conference_roster(state)?.into_iter().enumerate() {
            rows.push(self.peace_record(conference, sequence as u64, Some(hour), false)?);
        }
        Ok(TableRows::PeaceBids(rows))
    }

    pub(in crate::native) fn peace_settlement(
        &self,
        conference: usize,
        sequence: u64,
        hour: Option<i32>,
    ) -> Result<PeaceSettlementRow> {
        self.peace_record(conference, sequence, hour, true)
    }

    fn peace_record(
        &self,
        conference: usize,
        sequence: u64,
        hour: Option<i32>,
        settled: bool,
    ) -> Result<PeaceSettlementRow> {
        let mut row = PeaceSettlementRow {
            sequence,
            hour,
            conference: Some(self.conference_identity(conference)?),
            ..Default::default()
        };
        let finalized = self.field::<u8>(conference, FINALIZED)?;
        if finalized > 1 || settled && finalized == 0 {
            return Err("native peace conference finalization mismatch");
        }
        row.winners = words(self, self.array(conference, WINNERS, 4)?)?;
        row.losers = words(self, self.array(conference, LOSERS, 4)?)?;
        if !settled && finalized == 1 {
            return Ok(row);
        }
        let sentinel = conference + HISTORY_HEADER;
        let header: [u8; 40] = self.field(sentinel, 0)?;
        ordered::walk::<{ TURNS + 16 }, _>(self, sentinel, &header, |_, _, node| {
            let country = node.field::<u32>(HISTORY_COUNTRY)?;
            let turns = engine_native_memory::cpdx_array::Array::from_header(node.field(TURNS)?, 8)
                .ok_or("invalid native peace turn history")?;
            for (turn, pointer) in self.read_slots(turns)?.into_iter().enumerate() {
                self.check(
                    pointer,
                    BIDDING_TURN,
                    "native peace bidding turn type mismatch",
                )?;
                if self.field::<u32>(pointer, TURN_COUNTRY)? != country {
                    return Err("native peace bidding turn country mismatch");
                }
                for (ordinal, action) in self.pointers(pointer, ACTIONS)?.into_iter().enumerate() {
                    if let Some(action) =
                        self.peace_action(action, country, turn as u32, ordinal as u32, settled)?
                    {
                        row.actions.push(action);
                    }
                }
            }
            Ok(())
        })?;
        if settled {
            self.peace_transfers(conference, &mut row)?;
        }
        if hour.is_none() {
            row.failure = Some(b"peace finalizer hour unreadable".to_vec());
        }
        Ok(row)
    }

    fn peace_action(
        &self,
        pointer: usize,
        country: u32,
        turn: u32,
        ordinal: u32,
        settled: bool,
    ) -> Result<Option<SettledPeaceAction>> {
        let body = Block::<{ COST + 4 }>::read(self, pointer)?;
        let class = self
            .image
            .which(body.pointer(0)?)
            .ok_or("unverified native peace action")?;
        let form = match class {
            TAKE_STATE => 0,
            LIBERATE => 1,
            PUPPET => 2,
            GOVERNMENT => 3,
            TAKE_NAVY => 4,
            _ => return Err("unsupported native peace action type"),
        };
        let status = body.field(STATUS)?;
        if settled && matches!(status, 3 | 4) {
            return Ok(None);
        }
        let mut action = SettledPeaceAction {
            country,
            turn,
            ordinal,
            status,
            form,
            token: body.field(TOKEN)?,
            cached_name: Some(body.text(self, pointer, CACHED_NAME)?),
            taker: body.field(TAKER)?,
            giver: body.field(GIVER)?,
            negotiator: body.field(NEGOTIATOR)?,
            cost: body.field(COST)?,
            ..Default::default()
        };
        if class == TAKE_NAVY {
            let label: [u8; 22] =
                self.field(self.site(engine_sites::linux::PEACE_TAKE_NAVY_LABEL)?, 0)?;
            let end = label
                .iter()
                .position(|&value| value == 0)
                .ok_or("native peace navy label unterminated")?;
            action.name_key = Some(label[..end].to_vec());
            let ship = self.pointer(pointer, SELECTED_SHIP)?;
            action.ship = Some(if ship == 0 {
                0
            } else {
                self.check(ship, SHIP, "native peace ship type mismatch")?;
                let reference = self.field(ship, SHIP_REFERENCE)?;
                if reference == 0 {
                    return Err("missing native peace ship identity");
                }
                reference
            });
            action.ratio = Some(self.field(pointer, SHIP_RATIO)?);
        } else {
            action.state = Some(self.field(pointer, STATE_OPERAND)?);
            action.flags = Some(self.field(pointer, FLAGS)?);
            if class != TAKE_STATE {
                action.country_operand = Some(self.field(pointer, COUNTRY_OPERAND)?);
            }
            if class == PUPPET {
                action.puppet_auxiliary = Some(self.field(pointer, PUPPET_AUXILIARY)?);
            }
        }
        Ok(Some(action))
    }

    fn peace_transfers(&self, conference: usize, row: &mut PeaceSettlementRow) -> Result<()> {
        for (offset, class) in PARTICIPANTS {
            for participant in self.pointers(conference, offset)? {
                self.check(participant, class, "native peace participant type mismatch")?;
                let result = matches!(class, SUBJECT | FORCED_GOVERNMENT);
                let taker =
                    self.field(participant, if result { RESULT_COUNTRY } else { COUNTRY })?;
                if class == SUBJECT {
                    row.subjects.push(SettledPeaceSubject {
                        overlord: self.field(participant, OVERLORD)?,
                        subject: taker,
                    });
                }
                for state in self.pointers(participant, STATES)? {
                    self.check(state, STATE, "native peace transfer state type mismatch")?;
                    row.transfers.push(SettledPeaceTransfer {
                        state: self.field(state, STATE_ID)?,
                        taker,
                        automatic: false,
                    });
                }
                if class == WINNER {
                    let states = words(self, self.array(participant, AUTOMATIC_STATES, 4)?)?;
                    for state in states {
                        row.transfers.push(SettledPeaceTransfer {
                            state: state as i32,
                            taker,
                            automatic: true,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}
