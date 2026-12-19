use super::game::Game;
use engine_sites::Rva;

pub(super) const PRODUCTION_STATUS: Rva = Rva(0x43b1278);
const CONSUMER_GOODS: Rva = Rva(0x449b6f0);
const SPECIAL_PROJECTS: Rva = Rva(0x449b730);
const LICENSED_PRODUCTION: Rva = Rva(0x449b770);
const TRADE: Rva = Rva(0x449b7b0);
const CONTRACT_PAYMENT: Rva = Rva(0x43b08f0);

pub(super) fn vtables(game: &Game) -> Result<[usize; 6], &'static str> {
    Ok([
        game.site(PRODUCTION_STATUS)?,
        game.site(CONSUMER_GOODS)?,
        game.site(SPECIAL_PROJECTS)?,
        game.site(LICENSED_PRODUCTION)?,
        game.site(TRADE)?,
        game.site(CONTRACT_PAYMENT)?,
    ])
}
