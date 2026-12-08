use crate::{
    AudioConfig, EncoderControl, Finished, Nv12Frame, Quality, VideoConfig, VideoSink, WorkerCommand, color,
    transport::{ChildOptions, OwnedChild, cancelled, hidden_command},
};
use std::{
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

pub const WORKER_ARG: &str = "--video-encoder-worker";
pub const PROTOCOL_VERSION: u32 = 2;
const MAGIC: &[u8; 8] = b"BPVENC\x01\n";
const MAGIC_SCAN_LIMIT: usize = 1 << 20;
const MAX_TEXT: u32 = 64 * 1024;

const OPEN: u8 = b'O';
const VIDEO: u8 = b'V';
const AUDIO: u8 = b'A';
const FINISH: u8 = b'F';
const READY: u8 = b'R';
const LABEL: u8 = b'L';
const DONE: u8 = b'D';
const ERROR: u8 = b'E';

pub fn is_worker_invocation(mut args: impl Iterator<Item = std::ffi::OsString>) -> bool {
    args.nth(1).is_some_and(|arg| arg == WORKER_ARG)
}

pub fn run_worker() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    match serve(BufReader::with_capacity(1 << 20, stdin.lock()), stdout.lock()) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            1
        }
    }
}

fn header(out: &mut Vec<u8>, tag: u8, len: usize) -> io::Result<()> {
    let len = u32::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "encoder message exceeds 4 GiB"))?;
    out.push(tag);
    out.extend_from_slice(&len.to_le_bytes());
    Ok(())
}

fn message(tag: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(payload.len() + 5);
    header(&mut out, tag, payload.len())?;
    out.extend_from_slice(payload);
    Ok(out)
}

fn read_header(input: &mut impl Read) -> io::Result<Option<(u8, u32)>> {
    let mut head = [0u8; 5];
    match input.read_exact(&mut head) {
        Ok(()) => Ok(Some((head[0], u32::from_le_bytes([head[1], head[2], head[3], head[4]])))),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_text(input: &mut impl Read, len: u32) -> io::Result<String> {
    if len > MAX_TEXT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "encoder message text is too long"));
    }
    let mut text = vec![0u8; len as usize];
    input.read_exact(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

struct Open {
    config: VideoConfig,
    audio: Option<AudioConfig>,
    stage: PathBuf,
}

fn encode_open(config: &VideoConfig, audio: Option<AudioConfig>, stage: &Path) -> io::Result<Vec<u8>> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    for value in [config.width, config.height, config.fps] {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    payload.push(match config.quality {
        Quality::Standard => 0,
        Quality::High => 1,
        Quality::Maximum => 2,
    });
    let audio_config = audio.unwrap_or_default();
    payload.push(u8::from(audio.is_some()));
    payload.extend_from_slice(&audio_config.sample_rate.to_le_bytes());
    payload.extend_from_slice(&audio_config.channels.to_le_bytes());
    payload.extend_from_slice(&audio_config.bitrate.to_le_bytes());
    let (rate, bps) = match config.rate {
        crate::Rate::Quality => (0u8, 0u32),
        crate::Rate::Capped(bps) => (1, bps),
        crate::Rate::Constant => (2, 0),
    };
    payload.push(rate);
    payload.extend_from_slice(&bps.to_le_bytes());
    payload.push(u8::from(config.software));
    let stage = std::path::absolute(stage)?;
    payload.extend_from_slice(stage.as_os_str().as_encoded_bytes());
    message(OPEN, &payload)
}

fn decode_open(payload: &[u8]) -> io::Result<Open> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "malformed encoder open message");
    let u32_at = |at: usize| payload.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad);
    let version = u32_at(0)?;
    if version != PROTOCOL_VERSION {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("encoder protocol {version} is not {PROTOCOL_VERSION}")));
    }
    let quality = match payload.get(16).ok_or_else(bad)? {
        0 => Quality::Standard,
        1 => Quality::High,
        2 => Quality::Maximum,
        _ => return Err(bad()),
    };
    let has_audio = *payload.get(17).ok_or_else(bad)? == 1;
    let channels = payload.get(22..24).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(bad)?;
    let audio = AudioConfig { sample_rate: u32_at(18)?, channels, bitrate: u32_at(24)? };
    let rate = match payload.get(28).ok_or_else(bad)? {
        0 => crate::Rate::Quality,
        1 => crate::Rate::Capped(u32_at(29)?),
        2 => crate::Rate::Constant,
        _ => return Err(bad()),
    };
    let software = *payload.get(33).ok_or_else(bad)? == 1;
    let path = payload.get(34..).ok_or_else(bad)?;
    let text = std::str::from_utf8(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "encoder stage path is not valid text"))?;
    Ok(Open {
        config: VideoConfig {
            width: u32_at(4)?,
            height: u32_at(8)?,
            fps: u32_at(12)?,
            quality,
            backend: crate::BackendChoice::MediaFoundation,
            ffmpeg_path: None,
            rate,
            software,
        },
        audio: has_audio.then_some(audio),
        stage: PathBuf::from(text),
    })
}

pub fn serve(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    output.write_all(MAGIC)?;
    output.flush()?;
    let reply = |output: &mut dyn Write, tag: u8, payload: &[u8]| -> io::Result<()> {
        output.write_all(&message(tag, payload)?)?;
        output.flush()
    };
    let Some((tag, len)) = read_header(&mut input)? else {
        return Ok(());
    };
    if tag != OPEN || len > MAX_TEXT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the encoder worker expected an open message"));
    }
    let mut payload = vec![0u8; len as usize];
    input.read_exact(&mut payload)?;
    let open = decode_open(&payload)?;
    let result = serve_open(open, &mut input, &mut output, &reply);
    if let Err(error) = &result {
        let _ = reply(&mut output, ERROR, error.to_string().as_bytes());
    }
    result
}

#[cfg(windows)]
fn serve_open(open: Open, input: &mut impl Read, output: &mut impl Write, reply: &dyn Fn(&mut dyn Write, u8, &[u8]) -> io::Result<()>) -> io::Result<()> {
    if let Some(audio) = open.audio {
        audio.validate()?;
    }
    let mut encoder = crate::mf::MfEncoder::open(open.config, open.audio, open.stage)?;
    reply(output, READY, encoder.label().as_bytes())?;
    loop {
        let Some((tag, len)) = read_header(input)? else {
            encoder.abort();
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the encoder's input closed before it finished"));
        };
        let step = match tag {
            VIDEO if len as usize == encoder.frame_bytes() => encoder.push_video_with(|dst| input.read_exact(dst)).and_then(|label| match label {
                Some(label) => reply(output, LABEL, label.as_bytes()),
                None => Ok(()),
            }),
            VIDEO => Err(io::Error::new(io::ErrorKind::InvalidData, format!("video frame holds {len} bytes, not {}", encoder.frame_bytes()))),
            AUDIO => encoder.push_audio_with(len as usize, |dst| input.read_exact(dst)),
            FINISH => {
                let never = AtomicBool::new(false);
                let finished = encoder.finish(&never)?;
                let mut payload = Vec::new();
                payload.extend_from_slice(&finished.frames.to_le_bytes());
                payload.extend_from_slice(&finished.audio_frames.to_le_bytes());
                payload.extend_from_slice(finished.backend.as_bytes());
                return reply(output, DONE, &payload);
            }
            other => Err(io::Error::new(io::ErrorKind::InvalidData, format!("unknown encoder message {other}"))),
        };
        if let Err(error) = step {
            let (frames, audio) = encoder.counts();
            encoder.abort();
            return Err(io::Error::other(format!("{error} (after {frames} frames and {audio} audio sample frames)")));
        }
    }
}

#[cfg(not(windows))]
fn serve_open(open: Open, _input: &mut impl Read, _output: &mut impl Write, _reply: &dyn Fn(&mut dyn Write, u8, &[u8]) -> io::Result<()>) -> io::Result<()> {
    let _ = std::fs::remove_file(&open.stage);
    Err(io::Error::new(io::ErrorKind::Unsupported, "Windows Media Foundation is only available on Windows"))
}

enum Reply {
    Ready(String),
    Label(String),
    Done { frames: u64, audio_frames: u64, label: String },
    Error(String),
    Gone(String),
}

fn read_replies(stdout: impl Read + Send + 'static, replies: mpsc::Sender<Reply>) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut input = BufReader::new(stdout);
        let mut seen = 0usize;
        let mut matched = 0usize;
        let mut byte = [0u8; 1];
        while matched < MAGIC.len() {
            if seen >= MAGIC_SCAN_LIMIT || input.read_exact(&mut byte).is_err() {
                let _ = replies.send(Reply::Gone("the encoder worker exited before it started".to_owned()));
                return;
            }
            seen += 1;
            matched = if byte[0] == MAGIC[matched] {
                matched + 1
            } else {
                usize::from(byte[0] == MAGIC[0])
            };
        }
        loop {
            let reply = match read_header(&mut input) {
                Ok(Some((READY, len))) => read_text(&mut input, len).map(Reply::Ready),
                Ok(Some((LABEL, len))) => read_text(&mut input, len).map(Reply::Label),
                Ok(Some((ERROR, len))) => read_text(&mut input, len).map(Reply::Error),
                Ok(Some((DONE, len))) if len >= 16 => {
                    let mut counts = [0u8; 16];
                    input.read_exact(&mut counts).and_then(|()| read_text(&mut input, len - 16)).map(|label| Reply::Done {
                        frames: u64::from_le_bytes(counts[..8].try_into().unwrap_or_default()),
                        audio_frames: u64::from_le_bytes(counts[8..].try_into().unwrap_or_default()),
                        label,
                    })
                }
                Ok(Some((tag, _))) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("unknown worker reply {tag}"))),
                Ok(None) => {
                    let _ = replies.send(Reply::Gone("the encoder worker exited".to_owned()));
                    return;
                }
                Err(error) => Err(error),
            };
            match reply {
                Ok(reply) => {
                    if replies.send(reply).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    let _ = replies.send(Reply::Gone(format!("the encoder worker's replies broke off: {error}")));
                    return;
                }
            }
        }
    })
}

pub struct WorkerSink {
    child: Option<OwnedChild>,
    control: EncoderControl,
    replies: mpsc::Receiver<Reply>,
    reader: Option<JoinHandle<()>>,
    stage: PathBuf,
    label: String,
    width: u32,
    height: u32,
    rgba_bytes: usize,
    frames: u64,
    audio_frames: u64,
    finished: bool,
}

impl WorkerSink {
    pub fn open(command: &WorkerCommand, config: &VideoConfig, audio: Option<AudioConfig>, stage: &Path, control: EncoderControl) -> io::Result<Self> {
        config.validate()?;
        let open = encode_open(config, audio, stage)?;
        let mut cmd = hidden_command(&command.program);
        cmd.args(&command.args).envs(command.env.iter().map(|(k, v)| (k, v)));
        let mut child = OwnedChild::spawn(cmd, ChildOptions { stdout: true, stderr_lines: None })
            .map_err(|error| io::Error::other(format!("Couldn’t start the Media Foundation encoder worker: {error}")))?;
        control.adopt(child.killer())?;
        let (tx, replies) = mpsc::channel();
        let stdout = child.take_stdout().ok_or_else(|| io::Error::other("the encoder worker has no output pipe"))?;
        let reader = read_replies(stdout, tx);
        let mut sink = Self {
            child: Some(child),
            control,
            replies,
            reader: Some(reader),
            stage: stage.to_path_buf(),
            label: crate::Backend::MediaFoundation.name().to_owned(),
            width: config.width,
            height: config.height,
            rgba_bytes: config.rgba_frame_bytes()?,
            frames: 0,
            audio_frames: 0,
            finished: false,
        };
        if let Err(error) = sink.child.as_mut().map_or(Ok(()), |child| child.send(open)) {
            return Err(sink.fail(error));
        }
        match sink.replies.recv() {
            Ok(Reply::Ready(label)) => {
                sink.label = label;
                Ok(sink)
            }
            Ok(Reply::Error(message)) => Err(sink.fail(io::Error::other(message))),
            Ok(Reply::Gone(message)) => Err(sink.fail(io::Error::other(message))),
            Ok(_) => Err(sink.fail(io::Error::other("the encoder worker answered out of order"))),
            Err(_) => Err(sink.fail(io::Error::other("the encoder worker exited before it started"))),
        }
    }

    fn worker_error(&mut self) -> Option<String> {
        loop {
            match self.replies.try_recv() {
                Ok(Reply::Label(label)) => self.label = label,
                Ok(Reply::Error(message) | Reply::Gone(message)) => return Some(message),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    fn fail(&mut self, error: io::Error) -> io::Error {
        self.finished = true;
        let exit = self.child.take().map(OwnedChild::kill_and_wait);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.control.release();
        crate::remove_stage(&self.stage);
        if self.control.is_terminated() {
            return cancelled();
        }
        let reported = self.worker_error();
        match (reported, exit) {
            (Some(message), _) => io::Error::other(message),
            (None, Some(exit)) if !exit.stderr.is_empty() => io::Error::other(exit.describe("The Media Foundation encoder worker")),
            _ => error,
        }
    }

    fn send(&mut self, tag: u8, len: usize, fill: impl FnOnce(&mut Vec<u8>)) -> io::Result<()> {
        if let Some(message) = self.worker_error() {
            return Err(self.fail(io::Error::other(message)));
        }
        let Some(child) = self.child.as_mut() else {
            return Err(io::Error::other("the Media Foundation encoder worker is closed"));
        };
        let mut buffer = child.buffer();
        header(&mut buffer, tag, len)?;
        fill(&mut buffer);
        debug_assert_eq!(buffer.len(), len + 5);
        if let Err(error) = child.send(buffer) {
            return Err(self.fail(error));
        }
        Ok(())
    }

    fn finish_inner(&mut self) -> io::Result<Finished> {
        self.send(FINISH, 0, |_| {})?;
        if let Some(child) = self.child.as_mut() {
            child.close_input();
        }
        let reply = loop {
            match self.replies.recv() {
                Ok(Reply::Label(label)) => self.label = label,
                Ok(other) => break other,
                Err(_) => break Reply::Gone("the encoder worker exited".to_owned()),
            }
        };
        match reply {
            Reply::Done { frames, audio_frames, label } if frames == self.frames && audio_frames == self.audio_frames => {
                let exit = self.child.take().map(OwnedChild::wait);
                if let Some(reader) = self.reader.take() {
                    let _ = reader.join();
                }
                self.control.release();
                if self.control.is_terminated() {
                    return Err(self.fail(cancelled()));
                }
                if exit.as_ref().is_some_and(|exit| !exit.success()) {
                    let exit = exit.map(|exit| exit.describe("The Media Foundation encoder worker")).unwrap_or_default();
                    return Err(self.fail(io::Error::other(exit)));
                }
                self.finished = true;
                Ok(Finished { path: self.stage.clone(), frames, audio_frames, backend: label })
            }
            Reply::Done { frames, audio_frames, .. } => Err(self.fail(io::Error::other(format!(
                "the encoder worker wrote {frames} frames and {audio_frames} audio sample frames; {} and {} were sent",
                self.frames, self.audio_frames
            )))),
            Reply::Error(message) | Reply::Gone(message) => Err(self.fail(io::Error::other(message))),
            Reply::Ready(_) | Reply::Label(_) => Err(self.fail(io::Error::other("the encoder worker answered out of order"))),
        }
    }
}

impl Drop for WorkerSink {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.fail(cancelled());
        }
    }
}

impl VideoSink for WorkerSink {
    fn push_video_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        if rgba.len() != self.rgba_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Expected {} RGBA bytes, got {}", self.rgba_bytes, rgba.len())));
        }
        let (width, height) = (self.width as usize, self.height as usize);
        let len = color::nv12_planes_tight(width, height)?;
        let mut nv12 = Vec::new();
        color::rgba_to_nv12_bt709(rgba, width, height, &mut nv12);
        self.send(VIDEO, len, |buffer| buffer.extend_from_slice(&nv12))?;
        self.frames += 1;
        Ok(())
    }

    fn push_video_nv12(&mut self, frame: &Nv12Frame<'_>) -> io::Result<()> {
        frame.validate([self.width, self.height])?;
        let len = color::nv12_planes_tight(self.width as usize, self.height as usize)?;
        self.send(VIDEO, len, |buffer| frame.write_tight(buffer))?;
        self.frames += 1;
        Ok(())
    }

    fn push_audio_stereo_i16(&mut self, pcm: &[i16]) -> io::Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        if pcm.len() % 2 != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Stereo PCM chunk must hold an even number of samples"));
        }
        self.send(AUDIO, pcm.len() * 2, |buffer| buffer.extend(pcm.iter().flat_map(|sample| sample.to_le_bytes())))?;
        self.audio_frames += (pcm.len() / 2) as u64;
        Ok(())
    }

    fn frames_written(&self) -> u64 {
        self.frames
    }

    fn audio_frames_written(&self) -> u64 {
        self.audio_frames
    }

    fn backend_name(&self) -> &str {
        &self.label
    }

    fn finish(mut self: Box<Self>) -> io::Result<Finished> {
        self.finish_inner()
    }

    fn finish_cancellable(mut self: Box<Self>, cancel: &AtomicBool) -> io::Result<Finished> {
        if cancel.load(Ordering::Acquire) {
            self.abort();
            return Err(cancelled());
        }
        let control = self.control.clone();
        crate::transport::terminate_when(cancel, &control, || self.finish_inner())
    }

    fn abort(mut self: Box<Self>) {
        if !self.finished {
            let _ = self.fail(cancelled());
        }
    }

    fn control(&self) -> Option<EncoderControl> {
        Some(self.control.clone())
    }

    fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().map(OwnedChild::pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_message_carries_the_rate_control_and_the_software_choice() {
        let stage = std::env::temp_dir().join("bp-open-message.mp4.stage");
        for (rate, software) in [(crate::Rate::Quality, false), (crate::Rate::Capped(750_000), true), (crate::Rate::Constant, true)] {
            let config = VideoConfig { rate, software, ..VideoConfig::new([1280, 720], 30, Quality::Standard, crate::BackendChoice::MediaFoundation, None) };
            let message = encode_open(&config, None, &stage).unwrap();
            let open = decode_open(&message[5..]).unwrap();
            assert_eq!((open.config, open.stage), (config, std::path::absolute(&stage).unwrap()));
        }
    }
}
