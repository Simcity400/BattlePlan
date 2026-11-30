use crate::{
    CacheKey, Codec, Error, Span,
    format::{Commit, DAY, DAY_BASE, FIXED_HEADER, Header, KEY, KEYFRAME_EVERY, NONE, Pass, Ref, SLOT_LEN, SLOT_OFFSETS},
    image::Image,
    sys::{self, Lock},
    view::View,
};
use std::{fs::File, io, path::Path};

pub(crate) const FOREIGN_KEY: &str = "cache key";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Exact,
    Coarse,
    Beyond,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub hour: i32,
    pub shows: i32,
    pub quality: Quality,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frontier {
    pub fine_through: i32,
    pub coarse_through: Option<i32>,
}

pub(crate) struct Timeline {
    file: File,
    image: Image,
    header: Header,
    commit: Commit,
}

pub(crate) fn read_header(file: &File) -> Result<Header, Error> {
    let read = |offset: u64, len: usize| {
        let mut bytes = vec![0; len];
        sys::read_exact_at(file, &mut bytes, offset).map(|()| bytes)
    };
    let fixed = match read(0, FIXED_HEADER) {
        Ok(fixed) => fixed,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Err(Error::Mismatch("not a timeline file")),
        Err(error) => return Err(error.into()),
    };
    Header::decode(&fixed, |offset, len| read(offset, len).ok())
}

pub(crate) fn read_slots(file: &File) -> Result<Vec<Commit>, Error> {
    let mut bytes = [0u8; 2 * SLOT_LEN];
    sys::read_exact_at(file, &mut bytes, SLOT_OFFSETS[0] as u64)?;
    Ok(bytes
        .chunks_exact(SLOT_LEN)
        .filter_map(|slot| Commit::decode(slot.try_into().expect("a slot is SLOT_LEN bytes")))
        .collect())
}

pub(crate) fn latest_commit(file: &File, image: &mut Image, header: &Header, current: Option<Commit>) -> Result<Option<Commit>, Error> {
    for _ in 0..4 {
        let newer: Vec<Commit> =
            read_slots(file)?.into_iter().filter(|commit| current.is_none_or(|current| commit.seq > current.seq)).collect();
        if newer.iter().any(|commit| commit.data_end > image.len()) && file.metadata()?.len() > image.len() {
            *image = Image::map(file)?;
        }
        if let Some(found) = newer.iter().filter(|commit| commit.fits(header, image.len())).max_by_key(|commit| commit.seq) {
            if read_slots(file)?.contains(found) {
                return Ok(Some(*found));
            }
            continue;
        }
        if !newer.is_empty() || current.is_some() {
            break;
        }
    }
    Ok(current)
}

impl Timeline {
    pub(crate) fn open(path: &Path, key: &CacheKey, span: Span) -> Result<Self, Error> {
        let file = File::open(path)?;
        if !sys::try_lock(&file, Lock::Presence, false)? {
            return Err(Error::InUse);
        }
        let header = read_header(&file)?;
        if header.key != key.canonical() {
            return Err(Error::Mismatch(FOREIGN_KEY));
        }
        if header.span != span {
            return Err(Error::Mismatch("branch span"));
        }
        let mut image = Image::map(&file)?;
        let commit = latest_commit(&file, &mut image, &header, None)?.ok_or(Error::Corrupt("no valid commit"))?;
        View { file: &file, image: &image, header: &header, commit: &commit }.initial()?;
        Ok(Self { file, image, header, commit })
    }

    pub(crate) fn refresh(&mut self) -> Result<bool, Error> {
        let found = latest_commit(&self.file, &mut self.image, &self.header, Some(self.commit))?.unwrap_or(self.commit);
        let moved = found.seq != self.commit.seq;
        self.commit = found;
        Ok(moved)
    }

    pub(crate) fn view(&self) -> View<'_> {
        View { file: &self.file, image: &self.image, header: &self.header, commit: &self.commit }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Fine(i32),
    Coarse(u32),
}

pub(crate) fn frontier(span: Span, commit: &Commit) -> Frontier {
    Frontier {
        fine_through: commit.fine_frontier,
        coarse_through: commit.coarse_days.checked_sub(1).map(|day| span.day_end(day)),
    }
}

pub(crate) fn resolve(span: Span, commit: &Commit, hour: i32) -> Result<(Target, Position), Error> {
    if !span.contains(hour) {
        return Err(Error::Outside { hour });
    }
    let fine = commit.fine_frontier;
    if hour <= fine {
        return Ok((Target::Fine(hour), Position { hour, shows: hour, quality: Quality::Exact }));
    }
    let day = span.day_of(hour);
    let coarse = if span.day_end(day) <= hour { Some(day) } else { day.checked_sub(1) }
        .map(|day| day.min(commit.coarse_days.saturating_sub(1)))
        .filter(|_| commit.coarse_days > 0)
        .map(|day| (day, span.day_end(day)));
    let (target, shows) = match coarse {
        Some((day, end)) if end > fine => (Target::Coarse(day), end),
        _ => (Target::Fine(fine), fine),
    };
    let known = frontier(span, commit).coarse_through.map_or(fine, |coarse| coarse.max(fine));
    let quality = if shows == hour {
        Quality::Exact
    } else if hour <= known {
        Quality::Coarse
    } else {
        Quality::Beyond
    };
    Ok((target, Position { hour, shows, quality }))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BaseId {
    End(Pass, i64),
    Sub(u64),
}

struct End<S> {
    pass: Pass,
    day: i64,
    state: S,
}

struct Derived<S> {
    base: BaseId,
    payload: Ref,
    state: S,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Nothing,
    End,
    Current,
}

enum Start {
    Held,
    Initial,
    Key(Ref),
}

pub(crate) struct Engine<S> {
    end: Option<End<S>>,
    sub: Option<Derived<S>>,
    current: Option<Derived<S>>,
    shown: Shown,
    path: Vec<Ref>,
}

impl<S: Clone> Engine<S> {
    pub(crate) fn new() -> Self {
        Self { end: None, sub: None, current: None, shown: Shown::Nothing, path: Vec::new() }
    }

    pub(crate) fn state(&self) -> Option<&S> {
        match self.shown {
            Shown::Nothing => None,
            Shown::End => self.end.as_ref().map(|end| &end.state),
            Shown::Current => self.current.as_ref().map(|current| &current.state),
        }
    }

    pub(crate) fn sub_state(&self) -> Option<&S> {
        self.sub.as_ref().map(|sub| &sub.state)
    }

    pub(crate) fn materialize<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, target: Target) -> Result<(), Error> {
        let result = self.place(view, codec, target);
        if result.is_err() {
            *self = Self::new();
        }
        result
    }

    fn place<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, target: Target) -> Result<(), Error> {
        let hour = match target {
            Target::Coarse(day) => {
                self.end_of(view, codec, Pass::Coarse, i64::from(day))?;
                self.shown = Shown::End;
                return Ok(());
            }
            Target::Fine(hour) => hour,
        };
        let day = view.header.span.day_of(hour);
        self.end_of(view, codec, Pass::Fine, i64::from(day) - 1)?;
        let reading = match view.fine_record(day)? {
            Some(record) => record.reading_at(hour).map(|index| (record, index)),
            None => None,
        };
        let Some((record, index)) = reading else {
            self.shown = Shown::End;
            return Ok(());
        };
        let entry = record.entry(index);
        let day_base = BaseId::End(Pass::Fine, i64::from(day) - 1);
        let base = if entry.base == DAY_BASE {
            day_base
        } else {
            let sub = record.entry(usize::from(entry.base));
            derive(&mut self.sub, view, codec, &self.end.as_ref().expect("day base is held").state, day_base, sub.payload)?;
            BaseId::Sub(sub.payload.offset)
        };
        let base_state = match base {
            BaseId::Sub(_) => &self.sub.as_ref().expect("sub-base is held").state,
            BaseId::End(..) => &self.end.as_ref().expect("day base is held").state,
        };
        derive(&mut self.current, view, codec, base_state, base, entry.payload)?;
        self.shown = Shown::Current;
        Ok(())
    }

    pub(crate) fn end_of<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, pass: Pass, day: i64) -> Result<(), Error> {
        if self.end.as_ref().is_some_and(|end| end.pass == pass && end.day == day) {
            return Ok(());
        }
        let held = self.end.as_ref().filter(|end| end.pass == pass && end.day <= day).map(|end| end.day);
        self.path.clear();
        let mut at = view.last_change(pass, day)?;
        let start = loop {
            if held.is_some_and(|held| at <= held) {
                break Start::Held;
            }
            if at < 0 {
                break Start::Initial;
            }
            let record = view.change_record(pass, at as u32)?;
            let prev = if record.header.prev == NONE { -1 } else { i64::from(record.header.prev) };
            let day_delta = record.find(DAY).expect("change records hold a day delta").payload;
            if let Some(key) = record.find(KEY)
                && !held.is_some_and(|held| held >= prev)
            {
                break Start::Key(key.payload);
            }
            self.path.push(day_delta);
            if self.path.len() > 4 * KEYFRAME_EVERY as usize {
                return Err(Error::Corrupt("day chain without a keyframe"));
            }
            at = prev;
        };
        let mut state = match start {
            Start::Held => self.end.take().expect("held day state").state,
            Start::Initial => codec.decode_full(&view.initial()?)?,
            Start::Key(key) => codec.decode_full(&view.payload(key)?)?,
        };
        self.end = None;
        for &delta in self.path.iter().rev() {
            codec.apply_delta(&mut state, &view.payload(delta)?)?;
        }
        self.end = Some(End { pass, day, state });
        Ok(())
    }

    pub(crate) fn end_state(&self) -> Option<&S> {
        self.end.as_ref().map(|end| &end.state)
    }
}

fn derive<C: Codec>(
    slot: &mut Option<Derived<C::State>>,
    view: &View<'_>,
    codec: &mut C,
    base_state: &C::State,
    base: BaseId,
    payload: Ref,
) -> Result<(), Error> {
    if slot.as_ref().is_some_and(|held| held.base == base && held.payload == payload) {
        return Ok(());
    }
    let delta = view.payload(payload)?;
    let held = slot.take();
    let previous = match &held {
        Some(held) if held.base == base => Some(view.payload(held.payload)?),
        _ => None,
    };
    let mut state = match held {
        Some(held) => held.state,
        None => base_state.clone(),
    };
    codec.reapply(&mut state, base_state, previous.as_deref(), &delta)?;
    *slot = Some(Derived { base, payload, state });
    Ok(())
}

pub struct Cursor<C: Codec> {
    timeline: Timeline,
    codec: C,
    engine: Engine<C::State>,
    position: Option<Position>,
}

impl<C: Codec> Cursor<C> {
    pub fn open(path: &Path, key: &CacheKey, span: Span, codec: C) -> Result<Self, Error> {
        let timeline = Timeline::open(path, key, span)?;
        Ok(Self { timeline, codec, engine: Engine::new(), position: None })
    }

    pub fn span(&self) -> Span {
        self.timeline.header.span
    }

    pub fn frontier(&self) -> Frontier {
        frontier(self.span(), &self.timeline.commit)
    }

    pub fn refresh(&mut self) -> Result<Frontier, Error> {
        self.timeline.refresh()?;
        Ok(self.frontier())
    }

    pub fn seek(&mut self, hour: i32) -> Result<Position, Error> {
        self.timeline.refresh()?;
        let (target, position) = resolve(self.span(), &self.timeline.commit, hour)?;
        self.position = None;
        self.engine.materialize(&self.timeline.view(), &mut self.codec, target)?;
        self.position = Some(position);
        Ok(position)
    }

    pub fn step_to(&mut self, hour: i32) -> Result<Position, Error> {
        if let Some(position) = self.position
            && hour < position.hour
        {
            return Err(Error::Order { expected: i64::from(position.hour), got: i64::from(hour) });
        }
        self.seek(hour)
    }

    pub fn position(&self) -> Option<Position> {
        self.position
    }

    pub fn state(&self) -> Option<&C::State> {
        self.position.and(self.engine.state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodecError, ViewKey, Writer};
    use std::path::PathBuf;

    struct Raw;

    impl Codec for Raw {
        type State = Vec<u8>;

        fn encode_full(&mut self, state: &Vec<u8>, out: &mut Vec<u8>) {
            out.extend_from_slice(state);
        }

        fn decode_full(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CodecError> {
            Ok(bytes.to_vec())
        }

        fn encode_delta(&mut self, _: &Vec<u8>, new: &Vec<u8>, out: &mut Vec<u8>) {
            out.extend_from_slice(new);
        }

        fn apply_delta(&mut self, state: &mut Vec<u8>, delta: &[u8]) -> Result<(), CodecError> {
            state.clear();
            state.extend_from_slice(delta);
            Ok(())
        }
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join("timeline-tests").join(format!("unit-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch directory");
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn key() -> CacheKey {
        CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("unit"), 1)
    }

    fn state(hour: i32) -> Vec<u8> {
        vec![hour as u8; 64 + 300 * hour as usize]
    }

    #[test]
    fn a_commit_published_twice_after_the_map_is_found_by_remapping() {
        let dir = Dir::new("remap");
        let path = dir.0.join("t.bptl");
        let span = Span::new(0, 99).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &state(0)).expect("create");
        writer.append_hour(1, Some(&state(1))).expect("append");
        writer.commit().expect("commit");
        let file = File::open(&path).expect("open");
        let header = read_header(&file).expect("header");
        let mut image = Image::map(&file).expect("map");
        let mapped = image.len();
        for hour in 2..=3 {
            writer.append_hour(hour, Some(&state(hour))).expect("append");
            writer.commit().expect("commit");
        }
        let found = latest_commit(&file, &mut image, &header, None).expect("slots").expect("a commit");
        assert_eq!(found.fine_frontier, 3);
        assert!(image.len() > mapped);
    }

    #[test]
    fn bytes_that_fail_through_the_map_are_read_again_from_the_file() {
        let dir = Dir::new("incoherent");
        let path = dir.0.join("t.bptl");
        let span = Span::new(0, 99).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &state(0)).expect("create");
        for hour in 1..=60 {
            writer.append_hour(hour, (hour % 3 == 0).then(|| state(hour)).as_ref()).expect("append");
        }
        writer.close().expect("close");
        let mut stale = std::fs::read(&path).expect("read");
        for byte in &mut stale[SLOT_OFFSETS[0]..] {
            *byte ^= 0xA5;
        }
        let stale_path = dir.0.join("stale.bptl");
        std::fs::write(&stale_path, &stale).expect("write");
        let file = File::open(&path).expect("open");
        let header = read_header(&file).expect("header");
        let mut image = Image::map(&File::open(&stale_path).expect("open stale")).expect("map");
        let commit = latest_commit(&file, &mut image, &header, None).expect("slots").expect("a commit");
        let timeline = Timeline { file, image, header, commit };
        let mut cursor = Cursor { timeline, codec: Raw, engine: Engine::new(), position: None };
        for hour in 0..=60 {
            cursor.seek(hour).expect("seek");
            assert_eq!(cursor.state(), Some(&state(hour - hour % 3)), "hour {hour}");
        }
    }
}
