use crate::{
    frame::{DecodedFrame, TableView},
    rows::{CountryEquipmentModuleRow, TableId, tables},
    scope::{CaptureMode, NOT_IN_SESSION},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockedModules<'a> {
    Recorded(&'a CountryEquipmentModuleRow),
    NotRecorded(Missing<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing<'a> {
    MadeBefore,
    OutsideCapture(CaptureMode),
    Unread(&'a str),
    NoCountry,
}

impl DecodedFrame {
    pub fn unlocked_modules(&self, country: u32) -> UnlockedModules<'_> {
        let missing = match &*self.tables[TableId::CountryEquipmentModules.index()] {
            TableView::Complete(rows) => {
                let Some(rows) = rows.rows::<tables::CountryEquipmentModules>() else {
                    return UnlockedModules::NotRecorded(Missing::Unread("the unlocked equipment module view holds another table's rows"));
                };
                return match rows.binary_search_by_key(&country, |row| row.country) {
                    Ok(index) => UnlockedModules::Recorded(&rows[index]),
                    Err(_) => UnlockedModules::NotRecorded(Missing::NoCountry),
                };
            }
            TableView::Truncated { .. } => Missing::Unread("the unlocked equipment modules were read only in part"),
            TableView::Unavailable { reason } if reason.ends_with(NOT_IN_SESSION) => Missing::MadeBefore,
            TableView::Unavailable { reason } => Missing::Unread(reason),
            TableView::NotRecorded { mode } => Missing::OutsideCapture(*mode),
        };
        UnlockedModules::NotRecorded(missing)
    }
}
