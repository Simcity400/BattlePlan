use crate::color::ColorSignal;
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

const MAX_SPS_BYTES: u64 = 4096;
const TABLE_CHUNK_ENTRIES: usize = 1024;
pub const AAC_FRAME_SAMPLES: u64 = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBox {
    pub kind: [u8; 4],
    pub offset: u64,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mp4Summary {
    pub boxes: Vec<TopBox>,
    pub moov_before_mdat: bool,
    pub has_avc1: bool,
    pub has_mp4a: bool,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackTable {
    pub handler: [u8; 4],
    pub codec: Option<[u8; 4]>,
    pub timescale: u32,
    pub media_duration: u64,
    pub sample_count: u64,
    pub timed_samples: u64,
    pub timed_duration: u64,
    pub min_delta: Option<u32>,
    pub max_delta: Option<u32>,
    pub width: u16,
    pub height: u16,
    pub sample_rate: u32,
    pub channels: u16,
    pub colr: Option<ColorSignal>,
    pub stream_color: Option<ColorSignal>,
    pub edit_media_time: Option<i64>,
    pub edit_duration: Option<u64>,
}

impl TrackTable {
    pub fn presented_duration(&self, movie_timescale: u32) -> u64 {
        match self.edit_duration {
            Some(edit) if movie_timescale > 0 => {
                u64::try_from(u128::from(edit) * u128::from(self.timescale) / u128::from(movie_timescale)).unwrap_or(u64::MAX)
            }
            _ => self.timed_duration.saturating_sub(self.edit_media_time.and_then(|t| u64::try_from(t).ok()).unwrap_or(0)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaTables {
    pub boxes: Vec<TopBox>,
    pub moov_before_mdat: bool,
    pub movie_timescale: u32,
    pub movie_duration: u64,
    pub video: Option<TrackTable>,
    pub audio: Option<TrackTable>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaExpectation {
    pub frames: u64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub audio_frames: Option<u64>,
    pub color: ColorSignal,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Copy, Debug)]
struct BoxHeader {
    kind: [u8; 4],
    start: u64,
    body: u64,
    end: u64,
}

struct Walker<R> {
    inner: R,
}

impl<R: Read + Seek> Walker<R> {
    fn at(&mut self, pos: u64) -> io::Result<()> {
        self.inner.seek(SeekFrom::Start(pos)).map(|_| ())
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut out = [0u8; N];
        self.inner.read_exact(&mut out).map_err(|error| if error.kind() == io::ErrorKind::UnexpectedEof { invalid("MP4 table is truncated") } else { error })?;
        Ok(out)
    }

    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }

    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_be_bytes(self.bytes()?))
    }

    fn header(&mut self, start: u64, parent_end: u64) -> io::Result<Option<BoxHeader>> {
        if start == parent_end {
            return Ok(None);
        }
        if start.checked_add(8).is_none_or(|end| end > parent_end) {
            return Err(invalid("MP4 box header runs past its parent"));
        }
        self.at(start)?;
        let size32 = self.u32()?;
        let kind = self.bytes::<4>()?;
        let (body, size) = match size32 {
            0 => (start + 8, parent_end - start),
            1 => {
                if start + 16 > parent_end {
                    return Err(invalid("truncated 64-bit MP4 box header"));
                }
                (start + 16, self.u64()?)
            }
            other => (start + 8, u64::from(other)),
        };
        let end = start.checked_add(size).ok_or_else(|| invalid("MP4 box size overflows"))?;
        if end < body || end > parent_end {
            return Err(invalid(format!("MP4 box {} has an invalid size", String::from_utf8_lossy(&kind))));
        }
        Ok(Some(BoxHeader { kind, start, body, end }))
    }

    fn children(&mut self, body: u64, end: u64, mut visit: impl FnMut(&mut Self, BoxHeader) -> io::Result<()>) -> io::Result<()> {
        let mut pos = body;
        while let Some(child) = self.header(pos, end)? {
            visit(self, child)?;
            pos = child.end;
        }
        Ok(())
    }

    fn require(&self, header: BoxHeader, from: u64, bytes: u64) -> io::Result<()> {
        if from.checked_add(bytes).is_none_or(|need| need > header.end) {
            return Err(invalid(format!("MP4 {} table is truncated", String::from_utf8_lossy(&header.kind))));
        }
        Ok(())
    }
}

fn top_boxes<R: Read + Seek>(walker: &mut Walker<R>, len: u64) -> io::Result<Vec<TopBox>> {
    let mut boxes = Vec::new();
    walker.children(0, len, |_, header| {
        boxes.push(TopBox { kind: header.kind, offset: header.start, size: header.end - header.start });
        Ok(())
    })?;
    Ok(boxes)
}

pub fn read_sample_tables(path: &Path) -> io::Result<MediaTables> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut walker = Walker { inner: BufReader::with_capacity(64 * 1024, file) };
    let boxes = top_boxes(&mut walker, len)?;
    if boxes.iter().any(|b| &b.kind == b"moof") {
        return Err(invalid("fragmented MP4 is unsupported for export"));
    }
    let mut chunks = Vec::new();
    let moov = boxes.iter().position(|b| &b.kind == b"moov");
    let mdat = boxes.iter().position(|b| &b.kind == b"mdat");
    let mut tables = MediaTables { moov_before_mdat: matches!((moov, mdat), (Some(m), Some(d)) if m < d), ..MediaTables::default() };
    if let Some(index) = moov {
        let moov = boxes[index].clone();
        let header = walker.header(moov.offset, moov.offset + moov.size)?.ok_or_else(|| invalid("empty moov box"))?;
        walker.children(header.body, header.end, |w, child| {
            match &child.kind {
                b"mvhd" => {
                    let (timescale, duration) = read_time_header(w, child)?;
                    tables.movie_timescale = timescale;
                    tables.movie_duration = duration;
                }
                b"trak" => {
                    let track = read_track(w, child, &mut chunks)?;
                    let slot = match &track.handler {
                        b"vide" => &mut tables.video,
                        b"soun" => &mut tables.audio,
                        _ => return Ok(()),
                    };
                    if slot.is_some() {
                        return Err(invalid(format!("the file holds more than one {} track", String::from_utf8_lossy(&track.handler))));
                    }
                    *slot = Some(track);
                }
                _ => {}
            }
            Ok(())
        })?;
    }
    check_chunk_ranges(&mut walker, &boxes, &mut chunks)?;
    tables.boxes = boxes;
    Ok(tables)
}

fn read_time_header<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader) -> io::Result<(u32, u64)> {
    w.at(header.body)?;
    let version = w.u8()?;
    let _flags = w.bytes::<3>()?;
    if version == 1 {
        w.require(header, header.body, 32)?;
        let _times = w.bytes::<16>()?;
        Ok((w.u32()?, w.u64()?))
    } else {
        w.require(header, header.body, 20)?;
        let _times = w.bytes::<8>()?;
        Ok((w.u32()?, u64::from(w.u32()?)))
    }
}

fn read_track<R: Read + Seek>(w: &mut Walker<R>, trak: BoxHeader, chunks: &mut Vec<Chunk>) -> io::Result<TrackTable> {
    let mut track = TrackTable::default();
    let mut stsz = None;
    let mut stsc = None;
    let mut offsets = None;
    let mut stts = false;
    w.children(trak.body, trak.end, |w, child| match &child.kind {
        b"edts" => w.children(child.body, child.end, |w, edit| {
            if &edit.kind == b"elst" {
                read_edit_list(w, edit, &mut track)?;
            }
            Ok(())
        }),
        b"mdia" => w.children(child.body, child.end, |w, part| match &part.kind {
            b"mdhd" => {
                let (timescale, duration) = read_time_header(w, part)?;
                track.timescale = timescale;
                track.media_duration = duration;
                Ok(())
            }
            b"hdlr" => {
                w.require(part, part.body, 12)?;
                w.at(part.body + 8)?;
                track.handler = w.bytes()?;
                Ok(())
            }
            b"minf" => w.children(part.body, part.end, |w, info| {
                if &info.kind != b"stbl" {
                    return Ok(());
                }
                w.children(info.body, info.end, |w, table| {
                    match &table.kind {
                        b"stsd" => read_sample_description(w, table, &mut track)?,
                        b"stts" => {
                            read_time_to_sample(w, table, &mut track)?;
                            stts = true;
                        }
                        b"stsz" | b"stz2" => {
                            if stsz.is_some() {
                                return Err(invalid("the track has more than one sample size table"));
                            }
                            stsz = Some(read_sample_sizes(w, table)?);
                        }
                        b"stsc" => {
                            if stsc.replace(table).is_some() {
                                return Err(invalid("the track has more than one sample-to-chunk table"));
                            }
                        }
                        b"stco" | b"co64" => {
                            if offsets.replace(table).is_some() {
                                return Err(invalid("the track has more than one chunk offset table"));
                            }
                        }
                        _ => {}
                    }
                    Ok(())
                })
            }),
            _ => Ok(()),
        }),
        _ => Ok(()),
    })?;
    if !matches!(&track.handler, b"vide" | b"soun") {
        return Ok(track);
    }
    let label = String::from_utf8_lossy(&track.handler).into_owned();
    if !stts {
        return Err(invalid(format!("the {label} track has no time-to-sample table")));
    }
    let sizes = stsz.ok_or_else(|| invalid(format!("the {label} track has no sample size table")))?;
    track.sample_count = sizes.count;
    if track.sample_count != track.timed_samples {
        return Err(invalid(format!(
            "the {label} track's sample size table counts {} samples but its timing table counts {}",
            track.sample_count, track.timed_samples
        )));
    }
    if track.timescale == 0 {
        return Err(invalid(format!("the {label} track has no timescale")));
    }
    if track.sample_count != 0 {
        let mapping = stsc.ok_or_else(|| invalid(format!("the {label} track has no sample-to-chunk table")))?;
        let offsets = offsets.ok_or_else(|| invalid(format!("the {label} track has no chunk offset table")))?;
        read_chunks(w, mapping, offsets, sizes, chunks)?;
    }
    Ok(track)
}

fn read_edit_list<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader, track: &mut TrackTable) -> io::Result<()> {
    w.require(header, header.body, 8)?;
    w.at(header.body)?;
    let version = w.u8()?;
    let _flags = w.bytes::<3>()?;
    let count = u64::from(w.u32()?);
    let entry = if version == 1 { 20 } else { 12 };
    w.require(header, header.body + 8, count.checked_mul(entry).ok_or_else(|| invalid("edit list size overflows"))?)?;
    let mut total = 0u64;
    for _ in 0..count {
        let (duration, media_time) = if version == 1 { (w.u64()?, w.u64()? as i64) } else { (u64::from(w.u32()?), i64::from(w.u32()? as i32)) };
        let _rate = w.u32()?;
        if media_time >= 0 {
            track.edit_media_time.get_or_insert(media_time);
            total = total.checked_add(duration).ok_or_else(|| invalid("edit list duration overflows"))?;
        }
    }
    if track.edit_media_time.is_some() {
        track.edit_duration = Some(total);
    }
    Ok(())
}

fn read_time_to_sample<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader, track: &mut TrackTable) -> io::Result<()> {
    w.require(header, header.body, 8)?;
    w.at(header.body + 4)?;
    let count = u64::from(w.u32()?);
    w.require(header, header.body + 8, count.checked_mul(8).ok_or_else(|| invalid("stts size overflows"))?)?;
    let mut chunk = vec![0u8; TABLE_CHUNK_ENTRIES * 8];
    let mut left = count;
    while left > 0 {
        let take = usize::try_from(left.min(TABLE_CHUNK_ENTRIES as u64)).unwrap_or(TABLE_CHUNK_ENTRIES);
        w.inner.read_exact(&mut chunk[..take * 8]).map_err(|_| invalid("MP4 stts table is truncated"))?;
        for entry in chunk[..take * 8].chunks_exact(8) {
            let samples = u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]);
            let delta = u32::from_be_bytes([entry[4], entry[5], entry[6], entry[7]]);
            if samples == 0 {
                continue;
            }
            track.timed_samples = track.timed_samples.checked_add(u64::from(samples)).ok_or_else(|| invalid("stts sample count overflows"))?;
            track.timed_duration = u64::from(samples)
                .checked_mul(u64::from(delta))
                .and_then(|span| track.timed_duration.checked_add(span))
                .ok_or_else(|| invalid("stts duration overflows"))?;
            track.min_delta = Some(track.min_delta.map_or(delta, |min| min.min(delta)));
            track.max_delta = Some(track.max_delta.map_or(delta, |max| max.max(delta)));
        }
        left -= take as u64;
    }
    Ok(())
}

struct SampleSizes {
    count: u64,
    data: u64,
    uniform: u32,
    bits: u8,
}

fn read_sample_sizes<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader) -> io::Result<SampleSizes> {
    w.require(header, header.body, 12)?;
    w.at(header.body + 4)?;
    let (uniform, bits) = if &header.kind == b"stz2" {
        let field = w.bytes::<4>()?[3];
        if !matches!(field, 4 | 8 | 16) {
            return Err(invalid(format!("stz2 field size {field} is not 4, 8 or 16 bits")));
        }
        (0, field)
    } else {
        (w.u32()?, 32)
    };
    let count = u64::from(w.u32()?);
    let data = header.body + 12;
    if uniform == 0 {
        w.require(header, data, (count * u64::from(bits)).div_ceil(8))?;
    }
    Ok(SampleSizes { count, data, uniform, bits })
}

struct Chunk {
    start: u64,
    end: u64,
    run_samples: u32,
}

fn table_count<R: Read + Seek>(w: &mut Walker<R>, table: BoxHeader, entry_bytes: u64) -> io::Result<u32> {
    w.require(table, table.body, 8)?;
    w.at(table.body + 4)?;
    let count = w.u32()?;
    w.require(table, table.body + 8, u64::from(count) * entry_bytes)?;
    Ok(count)
}

fn read_chunks<R: Read + Seek>(
    w: &mut Walker<R>,
    mapping: BoxHeader,
    offsets: BoxHeader,
    sizes: SampleSizes,
    chunks: &mut Vec<Chunk>,
) -> io::Result<()> {
    let wide = &offsets.kind == b"co64";
    let count = table_count(w, offsets, if wide { 8 } else { 4 })?;
    if count == 0 || u64::from(count) > sizes.count {
        return Err(invalid("invalid number of chunks for the track's samples"));
    }
    let base = chunks.len();
    for _ in 0..count {
        let start = if wide { w.u64()? } else { u64::from(w.u32()?) };
        chunks.push(Chunk { start, end: start, run_samples: 0 });
    }
    let track = &mut chunks[base..];
    let mut previous = 0;
    for _ in 0..table_count(w, mapping, 12)? {
        let first = w.u32()?;
        let samples = w.u32()?;
        let description = w.u32()?;
        if first <= previous || first > count || samples == 0 {
            return Err(invalid("invalid sample-to-chunk run"));
        }
        if description != 1 {
            return Err(invalid("chunk refers to an unsupported sample description"));
        }
        track[(first - 1) as usize].run_samples = samples;
        previous = first;
    }
    if track[0].run_samples == 0 {
        return Err(invalid("sample-to-chunk table does not cover the first chunk"));
    }

    w.at(sizes.data)?;
    let mut per_chunk = 0;
    let mut sample = 0;
    let mut packed = 0;
    for chunk in track {
        if chunk.run_samples != 0 {
            per_chunk = u64::from(chunk.run_samples);
        }
        let next = sample + per_chunk;
        if next > sizes.count {
            return Err(invalid("chunks refer to more samples than the sample size table holds"));
        }
        let mut bytes = per_chunk * u64::from(sizes.uniform);
        if sizes.uniform == 0 {
            for index in sample..next {
                let size = match sizes.bits {
                    4 if index % 2 == 0 => {
                        packed = w.u8()?;
                        u32::from(packed >> 4)
                    }
                    4 => u32::from(packed & 15),
                    8 => u32::from(w.u8()?),
                    16 => u32::from(w.u16()?),
                    _ => w.u32()?,
                };
                if size == 0 {
                    return Err(invalid("the track contains an empty sample"));
                }
                bytes += u64::from(size);
            }
        }
        chunk.end = chunk.start.checked_add(bytes).ok_or_else(|| invalid("chunk offset overflows"))?;
        sample = next;
    }
    if sample != sizes.count {
        return Err(invalid("the track has samples outside its chunks"));
    }
    Ok(())
}

fn check_chunk_ranges<R: Read + Seek>(w: &mut Walker<R>, boxes: &[TopBox], chunks: &mut [Chunk]) -> io::Result<()> {
    chunks.sort_unstable_by_key(|chunk| chunk.start);
    let mut media = boxes.iter().filter(|b| &b.kind == b"mdat");
    let mut payload = 0..0;
    let mut previous_end = 0;
    for chunk in chunks {
        if chunk.start < previous_end {
            return Err(invalid("MP4 media chunks overlap"));
        }
        while chunk.start >= payload.end {
            let mdat = media.next().ok_or_else(|| invalid("chunk offset is outside the MP4 media data"))?;
            let header = w.header(mdat.offset, mdat.offset + mdat.size)?.ok_or_else(|| invalid("missing mdat header"))?;
            payload = header.body..header.end;
        }
        if chunk.start < payload.start || chunk.end > payload.end {
            return Err(invalid("chunk runs outside the MP4 media data"));
        }
        previous_end = chunk.end;
    }
    Ok(())
}

fn read_sample_description<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader, track: &mut TrackTable) -> io::Result<()> {
    w.require(header, header.body, 8)?;
    w.at(header.body + 4)?;
    if w.u32()? == 0 {
        return Err(invalid("the sample description table is empty"));
    }
    let Some(entry) = w.header(header.body + 8, header.end)? else {
        return Err(invalid("the sample description table is empty"));
    };
    track.codec = Some(entry.kind);
    match &entry.kind {
        b"avc1" | b"avc3" => {
            w.require(entry, entry.body, 78)?;
            w.at(entry.body + 24)?;
            track.width = w.u16()?;
            track.height = w.u16()?;
            w.children(entry.body + 78, entry.end, |w, child| {
                match &child.kind {
                    b"avcC" => track.stream_color = read_avc_config(w, child)?,
                    b"colr" => track.colr = read_colr(w, child)?,
                    _ => {}
                }
                Ok(())
            })?;
        }
        b"mp4a" => {
            w.require(entry, entry.body, 28)?;
            w.at(entry.body + 16)?;
            track.channels = w.u16()?;
            w.at(entry.body + 24)?;
            track.sample_rate = w.u32()? >> 16;
        }
        _ => {}
    }
    Ok(())
}

fn read_colr<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader) -> io::Result<Option<ColorSignal>> {
    w.require(header, header.body, 4)?;
    w.at(header.body)?;
    let kind = w.bytes::<4>()?;
    if &kind != b"nclx" && &kind != b"nclc" {
        return Ok(None);
    }
    w.require(header, header.body, if &kind == b"nclx" { 11 } else { 10 })?;
    let code = |v: u16| u8::try_from(v).unwrap_or(u8::MAX);
    let primaries = code(w.u16()?);
    let transfer = code(w.u16()?);
    let matrix = code(w.u16()?);
    let full_range = &kind == b"nclx" && w.u8()? & 0x80 != 0;
    Ok(Some(ColorSignal { primaries, transfer, matrix, full_range }))
}

fn read_avc_config<R: Read + Seek>(w: &mut Walker<R>, header: BoxHeader) -> io::Result<Option<ColorSignal>> {
    w.require(header, header.body, 6)?;
    w.at(header.body + 5)?;
    if w.u8()? & 0x1f == 0 {
        return Ok(None);
    }
    w.require(header, header.body + 6, 2)?;
    let len = u64::from(w.u16()?);
    if len > MAX_SPS_BYTES {
        return Err(invalid("the H.264 sequence parameter set is implausibly large"));
    }
    w.require(header, header.body + 8, len)?;
    let mut sps = vec![0u8; usize::try_from(len).unwrap_or(0)];
    w.inner.read_exact(&mut sps)?;
    sps_color(&sps)
}

struct Bits {
    bytes: Vec<u8>,
    pos: usize,
}

impl Bits {
    fn new(nal: &[u8]) -> Self {
        let mut bytes = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &b in nal {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            bytes.push(b);
        }
        Self { bytes, pos: 0 }
    }

    fn bit(&mut self) -> io::Result<u32> {
        let byte = self.bytes.get(self.pos / 8).ok_or_else(|| invalid("the H.264 sequence parameter set is truncated"))?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Ok(u32::from(bit))
    }

    fn bits(&mut self, n: u32) -> io::Result<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Ok(v)
    }

    fn ue(&mut self) -> io::Result<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return Err(invalid("the H.264 sequence parameter set has an invalid code"));
            }
        }
        Ok((1u32 << zeros) - 1 + self.bits(zeros)?)
    }

    fn se(&mut self) -> io::Result<i32> {
        let k = self.ue()?;
        Ok(if k % 2 == 1 { (k / 2 + 1) as i32 } else { -((k / 2) as i32) })
    }
}

pub fn sps_color(nal: &[u8]) -> io::Result<Option<ColorSignal>> {
    let mut b = Bits::new(nal);
    let _nal_header = b.bits(8)?;
    let profile = b.bits(8)?;
    let _constraints = b.bits(8)?;
    let _level = b.bits(8)?;
    let _id = b.ue()?;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        let chroma = b.ue()?;
        if chroma == 3 {
            let _separate = b.bit()?;
        }
        let _luma_depth = b.ue()?;
        let _chroma_depth = b.ue()?;
        let _bypass = b.bit()?;
        if b.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if b.bit()? == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let (mut last, mut next) = (8i32, 8i32);
                    for _ in 0..size {
                        if next != 0 {
                            next = (last + b.se()? + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    let _frame_num = b.ue()?;
    match b.ue()? {
        0 => {
            let _poc_lsb = b.ue()?;
        }
        1 => {
            let _always_zero = b.bit()?;
            let _non_ref = b.se()?;
            let _top_bottom = b.se()?;
            for _ in 0..b.ue()? {
                let _offset = b.se()?;
            }
        }
        _ => {}
    }
    let _refs = b.ue()?;
    let _gaps = b.bit()?;
    let _width = b.ue()?;
    let _height = b.ue()?;
    if b.bit()? == 0 {
        let _adaptive = b.bit()?;
    }
    let _direct = b.bit()?;
    if b.bit()? == 1 {
        for _ in 0..4 {
            let _crop = b.ue()?;
        }
    }
    if b.bit()? == 0 {
        return Ok(None);
    }
    if b.bit()? == 1 && b.bits(8)? == 255 {
        let _sar = b.bits(32)?;
    }
    if b.bit()? == 1 {
        let _overscan = b.bit()?;
    }
    if b.bit()? == 0 {
        return Ok(None);
    }
    let _format = b.bits(3)?;
    let full_range = b.bit()? == 1;
    if b.bit()? == 0 {
        return Ok(Some(ColorSignal { primaries: 2, transfer: 2, matrix: 2, full_range }));
    }
    let primaries = b.bits(8)? as u8;
    let transfer = b.bits(8)? as u8;
    let matrix = b.bits(8)? as u8;
    Ok(Some(ColorSignal { primaries, transfer, matrix, full_range }))
}

pub fn verify_media(path: &Path, expect: &MediaExpectation) -> Result<MediaTables, String> {
    let shown = path.display();
    let tables = read_sample_tables(path).map_err(|error| format!("{shown} could not be read back: {error}"))?;
    if !tables.moov_before_mdat {
        return Err(format!("{shown} is not fast-start: its index follows the media data"));
    }
    let video = tables.video.as_ref().ok_or_else(|| format!("{shown} has no video track"))?;
    if !matches!(video.codec.as_ref(), Some(b"avc1" | b"avc3")) {
        return Err(format!("{shown} video is not H.264"));
    }
    if video.sample_count != expect.frames {
        return Err(format!("{shown} holds {} video frames; {} were scheduled and accepted", video.sample_count, expect.frames));
    }
    if (u32::from(video.width), u32::from(video.height)) != (expect.width, expect.height) {
        return Err(format!("{shown} is {}x{}, not {}x{}", video.width, video.height, expect.width, expect.height));
    }
    if video.max_delta.zip(video.min_delta).is_some_and(|(max, min)| max - min > 1) {
        return Err(format!("{shown} video is not constant frame rate"));
    }
    let timescale = u128::from(video.timescale);
    let span = u128::from(video.timed_duration) * u128::from(expect.fps);
    let want = u128::from(expect.frames) * timescale;
    if span.abs_diff(want) * 2 > timescale {
        return Err(format!(
            "{shown} video lasts {:.4} s; {} frames at {} fps last {:.4} s",
            video.timed_duration as f64 / video.timescale as f64,
            expect.frames,
            expect.fps,
            expect.frames as f64 / f64::from(expect.fps)
        ));
    }
    let signalled = video.stream_color.or(video.colr).ok_or_else(|| format!("{shown} does not signal its colour encoding"))?;
    for found in [video.stream_color, video.colr].into_iter().flatten() {
        if found != expect.color {
            return Err(format!("{shown} signals {}; expected {}", found.describe(), expect.color.describe()));
        }
    }
    debug_assert_eq!(signalled, expect.color);
    match (expect.audio_frames, tables.audio.as_ref()) {
        (None, None) => {}
        (None, Some(_)) => return Err(format!("{shown} has an audio track that was not asked for")),
        (Some(_), None) => return Err(format!("{shown} has no audio track")),
        (Some(pcm), Some(audio)) => {
            if audio.codec.as_ref() != Some(b"mp4a") {
                return Err(format!("{shown} audio is not AAC"));
            }
            if audio.sample_rate != crate::AUDIO_SAMPLE_RATE || audio.channels != crate::AUDIO_CHANNELS {
                return Err(format!("{shown} audio is {} Hz {} ch, not 44,100 Hz stereo", audio.sample_rate, audio.channels));
            }
            let presented = u128::from(audio.presented_duration(tables.movie_timescale)) * u128::from(crate::AUDIO_SAMPLE_RATE)
                / u128::from(audio.timescale);
            if presented.abs_diff(u128::from(pcm)) > u128::from(AAC_FRAME_SAMPLES) {
                return Err(format!("{shown} audio presents {presented} sample frames; {pcm} were accepted"));
            }
        }
    }
    Ok(tables)
}

pub fn inspect_mp4(path: &Path) -> io::Result<Mp4Summary> {
    let tables = read_sample_tables(path)?;
    let duration_ms = (tables.movie_timescale > 0)
        .then(|| u64::try_from(u128::from(tables.movie_duration) * 1000 / u128::from(tables.movie_timescale)).unwrap_or(u64::MAX));
    Ok(Mp4Summary {
        moov_before_mdat: tables.moov_before_mdat,
        has_avc1: tables.video.as_ref().is_some_and(|v| matches!(v.codec.as_ref(), Some(b"avc1" | b"avc3"))),
        has_mp4a: tables.audio.as_ref().is_some_and(|a| a.codec.as_ref() == Some(b"mp4a")),
        duration_ms,
        boxes: tables.boxes,
    })
}

pub fn relocate_moov_before_mdat(path: &Path) -> io::Result<()> {
    let never = std::sync::atomic::AtomicBool::new(false);
    relocate_moov_before_mdat_cancellable(path, &never)
}

pub fn relocate_moov_before_mdat_cancellable(path: &Path, cancel: &std::sync::atomic::AtomicBool) -> io::Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(crate::transport::cancelled());
    }
    let boxes = {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        top_boxes(&mut Walker { inner: BufReader::new(file) }, len)?
    };
    let Some(moov) = boxes.iter().find(|b| &b.kind == b"moov").cloned() else {
        return Ok(());
    };
    let Some(first_mdat) = boxes.iter().find(|b| &b.kind == b"mdat").cloned() else {
        return Ok(());
    };
    if moov.offset < first_mdat.offset {
        return Ok(());
    }
    let moov_len = usize::try_from(moov.size).map_err(|_| invalid("MP4 moov box exceeds addressable memory"))?;
    let mut moov_bytes = vec![0u8; moov_len];
    let file_len = {
        let mut src = File::open(path)?;
        let len = src.metadata()?.len();
        src.seek(SeekFrom::Start(moov.offset))?;
        src.read_exact(&mut moov_bytes)?;
        len
    };

    patch_chunk_offsets(&mut moov_bytes, first_mdat.offset, moov.offset, moov.size)?;

    let tmp_path = crate::stage_sidecar(path, crate::FASTSTART_SIDECAR);
    let write_res = (|| -> io::Result<()> {
        let mut src = File::open(path)?;
        let mut dst = fs::OpenOptions::new().write(true).create_new(true).open(&tmp_path)?;
        copy_range(&mut src, &mut dst, 0, first_mdat.offset, cancel)?;
        dst.write_all(&moov_bytes)?;
        copy_range(&mut src, &mut dst, first_mdat.offset, moov.offset - first_mdat.offset, cancel)?;
        let moov_end = moov.offset + moov.size;
        if file_len > moov_end {
            copy_range(&mut src, &mut dst, moov_end, file_len - moov_end, cancel)?;
        }
        dst.flush()?;
        Ok(())
    })();
    if let Err(error) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        let _ = fs::remove_file(&tmp_path);
        return Err(crate::transport::cancelled());
    }
    let _ = fs::remove_file(path);
    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    Ok(())
}

fn copy_range(src: &mut File, dst: &mut File, start: u64, mut remaining: u64, cancel: &std::sync::atomic::AtomicBool) -> io::Result<()> {
    src.seek(SeekFrom::Start(start))?;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::transport::cancelled());
        }
        let take = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        src.read_exact(&mut buf[..take])?;
        dst.write_all(&buf[..take])?;
        remaining -= take as u64;
    }
    Ok(())
}

fn patch_chunk_offsets(bytes: &mut [u8], insert_offset: u64, moov_offset: u64, delta: u64) -> io::Result<()> {
    patch_children(bytes, 0, bytes.len(), insert_offset, moov_offset, delta)
}

fn patch_children(bytes: &mut [u8], start: usize, end: usize, insert_offset: u64, moov_offset: u64, delta: u64) -> io::Result<()> {
    let mut pos = start;
    while pos + 8 <= end {
        let size32 = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
        let kind = [bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]];
        let (header, size) = match size32 {
            0 => (8usize, end - pos),
            1 => {
                if pos + 16 > end {
                    return Err(invalid("truncated 64-bit box inside moov"));
                }
                let ext = u64::from_be_bytes([
                    bytes[pos + 8],
                    bytes[pos + 9],
                    bytes[pos + 10],
                    bytes[pos + 11],
                    bytes[pos + 12],
                    bytes[pos + 13],
                    bytes[pos + 14],
                    bytes[pos + 15],
                ]);
                (16usize, usize::try_from(ext).map_err(|_| invalid("oversized box inside moov"))?)
            }
            other => (8usize, other as usize),
        };
        if size < header || pos + size > end {
            return Err(invalid("invalid child box inside moov"));
        }
        let body_start = pos + header;
        let box_end = pos + size;
        let count_at = |bytes: &[u8]| -> io::Result<usize> {
            if body_start + 8 > box_end {
                return Err(invalid("truncated chunk offset box"));
            }
            Ok(u32::from_be_bytes([bytes[body_start + 4], bytes[body_start + 5], bytes[body_start + 6], bytes[body_start + 7]]) as usize)
        };
        match &kind {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" | b"dinf" | b"udta" => {
                patch_children(bytes, body_start, box_end, insert_offset, moov_offset, delta)?;
            }
            b"stco" => {
                let count = count_at(bytes)?;
                let entries_start = body_start + 8;
                if count.checked_mul(4).is_none_or(|len| entries_start + len > box_end) {
                    return Err(invalid("truncated stco entries"));
                }
                for i in 0..count {
                    let at = entries_start + i * 4;
                    let off = u64::from(u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]));
                    if off >= insert_offset && off < moov_offset {
                        let shifted = off
                            .checked_add(delta)
                            .and_then(|v| u32::try_from(v).ok())
                            .ok_or_else(|| invalid("stco offset exceeds 32-bit range"))?;
                        bytes[at..at + 4].copy_from_slice(&shifted.to_be_bytes());
                    }
                }
            }
            b"co64" => {
                let count = count_at(bytes)?;
                let entries_start = body_start + 8;
                if count.checked_mul(8).is_none_or(|len| entries_start + len > box_end) {
                    return Err(invalid("truncated co64 entries"));
                }
                for i in 0..count {
                    let at = entries_start + i * 8;
                    let mut raw = [0u8; 8];
                    raw.copy_from_slice(&bytes[at..at + 8]);
                    let off = u64::from_be_bytes(raw);
                    if off >= insert_offset && off < moov_offset {
                        let shifted = off.checked_add(delta).ok_or_else(|| invalid("co64 offset overflow"))?;
                        bytes[at..at + 8].copy_from_slice(&shifted.to_be_bytes());
                    }
                }
            }
            _ => {}
        }
        pos = box_end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let size = (8 + payload.len()) as u32;
        [&size.to_be_bytes()[..], kind, payload].concat()
    }

    fn full(kind: &[u8; 4], version: u8, payload: &[u8]) -> Vec<u8> {
        make_box(kind, &[&[version, 0, 0, 0][..], payload].concat())
    }

    struct BitWriter {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl BitWriter {
        fn put(&mut self, value: u32, n: u32) {
            for i in (0..n).rev() {
                if self.bits % 8 == 0 {
                    self.bytes.push(0);
                }
                let bit = ((value >> i) & 1) as u8;
                let last = self.bytes.len() - 1;
                self.bytes[last] |= bit << (7 - self.bits % 8);
                self.bits += 1;
            }
        }

        fn ue(&mut self, value: u32) {
            let code = value + 1;
            let len = 32 - code.leading_zeros();
            self.put(0, len - 1);
            self.put(code, len);
        }
    }

    fn sps(signal: Option<ColorSignal>) -> Vec<u8> {
        let mut w = BitWriter { bytes: Vec::new(), bits: 0 };
        w.put(0x67, 8);
        w.put(100, 8);
        w.put(0, 8);
        w.put(40, 8);
        w.ue(0);
        w.ue(1);
        w.ue(0);
        w.ue(0);
        w.put(0, 1);
        w.put(0, 1);
        w.ue(0);
        w.ue(0);
        w.ue(0);
        w.ue(2);
        w.put(0, 1);
        w.ue(19);
        w.ue(10);
        w.put(1, 1);
        w.put(1, 1);
        w.put(0, 1);
        match signal {
            None => w.put(0, 1),
            Some(signal) => {
                w.put(1, 1);
                w.put(0, 1);
                w.put(0, 1);
                w.put(1, 1);
                w.put(5, 3);
                w.put(u32::from(signal.full_range), 1);
                w.put(1, 1);
                w.put(u32::from(signal.primaries), 8);
                w.put(u32::from(signal.transfer), 8);
                w.put(u32::from(signal.matrix), 8);
            }
        }
        w.put(0, 1);
        w.put(1, 1);
        w.bytes
    }

    struct Clip {
        frames: u32,
        delta: u32,
        timescale: u32,
        sizes_listed: u32,
        signal: Option<ColorSignal>,
        audio: Option<(u32, i32, u32)>,
    }

    fn movie(clip: &Clip, fast: bool) -> Vec<u8> {
        let ftyp = make_box(b"ftyp", b"isom\x00\x00\x02\x00isom");
        let video_bytes = clip.sizes_listed * 100;
        let audio_bytes = clip.audio.map_or(0, |(frames, ..)| frames * 9);
        let mdat = make_box(b"mdat", &vec![1; (video_bytes + audio_bytes) as usize]);
        let first_byte = ftyp.len() as u32 + 8;
        let stsc = |count: u32| {
            full(b"stsc", 0, &[1u32.to_be_bytes(), 1u32.to_be_bytes(), count.to_be_bytes(), 1u32.to_be_bytes()].concat())
        };
        let stco = full(b"stco", 0, &[1u32.to_be_bytes(), first_byte.to_be_bytes()].concat());
        let mut mvhd = vec![0u8; 96];
        mvhd[8..12].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        let mdhd = |timescale: u32, duration: u32| {
            let mut body = vec![0u8; 20];
            body[8..12].copy_from_slice(&timescale.to_be_bytes());
            body[12..16].copy_from_slice(&duration.to_be_bytes());
            full(b"mdhd", 0, &body)
        };
        let hdlr = |kind: &[u8; 4]| full(b"hdlr", 0, &[&[0u8; 4][..], kind, &[0u8; 13]].concat());
        let stts = |entries: &[(u32, u32)]| {
            let mut body = (entries.len() as u32).to_be_bytes().to_vec();
            for (count, delta) in entries {
                body.extend_from_slice(&count.to_be_bytes());
                body.extend_from_slice(&delta.to_be_bytes());
            }
            full(b"stts", 0, &body)
        };
        let stsz = |count: u32| {
            let mut body = [0u32.to_be_bytes(), count.to_be_bytes()].concat();
            for _ in 0..count {
                body.extend_from_slice(&100u32.to_be_bytes());
            }
            full(b"stsz", 0, &body)
        };
        let mut visual = [0u8; 78];
        visual[24..26].copy_from_slice(&320u16.to_be_bytes());
        visual[26..28].copy_from_slice(&180u16.to_be_bytes());
        let sps = sps(clip.signal);
        let avcc = make_box(b"avcC", &[&[1, 100, 0, 40, 0xff, 0xe1][..], &(sps.len() as u16).to_be_bytes(), &sps, &[0]].concat());
        let colr = make_box(b"colr", &[&b"nclx"[..], &1u16.to_be_bytes(), &1u16.to_be_bytes(), &1u16.to_be_bytes(), &[0]].concat());
        let avc1 = make_box(b"avc1", &[&visual[..], &avcc, &colr].concat());
        let stsd = full(b"stsd", 0, &[&1u32.to_be_bytes()[..], &avc1].concat());
        let stbl = make_box(b"stbl", &[stsd, stts(&[(clip.frames, clip.delta)]), stsz(clip.sizes_listed), stsc(clip.frames), stco].concat());
        let video = make_box(
            b"trak",
            &make_box(b"mdia", &[mdhd(clip.timescale, clip.frames * clip.delta), hdlr(b"vide"), make_box(b"minf", &stbl)].concat()),
        );
        let mut tracks = video;
        if let Some((frames, priming, presented)) = clip.audio {
            let mut sound = vec![0u8; 28];
            sound[16..18].copy_from_slice(&2u16.to_be_bytes());
            sound[24..28].copy_from_slice(&(44_100u32 << 16).to_be_bytes());
            let stsd = full(b"stsd", 0, &[&1u32.to_be_bytes()[..], &make_box(b"mp4a", &sound)].concat());
            let stz2 = full(b"stz2", 0, &[&[0, 0, 0, 8][..], &frames.to_be_bytes(), &vec![9u8; frames as usize]].concat());
            let audio_start = u64::from(first_byte + video_bytes);
            let co64 = full(b"co64", 0, &[&1u32.to_be_bytes()[..], &audio_start.to_be_bytes()].concat());
            let stbl = make_box(b"stbl", &[stsd, stts(&[(frames, 1024)]), stz2, stsc(frames), co64].concat());
            let elst = full(b"elst", 0, &[&1u32.to_be_bytes()[..], &presented.to_be_bytes(), &priming.to_be_bytes(), &0x0001_0000u32.to_be_bytes()].concat());
            tracks.extend(make_box(
                b"trak",
                &[
                    make_box(b"edts", &elst),
                    make_box(b"mdia", &[mdhd(44_100, frames * 1024), hdlr(b"soun"), make_box(b"minf", &stbl)].concat()),
                ]
                .concat(),
            ));
        }
        let mut moov = make_box(b"moov", &[full(b"mvhd", 0, &mvhd), tracks].concat());
        if fast {
            let shift = moov.len() as u64;
            patch_chunk_offsets(&mut moov, ftyp.len() as u64, (ftyp.len() + mdat.len()) as u64, shift).unwrap();
            [ftyp, moov, mdat].concat()
        } else {
            [ftyp, mdat, moov].concat()
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bp-mp4-tables-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn expect(frames: u64, audio: Option<u64>) -> MediaExpectation {
        MediaExpectation { frames, fps: 30, width: 320, height: 180, audio_frames: audio, color: ColorSignal::BT709_LIMITED }
    }

    #[test]
    fn sample_tables_count_frames_and_audio_and_refuse_broken_or_mismatched_files() {
        let dir = scratch("tables");
        let path = dir.join("clip.mp4");
        let good = Clip { frames: 30, delta: 512, timescale: 15_360, sizes_listed: 30, signal: Some(ColorSignal::BT709_LIMITED), audio: Some((44, 1024, 1000)) };
        fs::write(&path, movie(&good, true)).unwrap();
        let tables = verify_media(&path, &expect(30, Some(44_100))).unwrap();
        let video = tables.video.unwrap();
        assert_eq!((video.sample_count, video.timed_duration, video.timescale), (30, 15_360, 15_360));
        assert_eq!(video.stream_color, Some(ColorSignal::BT709_LIMITED));
        assert_eq!(video.colr, Some(ColorSignal::BT709_LIMITED));
        let audio = tables.audio.unwrap();
        assert_eq!((audio.sample_count, audio.edit_media_time, audio.presented_duration(1000)), (44, Some(1024), 44_100));

        assert!(verify_media(&path, &expect(29, Some(44_100))).unwrap_err().contains("holds 30 video frames; 29"));
        assert!(verify_media(&path, &expect(30, None)).unwrap_err().contains("audio track that was not asked for"));
        assert!(verify_media(&path, &expect(30, Some(40_000))).unwrap_err().contains("presents 44100 sample frames; 40000"));

        let valid = movie(&good, true);
        let body = |kind: &[u8; 4]| valid.windows(4).position(|word| word == kind).unwrap() + 4;
        let mut accepted = Vec::new();
        let mut reject = |case, bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            if verify_media(&path, &expect(30, Some(44_100))).is_ok() {
                accepted.push(case);
            }
        };
        for kind in [b"stsc", b"stco", b"co64"] {
            let mut missing = valid.clone();
            missing[body(kind) - 4..body(kind)].copy_from_slice(b"free");
            reject(std::str::from_utf8(kind).unwrap(), &missing);
        }
        let mut short = valid.clone();
        let media = body(b"mdat");
        short.truncate(media + 4);
        short[media - 8..media - 4].copy_from_slice(&12u32.to_be_bytes());
        reject("short media payload", &short);
        let mut wrong_offset = valid.clone();
        wrong_offset[body(b"stco") + 8..body(b"stco") + 12].copy_from_slice(&(media as u32 - 1).to_be_bytes());
        reject("chunk starts inside header", &wrong_offset);
        let mut wrong_count = valid.clone();
        wrong_count[body(b"stsc") + 12..body(b"stsc") + 16].copy_from_slice(&29u32.to_be_bytes());
        reject("unmapped sample", &wrong_count);
        let mut overflow = valid.clone();
        overflow[body(b"co64") + 8..body(b"co64") + 16].copy_from_slice(&u64::MAX.to_be_bytes());
        reject("chunk offset overflows", &overflow);
        let mut overlap = valid.clone();
        overlap[body(b"co64") + 8..body(b"co64") + 16].copy_from_slice(&(media as u64).to_be_bytes());
        reject("audio overlaps video", &overlap);
        let mut truncated = valid.clone();
        truncated[body(b"stco") + 4..body(b"stco") + 8].copy_from_slice(&u32::MAX.to_be_bytes());
        reject("truncated chunk table", &truncated);
        let mut fragmented = valid.clone();
        fragmented.extend(make_box(b"moof", &[]));
        reject("unverified movie fragments", &fragmented);
        assert!(accepted.is_empty(), "invalid chunks passed verification: {accepted:?}");

        fs::write(&path, movie(&good, false)).unwrap();
        assert!(verify_media(&path, &expect(30, Some(44_100))).unwrap_err().contains("not fast-start"));

        fs::write(&path, movie(&Clip { sizes_listed: 29, ..good }, true)).unwrap();
        let mismatch = read_sample_tables(&path).unwrap_err().to_string();
        assert!(mismatch.contains("counts 29 samples but its timing table counts 30"), "{mismatch}");

        let mut cut = movie(&Clip { frames: 30, delta: 512, timescale: 15_360, sizes_listed: 30, signal: Some(ColorSignal::BT709_LIMITED), audio: None }, false);
        cut.truncate(cut.len() - 40);
        assert!(read_sample_tables(&path.with_file_name("missing.mp4")).is_err());
        fs::write(&path, &cut).unwrap();
        assert_eq!(read_sample_tables(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);

        let unsignalled = Clip { frames: 30, delta: 512, timescale: 15_360, sizes_listed: 30, signal: Some(ColorSignal { primaries: 6, transfer: 6, matrix: 6, full_range: true }), audio: None };
        fs::write(&path, movie(&unsignalled, true)).unwrap();
        assert!(verify_media(&path, &expect(30, None)).unwrap_err().contains("matrix BT.601, full range"));

        let long = Clip { frames: 30, delta: 600, timescale: 15_360, sizes_listed: 30, signal: Some(ColorSignal::BT709_LIMITED), audio: None };
        fs::write(&path, movie(&long, true)).unwrap();
        assert!(verify_media(&path, &expect(30, None)).unwrap_err().contains("video lasts 1.1719 s"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sps_colour_is_read_from_the_stream_or_reported_absent() {
        assert_eq!(sps_color(&sps(Some(ColorSignal::BT709_LIMITED))).unwrap(), Some(ColorSignal::BT709_LIMITED));
        assert_eq!(sps_color(&sps(None)).unwrap(), None);
        assert!(sps_color(&[0x67, 100]).is_err());
    }

    #[test]
    fn relocating_the_index_moves_moov_before_mdat_and_shifts_chunk_offsets() {
        let dir = scratch("relocate");
        let ftyp = make_box(b"ftyp", b"isom\x00\x00\x02\x00isom");
        let mdat = make_box(b"mdat", &[1, 2, 3, 4]);
        let mut mvhd = vec![0u8; 96];
        mvhd[8..12].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[12..16].copy_from_slice(&2500u32.to_be_bytes());
        let mdat_payload_offset = (ftyp.len() + 8) as u32;
        let stco = full(b"stco", 0, &[1u32.to_be_bytes(), mdat_payload_offset.to_be_bytes()].concat());
        let moov = make_box(b"moov", &[full(b"mvhd", 0, &mvhd), make_box(b"trak", &make_box(b"mdia", &make_box(b"minf", &make_box(b"stbl", &stco))))].concat());
        let relocate = dir.join("relocate.mp4");
        fs::write(&relocate, [&ftyp[..], &mdat[..], &moov[..]].concat()).unwrap();
        assert!(!inspect_mp4(&relocate).is_ok_and(|s| s.moov_before_mdat));
        relocate_moov_before_mdat(&relocate).unwrap();
        let raw = fs::read(&relocate).unwrap();
        let stco_at = raw.windows(4).position(|w| w == b"stco").unwrap();
        let shifted = u32::from_be_bytes(raw[stco_at + 12..stco_at + 16].try_into().unwrap()) as usize;
        assert_eq!(&raw[shifted..shifted + 4], &[1, 2, 3, 4]);
        let boxes = top_boxes(&mut Walker { inner: std::io::Cursor::new(&raw) }, raw.len() as u64).unwrap();
        assert_eq!(boxes.iter().map(|b| b.kind).collect::<Vec<_>>(), [*b"ftyp", *b"moov", *b"mdat"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
