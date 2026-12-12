use viewer_layers_political::mode_fills::{Fill, Paint};
use engine_executable::executable_tables::Tables;
use replay_frame::frame::DecodedFrame;
use replay_data::rows::TableId;
use std::io;
use viewer_foundation::perspective::Choice;
use viewer_borders::{border_pass::ClassPlan, demilitarized::ZonePlan};
use viewer_map_modes::map_mode::{MapMode, Stock};

impl Paint for crate::document::Content {
    fn tables(&self) -> Option<Tables> {
        self.tables
    }

    fn row_tables(&self, mode: Stock) -> Vec<TableId> {
        viewer_foundation::perspective::VISION_TABLES.iter().copied()
            .chain([TableId::Campaign, TableId::NavalSupremacy, TableId::RelationTuples])
            .chain(mode.tables().iter().copied())
            .chain(matches!(mode, Stock::Resistance | Stock::Compliance | Stock::Operatives).then_some(content_reader_country_names::country_names::TABLES).into_iter().flatten())
            .collect()
    }

    fn paint(&self, frame: &DecodedFrame, choice: &Choice, mode: &MapMode, selected: Option<u32>) -> io::Result<Fill> {
        let product = crate::document::Hour::new(self, frame, 0.0).political_product(mode, choice, selected, None)?;
        let regions = product.layers.regions;
        let classes = ClassPlan::new(&self.border_meshes, &regions, &product.zone);
        let highlighted = ZonePlan::new(&self.border_meshes, &regions, &product.zone);
        let quiet = match &*product.projection {
            map_display_data::landscape::ModeProjection::Stock { fill } => fill.quiet,
            map_display_data::landscape::ModeProjection::Scripted { .. } => None,
        };
        let quiet = quiet.and_then(|quiet| {
            let (map_display_data::landscape::Quiet::Occupies { country } | map_display_data::landscape::Quiet::Networks { country }) = quiet;
            let names = content_reader_country_names::country_names::CountryNames::read_selected(frame, &self.combat.localisation, [country]);
            names.name(country).ok().map(|name| (quiet, name))
        });
        Ok(Fill { mode: mode.clone(), regions, zone: product.zone, classes, highlighted, quiet })
    }
}
