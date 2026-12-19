use super::{Image, Memory, Outcome, Rva, Token, at, creference_registry, read, walk_image, word};
use engine_native_memory::walk::Buffer;
use engine_sites::linux::Located;

const WIN_EVENT: usize = 0x4f8;
const LOSE_EVENT: usize = 0x518;
const EFFECT: Rva = Rva(0x437c120);
const ADD_POLITICAL_POWER_EFFECT: Rva = Rva(0x437ffd8);
const ADD_ARMY_EXPERIENCE_EFFECT: Rva = Rva(0x438d2e8);
const ADD_STABILITY_EFFECT: Rva = Rva(0x438bcd0);
const ADD_WAR_SUPPORT_EFFECT: Rva = Rva(0x438bf40);
const ADD_STATE_CLAIM_EFFECT: Rva = Rva(0x4384ed8);
const TRANSFER_STATE_EFFECT: Rva = Rva(0x43849d0);
const START_BORDER_WAR_EFFECT: Rva = Rva(0x437e798);
const DECLARE_WAR_EFFECT: Rva = Rva(0x43807f8);
const ANNEX_COUNTRY_EFFECT: Rva = Rva(0x43891b0);
const ADD_TO_FACTION_EFFECT: Rva = Rva(0x4361018);
const ADD_MASTERY_EFFECT: Rva = Rva(0x4377210);
const ADD_DOCTRINE_COST_REDUCTION: Rva = Rva(0x439fbf0);
const ADD_TIMED_IDEA_EFFECT: Rva = Rva(0x4383d40);
const COUNTRY_EVENT_EFFECT: Rva = Rva(0x43884c8);
const DELETE_TEMPLATE_AND_ITS_UNITS: Rva = Rva(0x437ee98);
const CLEAR_VARIABLE_EFFECT: Rva = Rva(0x43919d0);
const SET_COUNTRY_FLAG_EFFECT: Rva = Rva(0x4388108);
const CLEAR_COUNTRY_FLAG_EFFECT: Rva = Rva(0x4388388);
const CLEAR_STATE_FLAG_EFFECT: Rva = Rva(0x439c6a0);
const SAVE_EVENT_TARGET_AS_EFFECT: Rva = Rva(0x438d6d0);
const CONTEXT_EFFECT: Rva = Rva(0x437c308);
const EVERY_STATE_EFFECT: Rva = Rva(0x4389f48);
const HIDDEN_EFFECT: Rva = Rva(0x437d350);
const EFFECT_TOOLTIP_EFFECT: Rva = Rva(0x437d488);
const CUSTOM_EFFECT_TOOLTIP_EFFECT: Rva = Rva(0x437d708);

impl Image for &Located {
    const COMBATS: [Rva; 3] = [Rva(0x4427a58), Rva(0x4422308), Rva(0x4424fe0)];
    const BODY: Rva = Rva(0x44250e8);
    const SIDE: Rva = Rva(0x4425150);
    const IS_ATTACKER: usize = engine_native::cland_combatant::LINUX_IS_ATTACKER;
    const RESULTS: [usize; 2] = [WIN_EVENT, LOSE_EVENT];
    const NAMESPACES: Rva = Rva(0x454eb98);
    const EVENT: Rva = Rva(0x446ee00);
    const OPERATIVE: usize = 0x40d;
    const OPTIONS: usize = 0x360;
    const OPTION: Rva = Rva(0x446ef90);
    const OPTION_EFFECT: usize = 0x118;
    const REMOVE: Rva = Rva(0x4381af0);
    const CONDITIONAL: Rva = Rva(0x437cce0);
    const EFFECTS: &'static [Rva] = &[
        EFFECT,
        Self::CONDITIONAL,
        Self::REMOVE,
        ADD_POLITICAL_POWER_EFFECT,
        ADD_ARMY_EXPERIENCE_EFFECT,
        ADD_STABILITY_EFFECT,
        ADD_WAR_SUPPORT_EFFECT,
        ADD_STATE_CLAIM_EFFECT,
        TRANSFER_STATE_EFFECT,
        START_BORDER_WAR_EFFECT,
        DECLARE_WAR_EFFECT,
        ANNEX_COUNTRY_EFFECT,
        ADD_TO_FACTION_EFFECT,
        ADD_MASTERY_EFFECT,
        ADD_DOCTRINE_COST_REDUCTION,
        ADD_TIMED_IDEA_EFFECT,
        COUNTRY_EVENT_EFFECT,
        DELETE_TEMPLATE_AND_ITS_UNITS,
        CLEAR_VARIABLE_EFFECT,
        SET_COUNTRY_FLAG_EFFECT,
        CLEAR_COUNTRY_FLAG_EFFECT,
        CLEAR_STATE_FLAG_EFFECT,
        SAVE_EVENT_TARGET_AS_EFFECT,
        CONTEXT_EFFECT,
        EVERY_STATE_EFFECT,
        HIDDEN_EFFECT,
        EFFECT_TOOLTIP_EFFECT,
        CUSTOM_EFFECT_TOOLTIP_EFFECT,
    ];

    fn at(self, key: Rva) -> Option<usize> {
        Located::at(self, key)
    }

    fn valid(self, pointer: usize) -> bool {
        self.which(pointer).is_some()
    }

    fn class(self, address: usize, keys: &[Rva]) -> Result<Option<Rva>, &'static str> {
        Ok(self.which(address).filter(|key| keys.contains(key)))
    }

    fn resolve(self, memory: &impl Memory, handle: u64) -> Result<Option<usize>, &'static str> {
        creference_registry::resolve_linux(memory, self, handle)
    }

    fn text(self, memory: &impl Memory, object: usize) -> Result<Token, &'static str> {
        let header = read::<[u8; 32]>(memory, object).ok_or("border demand string unreadable")?;
        let address = word(&header[..8]) as usize;
        let len = word(&header[8..16]) as usize;
        let capacity = if address == at(object, 16)? {
            15
        } else {
            word(&header[16..24]) as usize
        };
        if address == 0 || len > capacity || read::<u8>(memory, at(address, len)?) != Some(0) {
            return Err("border demand string invalid");
        }
        Ok(Token { address, len })
    }
}

pub fn walk_linux(
    memory: &impl Memory,
    image: &Located,
    game_state: usize,
) -> Result<Vec<Token>, &'static str> {
    let mut tokens = Vec::new();
    let walk = walk_image(
        memory,
        image,
        game_state,
        Buffer::Growing(&mut tokens),
        Buffer::Growing(&mut Vec::new()),
        Buffer::Growing(&mut Vec::new()),
    );
    match walk.outcome {
        Outcome::Rows { len } => {
            tokens.truncate(len);
            Ok(tokens)
        }
        Outcome::Unavailable { reason } => Err(reason),
        Outcome::Truncated { .. } => Err("border demand truncated"),
    }
}
