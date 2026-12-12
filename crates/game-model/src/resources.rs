pub const DECIMALS: u8 = 5;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub produced: i64,
    pub imported: i64,
    pub exported: i64,
    pub special_projects: i64,
    pub production: i64,
    pub net: i64,
}

impl Screen {
    pub fn inflow(&self) -> i64 {
        self.produced + self.imported
    }

    pub fn outflow(&self) -> i64 {
        -(self.exported + self.special_projects + self.production)
    }
}

pub fn whole(fixed5: i128) -> i128 {
    let (quotient, remainder) = (fixed5 / 100_000, fixed5 % 100_000);
    if remainder >= 50_000 {
        quotient + 1
    } else if remainder <= -50_000 {
        quotient - 1
    } else {
        quotient
    }
}

fn whole64(fixed5: i64) -> i64 {
    whole(i128::from(fixed5)) as i64
}

pub fn screen(row: ResourceRow, adjustment_total: i128) -> Screen {
    let adjustment = whole64(row.adjustment);
    Screen {
        produced: whole64(row.produced) + if adjustment_total > 0 { adjustment } else { 0 },
        imported: whole64(row.imported),
        exported: -whole64(row.to_export) + if adjustment_total < 0 { adjustment } else { 0 },
        special_projects: whole(i128::from(row.special_total) - i128::from(row.used)) as i64,
        production: whole64(row.production_demand),
        net: whole(i128::from(row.special_total) + i128::from(row.production_demand)) as i64,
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
    use super::{DECIMALS, ResourceRow, Screen, balance_order, name_key, screen, whole};

    #[test]
    fn a_resource_is_named_by_the_interface_key_of_its_token_in_capitals() {
        assert_eq!(name_key("zz_ore"), "PRODUCTION_MATERIALS_ZZ_ORE");
        assert_eq!(name_key("Mixed9"), "PRODUCTION_MATERIALS_MIXED9");
        assert_eq!(name_key("é_x"), "PRODUCTION_MATERIALS_é_X", "only ASCII letters change case, as the game's C runtime does");
        assert_eq!(name_key("ab\0cd"), "PRODUCTION_MATERIALS_AB\0cd", "the game stops changing case at a NUL");
    }

    #[test]
    fn whole_rounds_half_away_from_zero_as_fixed5_round_to_integer_does() {
        assert_eq!([whole(149_999), whole(150_000), whole(-149_999), whole(-150_000), whole(20_000), whole(-20_000)], [1, 2, -1, -2, 0, 0]);
    }

    #[test]
    fn resource_balance_shows_the_trade_screen_figures_each_rounded_whole_and_orders_shortages_before_surpluses() {
        assert_eq!(DECIMALS, 5);
        let tungsten = ResourceRow { produced: 53_500_000, adjustment: 0, imported: 0, used: 53_520_000, special_total: 53_520_000, production_demand: -52_820_000, to_export: 0 };
        assert_eq!(screen(tungsten, 0), Screen { produced: 535, imported: 0, exported: 0, special_projects: 0, production: -528, net: 7 }, "each figure is rounded on its own, so 528.2 shows 528 and the net of 7 stays 7");
        let row = ResourceRow { produced: 1_040_000, adjustment: 260_000, imported: 300_000, used: 900_000, special_total: 750_000, production_demand: -449_999, to_export: 600_000 };
        assert_eq!(screen(row, 1), Screen { produced: 13, imported: 3, exported: -6, special_projects: -2, production: -4, net: 3 }, "a positive adjustment total adds the resource's adjustment to Produced");
        assert_eq!(screen(row, -1), Screen { produced: 10, imported: 3, exported: -3, special_projects: -2, production: -4, net: 3 }, "a negative adjustment total adds it to Exported, whatever its own sign");
        assert_eq!(screen(row, 0), Screen { produced: 10, imported: 3, exported: -6, special_projects: -2, production: -4, net: 3 }, "a zero total shows it nowhere");
        assert_eq!((screen(row, 1).inflow(), screen(row, 1).outflow()), (16, 12));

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
