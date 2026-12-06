use widget_core::model::Cell;
use widget_core::{Text, TextValue};

use crate::descriptor::{CellKind, ColumnSpec};
use crate::names::Names;
use crate::rows::reason;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Land,
    Armor,
    Air,
    CapitalShips,
    ScreenShips,
    OtherShips,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Factory {
    Military,
    Dockyards,
}

pub const NONE: &str = "The equipment type has no production category";

impl Category {
    pub const ORDER: [Category; 6] = [Self::Land, Self::Armor, Self::Air, Self::CapitalShips, Self::ScreenShips, Self::OtherShips];

    pub const fn token(self) -> &'static str {
        match self {
            Self::Land => "interface_category_land",
            Self::Armor => "interface_category_armor",
            Self::Air => "interface_category_air",
            Self::CapitalShips => "interface_category_capital_ships",
            Self::ScreenShips => "interface_category_screen_ships",
            Self::OtherShips => "interface_category_other_ships",
        }
    }

    pub const fn name_key(self) -> &'static str {
        match self {
            Self::Land => "PRODUCTION_EQUIPMENT_FILTER",
            Self::Armor => "PRODUCTION_ARMOR_FILTER",
            Self::Air => "PRODUCTION_AIR_FILTER",
            Self::CapitalShips => "PRODUCTION_CAPITAL_SHIPS_FILTER",
            Self::ScreenShips => "PRODUCTION_SCREEN_SHIPS_FILTER",
            Self::OtherShips => "PRODUCTION_OTHER_SHIPS_FILTER",
        }
    }

    pub const fn sprite(self) -> &'static str {
        match self {
            Self::Land => "GFX_inf_art_checkbox",
            Self::Armor => "GFX_armour_checkbox",
            Self::Air => "GFX_air_checkbox",
            Self::CapitalShips => "GFX_capital_ships_checkbox",
            Self::ScreenShips => "GFX_screen_ships_checkbox",
            Self::OtherShips => "GFX_other_ships_checkbox",
        }
    }

    pub const fn factory(self) -> Factory {
        match self {
            Self::Land | Self::Armor | Self::Air => Factory::Military,
            Self::CapitalShips | Self::ScreenShips | Self::OtherShips => Factory::Dockyards,
        }
    }

    pub fn of_token(token: &str) -> Result<Self, String> {
        Self::ORDER
            .into_iter()
            .find(|category| category.token().eq_ignore_ascii_case(token))
            .ok_or_else(|| format!("The equipment type's production category {token} is not one of the six the production screen groups equipment by"))
    }

    pub fn of_type(token: Option<&str>, capital: bool) -> Result<Option<Self>, String> {
        if capital {
            return Ok(Some(Self::CapitalShips));
        }
        token.map(Self::of_token).transpose()
    }
}

impl Factory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Military => "Military Factories",
            Self::Dockyards => "Dockyards",
        }
    }
}

pub const FACTORY: ColumnSpec = ColumnSpec::new("factory", CellKind::Text, "The factories that build the design's production category: Military Factories or Dockyards, app labels for the game's two kinds of production line").label("Factories");
pub const CATEGORY: ColumnSpec = ColumnSpec::new("category", CellKind::Text, "The production screen's category of the design, named by the game's filter heading in the recording's localisation; a capital-ship design is a capital ship whatever its type").label("Category");
pub const CATEGORY_ART: ColumnSpec = ColumnSpec::new("category-art", CellKind::Art, "The production screen's checkbox icon for the category, drawn from the installed game");
pub const CATEGORY_KEY: ColumnSpec = ColumnSpec::new("category-key", CellKind::Text, "The game's interface_category token of the category, for grouping in any language; the six follow the game's order");

pub const COLUMNS: [ColumnSpec; 4] = [FACTORY, CATEGORY, CATEGORY_ART, CATEGORY_KEY];
pub const TEXT_KEYS: [&str; 3] = [FACTORY.key, CATEGORY.key, CATEGORY_KEY.key];

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

pub fn cells(names: &Names, category: &Result<Option<Category>, String>) -> [Cell; 4] {
    match category {
        Ok(Some(category)) => [
            Cell::Text(known(category.factory().label())),
            Cell::Text(names.text(category.name_key())),
            Cell::Art(crate::art::sprite(category.sprite(), "Category")),
            Cell::Text(known(category.token())),
        ],
        Ok(None) => std::array::from_fn(|column| if column == 2 { Cell::Empty } else { Cell::Text(TextValue::NotApplicable(reason(NONE))) }),
        Err(why) => std::array::from_fn(|column| if column == 2 { Cell::Empty } else { Cell::Text(TextValue::NotRecorded(reason(why))) }),
    }
}
