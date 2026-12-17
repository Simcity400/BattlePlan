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
