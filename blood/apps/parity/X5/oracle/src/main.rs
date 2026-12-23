//! What the app's own libraries answer, one line for each case. `x5-oracle answers CASES OUT`, `x5-oracle pixels LIST FOLDER`.
#![allow(clippy::all, clippy::pedantic, dead_code, unused)]
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

mod native {
    pub enum Failure { Undecodable(String), Unsupported(String), Undefined(String), Device(String), OverBudget(String) }
    fn oversized(width: u32, height: u32) -> Result<(), Failure> {
        if width > 16384 || height > 16384 { Err(Failure::Device(format!("too large {width}x{height}"))) } else { Ok(()) }
    }
    #[path = "../../../content-reader-image/src/native/libjpeg.rs"]
    pub mod libjpeg;
    #[path = "../../../content-reader-image/src/native/libjpeg_idct.rs"]
    mod libjpeg_idct;
    pub fn jpeg(bytes: &[u8]) -> Result<(usize, usize, usize, bool, Vec<u8>), String> {
        match libjpeg::decode(bytes) {
            Ok(d) => Ok((d.width, d.height, d.components, d.cmyk, d.samples)),
            Err(libjpeg::Stop::Fatal(w)) | Err(libjpeg::Stop::Undefined(w)) | Err(libjpeg::Stop::Device(w)) | Err(libjpeg::Stop::OverBudget(w)) => Err(w),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().fold(String::new(), |mut text, byte| { write!(text, "{byte:02x}").unwrap(); text })
}

fn floats(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_bits().to_le_bytes()).collect()
}

/// A damaged Vorbis file can make sums that are no number. Rust leaves the bits of such a NaN open, so all count as one.
fn plain(mut samples: Vec<f32>) -> Vec<f32> {
    for s in &mut samples { if s.is_nan() { *s = f32::from_bits(0x7fc0_0000) } }
    samples
}

/// `flip:AT:MASK`, `cut:LENGTH`, `add:BYTE:COUNT`, `fill:AT:COUNT:BYTE`, joined by `;`. Places count modulo the length.
fn changed(mut bytes: Vec<u8>, recipe: &str) -> Vec<u8> {
    for step in recipe.split(';').filter(|s| !s.is_empty() && *s != "-") {
        let parts: Vec<&str> = step.split(':').collect();
        let n = |i: usize| parts[i].parse::<usize>().unwrap();
        match parts[0] {
            "flip" => if !bytes.is_empty() { let at = n(1) % bytes.len(); bytes[at] ^= n(2) as u8 },
            "cut" => { let l = n(1).min(bytes.len()); bytes.truncate(l) }
            "add" => bytes.extend(std::iter::repeat_n(n(1) as u8, n(2))),
            "fill" => if !bytes.is_empty() { let at = n(1) % bytes.len(); let end = (at + n(2)).min(bytes.len()); bytes[at..end].fill(n(3) as u8) },
            other => panic!("recipe {other}"),
        }
    }
    bytes
}

fn option<'a>(arg: &'a str, name: &str) -> Option<&'a str> {
    arg.split(',').find_map(|part| part.strip_prefix(name)).and_then(|rest| if rest.is_empty() { Some("") } else { rest.strip_prefix('=') })
}

trait Source: std::io::BufRead + std::io::Seek {}
impl<T: std::io::BufRead + std::io::Seek> Source for T {}

fn png_decoder(bytes: &[u8], arg: &str) -> png::Decoder<Box<dyn Source>> {
    let whole = Cursor::new(bytes.to_vec());
    let source: Box<dyn Source> = if option(arg, "buffered").is_some() { Box::new(std::io::BufReader::new(whole)) } else { Box::new(whole) };
    let mut decoder = png::Decoder::new(source);
    let mut t = png::Transformations::IDENTITY;
    if option(arg, "expand").is_some() { t |= png::Transformations::EXPAND }
    if option(arg, "alpha").is_some() { t |= png::Transformations::ALPHA }
    if option(arg, "strip").is_some() { t |= png::Transformations::STRIP_16 }
    decoder.set_transformations(t);
    if let Some(limit) = option(arg, "limit") { decoder.set_limits(png::Limits { bytes: limit.parse().unwrap() }) }
    if option(arg, "notexts").is_some() { decoder.set_ignore_text_chunk(true) }
    decoder
}

fn png_read(bytes: &[u8], arg: &str) -> Result<String, String> {
    let kind = |e: png::DecodingError| match e {
        png::DecodingError::IoError(e) => format!("io {e}"),
        png::DecodingError::Format(e) => format!("format {e}"),
        png::DecodingError::Parameter(e) => format!("parameter {e}"),
        png::DecodingError::LimitsExceeded => "limits".to_owned(),
    };
    let mut decoder = png_decoder(bytes, arg);
    if option(arg, "header").is_some() {
        let h = decoder.read_header_info().map_err(kind)?;
        return Ok(format!("{} {} {:?} {} {}", h.width, h.height, h.color_type, h.bit_depth as u8, h.interlaced));
    }
    let mut reader = decoder.read_info().map_err(kind)?;
    if option(arg, "check").is_some() {
        while reader.next_row().map_err(kind)?.is_some() {}
        return Ok("whole".to_owned());
    }
    let size = reader.output_buffer_size().ok_or("no size")?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(kind)?;
    buf.truncate(info.buffer_size());
    Ok(format!("{} {} {:?} {} {} {}", info.width, info.height, info.color_type, info.bit_depth as u8, info.line_size, hex(&buf)))
}

fn picture(bytes: &[u8], arg: &str) -> Result<String, String> {
    use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};
    let format = match arg {
        "tga" => Some(ImageFormat::Tga), "bmp" => Some(ImageFormat::Bmp), "ico" => Some(ImageFormat::Ico), "png" => Some(ImageFormat::Png),
        _ => image::guess_format(bytes).ok(),
    };
    let Some(format) = format else { return Ok("unknown".into()) };
    if !matches!(format, ImageFormat::Bmp | ImageFormat::Ico | ImageFormat::Png | ImageFormat::Tga) { return Ok(format!("{format:?}")) }
    let kind = |e: ImageError| match e { ImageError::Limits(_) => format!("{format:?} limits {e}"), _ => format!("{format:?} other {e}") };
    let decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder().map_err(kind)?;
    let (w, h) = decoder.dimensions();
    let head = format!("{format:?} {w} {h} {} {}", decoder.color_type() == image::ColorType::Rgba8, decoder.total_bytes());
    if w == 0 || h == 0 || w > 16384 || h > 16384 { return Ok(head) }
    let mut memory = image::Limits::default();
    if memory.reserve(decoder.total_bytes()).is_err() { return Ok(format!("{head} too much")) }
    let image = DynamicImage::from_decoder(decoder).map_err(kind)?;
    Ok(format!("{head} {}", hex(image.into_rgba8().as_raw())))
}

fn pixels(bytes: &[u8]) -> (u32, u32, &[u8]) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    (word(0), word(4), &bytes[8..])
}

fn png_write(bytes: &[u8], arg: &str) -> Result<String, String> {
    let (width, height, data) = pixels(bytes);
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    let rgb = option(arg, "rgb").is_some();
    e.set_color(if rgb { png::ColorType::Rgb } else { png::ColorType::Rgba });
    e.set_depth(png::BitDepth::Eight);
    if option(arg, "fast").is_some() { e.set_compression(png::Compression::Fast) }
    if option(arg, "fastest").is_some() { e.set_compression(png::Compression::Fastest); e.set_filter(png::Filter::NoFilter) }
    if option(arg, "srgb").is_some() { e.set_source_srgb(png::SrgbRenderingIntent::Perceptual) }
    let mut w = e.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = if rgb { data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect() } else { data.to_vec() };
    w.write_image_data(&data).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(format!("{} {}", out.len(), hex(&out)))
}

/// Every frame is the same picture, turned upside down by its bytes when the frame's number is odd.
fn frame(data: &[u8], index: usize) -> Vec<u8> {
    if index % 2 == 0 { data.to_vec() } else { data.chunks_exact(4).rev().flatten().copied().collect() }
}

fn gif_write(bytes: &[u8], arg: &str) -> Result<String, String> {
    let (width, height, data) = pixels(bytes);
    let colours: usize = option(arg, "colours").unwrap().parse().unwrap();
    let frames: usize = option(arg, "frames").unwrap().parse().unwrap();
    let text = |e: gif::EncodingError| e.to_string();
    let mut encoder = gif::Encoder::new(Vec::new(), width as u16, height as u16, &[]).map_err(text)?;
    encoder.set_repeat(gif::Repeat::Infinite).map_err(text)?;
    for index in 0..frames {
        let rgba = frame(data, index);
        let quant = color_quant::NeuQuant::new(10, colours, &rgba);
        let palette = quant.color_map_rgb();
        let indices: Vec<u8> = rgba.chunks_exact(4).map(|p| quant.index_of(p) as u8).collect();
        let mut f = gif::Frame { width: width as u16, height: height as u16, delay: 3 + index as u16, palette: Some(palette), ..gif::Frame::default() };
        f.buffer = std::borrow::Cow::Owned(indices);
        encoder.write_frame(&f).map_err(text)?;
    }
    let out = encoder.into_inner().map_err(|e| e.to_string())?;
    Ok(format!("{} {}", out.len(), hex(&out)))
}

fn webp_write(bytes: &[u8], arg: &str) -> Result<String, String> {
    use webp_animation::{AnimParams, ColorMode, Encoder, EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};
    let (width, height, data) = pixels(bytes);
    let quality: f32 = option(arg, "quality").unwrap().parse().unwrap();
    let frames: usize = option(arg, "frames").unwrap().parse().unwrap();
    let frame_bytes: Option<usize> = option(arg, "size").map(|s| s.parse().unwrap());
    let text = |e: webp_animation::Error| format!("{e:?}");
    let lossy = LossyEncodingConfig { target_size: frame_bytes.unwrap_or(0), pass: if frame_bytes.is_some() { 6 } else { 1 }, ..LossyEncodingConfig::default() };
    let encoding = EncodingConfig { encoding_type: EncodingType::Lossy(lossy), quality, method: 4 };
    let options = EncoderOptions { anim_params: AnimParams { loop_count: 0 }, color_mode: ColorMode::Rgba, encoding_config: Some(encoding), ..EncoderOptions::default() };
    let mut encoder = Encoder::new_with_options((width, height), options).map_err(text)?;
    for index in 0..frames { encoder.add_frame(&frame(data, index), index as i32 * 40).map_err(text)? }
    let out = encoder.finalize(frames as i32 * 40).map_err(text)?;
    Ok(format!("{} {}", out.len(), hex(&out)))
}

/// As the ZIP reader asks for a member: sixteen KiB in, sixty-four out, until `size` bytes are there.
fn inflate(bytes: &[u8], arg: &str) -> Result<String, String> {
    use miniz_oxide::{DataFormat, MZFlush, MZStatus, inflate::stream::{InflateState, inflate}};
    let size: usize = option(arg, "size").unwrap().parse().unwrap();
    let grain: usize = option(arg, "grain").map_or(0x4000, |g| g.parse().unwrap());
    let room: usize = option(arg, "room").map_or(0x10000, |g| g.parse().unwrap());
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let (mut out, mut from, mut to, mut calls) = (Vec::new(), 0, 0, String::new());
    let mut chunk = vec![0; room];
    while out.len() < size {
        if from == to && to < bytes.len() { to = (to + grain).min(bytes.len()) }
        let want = (size - out.len()).min(chunk.len());
        let result = inflate(&mut state, &bytes[from..to], &mut chunk[..want], MZFlush::None);
        from += result.bytes_consumed;
        out.extend_from_slice(&chunk[..result.bytes_written]);
        write!(calls, "{} {} {};", result.bytes_consumed, result.bytes_written, result.status == Ok(MZStatus::Ok)).unwrap();
        if result.status != Ok(MZStatus::Ok) || (result.bytes_consumed == 0 && result.bytes_written == 0 && to == bytes.len()) { break }
    }
    Ok(format!("{} {} {}", out.len(), hex(&out), hex(calls.as_bytes())))
}

/// The app's own wrapper of libzstd, with room for the frame as `recording-format` makes it.
fn zstd(raw: &[u8], arg: &str) -> Result<String, String> {
    use engine_allocation::zstd::{Compressor, Decompressor, bound};
    let level = option(arg, "level").unwrap().parse().unwrap();
    let mut c = Compressor::new(level).unwrap();
    c.cap_window(level, option(arg, "window").unwrap().parse().unwrap()).unwrap();
    if option(arg, "far").is_some() { c.enable_ldm().unwrap() }
    c.disable_content_size().unwrap();
    let base = raw.len() / 3;
    let mut said = String::new();
    // Twice, because the app keeps its compressors.
    for _ in 0..2 {
        let (mut out, want) = match option(arg, "way").unwrap() {
            "whole" => { let mut out = Vec::with_capacity(bound(raw.len())); c.compress_append(raw, &mut out).unwrap(); (out, raw) }
            "long" => { let mut out = Vec::with_capacity((raw.len() / 8).clamp(64 << 10, 512 << 10)); c.compress_stream(raw, &mut out).unwrap(); (out, raw) }
            "on" => { let mut out = Vec::new(); assert!(c.compress_prefixed_while(&raw[..base], &raw[base..], &mut out, &mut || true).unwrap()); (out, &raw[base..]) }
            other => panic!("way {other}"),
        };
        write!(said, "{} {} ", out.len(), hex(&out)).unwrap();
        if let Some(at) = option(arg, "break") { let at = at.parse::<usize>().unwrap() % out.len(); out[at] ^= 0x10 }
        let (mut d, mut back) = (Decompressor::new().unwrap(), Vec::with_capacity(want.len()));
        let done = if option(arg, "way") == Some("on") { d.decompress_append_prefixed(&raw[..base], &out, &mut back) } else { d.decompress_append(&out, &mut back) };
        match done { Ok(_) => write!(said, "{} {} ", back.len(), hex(&back)).unwrap(), Err(e) => write!(said, "{} ", e.name()).unwrap() }
    }
    Ok(said.trim_end().to_owned())
}

fn pcm(pcm: content_reader_sound::wav::Pcm) -> String {
    format!("{} {} {:?} {} {}", pcm.rate, pcm.channels, pcm.format, pcm.samples.len(), hex(&floats(&pcm.samples)))
}

fn stream(bytes: Vec<u8>) -> Result<String, String> {
    let mut stream = content_reader_sound::ogg::open(bytes)?;
    let mut packets = 0;
    let mut said = Sha256::new();
    loop {
        match stream.decode_next() {
            Ok(Some(p)) => { packets += 1; said.update(format!("{} {} {};", p.rate, p.channels, p.samples.len())); said.update(floats(&plain(p.samples))) }
            Ok(None) => break,
            Err(why) => return Err(format!("after {packets}: {why}")),
        }
    }
    Ok(format!("{packets} packets {}", said.finalize().iter().fold(String::new(), |mut t, b| { write!(t, "{b:02x}").unwrap(); t })))
}

fn answer(kind: &str, arg: &str, bytes: Vec<u8>) -> Result<String, String> {
    match kind {
        "lz4" => { let out = lz4_flex::block::compress(&bytes); Ok(format!("{} {}", out.len(), hex(&out))) }
        "zstd" => zstd(&bytes, arg),
        "png" => png_read(&bytes, arg),
        "picture" => picture(&bytes, arg),
        "jpeg" => native::jpeg(&bytes).map(|(w, h, c, k, s)| format!("{w} {h} {c} {k} {}", hex(&s))),
        "pngwrite" => png_write(&bytes, arg),
        "gif" => gif_write(&bytes, arg),
        "webp" => webp_write(&bytes, arg),
        "inflate" => inflate(&bytes, arg),
        "wave" => content_reader_sound::wav::decode(&bytes).map(pcm).map_err(|e| e.to_string()),
        "ogg" => content_reader_sound::ogg::decode(bytes).map(|p| pcm(content_reader_sound::wav::Pcm { samples: plain(p.samples), ..p })),
        "probe" => content_reader_sound::ogg::probe(bytes).map(|()| "sound".to_owned()),
        "stream" => stream(bytes),
        other => panic!("kind {other}"),
    }
}

fn answers(cases: &str, out: &str) {
    std::panic::set_hook(Box::new(|_| {}));
    let mut said = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    let cases = std::fs::read_to_string(cases).unwrap();
    for (index, line) in cases.lines().enumerate() {
        let parts: Vec<&str> = line.split('\t').collect();
        let bytes = changed(std::fs::read(parts[2]).unwrap(), parts[3]);
        let answer = std::panic::catch_unwind(|| answer(parts[0], parts[1], bytes));
        let text = match answer { Ok(Ok(text)) => text, Ok(Err(why)) => format!("refused: {why}"), Err(_) => "panicked".to_owned() };
        writeln!(said, "{index}\t{}", text.replace('\n', "\\n")).unwrap();
    }
}

/// Raw pixels for the encoders: width and height, then RGBA. The source is any picture that `image` or our JPEG reader reads.
fn raw(list: &str, folder: &str) {
    std::fs::create_dir_all(folder).unwrap();
    for (index, line) in std::fs::read_to_string(list).unwrap().lines().enumerate() {
        let (path, crop) = line.split_once('\t').unwrap();
        let image = image::load_from_memory(&std::fs::read(path).unwrap()).unwrap().into_rgba8();
        let (w, h) = crop.split_once('x').unwrap();
        let (w, h) = (w.parse::<u32>().unwrap().min(image.width()), h.parse::<u32>().unwrap().min(image.height()));
        let part = image::imageops::crop_imm(&image, (image.width() - w) / 2, (image.height() - h) / 2, w, h).to_image();
        let mut out = Vec::new();
        out.extend(w.to_le_bytes()); out.extend(h.to_le_bytes()); out.extend(part.as_raw());
        std::fs::write(format!("{folder}/{index:03}.rgba"), out).unwrap();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["answers", cases, out] => answers(cases, out),
        ["pixels", list, folder] => raw(list, folder),
        _ => { eprintln!("usage: x5-oracle answers CASES OUT | pixels LIST FOLDER"); std::process::exit(2) }
    }
}
