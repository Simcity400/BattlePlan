use content_reader_map::map::ProvinceKind;
use viewer_map_modes::map_mode::{MapMode, Stock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ground {
    AirRegion(u32),
    NavalRegion(u32),
    State(u32),
    Close,
    Refused(String),
}

pub(crate) struct Picked {
    pub province: u32,
    pub kind: Option<ProvinceKind>,
    pub state: bool,
    pub region: Option<u32>,
    pub naval: Result<bool, String>,
}

pub(crate) fn route(mode: &MapMode, picked: &Picked) -> Option<Ground> {
    let region = |picked: &Picked| -> Option<Ground> {
        let region = picked.region?;
        Some(match &picked.naval {
            Ok(true) => Ground::NavalRegion(region),
            Ok(false) => Ground::Close,
            Err(why) => Ground::Refused(why.clone()),
        })
    };
    match mode {
        MapMode::Stock(Stock::StrategicAir) => picked.region.map(Ground::AirRegion),
        MapMode::Stock(Stock::StrategicNavy) => region(picked),
        _ => match picked.kind {
            Some(ProvinceKind::Sea) => region(picked),
            Some(ProvinceKind::Land) if picked.state => Some(Ground::State(picked.province)),
            Some(ProvinceKind::Land | ProvinceKind::Lake) => Some(Ground::Close),
            None => Some(Ground::Refused(format!("province {} has no class in the content", picked.province))),
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selected {
    Region(u32),
    State(u32),
}

pub(crate) fn selects(mode: &MapMode, picked: &Picked) -> Option<Selected> {
    let region = picked.region.map(Selected::Region);
    match mode {
        MapMode::Stock(Stock::StrategicAir | Stock::StrategicNavy) => region,
        _ => match picked.kind {
            Some(ProvinceKind::Sea) => region,
            Some(ProvinceKind::Land) if picked.state => Some(Selected::State(picked.province)),
            _ => None,
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outline {
    pub provinces: std::sync::Arc<[u32]>,
    pub state: bool,
}

pub(crate) fn state_provinces(frame: &replay_frame::frame::DecodedFrame, province: u32) -> std::io::Result<Vec<u32>> {
    let rows = frame
        .complete::<replay_data::rows::tables::Provinces>()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let state = rows
        .binary_search_by_key(&province, |row| row.id)
        .map(|at| rows[at].state)
        .map_err(|_| std::io::Error::other(format!("Provinces province {province} is absent")))?;
    Ok(rows.iter().filter(|row| state != 0 && row.state == state).map(|row| row.id).collect())
}

pub(crate) fn naval_region(region: u32, kinds: impl IntoIterator<Item = Option<ProvinceKind>>) -> Result<bool, String> {
    let mut unclassed = false;
    for kind in kinds {
        match kind {
            Some(ProvinceKind::Sea) => return Ok(true),
            Some(_) => {}
            None => unclassed = true,
        }
    }
    if unclassed {
        return Err(format!("strategic region {region} holds a province with no class in the content"));
    }
    Ok(false)
}

pub(crate) fn has_state(frame: &replay_frame::frame::DecodedFrame, province: u32) -> std::io::Result<bool> {
    let rows = frame
        .complete::<replay_data::rows::tables::Provinces>()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    rows.binary_search_by_key(&province, |row| row.id)
        .map(|at| rows[at].state != 0)
        .map_err(|_| std::io::Error::other(format!("Provinces province {province} is absent")))
}

impl super::Viewer {
    pub(super) fn select_province(
        &mut self,
        document: &crate::document::Document,
        frame: Option<&replay_frame::frame::DecodedFrame>,
        province: u32,
        ctx: &eframe::egui::Context,
    ) {
        let mode = self.shown_mode().clone();
        self.click(document, super::held_clicks::Click::Province { province, mode }, frame, ctx);
    }
}
