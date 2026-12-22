pub mod camera;
pub mod color;
pub mod ffmpeg;
pub mod follow;
pub mod gif_loop;
mod in_order;
pub mod loops;
#[cfg(windows)]
pub mod mf;
pub mod mf_worker;
pub mod mp4_boxes;
pub mod frame_key;
pub mod schedule;
pub mod size_plan;
pub mod transport;
pub mod webp_loop;

pub use color::ColorSignal;
pub use frame_key::{FrameKey, FrameKeyKind, Work};
pub use transport::EncoderControl;

use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

pub const AUDIO_SAMPLE_RATE: u32 = 44_100;
pub(crate) const AUDIO_CHANNELS: u16 = 2;
pub const DEFAULT_AUDIO_BITRATE: u32 = 192_000;
pub(crate) const PROBE_FRAMES: u64 = 2;

pub(crate) const VIDEO_SIDECAR: &str = ".video.mp4";
pub const AUDIO_SIDECAR: &str = ".audio.pcm";
pub(crate) const FASTSTART_SIDECAR: &str = ".faststart";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Standard,
    #[default]
    High,
    Maximum,
}

impl Quality {
    pub(crate) fn ffmpeg_crf(self) -> u32 {
        match self {
            Self::Standard => 23,
            Self::High => 18,
            Self::Maximum => 14,
        }
    }

    pub(crate) fn target_bitrate(self, width: u32, height: u32, fps: u32) -> u32 {
        let pixels = f64::from(width) * f64::from(height);
        let scale = (pixels / (1920.0 * 1080.0)).max(0.25);
        let fps_scale = (f64::from(fps) / 60.0).clamp(0.5, 2.0);
        let base_1080p60 = match self {
            Self::Standard => 10_000_000.0,
            Self::High => 18_000_000.0,
            Self::Maximum => 32_000_000.0,
        };
        (base_1080p60 * scale * fps_scale).clamp(1_000_000.0, 120_000_000.0) as u32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackendChoice {
    #[default]
    Auto,
    MediaFoundation,
    Ffmpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Backend {
    MediaFoundation,
    Ffmpeg,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Self::MediaFoundation => "Windows Media Foundation",
            Self::Ffmpeg => "FFmpeg",
        }
    }
}

pub fn candidates(choice: BackendChoice) -> Vec<Backend> {
    match choice {
        BackendChoice::MediaFoundation => vec![Backend::MediaFoundation],
        BackendChoice::Ffmpeg => vec![Backend::Ffmpeg],
        BackendChoice::Auto if cfg!(windows) => vec![Backend::MediaFoundation, Backend::Ffmpeg],
        BackendChoice::Auto => vec![Backend::Ffmpeg],
    }
}

pub(crate) const PROBE_CRF: u32 = 23;
pub(crate) const PROBE_MF_QUALITY: u32 = 70;
pub const NO_CONSTANT_QUALITY: &str = "The size probe needs a constant-quality H.264 encoder (Media Foundation's software encoder or FFmpeg's libx264)";
pub(crate) const NO_SOFTWARE: &str = "This FFmpeg build has no software H.264 encoder (libx264 or libopenh264) for the size limit's retry";
pub(crate) const SOFTWARE_ENCODERS: [&str; 2] = ["libx264", "libopenh264"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rate {
    #[default]
    Quality,
    Capped(u32),
    Constant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub quality: Quality,
    pub backend: BackendChoice,
    pub ffmpeg_path: Option<PathBuf>,
    pub rate: Rate,
    pub software: bool,
}

impl VideoConfig {
    pub fn new(size: [u32; 2], fps: u32, quality: Quality, backend: BackendChoice, ffmpeg_path: Option<PathBuf>) -> Self {
        VideoConfig { width: size[0], height: size[1], fps, quality, backend, ffmpeg_path, rate: Rate::Quality, software: false }
    }

    pub(crate) fn mean_bitrate(&self) -> u32 {
        match self.rate {
            Rate::Capped(bps) => bps,
            Rate::Quality | Rate::Constant => self.quality.target_bitrate(self.width, self.height, self.fps),
        }
    }

    pub(crate) fn buffer_bits(bps: u32) -> u32 {
        (f64::from(bps) * size_plan::VBV_SECONDS).round() as u32
    }

    pub fn takes(&self, encoder: &str) -> bool {
        !self.software || SOFTWARE_ENCODERS.contains(&encoder)
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.width < 2 || self.height < 2 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Video width and height must each be at least 2 pixels"));
        }
        if self.width % 2 != 0 || self.height % 2 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("H.264 video requires even dimensions, got {}x{}", self.width, self.height),
            ));
        }
        if !(1..=240).contains(&self.fps) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Unsupported video frame rate: {} fps", self.fps)));
        }
        Ok(())
    }

    pub(crate) fn rgba_frame_bytes(&self) -> io::Result<usize> {
        usize::try_from(self.width)
            .ok()
            .and_then(|w| usize::try_from(self.height).ok().and_then(|h| w.checked_mul(h)))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Video frame size overflows memory"))
    }

    pub(crate) fn nv12_frame_bytes(&self) -> io::Result<usize> {
        let width = usize::try_from(self.width).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Video width overflows memory"))?;
        let height = usize::try_from(self.height).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Video height overflows memory"))?;
        color::nv12_planes_tight(width, height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub bitrate: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self { sample_rate: AUDIO_SAMPLE_RATE, channels: AUDIO_CHANNELS, bitrate: DEFAULT_AUDIO_BITRATE }
    }
}

impl AudioConfig {
    pub fn validate(&self) -> io::Result<()> {
        if self.sample_rate != AUDIO_SAMPLE_RATE || self.channels != AUDIO_CHANNELS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Audio export requires 44,100 Hz stereo PCM, got {} Hz {} ch", self.sample_rate, self.channels),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Nv12Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub data: &'a [u8],
    pub color: ColorSignal,
}

impl Nv12Frame<'_> {
    pub fn validate(&self, size: [u32; 2]) -> io::Result<()> {
        let refuse = |message: String| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        if [self.width, self.height] != size {
            return refuse(format!("NV12 frame is {}x{} but the video is {}x{}", self.width, self.height, size[0], size[1]));
        }
        if self.color != ColorSignal::BT709_LIMITED {
            return refuse(format!("NV12 frame carries {}; the encoder takes BT.709 limited range", self.color.describe()));
        }
        if self.stride < self.width {
            return refuse(format!("NV12 row stride {} is narrower than the width {}", self.stride, self.width));
        }
        let rows = u64::from(self.height) + u64::from(self.height / 2);
        let needed = u64::from(self.stride) * (rows - 1) + u64::from(self.width);
        if (self.data.len() as u64) < needed {
            return refuse(format!("NV12 frame holds {} bytes; {needed} are needed", self.data.len()));
        }
        Ok(())
    }

    pub(crate) fn write_tight(&self, out: &mut Vec<u8>) {
        let (width, stride) = (self.width as usize, self.stride as usize);
        let rows = self.height as usize + self.height as usize / 2;
        out.reserve(width * rows);
        for row in 0..rows {
            out.extend_from_slice(&self.data[row * stride..row * stride + width]);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendAvailability {
    pub media_foundation: Result<String, String>,
    pub ffmpeg: Result<ffmpeg::FfmpegInfo, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub path: PathBuf,
    pub frames: u64,
    pub audio_frames: u64,
    pub backend: String,
}

pub trait VideoSink: Send {
    fn push_video_rgba(&mut self, rgba: &[u8]) -> io::Result<()>;
    fn push_video_nv12(&mut self, frame: &Nv12Frame<'_>) -> io::Result<()>;
    fn push_audio_stereo_i16(&mut self, pcm: &[i16]) -> io::Result<()>;
    fn frames_written(&self) -> u64;
    fn audio_frames_written(&self) -> u64;
    fn backend_name(&self) -> &str;
    fn finish(self: Box<Self>) -> io::Result<Finished>;
    fn finish_cancellable(self: Box<Self>, cancel: &std::sync::atomic::AtomicBool) -> io::Result<Finished> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            self.abort();
            return Err(transport::cancelled());
        }
        self.finish()
    }
    fn abort(self: Box<Self>);
    fn control(&self) -> Option<EncoderControl> {
        None
    }
    fn child_pid(&self) -> Option<u32> {
        None
    }
}

pub fn stage_sidecar(stage: &Path, suffix: &str) -> PathBuf {
    let mut name = stage.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn stage_sidecars(stage: &Path) -> [PathBuf; 3] {
    [VIDEO_SIDECAR, AUDIO_SIDECAR, FASTSTART_SIDECAR].map(|suffix| stage_sidecar(stage, suffix))
}

pub fn remove_stage(stage: &Path) {
    let _ = fs::remove_file(stage);
    for sidecar in stage_sidecars(stage) {
        let _ = fs::remove_file(sidecar);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

impl WorkerCommand {
    pub fn this_executable() -> io::Result<Self> {
        Ok(Self { program: std::env::current_exe()?, args: vec![OsString::from(mf_worker::WORKER_ARG)], env: Vec::new() })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodeRequest {
    pub video: VideoConfig,
    pub audio: Option<AudioConfig>,
    pub worker: Option<WorkerCommand>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub backend: Backend,
    pub ffmpeg: Option<(ffmpeg::FfmpegInfo, String)>,
    pub label: String,
    pub skipped: Vec<(Backend, String)>,
}

impl Selection {
    fn bare(backend: Backend) -> Self {
        Self { backend, ffmpeg: None, label: backend.name().to_owned(), skipped: Vec::new() }
    }

    pub fn report(&self) -> String {
        let mut text = format!("Encoding with {}", self.label);
        for (backend, reason) in &self.skipped {
            text.push_str(&format!("; {} was not used: {reason}", backend.name()));
        }
        text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub tried: Vec<(Backend, String)>,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.tried.as_slice() {
            [] => f.write_str("No MP4 encoder was tried"),
            [(_, reason)] => f.write_str(reason),
            tried => {
                f.write_str("No working MP4 encoder is available.")?;
                for (backend, reason) in tried {
                    write!(f, " {}: {reason}", backend.name())?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Refusal {}

pub fn likely(request: &EncodeRequest) -> Option<Selection> {
    let first = candidates(request.video.backend).into_iter().next()?;
    (first == Backend::MediaFoundation && request.worker.is_some()).then(|| Selection::bare(first))
}

pub fn probe_encoders(request: &EncodeRequest, probe_stage: &Path, control: &EncoderControl) -> Result<Selection, Refusal> {
    let refuse = |backend, error: io::Error| Refusal { tried: vec![(backend, error.to_string())] };
    request.video.validate().map_err(|error| refuse(Backend::Ffmpeg, error))?;
    if let Some(audio) = request.audio {
        audio.validate().map_err(|error| refuse(Backend::Ffmpeg, error))?;
    }
    let mut skipped = Vec::new();
    for backend in candidates(request.video.backend) {
        if control.is_terminated() {
            skipped.push((backend, "cancelled".to_owned()));
            break;
        }
        let tried = match backend {
            Backend::MediaFoundation => probe_one(request, &Selection::bare(backend), probe_stage, control),
            Backend::Ffmpeg => probe_ffmpeg(request, probe_stage, control),
        };
        match tried {
            Ok(selection) => return Ok(Selection { skipped, ..selection }),
            Err(error) => skipped.push((backend, error.to_string())),
        }
    }
    Err(Refusal { tried: skipped })
}

fn probe_ffmpeg(request: &EncodeRequest, probe_stage: &Path, control: &EncoderControl) -> io::Result<Selection> {
    let info = ffmpeg::probe_controlled(request.video.ffmpeg_path.as_deref(), control)?;
    if request.audio.is_some() && !info.has_aac {
        return Err(io::Error::other(ffmpeg::MISSING_AAC));
    }
    let mut failures = Vec::new();
    for encoder in info.encoders.iter().filter(|encoder| request.video.takes(encoder)) {
        let selection = Selection { ffmpeg: Some((info.clone(), encoder.clone())), ..Selection::bare(Backend::Ffmpeg) };
        match probe_one(request, &selection, probe_stage, control) {
            Ok(selection) => return Ok(selection),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => failures.push(format!("{encoder}: {error}")),
        }
    }
    Err(io::Error::other(format!("no listed H.264 encoder finished a test encode ({})", failures.join("; "))))
}

fn probe_one(request: &EncodeRequest, selection: &Selection, probe_stage: &Path, control: &EncoderControl) -> io::Result<Selection> {
    fs::OpenOptions::new().write(true).create_new(true).open(probe_stage)?;
    let result = (|| {
        let mut sink = open_selected(request, selection, probe_stage, control)?;
        let config = &request.video;
        let luma = config.width as usize * config.height as usize;
        let mut nv12 = vec![16u8; luma];
        nv12.resize(config.nv12_frame_bytes()?, 128);
        let frame = Nv12Frame { width: config.width, height: config.height, stride: config.width, data: &nv12, color: ColorSignal::BT709_LIMITED };
        let mut pcm_frames = 0u64;
        for index in 0..PROBE_FRAMES {
            sink.push_video_nv12(&frame)?;
            if request.audio.is_some() {
                let samples = schedule::audio_frames_for_index(index, config.fps);
                sink.push_audio_stereo_i16(&vec![0i16; samples * 2])?;
                pcm_frames += samples as u64;
            }
        }
        let finished = sink.finish()?;
        let expect = mp4_boxes::MediaExpectation {
            frames: PROBE_FRAMES,
            fps: config.fps,
            width: config.width,
            height: config.height,
            audio_frames: request.audio.map(|_| pcm_frames),
            color: ColorSignal::BT709_LIMITED,
        };
        mp4_boxes::verify_media(&finished.path, &expect).map_err(io::Error::other)?;
        Ok(Selection { label: finished.backend, ..selection.clone() })
    })();
    remove_stage(probe_stage);
    result
}

pub fn open_selected(request: &EncodeRequest, selection: &Selection, stage: &Path, control: &EncoderControl) -> io::Result<Box<dyn VideoSink>> {
    request.video.validate()?;
    if let Some(audio) = request.audio {
        audio.validate()?;
    }
    match selection.backend {
        Backend::MediaFoundation => match &request.worker {
            Some(worker) => mf_worker::WorkerSink::open(worker, &request.video, request.audio, stage, control.clone())
                .map(|sink| Box::new(sink) as Box<dyn VideoSink>),
            None => open_mf(&request.video, request.audio, stage),
        },
        Backend::Ffmpeg => {
            let (info, encoder) = match &selection.ffmpeg {
                Some((info, encoder)) => (info.clone(), encoder.clone()),
                None => {
                    let info = ffmpeg::probe_controlled(request.video.ffmpeg_path.as_deref(), control)?;
                    let encoder = info.encoders.iter().find(|encoder| request.video.takes(encoder)).cloned().ok_or_else(|| io::Error::other(NO_SOFTWARE))?;
                    (info, encoder)
                }
            };
            ffmpeg::FfmpegSink::open_with(&info, &encoder, &request.video, request.audio, stage, control.clone())
                .map(|sink| Box::new(sink) as Box<dyn VideoSink>)
        }
    }
}

pub fn probe_backends(ffmpeg_path: Option<&Path>) -> BackendAvailability {
    #[cfg(windows)]
    let media_foundation = mf::probe();
    #[cfg(not(windows))]
    let media_foundation = Err("Windows Media Foundation is only available on Windows".to_owned());
    let ffmpeg = ffmpeg::probe(ffmpeg_path).map_err(|error| error.to_string());
    BackendAvailability { media_foundation, ffmpeg }
}

pub fn open(config: &VideoConfig, audio: Option<AudioConfig>, staged_path: &Path) -> io::Result<Box<dyn VideoSink>> {
    config.validate()?;
    if let Some(audio) = audio {
        audio.validate()?;
    }
    let open_ffmpeg = || ffmpeg::FfmpegSink::open(config, audio, staged_path).map(|sink| Box::new(sink) as Box<dyn VideoSink>);
    match config.backend {
        BackendChoice::MediaFoundation => open_mf(config, audio, staged_path),
        BackendChoice::Ffmpeg => open_ffmpeg(),
        BackendChoice::Auto if cfg!(windows) => match open_mf(config, audio, staged_path) {
            Ok(sink) => Ok(sink),
            Err(mf_error) => open_ffmpeg().map_err(|ff_error| {
                io::Error::other(format!("No working MP4 encoder is available. Media Foundation: {mf_error}. FFmpeg: {ff_error}"))
            }),
        },
        BackendChoice::Auto => open_ffmpeg(),
    }
}

fn open_mf(config: &VideoConfig, audio: Option<AudioConfig>, staged_path: &Path) -> io::Result<Box<dyn VideoSink>> {
    #[cfg(windows)]
    {
        mf::MfSink::open(config, audio, staged_path).map(|sink| Box::new(sink) as Box<dyn VideoSink>)
    }
    #[cfg(not(windows))]
    {
        let _ = (config, audio, staged_path);
        Err(io::Error::new(io::ErrorKind::Unsupported, "Windows Media Foundation is only available on Windows; select FFmpeg instead"))
    }
}

