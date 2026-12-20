mod contracts;
pub(in crate::native) mod events;
mod leases;

use super::{
    Block, Country, Game, Result, Snapshot,
    equipment::{EQUIPMENT_TYPE, entries},
    ordered,
};
use engine_native::{cequipment_type, cequipment_variant::pool};
use engine_native_memory::cpdx_array::Array;
use engine_production::{cequipment_market_status as status, market_ledger as ledger};
use engine_sites::Rva;
use replay_data::rows::{
    CountryMarketRow, MarketEquipment, MarketPool, MarketPriceLevel, MarketSubsidy,
    SharedMarketPool, SharedMarketPriceLevels, SharedMarketSubsidies, TableId, TableRows,
};

pub(super) const MANAGER: usize = 0x3e0;
pub(super) const STATUS: usize = 0xf90;
pub(super) const MANAGER_LINK: usize = 0x90;
pub(super) const CONTRACT: Rva = Rva(0x43a7a10);
pub(super) const CLIENT: usize = 0x110;
pub(super) const CLIENT_TYPE: Rva = Rva(0x43a7948);
pub(super) const LEND_LEASE: Rva = Rva(0x43bcb00);
pub(super) const GIVER_RESOURCES: usize = 0xa8;
pub(super) const RECEIVER: usize = 0xb0;

const COUNTRY_LINK: usize = 0x88;
const AUTOMATION: usize = 0x80;
const PRICE_SENTINEL: usize = 0x18;
const PRICE_VARIANT: usize = 0x20;
const PRICE_LEVEL: usize = 0x28;
const SUBSIDY_TOTAL: usize = 0x40;
const SUBSIDIES: usize = 0x48;
const NULL_EQUIPMENT: Rva = Rva(0x43a20c0);
const SCRIPTED_TRIGGER_TEMPLATE: Rva = Rva(0x43cad50);

impl Game {
    pub(super) fn market(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let manager = self.pointer(state, MANAGER);
        let statuses = manager.and_then(|manager| {
            countries
                .iter()
                .map(|country| {
                    let pointer = self.pointer(country.pointer, STATUS)?;
                    if manager == 0
                        || self.pointer(pointer, MANAGER_LINK)? != manager
                        || self.pointer(pointer, COUNTRY_LINK)? != country.pointer
                    {
                        return Err("native market country or manager backlink mismatch");
                    }
                    Ok((country.id, pointer))
                })
                .collect::<Result<Vec<_>>>()
        });
        let contracts = statuses
            .as_ref()
            .map_err(|&reason| reason)
            .and_then(|_| self.market_contracts(manager?, countries, links));
        snapshot.record(
            TableId::CountryMarket,
            statuses.and_then(|statuses| {
                statuses
                    .into_iter()
                    .map(|(id, status)| self.market_country(id, status))
                    .collect::<Result<Vec<_>>>()
                    .map(TableRows::CountryMarket)
            }),
        );
        snapshot.scheduled(TableId::PurchaseContracts, hour, full, || {
            self.purchase_contracts(contracts.as_ref().map_err(|&reason| reason)?)
        });
        snapshot.record(
            TableId::MarketContractTerms,
            contracts.and_then(|contracts| self.market_terms(manager?, countries, &contracts)),
        );
        self.lend_lease(countries, links, hour, full, snapshot);
        snapshot.market = Some(events::Census::read(self, state, snapshot));
    }

    fn market_country(&self, country: u32, pointer: usize) -> Result<CountryMarketRow> {
        let stockpile = self.pointer(pointer, status::STOCKPILE)?;
        Ok(CountryMarketRow {
            country,
            inventory: self.market_pool(stockpile + ledger::STOCKPILE_EQUIPMENT)?,
            prices: self.market_prices(pointer + PRICE_SENTINEL)?,
            subsidies: self.market_subsidies(pointer + SUBSIDIES)?,
            subsidy_total_raw: self.field(pointer, SUBSIDY_TOTAL)?,
            auto_send_market_access: self.field::<u8>(pointer, AUTOMATION)? != 0,
            ..Default::default()
        })
    }

    fn market_pool(&self, pointer: usize) -> Result<SharedMarketPool> {
        let mut items = Vec::new();
        self.inventory(pointer, |_, variant, amount_raw| {
            items.push(MarketEquipment {
                variant,
                amount_raw,
            })
        })?;
        let allow_zero = self.field::<u8>(pointer, pool::ALLOW_ZERO)? != 0;
        Ok(MarketPool { allow_zero, items }.into())
    }

    fn market_prices(&self, sentinel: usize) -> Result<SharedMarketPriceLevels> {
        let mut prices = Vec::new();
        let header = Block::<40>::read(self, sentinel)?;
        ordered::walk::<{ PRICE_LEVEL + 4 }, _>(self, sentinel, &header.0, |_, _, node| {
            let level = node.field(PRICE_LEVEL)?;
            if !(0..=2).contains(&level) {
                return Err("unsupported native market price level");
            }
            prices.push(MarketPriceLevel {
                variant: node.field(PRICE_VARIANT)?,
                level,
            });
            Ok(())
        })?;
        Ok(prices.into())
    }

    fn market_subsidies(&self, pointer: usize) -> Result<SharedMarketSubsidies> {
        let subsidies = self.array(pointer, 0, ledger::SUBSIDY_STRIDE)?;
        let rows = entries::<{ ledger::SUBSIDY_STRIDE }, _>(self, subsidies, |entry| {
            let definition = entry.pointer(ledger::SUBSIDY_ARCHETYPE)?;
            let class = self.pointer(definition, 0)?;
            if class != self.site(EQUIPMENT_TYPE)? && class != self.site(NULL_EQUIPMENT)? {
                return Err("native subsidy archetype type mismatch");
            }
            let kind = entry.field(ledger::SUBSIDY_KIND)?;
            let (targets, trigger) = match kind {
                0 => {
                    let targets = Array::from_header(entry.field(ledger::SUBSIDY_CONDITION)?, 4)
                        .ok_or("invalid native subsidy targets")?;
                    (
                        entries::<4, _>(self, targets, |item| item.field(0))?,
                        Vec::new(),
                    )
                }
                1 => {
                    let trigger = entry.pointer(ledger::SUBSIDY_CONDITION)?;
                    self.check(
                        trigger,
                        SCRIPTED_TRIGGER_TEMPLATE,
                        "native subsidy trigger type mismatch",
                    )?;
                    (
                        Vec::new(),
                        self.text(trigger + ledger::SUBSIDY_TRIGGER_NAME)?,
                    )
                }
                _ => return Err("unsupported native subsidy condition"),
            };
            Ok(MarketSubsidy {
                cic_raw: entry.field(ledger::SUBSIDY_CIC)?,
                archetype: self.field(definition, cequipment_type::TOKEN)?,
                kind,
                targets,
                trigger,
            })
        })?;
        Ok(rows.into())
    }

    fn market_slot(&self, links: Array, country: u32) -> Result<u32> {
        let link = links
            .element(country, 4)
            .ok_or("native market country outside registry")?;
        self.field(link, 0)
    }
}
