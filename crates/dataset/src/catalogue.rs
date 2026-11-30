use crate::descriptor::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape};
use crate::register;

pub const PART: &str = "part:";

pub static ARMY: Descriptor = Descriptor {
    name: "land.army",
    version: 1,
    title: "Army size by country",
    shape: Shape::Table,
    key: "The country's tag; one row for every country the recording holds army totals for at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        ColumnSpec::new("battalions", CellKind::Value, "Battalions counted for the country").label("Battalions").unit("battalions"),
        ColumnSpec::new(PART, CellKind::Value, "Battalions of one unit group, labelled with the recorded content's group name, in its content order").unit("battalions").family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec {
        name: "count",
        choices: &["owner", "host"],
        default: "owner",
        meaning: "Whether expeditionary battalions count for the country that owns them or the one hosting them",
    }],
    missing: "A battalion count the recording does not hold is not recorded, never zero; a unit group without a recorded split is not recorded for that row",
};

register!(ARMY);

pub const FACTORY_GROUPS: [&str; 3] = ["military", "naval", "civilian"];
pub const FACTORY_MODES: [&str; 3] = ["built", "available", "top-bar"];

macro_rules! factory_columns {
    ($($group:literal: $label:literal),*) => {
        &[
            NAME,
            PAINT,
            ART,
            $(
                ColumnSpec::new(concat!($group, ".built"), CellKind::Value, "Factories of the group built, damaged ones included").label($label).unit("factories"),
                ColumnSpec::new(concat!($group, ".available"), CellKind::Value, "Factories of the group left after damage, factories given away and, for civilian, consumer goods, trade, projects, licences and contracts").label($label).unit("factories"),
                ColumnSpec::new(concat!($group, ".top-bar"), CellKind::Value, "The top bar's count for the group: built less damaged and given away").label($label).unit("factories"),
                ColumnSpec::new(concat!($group, ".damaged"), CellKind::Value, "Factories of the group damaged").label($label).unit("factories"),
            )*
            ColumnSpec::new("all.built", CellKind::Value, "Factories of every group built").label("Factories").unit("factories"),
            ColumnSpec::new("all.available", CellKind::Value, "Factories of every group available").label("Factories").unit("factories"),
            ColumnSpec::new("all.top-bar", CellKind::Value, "The top bar's count summed over the groups").label("Factories").unit("factories"),
        ]
    };
}

pub static FACTORIES: Descriptor = Descriptor {
    name: "world.factories",
    version: 1,
    title: "Factories by country",
    shape: Shape::Table,
    key: "The country's tag; one row for every country the recording holds factory counts for at the hour",
    columns: factory_columns!("military": "Military", "naval": "Naval", "civilian": "Civilian"),
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a total over groups is not recorded when any group is not",
};

register!(FACTORIES);
