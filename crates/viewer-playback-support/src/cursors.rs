use egui::CustomCursorImage;
use engine_executable::executable_tables::{
    Tables,
    cursors::{CursorAction, CursorTable},
};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapCursor {
    Normal,
    DragSelect,
    NoMove,
    AttackMove,
    AssignAir,
    PingOffensive,
    PingDefensive,
    FriendlyMove,
    MoveToEnemyProvince,
    AddUnits,
    ChainMove,
    ChainMoveNaval,
}

impl MapCursor {
    pub const ALL: [Self; 12] = [
        Self::Normal,
        Self::DragSelect,
        Self::NoMove,
        Self::AttackMove,
        Self::AssignAir,
        Self::PingOffensive,
        Self::PingDefensive,
        Self::FriendlyMove,
        Self::MoveToEnemyProvince,
        Self::AddUnits,
        Self::ChainMove,
        Self::ChainMoveNaval,
    ];

    pub const fn action(self) -> CursorAction {
        match self {
            Self::Normal => CursorAction::Normal,
            Self::DragSelect => CursorAction::DragSelect,
            Self::NoMove => CursorAction::NoMove,
            Self::AttackMove => CursorAction::AttackMove,
            Self::AssignAir => CursorAction::AssignAir,
            Self::PingOffensive => CursorAction::PingOffensive,
            Self::PingDefensive => CursorAction::PingDefensive,
            Self::FriendlyMove => CursorAction::FriendlyMove,
            Self::MoveToEnemyProvince => CursorAction::MoveToEnemyProvince,
            Self::AddUnits => CursorAction::AddUnits,
            Self::ChainMove => CursorAction::ChainMove,
            Self::ChainMoveNaval => CursorAction::ChainMoveNaval,
        }
    }

    pub const fn name(self) -> &'static str {
        self.action().name()
    }
}

#[derive(Debug)]
pub struct Animated {
    frames: Vec<CustomCursorImage>,
    steps: Vec<(usize, f64)>,
    period: f64,
}

const JIFFY: f64 = 1.0 / 60.0;

impl Animated {
    fn decode(path: &str, bytes: &[u8]) -> io::Result<Self> {
        let image = |cursor: content_reader_image::cursor::Cursor| CustomCursorImage {
            rgba: cursor.image.pixels.into(),
            size: [cursor.image.width as u16, cursor.image.height as u16],
            hotspot: cursor.hotspot,
        };
        let extension = path.rsplit_once('.').map(|(_, extension)| extension);
        let (frames, steps) = if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("ani")) {
            let animated = content_reader_image::cursor::decode_ani(bytes)?;
            let steps = animated
                .steps
                .iter()
                .map(|&(frame, jiffies)| (frame as usize, f64::from(jiffies) * JIFFY))
                .collect();
            (animated.frames.into_iter().map(image).collect(), steps)
        } else {
            let cursor = if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("cur")) {
                content_reader_image::cursor::decode(bytes)?
            } else if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
                content_reader_image::cursor::decode_png(bytes)?
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "unsupported cursor file format",
                ));
            };
            (vec![image(cursor)], vec![(0, f64::INFINITY)])
        };
        let period = steps.iter().map(|&(_, seconds)| seconds).sum();
        Ok(Self { frames, steps, period })
    }

    pub fn at(&self, seconds: f64) -> (&CustomCursorImage, Option<f64>) {
        if self.steps.len() == 1 {
            return (&self.frames[self.steps[0].0], None);
        }
        let mut into = seconds.max(0.0) % self.period;
        for &(frame, length) in &self.steps {
            if into < length {
                return (&self.frames[frame], Some(length - into));
            }
            into -= length;
        }
        let (frame, length) = self.steps[self.steps.len() - 1];
        (&self.frames[frame], Some(length))
    }
}

pub struct Cursors([Result<Animated, String>; MapCursor::ALL.len()]);

impl Cursors {
    pub fn load_from_tables<B: AsRef<[u8]>>(
        tables: Option<Tables>,
        read: impl Fn(&str) -> io::Result<B>,
    ) -> Self {
        match tables {
            Some(tables) => match &tables.cursors {
                Ok(registry) => Self::load(Ok(registry), read),
                Err(withheld) => {
                    let why = withheld.to_string();
                    Self::load(Err(why.as_str()), read)
                }
            },
            None => Self::load(
                Err("map cursor registry withheld: the recording's executable tables are not loaded"),
                read,
            ),
        }
    }

    pub fn load<B: AsRef<[u8]>>(
        registry: Result<&CursorTable, &str>,
        read: impl Fn(&str) -> io::Result<B>,
    ) -> Self {
        Self(MapCursor::ALL.map(|cursor| Self::read(registry, cursor, &read)))
    }

    pub fn read<B: AsRef<[u8]>>(
        registry: Result<&CursorTable, &str>,
        cursor: MapCursor,
        read: impl Fn(&str) -> io::Result<B>,
    ) -> Result<Animated, String> {
        let registry = registry.map_err(|why| format!("{}: {why}", cursor.name()))?;
        let path = registry.path_for(cursor.action())?;
        read(path)
            .and_then(|bytes| Animated::decode(path, bytes.as_ref()))
            .map_err(|error| format!("{} ({path}): {error}", cursor.name()))
    }

    pub fn get(&self, cursor: MapCursor) -> Result<&Animated, &str> {
        self.0[cursor as usize].as_ref().map_err(String::as_str)
    }

    pub fn refusals(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|cursor| cursor.as_ref().err().map(String::as_str))
    }
}
