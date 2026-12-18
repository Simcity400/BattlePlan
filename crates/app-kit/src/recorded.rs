use std::sync::Arc;

use content_reader_layers::content::facts::Pack;
use replay::campaign::recorded::Recorded;

pub const WRONG_FILE_TYPE: &str = "This file isn’t a BattlePlan recording.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedWith {
    pub game_version: String,
    pub format: Option<u32>,
    pub recorder: Option<String>,
    pub mods: Vec<String>,
    pub dlc: Vec<String>,
    pub histories: usize,
}

struct SliceSource(recording::FactSlice);

impl content_reader_layers::content::facts::PackSource for SliceSource {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
        self.0.read_at(offset, out)
    }

    fn release(&self) {
        self.0.release();
    }
}

pub fn session_pack(recorded: &Recorded) -> Result<Arc<Pack>, String> {
    let (format, slice) = recorded.reader().facts().slice(recording_facts::SESSION_FACTS).ok_or_else(|| "Art cannot be drawn: the recording holds no content facts".to_owned())?;
    if format != recording_facts::SESSION_FACTS_FORMAT {
        return Err(format!("Art cannot be drawn: the recording's content facts are in format {format}, which this build does not read"));
    }
    let key = slice.identity_key();
    let length = slice.len();
    Pack::open_shared(key, Arc::new(SliceSource(slice)), 0, length).map_err(|error| format!("Art cannot be drawn: the recording's game facts cannot be read: {error}"))
}

fn dlc_label(layers: &[content_reader_layers::content::facts::PackLayer], id: &str, hash: [u8; 32]) -> String {
    layers
        .iter()
        .find(|layer| layer.role == content_reader_layers::content::LayerRole::Dlc && layer.id == id && layer.hash == hash)
        .and_then(|layer| layer.dlc_name.clone())
        .unwrap_or_else(|| id.to_owned())
}

pub fn dlc_names(recorded: &Recorded) -> Vec<String> {
    let pack = session_pack(recorded).ok();
    let layers = pack.as_deref().map_or(&[][..], |pack| pack.layers.as_slice());
    recorded.identity.dlc.iter().map(|dlc| dlc_label(layers, &dlc.id, dlc.hash)).collect()
}
