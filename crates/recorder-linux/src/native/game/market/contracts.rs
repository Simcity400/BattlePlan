use super::{
    Array, Block, CLIENT, CLIENT_TYPE, CONTRACT, Country, Game, Result, Rva, TableRows, ledger,
};
use engine_production::{cpurchase_contract as contract, market_contract_manager as manager};
use replay_data::rows::{
    MarketContractRuntime, MarketContractTermsRow, MarketVariable, PurchaseContractRow,
};

pub(super) const REQUEST: Rva = Rva(0x4499208);
pub(super) const PENDING: usize = 0x60;
const DRAFT_PRICE_SENTINEL: usize = 0xb8;
const CONVOYS_ASSIGNED: usize = 0x130;
const CONVOYS_TOTAL: usize = 0x134;
const ROUTE_REQUEST: usize = 0x180;
const ROUTE_POOL: usize = 0x188;
const ROUTE_LENGTH: usize = 0x1c8;
const ROUTE_TYPE: usize = 0x1cc;
const EFFICIENCY: usize = 0x1d8;
const ROUTE_LOSSES: usize = 0x1e0;
const DAYS: usize = 0x1e8;
const FACTORY_PROGRESS: usize = 0x1f8;
pub(super) const EQUIPMENT_PROGRESS: usize = 0x200;
const COLLECTED: usize = 0x208;
const META_CIC: usize = 0x228;
const META_CONVOYS: usize = 0x230;
const META_EFFICIENCY: usize = 0x238;
const HISTORY_FACTORY: usize = 0x248;
const HISTORY_EQUIPMENT: usize = 0x250;
const HISTORY_COLLECTED: usize = 0x258;
pub(super) const COMPLETED: usize = 0x274;
const PERIOD_DAYS: usize = 0x280;
const VARIABLES: usize = 0x2c8;

pub(super) struct Contract {
    id: u64,
    address: usize,
    seller: u32,
    buyer: u32,
}

impl Game {
    pub(super) fn market_contracts(
        &self,
        manager: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<Vec<Contract>> {
        let mut contracts = Vec::new();
        for address in self.pointers(manager, manager::OWNED_CONTRACTS)? {
            let id = self.reference(address, CONTRACT, contract::TYPE)?;
            let seller = self.field(address, contract::SELLER)?;
            let buyer = self.field(address, contract::BUYER)?;
            self.check(
                address + CLIENT,
                CLIENT_TYPE,
                "native market convoy client type mismatch",
            )?;
            for (country, offset) in [
                (seller, manager::CONTRACT_TABLE_A),
                (buyer, manager::CONTRACT_TABLE_B),
            ] {
                let slot = self.market_slot(links, country)?;
                if !countries.iter().any(|c| c.canonical_slot == slot) {
                    return Err("native contract party missing from country roster");
                }
                let list = self
                    .array(manager, offset, manager::COUNTRY_VECTOR_STRIDE)?
                    .element(slot, manager::COUNTRY_VECTOR_STRIDE)
                    .ok_or("native contract party outside market index")?;
                if self
                    .pointers(list, 0)?
                    .iter()
                    .filter(|&&p| p == address)
                    .count()
                    != 1
                {
                    return Err("native contract directional membership missing or duplicated");
                }
            }
            contracts.push(Contract {
                id,
                address,
                seller,
                buyer,
            });
        }
        contracts.sort_unstable_by_key(|row| row.id);
        if contracts.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("duplicate native market contract");
        }
        Ok(contracts)
    }

    pub(super) fn purchase_contracts(&self, contracts: &[Contract]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(contracts.len());
        for contract in contracts {
            let body = Block::<{ COMPLETED + 4 }>::read(self, contract.address)?;
            rows.push(PurchaseContractRow {
                id: contract.id,
                seller: contract.seller,
                buyer: contract.buyer,
                speed: body.field(contract::SPEED)?,
                convoys_assigned: body.field(CONVOYS_ASSIGNED)?,
                convoys_total: body.field(CONVOYS_TOTAL)?,
                route_efficiency_sum_raw: body.field(EFFICIENCY)?,
                route_days: body.field(DAYS)?,
                factory_cic_progress_raw: body.field(FACTORY_PROGRESS)?,
                equipment_transfer_progress_raw: body.field(EQUIPMENT_PROGRESS)?,
                collected_raw: body.field(COLLECTED)?,
                completed_deliveries: body.field(COMPLETED)?,
            });
        }
        Ok(TableRows::PurchaseContracts(rows))
    }

    pub(super) fn market_terms(
        &self,
        manager: usize,
        countries: &[Country],
        contracts: &[Contract],
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        let pending = self.array(manager, PENDING, manager::COUNTRY_VECTOR_STRIDE)?;
        for country in countries {
            if country.canonical_slot >= pending.count {
                continue;
            }
            let list = pending
                .element(country.canonical_slot, manager::COUNTRY_VECTOR_STRIDE)
                .ok_or("native pending market requests outside index")?;
            for pointer in self.pointers(list, 0)? {
                self.check(pointer, REQUEST, "native purchase request type mismatch")?;
                let id = self.field(pointer, contract::ID_TYPE)?;
                rows.push(self.market_draft(pointer, id)?);
            }
        }
        for contract in contracts {
            let address = contract.address;
            let mut row = self.market_draft(address, contract.id)?;
            if row.country != contract.seller || row.buyer != contract.buyer {
                return Err("native market contract parties changed");
            }
            let store = self.variables(address + VARIABLES)?;
            let mut variables: Vec<_> = store
                .entries
                .into_iter()
                .map(|entry| MarketVariable {
                    name: entry.name,
                    amount_raw: entry.value_raw,
                })
                .collect();
            variables.sort_unstable_by(|left, right| left.name.cmp(&right.name));
            row.kind = 1;
            row.variables = variables.into();
            row.variable_state =
                self.field(address + VARIABLES, engine_native::cvariables::SEED)?;
            row.runtime = self.market_runtime(address)?;
            rows.push(row);
        }
        rows.sort_unstable_by_key(|row| (row.country, row.id, row.kind));
        Ok(TableRows::MarketContractTerms(rows))
    }

    fn market_draft(&self, pointer: usize, id: u64) -> Result<MarketContractTermsRow> {
        let draft = pointer + ledger::DRAFT;
        Ok(MarketContractTermsRow {
            id,
            country: self.field(pointer, contract::SELLER)?,
            buyer: self.field(pointer, contract::BUYER)?,
            speed: self.field(pointer, contract::SPEED)?,
            equipment: self.market_pool(draft + ledger::DRAFT_EQUIPMENT)?,
            prices: self.market_pool(draft)?,
            price_levels: self.market_prices(draft + DRAFT_PRICE_SENTINEL)?,
            subsidies: self.market_subsidies(draft + ledger::DRAFT_SUBSIDIES)?,
            ..Default::default()
        })
    }

    fn market_runtime(&self, pointer: usize) -> Result<MarketContractRuntime> {
        let body = Block::<{ PERIOD_DAYS + 4 }>::read(self, pointer)?;
        Ok(MarketContractRuntime {
            route_equipment: self.market_pool(pointer + ROUTE_POOL)?,
            route_length: body.field(ROUTE_LENGTH)?,
            route_type: body.field(ROUTE_TYPE)?,
            route_request: body.field(ROUTE_REQUEST)?,
            route_sunk_convoys_raw: body.field(ROUTE_LOSSES)?,
            period_days: body.field(PERIOD_DAYS)?,
            meta_cic_raw: body.field(META_CIC)?,
            meta_convoys_raw: body.field(META_CONVOYS)?,
            meta_efficiency_raw: body.field(META_EFFICIENCY)?,
            history_factory_raw: body.field(HISTORY_FACTORY)?,
            history_equipment_raw: body.field(HISTORY_EQUIPMENT)?,
            history_collected_raw: body.field(HISTORY_COLLECTED)?,
        })
    }
}
