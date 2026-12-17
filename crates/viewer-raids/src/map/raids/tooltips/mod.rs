
use viewer_native_gui::lazy_icons::LazyFlags;
mod chance;
pub mod content;
pub(crate) mod intel;
pub mod lane;
mod names;
mod recorded;
pub(super) mod requirements;
mod rules;
mod success;

use super::offers::TooltipTarget;
pub use recorded::{build, details};
use std::sync::Arc;
use viewer_foundation::tooltip_text::Tooltip;

pub struct Content {
    pub assets: Arc<super::RaidAssets>,
    pub flags: Arc<LazyFlags>,
    pub localisation: Arc<content_reader_localisation::localisation::Localisation>,
    pub recorded_language: String,
    pub scripted: Arc<dashboard_text::scripted_text::LazyScripted>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Raid {
        id: u32,
        reference_type: u32,
        incoming: bool,
    },
    Offer(Arc<[TooltipTarget]>),
    Type(Arc<TooltipTarget>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub header: Result<String, String>,
    pub entries: Vec<DetailEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailEntry {
    pub scope: replay_data::rows::RaidScope,
    pub name: Result<String, String>,
    pub icons: Result<Vec<(usize, Arc<str>, bool)>, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub key: Key,
    pub province: u32,
    pub layer: u64,
    pub supported: bool,
}
impl Hit {
    pub fn contains(&self, point: [f32; 2]) -> bool {
        (0..2).all(|i| point[i] >= self.origin[i] && point[i] < self.origin[i] + self.size[i])
    }
}
