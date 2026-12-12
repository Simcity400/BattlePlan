use crate::{
    AudioConfig, EncoderControl, Finished, Nv12Frame, VideoConfig, VideoSink, color,
    transport::{ChildOptions, OwnedChild, cancelled, hidden_command},
};
use serde::Serialize;
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegInfo {
    pub path: PathBuf,
    pub version: String,
    pub encoder: String,
    pub encoders: Vec<String>,
    pub has_aac: bool,
}

const PREFERRED_ENCODERS: [&str; 5] = ["libx264", "h264_nvenc", "h264_qsv", "h264_amf", "libopenh264"];

pub const MISSING_LINUX: &str = "FFmpeg was not found. Install your distribution's ffmpeg package with H.264 support, or choose an FFmpeg executable in Settings → Export encoding.";
pub const MISSING_WINDOWS: &str = "FFmpeg was not found on PATH. Install FFmpeg or choose its executable in Settings → Export encoding.";
pub const MISSING_AAC: &str = "This FFmpeg build has no AAC audio encoder. Turn off audio or choose an FFmpeg build with AAC support in Settings → Export encoding.";

pub fn locate(explicit: Option<&Path>) -> io::Result<PathBuf> {
    locate_in(explicit, std::env::var_os("PATH").as_deref())
}

pub fn locate_in(explicit: Option<&Path>, search: Option<&OsStr>) -> io::Result<PathBuf> {
    if let Some(path) = explicit
        && !path.as_os_str().is_empty()
    {
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("The FFmpeg executable chosen in Settings → Export encoding was not found: {}", path.display())));
    }
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    if let Some(paths) = search {
        for folder in std::env::split_paths(paths) {
            let candidate = folder.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, if cfg!(windows) { MISSING_WINDOWS } else { MISSING_LINUX }))
}

pub fn probe(explicit: Option<&Path>) -> io::Result<FfmpegInfo> {
    probe_controlled(explicit, &EncoderControl::new())
}

pub(crate) fn probe_controlled(explicit: Option<&Path>, control: &EncoderControl) -> io::Result<FfmpegInfo> {
    let path = locate(explicit)?;
    let query = |args: &[&str]| {
        let mut command = hidden_command(&path);
        command.args(args);
        control.probe_output(command, std::time::Duration::from_secs(15))
    };
    let version_out = query(&["-version"])?;
    let version = String::from_utf8_lossy(&version_out).lines().next().unwrap_or("ffmpeg").trim().to_owned();
    let enc_out = query(&["-hide_banner", "-encoders"])?;
    let text = String::from_utf8_lossy(&enc_out);
    let encoders: Vec<String> = PREFERRED_ENCODERS.iter().filter(|&&name| has_encoder(&text, name)).map(|&name| name.to_owned()).collect();
    let encoder = encoders.first().cloned().ok_or_else(|| {
        io::Error::other(format!("This FFmpeg build has no supported H.264 encoder ({})", PREFERRED_ENCODERS.join(", ")))
    })?;
    let has_aac = has_encoder(&text, "aac");
    Ok(FfmpegInfo { path, version, encoder, encoders, has_aac })
}

fn has_encoder(output: &str, name: &str) -> bool {
    output.lines().any(|line| {
        let mut parts = line.split_whitespace();
        let Some(flags) = parts.next() else {
            return false;
        };
        flags.len() == 6 && parts.next() == Some(name)
    })
}

const X264_THREAD_PIXELS: u64 = 2 * 3840 * 2160;
const X264_MAX_THREADS: u64 = 8;
const X264_LOOKAHEAD: &str = "5";

pub fn x264_threads(width: u32, height: u32) -> u64 {
    (X264_THREAD_PIXELS / (u64::from(width) * u64::from(height)).max(1)).clamp(1, X264_MAX_THREADS)
}

const COLOR_TAGS: [&str; 8] = ["-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];

pub fn rate_args(encoder: &str, config: &VideoConfig) -> io::Result<Vec<String>> {
    use crate::Rate;
    let text = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect::<Vec<_>>();
    let capped = |bps: u32| text(&["-b:v", &bps.to_string(), "-maxrate", &bps.to_string(), "-bufsize", &VideoConfig::buffer_bits(bps).to_string()]);
    let mut args = match (encoder, config.rate) {
        ("libx264", Rate::Quality) => text(&["-crf", &config.quality.ffmpeg_crf().to_string()]),
        ("libx264", Rate::Constant) => text(&["-crf", &crate::PROBE_CRF.to_string()]),
        ("libx264", Rate::Capped(bps)) => capped(bps),
        (_, Rate::Constant) => return Err(io::Error::other(crate::NO_CONSTANT_QUALITY)),
        ("libopenh264", Rate::Capped(bps)) => text(&["-b:v", &bps.to_string(), "-maxrate", &bps.to_string()]),
        ("h264_nvenc", Rate::Capped(bps)) => [text(&["-rc", "cbr"]), capped(bps)].concat(),
        (_, Rate::Capped(bps)) => capped(bps),
        (_, Rate::Quality) => text(&["-b:v", &config.mean_bitrate().to_string()]),
    };
    match encoder {
        "libx264" => {
            args.extend(text(&["-preset", "medium", "-profile:v", "high", "-pix_fmt", "yuv420p", "-threads", &x264_threads(config.width, config.height).to_string(), "-rc-lookahead", X264_LOOKAHEAD]));
        }
        "libopenh264" => args.extend(text(&["-pix_fmt", "yuv420p"])),
        _ => args.extend(text(&["-profile:v", "high"])),
    }
    Ok(args)
}

pub struct FfmpegSink {
    ffmpeg_path: PathBuf,
    encoder_name: String,
    width: u32,
    height: u32,
    rgba_bytes: usize,
    staged_final: PathBuf,
    video_output: PathBuf,
    pcm_path: Option<PathBuf>,
    pcm_writer: Option<BufWriter<File>>,
    audio: Option<AudioConfig>,
    child: Option<OwnedChild>,
    control: EncoderControl,
    frames: u64,
    audio_frames: u64,
    finished: bool,
}

impl FfmpegSink {
    pub fn open(config: &VideoConfig, audio: Option<AudioConfig>, staged_path: &Path) -> io::Result<Self> {
        let info = probe(config.ffmpeg_path.as_deref())?;
        let encoder = info.encoders.iter().find(|encoder| config.takes(encoder)).cloned().ok_or_else(|| io::Error::other(crate::NO_SOFTWARE))?;
        Self::open_with(&info, &encoder, config, audio, staged_path, EncoderControl::new())
    }

    pub fn open_with(
        info: &FfmpegInfo,
        encoder: &str,
        config: &VideoConfig,
        audio: Option<AudioConfig>,
        staged_path: &Path,
        control: EncoderControl,
    ) -> io::Result<Self> {
        config.validate()?;
        if audio.is_some() && !info.has_aac {
            return Err(io::Error::other(MISSING_AAC));
        }
        let (video_output, pcm_path, pcm_writer) = if audio.is_some() {
            let pcm_path = crate::stage_sidecar(staged_path, crate::AUDIO_SIDECAR);
            let file = fs::OpenOptions::new().write(true).create_new(true).open(&pcm_path)?;
            (crate::stage_sidecar(staged_path, crate::VIDEO_SIDECAR), Some(pcm_path), Some(BufWriter::new(file)))
        } else {
            (staged_path.to_path_buf(), None, None)
        };

        let mut cmd = hidden_command(&info.path);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "nv12"])
            .args(["-s:v", &format!("{}x{}", config.width, config.height), "-r", &config.fps.to_string()])
            .args(COLOR_TAGS)
            .args(["-i", "pipe:0", "-c:v", encoder]);
        cmd.args(rate_args(encoder, config)?);
        cmd.args(COLOR_TAGS).args(["-f", "mp4", "-movflags", "+faststart+write_colr"]).arg(&video_output);

        let child = OwnedChild::spawn(cmd, ChildOptions::default()).and_then(|child| control.adopt(child.killer()).map(|()| child));
        let child = match child {
            Ok(child) => child,
            Err(error) => {
                if let Some(pcm) = &pcm_path {
                    let _ = fs::remove_file(pcm);
                }
                return Err(if error.kind() == io::ErrorKind::Interrupted { error } else { io::Error::other(format!("Failed to start FFmpeg: {error}")) });
            }
        };
        Ok(Self {
            ffmpeg_path: info.path.clone(),
            encoder_name: format!("FFmpeg ({encoder})"),
            width: config.width,
            height: config.height,
            rgba_bytes: config.rgba_frame_bytes()?,
            staged_final: staged_path.to_path_buf(),
            video_output,
            pcm_path,
            pcm_writer,
            audio,
            child: Some(child),
            control,
            frames: 0,
            audio_frames: 0,
            finished: false,
        })
    }

    fn cleanup_temps(&self) {
        if let Some(pcm) = &self.pcm_path {
            let _ = fs::remove_file(pcm);
        }
        if self.video_output != self.staged_final {
            let _ = fs::remove_file(&self.video_output);
        }
    }

    fn fail(&mut self, error: io::Error) -> io::Error {
        self.finished = true;
        drop(self.pcm_writer.take());
        let exit = self.child.take().map(OwnedChild::kill_and_wait);
        self.control.release();
        self.cleanup_temps();
        let _ = fs::remove_file(&self.staged_final);
        if self.control.is_terminated() {
            return cancelled();
        }
        match exit {
            Some(exit) if !exit.stderr.is_empty() => io::Error::other(exit.describe("FFmpeg")),
            _ => error,
        }
    }

    fn abort_inner(&mut self) {
        if self.finished {
            return;
        }
        let _ = self.fail(cancelled());
    }

    fn send_frame(&mut self, fill: impl FnOnce(&mut Vec<u8>)) -> io::Result<()> {
        let Some(child) = self.child.as_mut() else {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "FFmpeg input pipe is closed"));
        };
        let mut buffer = child.buffer();
        fill(&mut buffer);
        if let Err(error) = child.send(buffer) {
            let error = match self.child.take().map(OwnedChild::wait) {
                Some(exit) => io::Error::other(exit.describe("FFmpeg")),
                None => error,
            };
            return Err(self.fail(error));
        }
        self.frames += 1;
        Ok(())
    }

    fn finish_inner(&mut self) -> io::Result<Finished> {
        if let Some(writer) = self.pcm_writer.as_mut()
            && let Err(error) = writer.flush()
        {
            return Err(self.fail(error));
        }
        let exit = self.child.take().map(OwnedChild::wait).ok_or_else(|| io::Error::other("FFmpeg already finished"))?;
        if !exit.success() {
            return Err(self.fail(io::Error::other(exit.describe("FFmpeg"))));
        }
        if let Some(writer) = self.pcm_writer.take() {
            drop(writer);
            let pcm_path = self.pcm_path.clone().ok_or_else(|| io::Error::other("audio sidecar missing"))?;
            let audio = self.audio.unwrap_or_default();
            let mut remux = hidden_command(&self.ffmpeg_path);
            remux
                .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
                .arg(&self.video_output)
                .args(["-f", "s16le", "-ar", &audio.sample_rate.to_string(), "-ac", &audio.channels.to_string(), "-i"])
                .arg(&pcm_path)
                .args(["-c:v", "copy", "-c:a", "aac", "-b:a", &audio.bitrate.to_string(), "-shortest"])
                .args(COLOR_TAGS)
                .args(["-f", "mp4", "-movflags", "+faststart+write_colr"])
                .arg(&self.staged_final);
            let mut child = OwnedChild::spawn(remux, ChildOptions::default()).map_err(|error| self.fail(error))?;
            child.close_input();
            if let Err(error) = self.control.adopt(child.killer()) {
                self.child = Some(child);
                return Err(self.fail(error));
            }
            let exit = child.wait();
            if !exit.success() {
                return Err(self.fail(io::Error::other(exit.describe("FFmpeg audio remux"))));
            }
        }
        self.control.release();
        self.cleanup_temps();
        if self.control.is_terminated() {
            return Err(self.fail(cancelled()));
        }
        self.finished = true;
        Ok(Finished { path: self.staged_final.clone(), frames: self.frames, audio_frames: self.audio_frames, backend: self.encoder_name.clone() })
    }
}

impl Drop for FfmpegSink {
    fn drop(&mut self) {
        self.abort_inner();
    }
}

impl VideoSink for FfmpegSink {
    fn push_video_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        if rgba.len() != self.rgba_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Expected {} RGBA bytes, got {}", self.rgba_bytes, rgba.len())));
        }
        let (width, height) = (self.width as usize, self.height as usize);
        self.send_frame(|buffer| color::rgba_to_nv12_bt709(rgba, width, height, buffer))
    }

    fn push_video_nv12(&mut self, frame: &Nv12Frame<'_>) -> io::Result<()> {
        frame.validate([self.width, self.height])?;
        self.send_frame(|buffer| frame.write_tight(buffer))
    }

    fn push_audio_stereo_i16(&mut self, pcm: &[i16]) -> io::Result<()> {
        let Some(writer) = self.pcm_writer.as_mut() else {
            return Ok(());
        };
        if pcm.len() % 2 != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Stereo PCM chunk must hold an even number of samples"));
        }
        let written = pcm.iter().try_for_each(|sample| writer.write_all(&sample.to_le_bytes()));
        if let Err(error) = written {
            return Err(self.fail(error));
        }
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
        &self.encoder_name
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
        self.abort_inner();
    }

    fn control(&self) -> Option<EncoderControl> {
        Some(self.control.clone())
    }

    fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().map(OwnedChild::pid)
    }
}

#[cfg(test)]
mod rate_tests {
    use super::*;
    use crate::Rate;

    fn config(rate: Rate) -> VideoConfig {
        VideoConfig { rate, ..VideoConfig::new([1280, 720], 30, crate::Quality::High, crate::BackendChoice::Ffmpeg, None) }
    }

    #[test]
    fn a_size_limit_bounds_the_peak_and_the_probe_runs_at_crf_23() {
        let args = rate_args("libx264", &config(Rate::Capped(800_000))).unwrap();
        assert!(args.windows(6).any(|run| run == ["-b:v", "800000", "-maxrate", "800000", "-bufsize", "800000"]), "{args:?}");
        assert!(!args.contains(&"-crf".to_owned()), "a capped libx264 encode drops CRF");
        assert!(rate_args("libx264", &config(Rate::Constant)).unwrap().windows(2).any(|run| run == ["-crf", "23"]));
        assert!(rate_args("h264_nvenc", &config(Rate::Capped(800_000))).unwrap().windows(2).any(|run| run == ["-rc", "cbr"]));
        assert!(rate_args("libopenh264", &config(Rate::Capped(800_000))).unwrap().windows(4).any(|run| run == ["-b:v", "800000", "-maxrate", "800000"]));
        assert_eq!(rate_args("h264_qsv", &config(Rate::Constant)).unwrap_err().to_string(), crate::NO_CONSTANT_QUALITY);
        assert!(rate_args("libx264", &config(Rate::Quality)).unwrap().windows(2).any(|run| run == ["-crf", "18"]), "no limit is unchanged");
    }

    #[test]
    fn the_size_limit_retry_runs_on_a_software_encoder_at_the_bounded_rate() {
        use crate::size_plan;
        let first = config(Rate::Capped(2_000_000));
        let (limit, seconds, overshoot) = (20.0, 60.0, 1.3);
        let again = size_plan::retry_rate(f64::from(first.mean_bitrate()), limit, limit * size_plan::MB * overshoot, seconds, 0.0, 40_000.0);
        let retry = VideoConfig { rate: Rate::Capped(again.round() as u32), software: true, ..first };
        assert!(retry.takes("libx264") && retry.takes("libopenh264"), "the retry keeps FFmpeg's software encoders");
        assert!(!retry.takes("h264_nvenc") && !retry.takes("h264_qsv") && !retry.takes("h264_amf"), "and never a hardware one");
        let bps = (again.round() as u32).to_string();
        let buffer = VideoConfig::buffer_bits(again.round() as u32).to_string();
        let args = rate_args("libx264", &retry).unwrap();
        assert!(args.windows(6).any(|run| run == ["-b:v", bps.as_str(), "-maxrate", bps.as_str(), "-bufsize", buffer.as_str()]), "{args:?}");
        assert!(size_plan::bounded_bytes(again, seconds, 0.0, 40_000.0) <= limit * size_plan::MB + 1e-6, "the retry's worst case fits the limit");
    }
}
