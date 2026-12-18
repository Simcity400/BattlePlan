use crate::protocol::{
    CampaignMapSettings, MapAudio, MapGraphics, ResolvedMapSettings,
};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

static SAMPLE_COUNTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_sample_counts(counts: impl IntoIterator<Item = u32>) {
    let mask = counts
        .into_iter()
        .filter(|count| matches!(count, 1 | 2 | 4 | 8))
        .fold(0, |mask, count| mask | count);
    SAMPLE_COUNTS.store(mask, std::sync::atomic::Ordering::Relaxed);
}

pub fn sample_counts() -> Option<Vec<u32>> {
    let mask = SAMPLE_COUNTS.load(std::sync::atomic::Ordering::Relaxed);
    (mask != 0).then(|| {
        [1, 2, 4, 8]
            .into_iter()
            .filter(|count| mask & count != 0)
            .collect()
    })
}

pub fn campaign_key(campaign_id: &[u8]) -> String {
    try_campaign_key(campaign_id).expect("campaign key allocation failed")
}

pub fn try_campaign_key(campaign_id: &[u8]) -> io::Result<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let length = engine_allocation::mul(campaign_id.len(), 2)?;
    let mut key = engine_allocation::vec(length)?;
    for byte in campaign_id {
        key.push(HEX[(byte >> 4) as usize]);
        key.push(HEX[(byte & 15) as usize]);
    }
    Ok(String::from_utf8(key).expect("hexadecimal is ASCII"))
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    entries: BTreeMap<String, CampaignMapSettings>,
    error: Option<String>,
    game: Game,
    game_error: Option<String>,
    generation: u64,
}


#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Game {
    pub graphics: MapGraphics,
    pub audio: MapAudio,
}

const SIZE_LIMIT: usize = 4 * 1024 * 1024;

struct Scopes(BTreeMap<String, CampaignMapSettings>);

impl<'de> serde::Deserialize<'de> for Scopes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Scopes;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("map settings keyed by scope")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Scopes, A::Error> {
                use serde::de::Error;
                let mut scopes = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    let entry = map
                        .next_value::<CampaignMapSettings>()
                        .map_err(|why| A::Error::custom(format_args!("{key}: {why}")))?;
                    if scopes.contains_key(&key) {
                        return Err(A::Error::custom(format_args!("{key}: scope given twice")));
                    }
                    scopes.insert(key, entry);
                }
                Ok(Scopes(scopes))
            }
        }
        deserializer.deserialize_map(Visit)
    }
}

fn path() -> io::Result<PathBuf> {
    Ok(platform::data_dir()?.join("map-settings.json"))
}

impl Store {
    pub fn open() -> Self {
        Self::open_at(path())
    }
    fn open_at(path: io::Result<PathBuf>) -> Self {
        match path {
            Ok(path) => match Self::load_from(&path) {
                Ok(loaded) => Self { path: Some(path), ..loaded },
                Err(error) => Self { path: Some(path), error: Some(error.to_string()), ..Self::default() },
            },
            Err(error) => Self { error: Some(error.to_string()), ..Self::default() },
        }
    }
    fn held_path(&self) -> io::Result<PathBuf> {
        self.path.clone().ok_or_else(|| crate::invalid(self.error.clone().unwrap_or_else(|| "the map settings have no folder".to_owned())))
    }
    pub fn check(&self) -> Result<(), String> {
        self.error.clone().map_or(Ok(()), Err)
    }
    pub fn reload(&mut self) {
        self.reload_from(self.held_path());
    }
    fn reload_from(&mut self, path: io::Result<PathBuf>) {
        self.generation += 1;
        match path.and_then(|path| Self::load_from(&path)) {
            Ok(loaded) => {
                self.entries = loaded.entries;
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
    fn load_from(path: &std::path::Path) -> io::Result<Self> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let damaged = |why: &dyn std::fmt::Display| crate::invalid(format!("{}: {why}", path.display()));
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut io::Read::take(file, SIZE_LIMIT as u64 + 1), &mut bytes)?;
        if bytes.len() > SIZE_LIMIT {
            return Err(damaged(&"map settings exceed their size limit"));
        }
        let Scopes(entries) = serde_json::from_slice(&bytes).map_err(|error| damaged(&error))?;
        for (key, entry) in &entries {
            entry
                .validate()
                .map_err(|why| damaged(&format_args!("{key}: {why}")))?;
        }
        Ok(Self {
            entries,
            error: None,
            ..Self::default()
        })
    }
    pub fn game(&self) -> Option<Game> {
        self.game_error.is_none().then_some(self.game)
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn game_error(&self) -> Option<String> {
        self.game_error.clone()
    }
    pub fn inherited(&self, key: &str) -> ResolvedMapSettings {
        if key == "$global" {
            ResolvedMapSettings {
                graphics: self.game.graphics,
                audio: self.game.audio,
                ..Default::default()
            }
        } else if let Some((campaign, _)) = key.split_once("/widget/") {
            self.get(campaign)
        } else {
            self.get("$global")
        }
    }
    pub fn preferences(&self, key: &str) -> CampaignMapSettings {
        self.entries.get(key).cloned().unwrap_or_default()
    }
    pub fn get(&self, key: &str) -> ResolvedMapSettings {
        let mut settings = self.inherited(key).child(&self.preferences(key));
        let mut mods = settings.visual_mods.take().unwrap_or_default();
        mods.sort_by(|a, b| a.id.cmp(&b.id));
        mods.dedup_by(|a, b| a.id == b.id);
        settings.visual_mods = Some(mods);
        settings
    }
    pub fn flipped(
        &self,
        key: &str,
        setting: crate::protocol::MapSetting,
    ) -> Result<CampaignMapSettings, &'static str> {
        use crate::protocol::MapSetting;
        let current = self.get(key).graphics;
        let mut settings = self.preferences(key);
        match setting {
            MapSetting::DayNight => settings.graphics.day_night = Some(!current.day_night),
            MapSetting::AlliedPlans => {
                settings.graphics.show_allied_plans = Some(!current.show_allied_plans);
            }
            MapSetting::Fog => return Err("Fog is the view's own switch, not a map setting"),
        }
        Ok(settings)
    }

    pub fn flip(&mut self, key: String, setting: crate::protocol::MapSetting) -> io::Result<Option<String>> {
        self.update(key, |saved, key| {
            saved.flipped(key, setting).map_err(crate::invalid)
        })
    }

    pub fn save(&mut self, key: String, settings: CampaignMapSettings) -> io::Result<Option<String>> {
        self.update(key, |_, _| Ok(settings))
    }

    fn update(
        &mut self,
        key: String,
        choose: impl FnOnce(&Self, &str) -> io::Result<CampaignMapSettings>,
    ) -> io::Result<Option<String>> {
        self.check().map_err(crate::invalid)?;
        let path = self.held_path()?;
        self.update_at(&replay_settings::exit::EXIT, &path, key, choose)
    }

    fn update_at(
        &mut self,
        exit: &replay_settings::exit::Exit,
        path: &std::path::Path,
        key: String,
        choose: impl FnOnce(&Self, &str) -> io::Result<CampaignMapSettings>,
    ) -> io::Result<Option<String>> {
        let applied = exit.under_lock(&path.with_extension("lock"), replay_settings::exit::What::Change, |receipt| {
            let saved = Self {
                entries: Self::load_from(path)?.entries,
                game: self.game,
                ..Self::default()
            };
            let settings = choose(&saved, &key)?;
            settings.validate().map_err(crate::invalid)?;
            let mut entries = saved.entries;
            entries.insert(key, settings);
            let bytes = serde_json::to_vec(&entries)?;
            if bytes.len() > SIZE_LIMIT {
                return Err(crate::invalid("Map settings exceed their size limit"));
            }
            Ok(receipt.replace(path, |out| io::Write::write_all(out, &bytes))?.with(entries, ()))
        })?;
        self.entries = applied.value;
        self.generation += 1;
        Ok(applied.warning)
    }
}

pub const NO_GAME_FOLDER: &str = "Choose the game folder so BattlePlan can read your game’s settings.";
