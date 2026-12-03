use replay::campaign::Replay;
use replay_recording::columnar_natives::Natives;
use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
};

pub struct MapBinding {
    pub source: Option<Arc<dashboard_base::Source>>,
    natives: Mutex<Option<Arc<Natives>>>,
    reader: Option<(recording::Reader, recording::Choices)>,
}

impl MapBinding {
    pub fn new(source: &Arc<dashboard_base::Source>) -> Arc<Self> {
        Arc::new(Self {
            source: Some(Arc::clone(source)),
            natives: Mutex::new(None),
            reader: None,
        })
    }

    pub fn reading(source: &Arc<dashboard_base::Source>, reader: recording::Reader, choices: recording::Choices) -> Arc<Self> {
        Arc::new(Self {
            source: Some(Arc::clone(source)),
            natives: Mutex::new(None),
            reader: Some((reader, choices)),
        })
    }

    pub fn on_reader(on: &crate::on_reader::OnReader) -> Arc<Self> {
        Arc::new(Self {
            source: None,
            natives: Mutex::new(None),
            reader: Some((on.reader().clone(), on.choices().clone())),
        })
    }

    pub fn frames(&self) -> Option<crate::reader_frames::Frames> {
        self.reader.as_ref().map(|(reader, choices)| crate::reader_frames::Frames::new(reader, choices.clone()))
    }

    pub fn replay_handle(&self) -> Option<Arc<Replay>> {
        self.source.as_ref().map(|source| source.replay())
    }

    pub fn natives(&self) -> io::Result<Arc<Natives>> {
        let source = self.source.as_ref().ok_or_else(|| io::Error::other("this map reads its recording through the reader, not a columnar copy"))?;
        let mut held = self.natives.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(natives) = held.as_ref() {
            return Ok(Arc::clone(natives));
        }
        let natives = Arc::new(Natives::new(source.replay_ref().recording())?);
        *held = Some(Arc::clone(&natives));
        Ok(natives)
    }

    pub fn columnar(&self) -> io::Result<Arc<crate::map_source::Columnar>> {
        Ok(Arc::new(crate::map_source::Columnar::new(self.natives()?)))
    }

    pub fn open(&self, replay: Option<&Arc<Replay>>) -> io::Result<crate::map_source::MapSource> {
        match (&self.reader, replay) {
            (Some((reader, choices)), _) => Ok(crate::map_source::MapSource::reading(reader.clone(), choices.clone())),
            (None, Some(replay)) => self.columnar()?.open(Arc::clone(replay)),
            (None, None) => Err(io::Error::other("this map is bound to no recording it can read")),
        }
    }
}
