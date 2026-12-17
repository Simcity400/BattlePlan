use super::*;
use replay_rows::rows::Field;

const FIELDS: usize = 37;
type Words = [Option<u64>; FIELDS];

fn words(event: &EventFeedEvent, read_hour: i32) -> Words {
    let mut words = [None; FIELDS];
    words[0] = Some((i64::from(read_hour) - i64::from(event.hour)) as u64);
    words[1] = Some(event.source as u64);
    for (at, country) in [(2, event.actor), (5, event.target)] {
        words[at..at + 3].copy_from_slice(&[
            Some(country.reference.into()),
            Some(country.id.into()),
            Some(country.instance.into()),
        ]);
    }
    if let Recorded::Value(cause) = event.cause {
        words[8] = Some(cause.route as u64);
        words[9] = Some(cause.within as u64);
        words[10] = cause.conference;
        words[11] = cause.state.map(u64::from);
        if let Some(ally) = cause.ally {
            words[12..15].copy_from_slice(&[
                Some(ally.reference.into()),
                Some(ally.id.into()),
                Some(ally.instance.into()),
            ]);
        }
        words[15] = cause.reason.map(u64::from);
        words[16] = Some(cause.flags.into());
    }
    if let Some(script) = event.script {
        words[17] = Some(script.flags().into());
        for (at, value) in [
            script.token_start,
            script.token_len,
            script.scope_start,
            script.scope_len,
        ]
        .into_iter()
        .enumerate()
        {
            words[18 + at] = Some(value.into());
        }
        if let Some(identity) = script.native_event {
            words[22] = Some(identity.kind.into());
            words[23] = Some(identity.id.into());
        }
        words[24] = script.instance.map(u64::from);
        words[25] = script.option.map(|n| signed_word(n).into());
        words[26] = script.country_target.map(u64::from);
        words[27] = script.numeric_target.map(|n| signed_word(n).into());
        words[28] = script.lifecycle.map(|n| signed_word(n).into());
        words[29] = script.days.map(|n| signed_word(n).into());
        if let Some(change) = script.change {
            use EventFeedScriptChange::*;
            let (code, argument) = match change {
                PendingBaseline => (0, None),
                PendingStored { due_hour } => (1, Some(signed_word(due_hour))),
                PendingReady => (2, None),
                PendingRemoved => (3, None),
                FiredBaseline => (4, None),
                FiredMember => (5, None),
                FiredReady => (6, None),
                DelayedBaseline => (7, None),
                DelayedStored { remaining } => (8, Some(signed_word(remaining))),
                DelayedReady => (9, None),
                DelayedAdvance { count, finished } => (10 + u64::from(finished), Some(count)),
                DelayedRemoved { iteration, visited } => {
                    (12 + u64::from(iteration) + u64::from(visited), None)
                }
                DelayedEmpty => (15, None),
                FiredRemoved => (16, None),
                DelayedRefused => (18, None),
                Decision(decision) => {
                    words[32] = Some(decision.operation as u64);
                    words[33] = Some(decision.container.into());
                    words[34] = Some(decision.flags.into());
                    words[35] = Some(decision.ordinal.into());
                    words[36] = decision.political_power.map(|n| n as u64);
                    (17, None)
                }
            };
            words[30] = Some(code);
            words[31] = argument.map(u64::from);
        }
    }
    words
}

fn changed(words: &Words, previous: &Words) -> u64 {
    (0..FIELDS).fold(0, |mask, column| {
        mask | (u64::from(words[column] != previous[column]) << column)
    })
}

trait Sink {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn varint(&mut self, value: u128) -> io::Result<()>;
    fn change(&mut self, value: Option<u64>, previous: Option<u64>) -> io::Result<()>;
}
struct Count(usize);
impl Sink for Count {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0 = allocation::add(self.0, bytes.len())?;
        Ok(())
    }
    fn varint(&mut self, value: u128) -> io::Result<()> {
        self.0 = allocation::add(self.0, replay_rows::rows::varint_bytes(value))?;
        Ok(())
    }
    fn change(&mut self, value: Option<u64>, previous: Option<u64>) -> io::Result<()> {
        let bytes = match value {
            None => 1,
            Some(value) => {
                let delta = i128::from(value) - i128::from(previous.unwrap_or(0));
                1 + replay_rows::rows::varint_bytes(((delta as u128) << 1) ^ ((delta >> 127) as u128))
            }
        };
        self.0 = allocation::add(self.0, bytes)?;
        Ok(())
    }
}
impl Sink for Vec<u8> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.extend_from_slice(bytes);
        Ok(())
    }
    fn varint(&mut self, value: u128) -> io::Result<()> {
        replay_rows::codec::put_varint(self, value);
        Ok(())
    }
    fn change(&mut self, value: Option<u64>, previous: Option<u64>) -> io::Result<()> {
        Field::OptionalU64(value)
            .change(Field::OptionalU64(previous))?
            .encode(self)
    }
}

pub struct Batch<'a>(pub &'a EventFeedHistoryRow);
impl Batch<'_> {
    fn write(&self, output: &mut impl Sink) -> io::Result<()> {
        let count = u32::try_from(self.0.events.len())
            .map_err(|_| invalid("too many Event feed occurrences"))?;
        output.put(&count.to_le_bytes())?;
        let (mut sequence, mut previous, mut previous_mask) = (0, [None; FIELDS], 0);
        for event in &self.0.events {
            let gap = event
                .sequence
                .checked_sub(sequence)
                .ok_or_else(|| invalid("Event feed sequence decreased"))?;
            output.varint(gap.into())?;
            sequence = event.sequence;
            let words = words(event, self.0.read_hour);
            let mask = changed(&words, &previous);
            output.varint(if mask == previous_mask {
                0
            } else {
                u128::from(mask) << 1 | 1
            })?;
            for column in (0..FIELDS).filter(|column| mask & (1 << column) != 0) {
                output.change(words[column], previous[column])?;
            }
            (previous, previous_mask) = (words, mask);
        }
        Ok(())
    }
}
impl replay_rows::value::EncodeValue for Batch<'_> {
    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut count = Count(0);
        self.write(&mut count)?;
        Ok(count.0)
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        self.encoded_bytes()
    }
    fn encode_value(&self, output: &mut Vec<u8>) -> io::Result<()> {
        allocation::reserve(output, self.encoded_bytes()?)?;
        self.write(output)
    }
}

pub fn decode(
    row: &EventFeedHistoryRow,
    input: &mut Decoder<'_>,
) -> io::Result<Vec<EventFeedEvent>> {
    let count = input.count(2)?;
    let mut events = Vec::new();
    allocation::reserve_exact(&mut events, count)?;
    let (mut sequence, mut words, mut held, mut previous_mask) =
        (0_u64, [None; FIELDS], 0_u64, 0_u64);
    for index in 0..count {
        let gap = wide_read(input)?;
        if index != 0 && gap == 0 {
            return Err(invalid("Event feed sequence repeated"));
        }
        sequence = sequence
            .checked_add(gap)
            .ok_or_else(|| invalid("Event feed sequence overflow"))?;
        let mask = match input.varint()? {
            0 => previous_mask,
            code if code & 1 == 1
                && code >> 1 >> FIELDS == 0
                && code >> 1 != previous_mask.into() =>
            {
                (code >> 1) as u64
            }
            _ => return Err(invalid("Event feed changed-word mask differs")),
        };
        let mut columns = mask;
        while columns != 0 {
            let column = columns.trailing_zeros() as usize;
            columns &= columns - 1;
            let value = changed_word(input, words[column])?;
            if value == words[column] {
                return Err(invalid("Event feed unchanged word stored as a change"));
            }
            words[column] = value;
            held = held & !(1 << column) | u64::from(value.is_some()) << column;
        }
        events.push(event(row, sequence, &words, held)?);
        previous_mask = mask;
    }
    Ok(events)
}

fn changed_word(input: &mut Decoder<'_>, previous: Option<u64>) -> io::Result<Option<u64>> {
    match input.u8()? {
        0 => return Ok(None),
        1 => {}
        _ => return Err(invalid("invalid optional integer tag")),
    }
    let encoded = input.varint()?;
    let difference = ((encoded >> 1) as i128) ^ -((encoded & 1) as i128);
    if difference.unsigned_abs() > u128::from(u64::MAX) {
        return Err(invalid("numeric difference exceeds native field range"));
    }
    let value = i128::from(previous.unwrap_or(0))
        .checked_add(difference)
        .ok_or_else(|| invalid("numeric delta addition overflow"))?;
    u64::try_from(value)
        .map(Some)
        .map_err(|_| invalid("numeric delta exceeds native field range"))
}

struct Read<'w> {
    words: &'w Words,
    read: u64,
}

impl Read<'_> {
    fn optional_word(&mut self, at: usize) -> Option<u64> {
        self.read |= 1 << at;
        self.words[at]
    }
    fn required(&mut self, at: usize) -> io::Result<u64> {
        self.optional_word(at)
            .ok_or_else(|| invalid("Event feed column operand absent"))
    }
    fn word(&mut self, at: usize) -> io::Result<u32> {
        u32::try_from(self.required(at)?).map_err(|_| invalid("Event feed column exceeds u32"))
    }
    fn optional(&mut self, at: usize) -> io::Result<Option<u32>> {
        self.optional_word(at)
            .map(|n| u32::try_from(n).map_err(|_| invalid("Event feed column exceeds u32")))
            .transpose()
    }
    fn country(&mut self, at: usize) -> io::Result<EventFeedCountry> {
        Ok(EventFeedCountry {
            reference: self.word(at)?,
            id: self.word(at + 1)?,
            instance: self.word(at + 2)?,
        })
    }
    fn byte(&mut self, at: usize) -> io::Result<u8> {
        u8::try_from(self.required(at)?).map_err(|_| invalid("Event feed column exceeds u8"))
    }
}

impl ChangeOperands for Read<'_> {
    fn operand(&mut self) -> io::Result<u32> {
        self.word(31)
    }
    fn decision(&mut self) -> io::Result<decisions::DecisionChange> {
        let operation = self.byte(32)?;
        let (container, flags, ordinal) = (self.byte(33)?, self.byte(34)?, self.word(35)?);
        let operation = decisions::Operation::of(operation)?;
        Ok(decisions::DecisionChange {
            operation,
            container,
            flags,
            ordinal,
            political_power: if operation == decisions::Operation::Rebuild {
                self.optional_word(36).map(|n| n as i64)
            } else {
                None
            },
        })
    }
}

fn event(
    row: &EventFeedHistoryRow,
    sequence: u64,
    words: &Words,
    held: u64,
) -> io::Result<EventFeedEvent> {
    fn route(value: u8) -> io::Result<EventFeedRoute> {
        EventFeedRoute::decode(&mut Decoder::new(&[value]))
    }
    let mut read = Read { words, read: 0 };
    let age = read.word(0)?;
    let hour = i32::try_from(i64::from(row.read_hour) - i64::from(age))
        .map_err(|_| invalid("Event feed relative hour exceeds i32"))?;
    let source = EventFeedSource::decode(&mut Decoder::new(&[read.byte(1)?]))?;
    let actor = read.country(2)?;
    let target = read.country(5)?;
    let cause = if words[8].is_some() {
        Recorded::Value(EventFeedCause {
            route: route(read.byte(8)?)?,
            within: route(read.byte(9)?)?,
            conference: read.optional_word(10),
            state: read.optional(11)?,
            ally: if words[12].is_some() {
                Some(read.country(12)?)
            } else {
                None
            },
            reason: read.optional(15)?,
            flags: read.byte(16)?,
        })
    } else {
        Recorded::NotRecorded
    };
    let script = if words[17].is_some() {
        let flags = read.word(17)?;
        let mut script = EventFeedScript {
            token_start: read.word(18)?,
            token_len: read.word(19)?,
            scope_start: read.word(20)?,
            scope_len: read.word(21)?,
            native_event: if words[22].is_some() {
                Some(EventFeedEventIdentity {
                    kind: read.word(22)?,
                    id: read.word(23)?,
                })
            } else {
                None
            },
            instance: read.optional(24)?,
            option: read.optional(25)?.map(signed_value),
            country_target: read.optional(26)?,
            numeric_target: read.optional(27)?.map(signed_value),
            lifecycle: read.optional(28)?.map(signed_value),
            days: read.optional(29)?.map(signed_value),
            scope_unrecorded: flags & (1 << 5) != 0,
            token_unrecorded: flags & (1 << 6) != 0,
            change: None,
        };
        if words[30].is_some() {
            let code = read.byte(30)?;
            script.change = Some(EventFeedScriptChange::of(code, &mut read)?);
        }
        if script.flags() != flags {
            return Err(invalid("Event feed script column flags differ"));
        }
        Some(script)
    } else {
        None
    };
    if held & !read.read != 0 {
        return Err(invalid("Event feed unused column operand"));
    }
    Ok(EventFeedEvent {
        sequence,
        generation: row.generation,
        hour,
        source,
        actor,
        target,
        cause,
        script,
    })
}
