use std::io;

const MONTH_DAYS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
}

impl GameDate {
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid("save date is not ASCII"))?;
        let components = text.split('.').collect::<Vec<_>>();
        if components.len() != 4 {
            return Err(invalid("save date must contain year.month.day.hour"));
        }
        let date = Self {
            year: components[0]
                .parse()
                .map_err(|_| invalid("invalid save year"))?,
            month: components[1]
                .parse()
                .map_err(|_| invalid("invalid save month"))?,
            day: components[2]
                .parse()
                .map_err(|_| invalid("invalid save day"))?,
            hour: components[3]
                .parse()
                .map_err(|_| invalid("invalid save hour"))?,
        };
        date.engine_hour()?;
        Ok(date)
    }

    pub fn engine_hour(self) -> io::Result<i32> {
        if !(0..99_998).contains(&self.year) {
            return Err(invalid(
                "oracle supports save years 0 through 99997; BCE dates are unsupported",
            ));
        }
        let month = usize::from(self.month)
            .checked_sub(1)
            .filter(|&month| month < 12)
            .ok_or_else(|| invalid("save month must be 1 through 12"))?;
        if self.day == 0 || self.day > MONTH_DAYS[month] {
            return Err(invalid(
                "save day is outside the engine's fixed non-leap calendar",
            ));
        }
        if !(1..=24).contains(&self.hour) {
            return Err(invalid("save hour must be 1 through 24"));
        }
        let prior_days: i64 = MONTH_DAYS[..month]
            .iter()
            .map(|&days| i64::from(days))
            .sum();
        let days = i64::from(self.year) * 365 + prior_days + i64::from(self.day) - 1;
        i32::try_from(43_800_000 + days * 24 + i64::from(self.hour) - 1)
            .map_err(|_| invalid("save date exceeds the engine hour representation"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedDate {
    Calendar(GameDate),
    Invalid,
}

impl SavedDate {
    pub const INVALID_HOUR: i32 = 43_791_240;

    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes == b"-1.1.1.1" {
            Ok(Self::Invalid)
        } else {
            GameDate::parse(bytes).map(Self::Calendar)
        }
    }

    pub fn engine_hour(self) -> io::Result<i32> {
        match self {
            Self::Calendar(date) => date.engine_hour(),
            Self::Invalid => Ok(Self::INVALID_HOUR),
        }
    }
}

impl std::fmt::Display for GameDate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}.{}.{}.{}",
            self.year, self.month, self.day, self.hour
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailwayAdjacency {
    neighbors: Vec<Vec<u32>>,
}

impl RailwayAdjacency {
    pub fn read(layers: &content_reader_layers::ResolvedLayers) -> io::Result<Self> {
        Self::read_cached(layers, |layers| {
            let files = content_reader_key_names::terrain::read_default_map(layers)?;
            let definitions = layers.read(&files.file("definitions")?)?;
            let bitmap = layers.read(&files.file("provinces")?)?;
            let authored = content_reader_map::movement::adjacency::read_authored(layers, &files)?;
            Self::parse(&definitions, &bitmap, authored.as_deref())
        })
    }

    pub fn read_with_map(
        layers: &content_reader_layers::ResolvedLayers,
        map: &content_reader_map::map::MapData,
    ) -> io::Result<Self> {
        Self::read_cached(layers, |layers| {
            let files = content_reader_key_names::terrain::read_default_map(layers)?;
            let authored = content_reader_map::movement::adjacency::read_authored(layers, &files)?;
            Self::derive_slice(
                map.width as usize,
                map.height as usize,
                &map.province_ids,
                map.definitions.len(),
                authored.as_deref().unwrap_or_default(),
            )
        })
    }

    fn read_cached(
        layers: &content_reader_layers::ResolvedLayers,
        build: impl FnOnce(&content_reader_layers::ResolvedLayers) -> io::Result<Self>,
    ) -> io::Result<Self> {
        layers
            .recorded_product("railway adjacency", 1, &[], |layers| {
                let neighbors: Vec<Vec<u32>> = layers.cached_content(
                    "map",
                    "railway_adjacency",
                    1,
                    |layers| Ok(build(layers)?.neighbors),
                )?;
                Ok(Self { neighbors })
            })
            .map(|value| value.as_ref().clone())
    }

    pub fn parse(definitions: &[u8], bitmap: &[u8], authored: Option<&[u8]>) -> io::Result<Self> {
        let mut definitions = content_reader_map::map::read_definitions(definitions)?;
        let image = content_reader_map::map::decode_provinces_bmp(bitmap, &mut definitions)?;
        Self::derive_slice(
            image.width as usize,
            image.height as usize,
            &image.province_ids,
            definitions.provinces.len(),
            authored.unwrap_or_default(),
        )
    }

    pub fn neighbors(&self, province: u32) -> Option<&[u32]> {
        (province != 0)
            .then(|| self.neighbors.get(province as usize).map(Vec::as_slice))
            .flatten()
    }

    fn derive_slice(
        width: usize,
        height: usize,
        province_ids: &[u32],
        count: usize,
        authored: &[u8],
    ) -> io::Result<Self> {
        use content_reader_map::movement::adjacency;
        let ids: Vec<u32> = province_ids
            .chunks(width.max(1))
            .rev()
            .flatten()
            .copied()
            .collect();
        let mut neighbors = adjacency::raster(width, height, &ids, count)?;
        adjacency::append_authored(&mut neighbors, &mut Default::default(), authored)?;
        Ok(Self { neighbors })
    }
}
