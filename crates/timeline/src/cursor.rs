use crate::{
    CacheKey, Codec, Error, Span,
    format::{Commit, DAY, DAY_BASE, FIXED_HEADER, Header, KEY, KEYFRAME_EVERY, NONE, Pass, Ref, SLOT_OFFSETS},
    image::Image,
    sys::{self, Lock},
    view::View,
};
use std::{fs::File, path::Path};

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

pub(crate) fn read_header(image: &Image) -> Result<Header, Error> {
    let fixed = image.bytes(0, FIXED_HEADER).ok_or(Error::Mismatch("not a timeline file"))?;
    Header::decode(fixed, |offset, len| image.bytes(offset, len).map(<[u8]>::to_vec))
}

pub(crate) fn latest_commit(image: &Image, header: &Header, current: Option<Commit>) -> Option<Commit> {
    let len = image.len();
    let mut best = current;
    for _ in 0..4 {
        let found = SLOT_OFFSETS
            .iter()
            .filter_map(|&offset| image.slot(offset).and_then(|bytes| Commit::decode(&bytes)))
            .filter(|commit| commit.fits(header, len))
            .max_by_key(|commit| commit.seq);
        if let Some(found) = found {
            if best.is_none_or(|best| found.seq > best.seq) {
                best = Some(found);
            }
            return best;
        }
    }
    best
}

impl Timeline {
    pub(crate) fn open(path: &Path, key: &CacheKey) -> Result<Self, Error> {
        let file = File::open(path)?;
        if !sys::try_lock(&file, Lock::Presence, false)? {
            return Err(Error::InUse);
        }
        let image = Image::map(&file)?;
        let header = read_header(&image)?;
        if header.key != key.canonical() {
            return Err(Error::Mismatch("cache key"));
        }
        let commit = latest_commit(&image, &header, None).ok_or(Error::Corrupt("no valid commit"))?;
        View { image: &image, header: &header, commit: &commit }.initial()?;
        Ok(Self { file, image, header, commit })
    }

    pub(crate) fn refresh(&mut self) -> Result<bool, Error> {
        let grown = SLOT_OFFSETS
            .iter()
            .filter_map(|&offset| self.image.slot(offset).and_then(|bytes| Commit::decode(&bytes)))
            .any(|commit| commit.seq > self.commit.seq && commit.data_end > self.image.len());
        if grown {
            self.image = Image::map(&self.file)?;
        }
        let found = latest_commit(&self.image, &self.header, Some(self.commit)).unwrap_or(self.commit);
        let moved = found.seq != self.commit.seq;
        self.commit = found;
        Ok(moved)
    }

    pub(crate) fn view(&self) -> View<'_> {
        View { image: &self.image, header: &self.header, commit: &self.commit }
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
            Start::Initial => codec.decode_full(view.initial()?)?,
            Start::Key(key) => codec.decode_full(view.payload(key)?)?,
        };
        self.end = None;
        for &delta in self.path.iter().rev() {
            codec.apply_delta(&mut state, view.payload(delta)?)?;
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
    codec.reapply(&mut state, base_state, previous, delta)?;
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
    pub fn open(path: &Path, key: &CacheKey, codec: C) -> Result<Self, Error> {
        let timeline = Timeline::open(path, key)?;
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
