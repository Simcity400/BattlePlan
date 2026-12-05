pub const DECIMALS: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Balance {
    pub supply: i128,
    pub demand: i128,
    pub net: i128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceRow {
    pub produced: i64,
    pub adjustment: i64,
    pub imported: i64,
    pub used: i64,
    pub special_total: i64,
    pub production_demand: i64,
    pub to_export: i64,
}

pub fn balance(row: ResourceRow) -> Balance {
    let (adjustment, after_projects) = (i128::from(row.adjustment), i128::from(row.special_total));
    let production = -i128::from(row.production_demand);
    Balance {
        supply: i128::from(row.produced) + adjustment.max(0) + i128::from(row.imported),
        demand: i128::from(row.used) - after_projects + production + (-adjustment).max(0) + i128::from(row.to_export),
        net: after_projects - production,
    }
}

pub fn balance_order(net: Option<i128>, position: usize) -> (u8, i128, usize) {
    match net {
        Some(n) if n < 0 => (0, n, position),
        Some(n) if n > 0 => (1, -n, position),
        Some(_) => (2, 0, position),
        None => (3, 0, position),
    }
}

pub fn name_key(token: &str) -> String {
    let end = token.find('\0').unwrap_or(token.len());
    let (cased, kept) = token.split_at(end);
    format!("PRODUCTION_MATERIALS_{}{kept}", cased.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::{Balance, DECIMALS, ResourceRow, balance, balance_order, name_key};

    #[test]
    fn a_resource_is_named_by_the_interface_key_of_its_token_in_capitals() {
        assert_eq!(name_key("zz_ore"), "PRODUCTION_MATERIALS_ZZ_ORE");
        assert_eq!(name_key("Mixed9"), "PRODUCTION_MATERIALS_MIXED9");
        assert_eq!(name_key("é_x"), "PRODUCTION_MATERIALS_é_X", "only ASCII letters change case, as the game's C runtime does");
        assert_eq!(name_key("ab\0cd"), "PRODUCTION_MATERIALS_AB\0cd", "the game stops changing case at a NUL");
    }

    #[test]
    fn resource_balance_computes_supply_demand_net_and_orders_shortages_before_surpluses() {
        assert_eq!(DECIMALS, 5);
        let surplus = balance(ResourceRow {
            produced: 1_000_000,
            adjustment: 200_000,
            imported: 300_000,
            used: 900_000,
            special_total: 800_000,
            production_demand: -500_000,
            to_export: 600_000,
        });
        assert_eq!(surplus, Balance { supply: 1_500_000, demand: 1_200_000, net: 300_000 });

        let shortage = balance(ResourceRow {
            produced: 400_000,
            adjustment: -100_000,
            imported: 0,
            used: 300_000,
            special_total: 200_000,
            production_demand: -600_000,
            to_export: 0,
        });
        assert_eq!(shortage, Balance { supply: 400_000, demand: 800_000, net: -400_000 });

        let mut rows = vec![
            (Some(200_i128), 0usize),
            (None, 1),
            (Some(0), 2),
            (Some(-100), 3),
            (Some(-500), 4),
            (Some(600), 5),
            (Some(600), 0),
        ];
        rows.sort_by_key(|&(net, pos)| balance_order(net, pos));
        assert_eq!(rows, vec![
            (Some(-500), 4),
            (Some(-100), 3),
            (Some(600), 0),
            (Some(600), 5),
            (Some(200), 0),
            (Some(0), 2),
            (None, 1),
        ]);
    }
}
