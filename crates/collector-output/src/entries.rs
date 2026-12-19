pub mod line_output {
    pub use crate::table_capture::Drained;
    use replay_data::rows::{ConversionSource, OutputPurpose};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Entry {
        pub kind: OutputKind,
        pub line: u64,
        pub country: u32,
        pub variant: u64,
        pub mio: u64,
        pub units: i32,
        pub credit: i32,
        pub spending: Option<(i64, i64)>,
        pub exact: bool,
        pub purpose: OutputPurpose,
        pub conversion: Option<(ConversionSource, u64)>,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum OutputKind {
        #[default]
        Equipment,
        Spending(engine_production::line_output_sites::RocketFailure),
        Delivery {
            units_known: bool,
        },
        UnknownDelivery,
    }

    impl Entry {
        pub fn rocket_event(&self) -> crate::rocket_output::Entry {
            use crate::rocket_output::Entry as Rocket;
            match self.kind {
                OutputKind::Equipment => Rocket::Equipment,
                OutputKind::Spending(mut failure) => {
                    if failure == engine_production::line_output_sites::RocketFailure::None
                        && self.spending.is_none()
                    {
                        failure = engine_production::line_output_sites::RocketFailure::Amount;
                    }
                    let (spent_raw, instant_raw) = self.spending.unwrap_or_default();
                    Rocket::Spending(engine_production::line_output_sites::RocketTick {
                        country: self.country,
                        variant: self.variant,
                        spent_raw,
                        instant_raw,
                        failure,
                    })
                }
                OutputKind::Delivery { units_known } => Rocket::Delivery {
                    country: self.country,
                    variant: self.variant,
                    units: units_known.then_some(self.units),
                    coherent: self.exact,
                },
                OutputKind::UnknownDelivery => Rocket::Delivery {
                    country: 0,
                    variant: 0,
                    units: None,
                    coherent: false,
                },
            }
        }
    }
}

pub mod construction_ic {
    pub use crate::table_capture::Drained;
    use engine_production::construction_ic_sites::{
        AdvanceLevels, Identity, Operands, RAILWAY_INSTANT_AMOUNT,
    };

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Entry {
        pub line: u64,
        pub identity: Option<Identity>,
        pub carry: bool,
        pub amount: i64,
        pub bank: i64,
        pub railway: bool,
        pub repair: bool,
        pub instant: bool,
        pub partner: Option<u64>,
        pub completion: Option<replay_data::rows::ConstructionCompletion>,
        pub linked_completion: bool,
        pub count_reset: Option<i32>,
        pub levels: Option<Levels>,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Levels {
        pub built: u32,
        pub repaired: u32,
        pub unknown: bool,
    }

    pub fn spending(
        operands: Operands,
        railway: bool,
        amount: i64,
        carry: bool,
        cheat: bool,
    ) -> Result<Entry, &'static str> {
        let amount = if railway { amount } else { operands.speed };
        if railway && cheat && amount != RAILWAY_INSTANT_AMOUNT {
            return Err("construction output railway instant amount unsupported");
        }
        let unwithdrawn = cheat && !railway && operands.repair;
        let instant = cheat && !unwithdrawn;
        if (railway && amount < 0)
            || operands.bank < 0
            || (!carry && !instant && amount >= 0 && operands.bank > amount)
        {
            return Err("construction output amount or CIC bank draw unsupported");
        }
        let amount = if instant && !railway {
            amount.max(operands.cost)
        } else if unwithdrawn {
            amount.wrapping_sub(operands.bank)
        } else {
            amount
        };
        Ok(Entry {
            line: operands.line,
            identity: operands.identity,
            amount,
            bank: if carry || instant || unwithdrawn {
                0
            } else {
                operands.bank
            },
            railway,
            repair: operands.repair,
            instant,
            partner: operands.partner,
            carry,
            ..Entry::default()
        })
    }

    pub fn advanced(before: AdvanceLevels, after: AdvanceLevels) -> Option<Levels> {
        let built = i32::from(after.level) - i32::from(before.level);
        let repaired = i32::from(after.healthy_level) - i32::from(before.healthy_level);
        if after.line != before.line || built < 0 {
            return None;
        }
        if before.repair_levels > 0 {
            return (built == 0 && repaired >= 0).then_some(Levels {
                repaired: repaired as u32,
                ..Levels::default()
            });
        }
        Some(Levels {
            built: built as u32,
            ..Levels::default()
        })
    }

    pub fn linked_levels(levels: Levels, amount: Option<i32>) -> Option<Levels> {
        if levels == Levels::default() {
            return None;
        }
        let Some(amount) = amount.filter(|_| !levels.unknown) else {
            return Some(Levels {
                unknown: true,
                ..Levels::default()
            });
        };
        let built = levels.built.min(u32::try_from(amount).unwrap_or(0));
        (built != 0).then_some(Levels {
            built,
            ..Levels::default()
        })
    }
}
