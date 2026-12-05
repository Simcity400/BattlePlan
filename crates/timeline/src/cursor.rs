use crate::{
    CacheKey, Codec, Error, Span,
    file::Timeline,
    format::{Commit, DAY, KEY, KEYFRAME_EVERY, Kind, NONE, Pass, READING, Ref},
    view::{Record, View},
};
use std::path::Path;
#[cfg(test)]
use crate::{
    file::{Source, latest_commit, read_header, read_slots},
    format::{Header, SLOT_LEN, SLOT_OFFSETS},
    sys,
};
#[cfg(test)]
use std::fs::File;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadStats {
    pub payloads: u64,
    pub payload_bytes: u64,
}

impl ReadStats {
    fn record(&mut self, len: usize) {
        self.payloads += 1;
        self.payload_bytes += len as u64;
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

struct End<S> {
    pass: Pass,
    day: i64,
    state: S,
}

struct Current<S> {
    day: u32,
    applied: usize,
    last: Option<Ref>,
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
    current: Option<Current<S>>,
    shown: Shown,
    path: Vec<Ref>,
    read_stats: ReadStats,
}

impl<S: Clone> Engine<S> {
    pub(crate) fn new() -> Self {
        Self { end: None, current: None, shown: Shown::Nothing, path: Vec::new(), read_stats: ReadStats::default() }
    }

    pub(crate) fn state(&self) -> Option<&S> {
        match self.shown {
            Shown::Nothing => None,
            Shown::End => self.end.as_ref().map(|end| &end.state),
            Shown::Current => self.current.as_ref().map(|current| &current.state),
        }
    }

    pub(crate) fn materialize<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, target: Target) -> Result<(), Error> {
        let result = self.place(view, codec, target);
        if result.is_err() {
            let stats = self.read_stats;
            *self = Self::new();
            self.read_stats = stats;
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
        self.carry(view, codec, day)?;
        self.end_of(view, codec, Pass::Fine, i64::from(day) - 1)?;
        let Some(record) = view.fine_record(day)? else {
            self.shown = Shown::End;
            return Ok(());
        };
        let Some(count) = record.reading_at(hour).map(|index| index + 1) else {
            self.shown = Shown::End;
            return Ok(());
        };
        let held = self.current.as_ref().is_some_and(|current| current.day == day && holds(current, &record, count));
        if !held {
            let base = &self.end.as_ref().expect("day base is held").state;
            match &mut self.current {
                Some(current) => {
                    current.state.clone_from(base);
                    (current.day, current.applied, current.last) = (day, 0, None);
                }
                None => self.current = Some(Current { day, applied: 0, last: None, state: base.clone() }),
            }
        }
        let current = self.current.as_mut().expect("the reading is held");
        apply_through(current, &record, count, view, codec, &mut self.read_stats)?;
        self.shown = Shown::Current;
        Ok(())
    }

    fn carry<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, day: u32) -> Result<(), Error> {
        let Some(previous) = day.checked_sub(1) else { return Ok(()) };
        if self.end.as_ref().is_some_and(|end| end.pass == Pass::Fine && end.day == i64::from(previous)) {
            return Ok(());
        }
        let Some(current) = self.current.as_mut().filter(|current| current.day == previous) else { return Ok(()) };
        let Some(record) = view.fine_record(previous)?.filter(|record| !record.header.partial) else { return Ok(()) };
        let count = record.reading_at(i32::MAX).map_or(0, |index| index + 1);
        if !holds(current, &record, count) {
            return Ok(());
        }
        apply_through(current, &record, count, view, codec, &mut self.read_stats)?;
        let state = self.current.take().expect("the reading is held").state;
        self.end = Some(End { pass: Pass::Fine, day: i64::from(previous), state });
        Ok(())
    }

    pub(crate) fn end_of<C: Codec<State = S>>(&mut self, view: &View<'_>, codec: &mut C, pass: Pass, day: i64) -> Result<(), Error> {
        if self.end.as_ref().is_some_and(|end| end.pass == pass && end.day == day) {
            return Ok(());
        }
        let held = self.end.as_ref().filter(|end| end.pass == pass && end.day <= day).map(|end| end.day);
        self.path.clear();
        let mut at = view.last_change(pass, day)?;
        let mut days = 0;
        let start = loop {
            if held.is_some_and(|held| at <= held) {
                break Start::Held;
            }
            if at < 0 {
                break Start::Initial;
            }
            let record = view.change_record(pass, at as u32)?;
            let prev = if record.header.prev == NONE { -1 } else { i64::from(record.header.prev) };
            if let Some(key) = record.find(KEY)
                && !held.is_some_and(|held| held >= prev)
            {
                break Start::Key(key.payload);
            }
            let changes = (0..record.len()).rev().map(|index| record.entry(index)).filter(|entry| entry.is(READING) || entry.is(DAY));
            self.path.extend(changes.map(|entry| entry.payload));
            days += 1;
            if days > 4 * KEYFRAME_EVERY {
                return Err(Error::Corrupt("day chain without a keyframe"));
            }
            at = prev;
        };
        let mut state = match start {
            Start::Held => self.end.take().expect("held day state").state,
            Start::Initial => {
                let bytes = view.initial()?;
                self.read_stats.record(bytes.len());
                codec.decode_full(&bytes)?
            }
            Start::Key(key) => {
                let bytes = view.payload(key)?;
                self.read_stats.record(bytes.len());
                codec.decode_full(&bytes)?
            }
        };
        self.end = None;
        for &delta in self.path.iter().rev() {
            let bytes = view.payload(delta)?;
            self.read_stats.record(bytes.len());
            codec.apply_delta(&mut state, &bytes)?;
        }
        self.end = Some(End { pass, day, state });
        Ok(())
    }

    pub(crate) fn end_state(&self) -> Option<&S> {
        self.end.as_ref().map(|end| &end.state)
    }
}

fn holds<S>(current: &Current<S>, record: &Record<'_>, count: usize) -> bool {
    current.applied <= count && current.applied.checked_sub(1).map(|last| record.entry(last).payload) == current.last
}

fn apply_through<C: Codec>(current: &mut Current<C::State>, record: &Record<'_>, count: usize, view: &View<'_>, codec: &mut C, stats: &mut ReadStats) -> Result<(), Error> {
    while current.applied < count {
        let payload = record.entry(current.applied).payload;
        let bytes = view.payload(payload)?;
        stats.record(bytes.len());
        codec.apply_delta(&mut current.state, &bytes)?;
        (current.applied, current.last) = (current.applied + 1, Some(payload));
    }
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
        let timeline = Timeline::open(path, key, span)?.of(Kind::Chain)?;
        Ok(Self { timeline, codec, engine: Engine::new(), position: None })
    }

    pub fn read_stats(&self) -> ReadStats {
        self.engine.read_stats
    }

    pub fn take_read_stats(&mut self) -> ReadStats {
        std::mem::take(&mut self.engine.read_stats)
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

    pub fn scan_chain(&mut self) -> Result<Frontier, Error> {
        self.timeline.refresh()?;
        let view = self.timeline.view();
        view.initial()?;
        for pass in [Pass::Fine, Pass::Coarse] {
            let change = if pass == Pass::Fine { READING } else { DAY };
            let days = view.baked_days(pass);
            let (mut last_change, mut unkeyed) = (NONE, 0);
            let open = pass == Pass::Fine && view.header.span.day_of(view.commit.fine_frontier) == days;
            for day in 0..days + u32::from(open) {
                let record = if day < days { view.day_record(pass, day)? } else { view.fine_record(day)? };
                let changed = record.as_ref().is_some_and(|record| record.find(change).is_some());
                if day < days && view.dir_slot(pass, day)?.last_change != if changed { day } else { last_change } {
                    return Err(Error::Corrupt("directory slot breaks the day chain"));
                }
                let Some(record) = record else { continue };
                if changed && record.header.prev != last_change {
                    return Err(Error::Corrupt("record breaks the day chain"));
                }
                for entry in record.entries() {
                    view.payload(entry.payload)?;
                }
                if changed {
                    unkeyed = if record.find(KEY).is_some() { 0 } else { unkeyed + 1 };
                    if unkeyed > 4 * KEYFRAME_EVERY {
                        return Err(Error::Corrupt("day chain without a keyframe"));
                    }
                    last_change = day;
                }
            }
        }
        Ok(self.frontier())
    }

    pub fn verify_chain(&mut self) -> Result<u32, Error> {
        self.timeline.refresh()?;
        let view = self.timeline.view();
        let mut checked = 0;
        let passes = [Pass::Fine, Pass::Coarse];
        let days = passes.map(|pass| view.baked_days(pass));
        let mut states = [self.codec.decode_full(&view.initial()?)?, self.codec.decode_full(&view.initial()?)?];
        for day in 0..days[0].max(days[1]) {
            for (at, pass) in passes.into_iter().enumerate() {
                let Some(record) = (day < days[at]).then(|| view.day_record(pass, day)).transpose()?.flatten() else { continue };
                for entry in record.entries().filter(|entry| entry.is(READING) || entry.is(DAY)) {
                    self.codec.apply_delta(&mut states[at], &view.payload(entry.payload)?)?;
                }
                if let Some(key) = record.find(KEY) {
                    if self.codec.decode_full(&view.payload(key.payload)?)? != states[at] {
                        return Err(Error::WrongDelta { hour: view.header.span.day_end(day) });
                    }
                    checked += 1;
                }
            }
            if day < days[0] && day < days[1] && states[0] != states[1] {
                return Err(Error::WrongDelta { hour: view.header.span.day_end(day) });
            }
        }
        let open = view.header.span.day_of(view.commit.fine_frontier) == days[0];
        if let Some(record) = if open { view.fine_record(days[0])? } else { None } {
            for entry in record.entries().filter(|entry| entry.is(READING)) {
                self.codec.apply_delta(&mut states[0], &view.payload(entry.payload)?)?;
            }
        }
        Ok(checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Writer,
        testing::{Dir, Raw, key},
    };
    use std::path::PathBuf;

    #[test]
    fn a_fine_and_a_coarse_pass_that_disagree_at_a_day_end_are_named_by_the_check() {
        let dir = Dir::new("passes-disagree");
        let span = Span::new(0, 71).expect("span");
        for (coarse, agree) in [(b"day one".to_vec(), true), (b"another".to_vec(), false)] {
            let path = dir.file(if agree { "agree.bptl" } else { "disagree.bptl" });
            let mut writer = Writer::create(&path, &key(), span, Raw, &b"start".to_vec()).expect("create");
            writer.append_day_delta(0, Some(&coarse), || coarse.clone()).expect("coarse day 0");
            writer.append_hour_delta(1, Some(b"day one"), || b"day one".to_vec()).expect("hour 1");
            for hour in 2..=47 {
                writer.append_hour_delta(hour, None, || b"day one".to_vec()).expect("quiet hour");
            }
            writer.close().expect("close");
            let checked = Cursor::open(&path, &key(), span, Raw).expect("open").verify_chain();
            assert_eq!(checked.is_ok(), agree, "{checked:?}");
            if !agree {
                assert!(matches!(checked, Err(Error::WrongDelta { hour: 23 })), "the first disagreeing day end is named: {checked:?}");
            }
        }
    }

    fn scanned(path: &Path, span: Span) -> Result<Frontier, Error> {
        Cursor::open(path, &key(), span, Raw)?.scan_chain()
    }

    #[test]
    fn the_scan_finds_a_flipped_byte_in_any_payload_a_cut_tail_and_a_missing_hour() {
        let dir = Dir::new("scan");
        let span = Span::new(0, 71).expect("span");
        let state = |hour: i32| salted(hour - hour % 5, 1);
        let write = |path: &Path, through: i32| {
            let mut writer = Writer::create(path, &key(), span, Raw, &state(0)).expect("create");
            for hour in 1..=through {
                let day = span.day_of(hour);
                if span.day_end(day) == hour {
                    writer.append_day(day, Some(&state(hour))).expect("day");
                }
                writer.append_hour(hour, (hour % 5 == 0).then(|| state(hour)).as_ref()).expect("hour");
            }
            writer
        };
        let whole = dir.file("whole.bptl");
        write(&whole, 71).close().expect("close");
        let full = Frontier { fine_through: 71, coarse_through: Some(71) };
        assert_eq!(scanned(&whole, span).expect("a whole chain scans"), full);
        let mut parts = Vec::new();
        {
            let cursor = Cursor::open(&whole, &key(), span, Raw).expect("open");
            let view = cursor.timeline.view();
            for pass in [Pass::Fine, Pass::Coarse] {
                for day in 0..view.baked_days(pass) {
                    let Some(record) = view.day_record(pass, day).expect("record") else { continue };
                    parts.extend(record.entries().map(|entry| (entry.payload.offset, entry.payload.len as usize)));
                    let (offset, len) = view.dir_slot(pass, day).expect("slot").record.expect("a record");
                    parts.push((offset, len as usize));
                }
            }
        }
        assert!(parts.len() > 20, "the chain holds hours, days, keys and records: {}", parts.len());
        let bytes = std::fs::read(&whole).expect("read");
        let damaged = dir.file("damaged.bptl");
        for (offset, len) in parts {
            for at in [offset as usize, offset as usize + len / 2, offset as usize + len - 1] {
                let mut flipped = bytes.clone();
                flipped[at] ^= 0x20;
                std::fs::write(&damaged, &flipped).expect("write");
                assert!(scanned(&damaged, span).is_err(), "a flipped byte at {at} is found");
            }
        }
        for cut in [1, 7, 300] {
            std::fs::write(&damaged, &bytes[..bytes.len() - cut]).expect("write");
            assert_ne!(scanned(&damaged, span).ok(), Some(full), "a tail cut by {cut} bytes is found");
        }
        let short = dir.file("short.bptl");
        let mut writer = write(&short, 70);
        writer.commit().expect("commit");
        drop(writer);
        assert_eq!(scanned(&short, span).expect("a short chain scans").fine_through, 70, "a missing hour is found");
        let mut zeroed = bytes;
        let header = read_header(&File::open(&whole).expect("open")).expect("header");
        let slot = header.dir_offset(Pass::Fine, 1) as usize;
        zeroed[slot..slot + crate::format::DIR_SLOT].fill(0);
        std::fs::write(&damaged, &zeroed).expect("write");
        assert!(scanned(&damaged, span).is_err(), "a missing day is found");
    }

    fn salted(hour: i32, salt: u8) -> Vec<u8> {
        vec![(hour as u8) ^ salt; 256]
    }

    fn bake(path: &Path, salt: u8, through: i32) {
        let span = Span::new(0, 99).expect("span");
        let mut writer = Writer::create(path, &key(), span, Raw, &salted(0, salt)).expect("create");
        for hour in 1..=through {
            writer.append_hour(hour, (hour % 5 == 0).then(|| salted(hour, salt)).as_ref()).expect("append");
        }
        writer.commit().expect("commit");
        drop(writer);
    }

    #[test]
    fn a_one_hour_step_fetches_one_payload() {
        let dir = Dir::new("step-reads");
        let path = dir.file("t.bptl");
        let span = Span::new(0, 71).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &salted(0, 0)).expect("create");
        for hour in 1..=40 {
            writer.append_hour(hour, Some(&salted(hour, 0))).expect("append");
        }
        writer.commit().expect("commit");
        let mut fetched = Vec::new();
        for settle in [false, true] {
            if settle {
                while let Some(hour) = writer.next_hour() {
                    writer.append_hour(hour, None).expect("quiet hour");
                }
                writer.commit().expect("commit");
            }
            let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
            assert_eq!(matches!(cursor.timeline.source, Source::Settled(_)), settle);
            cursor.seek(28).expect("seek");
            let _ = cursor.take_read_stats();
            crate::view::PAYLOADS.set(0);
            cursor.step_to(29).expect("step");
            assert_eq!(cursor.state(), Some(&salted(29, 0)));
            assert_eq!(cursor.take_read_stats(), ReadStats { payloads: 1, payload_bytes: 256 });
            fetched.push(crate::view::PAYLOADS.get());
        }
        assert_eq!(fetched, [1, 1], "following and settled");
    }

    struct Lossy;

    impl Codec for Lossy {
        type State = Vec<u8>;

        fn encode_full(&mut self, state: &Vec<u8>, out: &mut Vec<u8>) {
            out.extend_from_slice(state);
        }

        fn decode_full(&mut self, bytes: &[u8]) -> Result<Vec<u8>, crate::CodecError> {
            Ok(bytes.to_vec())
        }

        fn encode_delta(&mut self, _: &Vec<u8>, new: &Vec<u8>, out: &mut Vec<u8>) {
            out.extend_from_slice(&new[..new.len() - 1]);
        }

        fn apply_delta(&mut self, state: &mut Vec<u8>, delta: &[u8]) -> Result<(), crate::CodecError> {
            state.clear();
            state.extend_from_slice(delta);
            Ok(())
        }
    }

    #[test]
    fn a_chain_whose_keyframe_its_deltas_do_not_reach_is_named_by_the_check() {
        let dir = Dir::new("verify-chain");
        let span = Span::new(0, 24 * 4 - 1).expect("span");
        let (sound, lossy) = (dir.file("sound.bptl"), dir.file("lossy.bptl"));
        let mut writer = Writer::create(&sound, &key(), span, Raw, &salted(0, 0)).expect("create");
        let mut broken = Writer::create(&lossy, &key(), span, Lossy, &salted(0, 0)).expect("create");
        for hour in 1..=span.last() {
            writer.append_hour(hour, Some(&salted(hour, 0))).expect("append");
            broken.append_hour(hour, Some(&salted(hour, 0))).expect("append");
        }
        writer.close().expect("close");
        broken.close().expect("close");
        let checked = Cursor::open(&sound, &key(), span, Raw).expect("open").verify_chain().expect("a sound chain");
        assert!(checked > 0);
        let result = Cursor::open(&lossy, &key(), span, Lossy).expect("open").verify_chain();
        assert!(matches!(result, Err(Error::WrongDelta { hour: 23 })), "{result:?}");
    }

    #[test]
    fn the_chain_check_covers_the_open_day() {
        let dir = Dir::new("verify-open-day");
        let path = dir.file("t.bptl");
        let span = Span::new(0, 47).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &salted(0, 0)).expect("create");
        for hour in 1..=5 {
            writer.append_hour(hour, Some(&salted(hour, 0))).expect("append");
        }
        writer.commit().expect("commit mid-day");
        let mut bytes = std::fs::read(&path).expect("read");
        let at = bytes.windows(256).position(|window| window.iter().all(|&byte| byte == 3)).expect("hour 3's reading");
        bytes[at + 100] ^= 0x40;
        std::fs::write(&path, &bytes).expect("damage hour 3's reading");
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert!(matches!(cursor.seek(3), Err(Error::Corrupt(_))), "a reader finds the damage");
        let result = cursor.verify_chain();
        assert!(matches!(result, Err(Error::Corrupt(_))), "{result:?}");
        drop(writer);
    }

    #[test]
    fn a_settled_reader_does_not_read_the_commit_slots_on_refresh() {
        let dir = Dir::new("settled");
        let path = dir.0.join("t.bptl");
        bake(&path, 0, 99);
        let mut cursor = Cursor::open(&path, &key(), Span::new(0, 99).expect("span"), Raw).expect("open");
        assert!(matches!(cursor.timeline.source, Source::Settled(_)));
        let held = cursor.timeline.commit;
        let planted = Commit { seq: held.seq + 5, fine_frontier: 10, ..held };
        let writer = std::fs::OpenOptions::new().write(true).open(&path).expect("open for write");
        sys::write_all_at(&writer, &planted.encode(cursor.timeline.header.creation), planted.slot() as u64).expect("plant a newer commit");
        assert_eq!(cursor.refresh().expect("refresh").fine_through, 99);
        let mut following = Timeline::open(&path, &key(), Span::new(0, 99).expect("span")).expect("open");
        following.source = Source::Following;
        following.refresh().expect("refresh");
        assert_eq!(following.commit, planted, "a following reader would have taken it");
    }

    #[test]
    fn a_commit_lookup_gives_up_after_bounded_retries_when_both_slots_are_torn() {
        let dir = Dir::new("torn-slots");
        let path = dir.0.join("t.bptl");
        bake(&path, 0, 30);
        let held = Timeline::open(&path, &key(), Span::new(0, 99).expect("span")).expect("open").commit;
        let writer = std::fs::OpenOptions::new().write(true).open(&path).expect("open for write");
        sys::write_all_at(&writer, &[0x33; 2 * SLOT_LEN], SLOT_OFFSETS[0] as u64).expect("tear both slots");
        let file = File::open(&path).expect("open");
        let header = read_header(&file).expect("header");
        assert_eq!(latest_commit(&file, &header, None).expect("slots"), None);
        assert_eq!(latest_commit(&file, &header, Some(held)).expect("slots"), Some(held));
        assert!(matches!(Timeline::open(&path, &key(), Span::new(0, 99).expect("span")), Err(Error::Corrupt(_))));
    }

    #[cfg(windows)]
    #[test]
    fn an_io_error_reading_the_key_is_an_io_error_not_a_damaged_header() {
        use crate::format::FIXED_HEADER;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx},
            System::IO::OVERLAPPED,
        };
        let dir = Dir::new("key-io");
        let path = dir.0.join("t.bptl");
        bake(&path, 0, 10);
        let holder = File::open(&path).expect("open");
        let mut overlapped = OVERLAPPED::default();
        overlapped.Anonymous.Anonymous.Offset = FIXED_HEADER as u32;
        // SAFETY: `holder` is a live handle and `overlapped` outlives the call.
        let locked = unsafe {
            LockFileEx(holder.as_raw_handle() as HANDLE, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 16, 0, &raw mut overlapped)
        };
        assert_ne!(locked, 0, "lock the key bytes from another handle");
        let file = File::open(&path).expect("open");
        assert!(matches!(read_header(&file), Err(Error::Io(_))));
    }


    struct Tear {
        path: PathBuf,
        old: [u8; SLOT_LEN],
        new: [u8; SLOT_LEN],
        quiet: Commit,
        creation: u64,
        change: Vec<u8>,
        hour: i32,
        span: Span,
    }

    fn reviewer_file(dir: &Dir, name: &str, span: Span, initial_end: u64, change_hour: i32, change_len: usize) -> Tear {
        let path = dir.0.join(name);
        let data_start = Header::new(span, key().canonical(), 0).data_start;
        let initial = vec![0u8; (initial_end - data_start) as usize];
        let change = vec![1u8; change_len];
        let mut writer = Writer::create(&path, &key(), span, Raw, &initial).expect("create");
        writer.append_hour(span.first() + 1, None).expect("quiet hour");
        writer.commit().expect("sequence 2");
        for hour in span.first() + 2..change_hour {
            writer.append_hour(hour, None).expect("quiet hour");
        }
        writer.append_hour(change_hour, Some(&change)).expect("the change");
        let file = File::open(&path).expect("open");
        let read_slot = |file: &File| {
            let mut slot = [0u8; SLOT_LEN];
            sys::read_exact_at(file, &mut slot, SLOT_OFFSETS[1] as u64).expect("slot");
            slot
        };
        let old = read_slot(&file);
        writer.commit().expect("sequence 3 over sequence 1");
        let new = read_slot(&file);
        let header = read_header(&file).expect("header");
        let quiet = read_slots(&file, &header).expect("slots").into_iter().find(|commit| commit.seq == 2).expect("sequence 2");
        drop(writer);
        Tear { path, old, new, quiet, creation: header.creation, change, hour: change_hour, span }
    }

    fn hybrid(tear: &Tear, landed: impl Fn(usize) -> bool) -> [u8; SLOT_LEN] {
        std::array::from_fn(|at| if landed(at) { tear.new[at] } else { tear.old[at] })
    }

    fn plant(tear: &Tear, slot: &[u8; SLOT_LEN]) {
        let file = std::fs::OpenOptions::new().write(true).open(&tear.path).expect("open for write");
        sys::write_all_at(&file, slot, SLOT_OFFSETS[1] as u64).expect("plant the hybrid");
    }

    fn check_hybrid(tear: &Tear, hybrid: [u8; SLOT_LEN]) {
        plant(tear, &hybrid);
        if let Some(commit) = Commit::decode(&hybrid, tear.creation) {
            let mut cursor = Cursor::open(&tear.path, &key(), tear.span, Raw).expect("open");
            let position = cursor.seek(tear.hour).expect("seek");
            let right = cursor.state() == Some(&tear.change);
            panic!("the hybrid validates as {commit:?}; seek({}) is {position:?}, state right: {right}", tear.hour);
        }
        assert!(matches!(Writer::resume(&tear.path, &key(), Raw), Err(Error::Corrupt(_))));
        let mut cursor = Cursor::open(&tear.path, &key(), tear.span, Raw).expect("open");
        assert_eq!(cursor.frontier().fine_through, tear.quiet.fine_frontier, "a reader takes the other slot");
        let position = cursor.seek(tear.hour).expect("seek");
        assert_eq!((position.quality, position.shows), (Quality::Beyond, tear.quiet.fine_frontier));
        drop(cursor);
        let cache_dir = Dir::new(&format!("r5-cache-{}", tear.hour));
        let cache = crate::Cache::new(&cache_dir.0, u64::MAX).expect("cache");
        let cached = cache.path(&key());
        std::fs::create_dir_all(cached.parent().expect("parent")).expect("dir");
        std::fs::copy(&tear.path, &cached).expect("copy into the cache");
        let rebuilt = cache.writer(&key(), tear.span, || Raw, Vec::new).expect("rebuild");
        assert_eq!(rebuilt.frontier().fine_through, tear.span.first());
    }

    #[test]
    fn a_tear_landing_slot_bytes_0_to_24_and_62_does_not_validate() {
        let dir = Dir::new("tear-62");
        let tear = reviewer_file(&dir, "t.bptl", Span::new(0, 23).expect("span"), 591, 9, 90_925);
        let new = Commit::decode(&tear.new, tear.creation).expect("the intended commit");
        assert_eq!((new.seq, new.fine_frontier, new.data_end, new.open), (3, 9, 91_572, Some((91_516, 56))));
        check_hybrid(&tear, hybrid(&tear, |at| at < 24 || at == 62));
    }

    #[test]
    fn a_contiguous_tear_of_the_first_24_bytes_does_not_validate() {
        let dir = Dir::new("tear-24");
        let tear = reviewer_file(&dir, "t.bptl", Span::new(0, 24 * 12 - 1).expect("span"), 10_000, 283, 392_562);
        let new = Commit::decode(&tear.new, tear.creation).expect("the intended commit");
        assert_eq!((new.seq, new.fine_frontier, new.data_end, new.open), (3, 283, 402_618, Some((402_562, 56))));
        check_hybrid(&tear, hybrid(&tear, |at| at < 24));
    }

    #[test]
    fn a_following_reader_never_reads_payloads_through_a_mapping() {
        assert_eq!(crate::format::crc(&[b"plumless"]), crate::format::crc(&[b"buckeroo"]), "the equal-CRC pair");
        let dir = Dir::new("equal-crc");
        let span = Span::new(0, 23).expect("span");
        let path = dir.0.join("t.bptl");
        let mut writer = Writer::create(&path, &key(), span, Raw, &vec![0]).expect("create");
        writer.append_day(0, Some(&b"plumless".to_vec())).expect("coarse day 0");
        writer.commit().expect("the coarse payload is flushed");
        writer.append_hour(1, Some(&b"buckeroo".to_vec())).expect("fine hour 1");
        writer.commit().expect("commit");
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert!(matches!(cursor.timeline.source, Source::Following), "an incomplete timeline is followed");
        let position = cursor.seek(1).expect("seek");
        assert_eq!(position.quality, Quality::Exact);
        assert_eq!(cursor.state(), Some(&b"buckeroo".to_vec()));
        let view = cursor.timeline.view();
        let record = view.fine_record(0).expect("record").expect("the open record");
        let entry = record.entry(record.reading_at(1).expect("the reading"));
        assert!(matches!(view.payload(entry.payload), Ok(std::borrow::Cow::Owned(_))), "read from the file, not borrowed from a map");
        drop(writer);
    }

    #[test]
    fn a_settled_reader_maps_only_the_committed_range() {
        let dir = Dir::new("mapped-range");
        let path = dir.file("t.bptl");
        bake(&path, 0, 99);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).expect("open");
        std::io::Write::write_all(&mut file, &[9u8; 5000]).expect("an uncommitted tail");
        drop(file);
        let cursor = Cursor::open(&path, &key(), Span::new(0, 99).expect("span"), Raw).expect("open");
        let committed = cursor.timeline.commit.data_end - cursor.timeline.header.directory;
        let Source::Settled(image) = &cursor.timeline.source else { panic!("a complete timeline settles") };
        assert_eq!(image.len(), committed as usize, "the mapping is the committed range, not the file");
    }

    #[test]
    fn a_directory_slot_copied_to_another_day_is_corrupt() {
        let dir = Dir::new("dir-slot-copy");
        let path = dir.file("t.bptl");
        let span = Span::new(0, 71).expect("span");
        let mut writer = Writer::create(&path, &key(), span, Raw, &salted(0, 0)).expect("create");
        for hour in 1..=71 {
            let changed = hour < 24 || hour == 50;
            writer.append_hour(hour, changed.then(|| salted(hour, 0)).as_ref()).expect("append");
        }
        writer.close().expect("close");
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).expect("open");
        let header = read_header(&file).expect("header");
        let mut quiet = [0u8; crate::format::DIR_SLOT];
        sys::read_exact_at(&file, &mut quiet, header.dir_offset(Pass::Fine, 1)).expect("day 1's slot");
        sys::write_all_at(&file, &quiet, header.dir_offset(Pass::Fine, 2)).expect("copy it over day 2's");
        drop(file);
        let mut cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        let result = cursor.seek(71).map(|_| cursor.state().cloned());
        assert!(matches!(result, Err(Error::Corrupt(_))), "{result:?}");
    }

    #[test]
    fn a_reader_never_follows_a_file_that_was_replaced_before_it_took_presence() {
        let dir = Dir::new("reader-race");
        let path = dir.file("t.bptl");
        bake(&path, 1, 10);
        let replace = path.clone();
        sys::PAUSE.set(Some(Box::new(move |_| {
            std::fs::remove_file(&replace).expect("evict the old file");
            bake(&replace, 2, 3);
        })));
        let cursor = Cursor::open(&path, &key(), Span::new(0, 99).expect("span"), Raw).expect("open");
        assert_eq!(cursor.frontier().fine_through, 3, "the replacement, not the unlinked file");
    }

    #[test]
    fn a_commit_slot_from_another_file_does_not_verify() {
        let dir = Dir::new("foreign-slot");
        let span = Span::new(0, 47).expect("span");
        let (a, b, fresh) = (dir.file("a.bptl"), dir.file("b.bptl"), dir.file("fresh.bptl"));
        let mut writer = Writer::create(&a, &key(), span, Raw, &salted(0, 0)).expect("create a");
        writer.append_hour(1, Some(&salted(1, 0))).expect("a changes at hour 1");
        writer.close().expect("a's sequence 2");
        let mut writer = Writer::create(&b, &key(), span, Raw, &salted(0, 0)).expect("create b");
        writer.append_hour(1, None).expect("quiet hour");
        writer.append_hour(2, None).expect("quiet hour");
        writer.close().expect("b's sequence 2");
        drop(Writer::create(&fresh, &key(), span, Raw, &salted(0, 0)).expect("create a fresh file"));
        let foreign = std::fs::read(&b).expect("read b")[SLOT_OFFSETS[0]..SLOT_OFFSETS[0] + SLOT_LEN].to_vec();
        for target in [&a, &fresh] {
            let file = std::fs::OpenOptions::new().write(true).open(target).expect("open for write");
            sys::write_all_at(&file, &foreign, SLOT_OFFSETS[0] as u64).expect("plant b's sequence 2");
            drop(file);
            let cursor = Cursor::open(target, &key(), span, Raw).expect("open");
            assert_eq!(cursor.frontier().fine_through, 0, "{}: the planted commit is never selected", target.display());
            drop(cursor);
            let resumed = Writer::resume(target, &key(), Raw).map(|writer| writer.frontier());
            assert!(matches!(resumed, Err(Error::Corrupt(_))), "{}: {resumed:?}", target.display());
        }
    }

    #[test]
    fn a_reader_takes_a_commit_only_from_the_slot_its_sequence_names() {
        let dir = Dir::new("misplaced-slot");
        let span = Span::new(0, 47).expect("span");
        let path = dir.file("t.bptl");
        let even = |path: &std::path::Path| std::fs::read(path).expect("read")[SLOT_OFFSETS[0]..SLOT_OFFSETS[0] + SLOT_LEN].to_vec();
        let mut writer = Writer::create(&path, &key(), span, Raw, &salted(0, 0)).expect("create");
        writer.append_hour(1, Some(&salted(1, 0))).expect("hour 1");
        writer.close().expect("sequence 2");
        let second = even(&path);
        for hour in [2, 3] {
            let mut writer = Writer::resume(&path, &key(), Raw).expect("resume");
            writer.append_hour(hour, Some(&salted(hour, 0))).expect("append");
            writer.close().expect("close");
        }
        let fourth = even(&path);
        assert_ne!(second, fourth, "the even slot was written again by sequence 4");
        let cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert_eq!(cursor.frontier().fine_through, 3, "the file is at hour 3 before anything is misplaced");
        drop(cursor);
        let file = std::fs::OpenOptions::new().write(true).open(&path).expect("open for write");
        sys::write_all_at(&file, &fourth, SLOT_OFFSETS[1] as u64).expect("sequence 4 lands in the odd slot");
        sys::write_all_at(&file, &second, SLOT_OFFSETS[0] as u64).expect("the even slot keeps sequence 2");
        drop(file);
        let cursor = Cursor::open(&path, &key(), span, Raw).expect("open");
        assert_eq!(cursor.frontier().fine_through, 1, "a commit in the slot of the other parity is not selected");
    }

    #[test]
    fn a_directory_slot_from_another_file_does_not_verify() {
        let dir = Dir::new("foreign-dir-slot");
        let span = Span::new(0, 71).expect("span");
        let (a, b) = (dir.file("a.bptl"), dir.file("b.bptl"));
        for (path, change) in [(&a, Some(5)), (&b, None)] {
            let mut writer = Writer::create(path, &key(), span, Raw, &salted(0, 0)).expect("create");
            for hour in 1..=23 {
                writer.append_hour(hour, (Some(hour) == change).then(|| salted(hour, 0)).as_ref()).expect("append");
            }
            writer.close().expect("close");
        }
        let header = read_header(&File::open(&a).expect("open")).expect("header");
        let at = header.dir_offset(Pass::Fine, 0) as usize;
        let quiet = std::fs::read(&b).expect("read b")[at..at + crate::format::DIR_SLOT].to_vec();
        let file = std::fs::OpenOptions::new().write(true).open(&a).expect("open for write");
        sys::write_all_at(&file, &quiet, at as u64).expect("plant b's quiet day 0");
        drop(file);
        let mut cursor = Cursor::open(&a, &key(), span, Raw).expect("open");
        let result = cursor.seek(23).map(|_| cursor.state().cloned());
        assert!(matches!(result, Err(Error::Corrupt(_))), "{result:?}");
    }
}
