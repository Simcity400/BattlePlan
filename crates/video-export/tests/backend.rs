use std::{
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
};
use video_export::{
    AudioConfig, Backend, BackendChoice, ColorSignal, EncodeRequest, EncoderControl, Nv12Frame, Quality, VideoConfig, WorkerCommand, color,
    ffmpeg, mp4_boxes, schedule::audio_frames_for_index,
    transport::{ChildOptions, OwnedChild},
};

const ROLE: &str = "BATTLEPLAN_VIDEO_EXPORT_TEST_ROLE";
const REQUIRE: &str = "BATTLEPLAN_REQUIRE_ENCODERS";
const COLOURS: [[u8; 3]; 5] = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255]];

#[test]
fn child_role_entry() {
    let Some(role) = std::env::var_os(ROLE) else { return };
    let mut stderr = std::io::stderr();
    match role.to_str() {
        Some("mf-worker") => std::process::exit(video_export::mf_worker::run_worker()),
        Some("exit-at-once") => {
            let _ = stderr.write_all(b"worker refused to start\n");
            std::process::exit(3);
        }
        Some("stall-after-one-byte") => {
            let mut byte = [0u8; 1];
            let _ = std::io::stdin().read_exact(&mut byte);
            let _ = stderr.write_all(b"stalled\n");
        }
        Some("stall-after-eof") => {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            let _ = stderr.write_all(b"input closed\n");
        }
        _ => std::process::exit(2),
    }
    let _ = stderr.flush();
    loop {
        std::thread::park();
    }
}

fn child_args() -> Vec<OsString> {
    ["--exact", "child_role_entry", "--test-threads=1", "--quiet"].map(OsString::from).to_vec()
}

fn child_command(role: &str) -> std::process::Command {
    let mut cmd = video_export::transport::hidden_command(&std::env::current_exe().unwrap());
    cmd.args(child_args()).env(ROLE, role);
    cmd
}

fn worker(role: &str) -> WorkerCommand {
    WorkerCommand { program: std::env::current_exe().unwrap(), args: child_args(), env: vec![(ROLE.into(), role.into())] }
}

fn required(backend: &str) -> bool {
    std::env::var(REQUIRE).is_ok_and(|list| list.split(',').any(|item| item.trim().eq_ignore_ascii_case(backend)))
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bp-video-backend-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(fps: u32, backend: BackendChoice) -> VideoConfig {
    VideoConfig::new([256, 144], fps, Quality::High, backend, None)
}

fn colour_at(index: u64, fps: u32) -> [u8; 3] {
    COLOURS[(index * COLOURS.len() as u64 / u64::from(fps)) as usize]
}

struct Decoded {
    width: usize,
    height: usize,
    stride: usize,
    frames: Vec<Vec<u8>>,
}

#[cfg(windows)]
fn decode(path: &Path) -> Decoded {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::Media::MediaFoundation::*,
        core::PCWSTR,
    };
    let wide: Vec<u16> = std::path::absolute(path).unwrap().as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: MFStartup/MFShutdown bracket this decode on the calling thread.
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.unwrap();
    // SAFETY: every Media Foundation call below gets live interfaces and valid out-pointers.
    let decoded = unsafe {
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None).unwrap();
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let wanted = MFCreateMediaType().unwrap();
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).unwrap();
        reader.SetCurrentMediaType(stream, None, &wanted).unwrap();
        let current = reader.GetCurrentMediaType(stream).unwrap();
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let (width, height) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(width, |s| s as i32 as usize);
        let mut frames = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&raw mut flags), None, Some(&raw mut sample)).unwrap();
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&raw mut ptr, None, Some(&raw mut len)).unwrap();
                frames.push(std::slice::from_raw_parts(ptr, len as usize).to_vec());
                buffer.Unlock().unwrap();
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        Decoded { width, height, stride, frames }
    };
    // SAFETY: pairs with the MFStartup above.
    unsafe { MFShutdown() }.unwrap();
    decoded
}

#[cfg(not(windows))]
fn decode(path: &Path) -> Decoded {
    let ffmpeg = ffmpeg::locate(None).expect("decoding a clip on this platform needs FFmpeg");
    let tables = mp4_boxes::read_sample_tables(path).unwrap();
    let video = tables.video.unwrap();
    let out = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "nv12", "-"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let (width, height) = (usize::from(video.width), usize::from(video.height));
    let frame = width * height * 3 / 2;
    Decoded { width, height, stride: width, frames: out.stdout.chunks(frame).map(<[u8]>::to_vec).collect() }
}

fn assert_decoded_colours(path: &Path, fps: u32) {
    let decoded = decode(path);
    assert_eq!(decoded.frames.len() as u32, fps, "decoded frame count");
    assert!((decoded.width, decoded.height) >= (256, 144));
    for (index, frame) in decoded.frames.iter().enumerate() {
        let [r, g, b] = colour_at(index as u64, fps);
        let want_y = color::rgb_to_y_bt709(r, g, b);
        let (want_cb, want_cr) = color::rgb_to_cbcr_bt709(i32::from(r), i32::from(g), i32::from(b));
        let (cx, cy) = (128usize, 72usize);
        let y = frame[cy * decoded.stride + cx];
        let uv = decoded.stride * decoded.height + (cy / 2) * decoded.stride + (cx / 2) * 2;
        let (cb, cr) = (frame[uv], frame[uv + 1]);
        let near = |got: u8, want: u8, slack: i16| (i16::from(got) - i16::from(want)).abs() <= slack;
        assert!(
            near(y, want_y, 3) && near(cb, want_cb, 4) && near(cr, want_cr, 4),
            "frame {index} of {}: decoded Y/Cb/Cr {y}/{cb}/{cr}, sent {want_y}/{want_cb}/{want_cr} for {r},{g},{b}",
            path.display()
        );
    }
}

fn encode_second(request: &EncodeRequest, dir: &Path, name: &str) -> (video_export::Finished, video_export::Selection) {
    let control = EncoderControl::new();
    let selection = video_export::probe_encoders(request, &dir.join(format!("{name}.probe")), &control).unwrap_or_else(|refusal| panic!("{refusal}"));
    let stage = dir.join(format!("{name}.mp4.stage"));
    std::fs::File::create_new(&stage).unwrap();
    let mut sink = video_export::open_selected(request, &selection, &stage, &control).unwrap();
    let cfg = &request.video;
    let (w, h) = (cfg.width as usize, cfg.height as usize);
    let stride = w.next_multiple_of(256);
    let mut nv12 = Vec::new();
    let mut accepted_pcm = 0u64;
    for index in 0..u64::from(cfg.fps) {
        let [r, g, b] = colour_at(index, cfg.fps);
        color::rgba_to_nv12_bt709_strided(&[r, g, b, 255].repeat(w * h), w, h, stride, &mut nv12);
        let frame = Nv12Frame { width: cfg.width, height: cfg.height, stride: stride as u32, data: &nv12, color: ColorSignal::BT709_LIMITED };
        sink.push_video_nv12(&frame).unwrap();
        if request.audio.is_some() {
            let samples = audio_frames_for_index(index, cfg.fps);
            let pcm: Vec<i16> = (0..samples).flat_map(|s| {
                let v = (((accepted_pcm as usize + s) as f32 * 0.05).sin() * 4000.0) as i16;
                [v, v]
            }).collect();
            sink.push_audio_stereo_i16(&pcm).unwrap();
            accepted_pcm += samples as u64;
        }
    }
    assert_eq!(sink.frames_written(), u64::from(cfg.fps));
    let finished = sink.finish().unwrap();
    assert_eq!(finished.frames, u64::from(cfg.fps));
    assert_eq!(finished.audio_frames, if request.audio.is_some() { 44_100 } else { 0 });
    assert_eq!(accepted_pcm, finished.audio_frames);
    (finished, selection)
}

fn check_clip(finished: &video_export::Finished, request: &EncodeRequest) {
    let cfg = &request.video;
    let expect = mp4_boxes::MediaExpectation {
        frames: u64::from(cfg.fps),
        fps: cfg.fps,
        width: cfg.width,
        height: cfg.height,
        audio_frames: request.audio.map(|_| finished.audio_frames),
        color: ColorSignal::BT709_LIMITED,
    };
    let tables = mp4_boxes::verify_media(&finished.path, &expect).unwrap_or_else(|why| panic!("{why}"));
    let video = tables.video.as_ref().unwrap();
    println!(
        "{}: {} frames, video {}/{} s, colour {:?}/{:?}, audio {:?}",
        finished.backend,
        video.sample_count,
        video.timed_duration,
        video.timescale,
        video.stream_color,
        video.colr,
        tables.audio.as_ref().map(|a| (a.sample_count, a.timed_duration, a.timescale, a.edit_media_time, a.edit_duration))
    );
    assert_decoded_colours(&finished.path, cfg.fps);
}

#[cfg(windows)]
#[test]
fn media_foundation_worker_encodes_one_second_clips_with_exact_counts_colour_and_fast_start() {
    if let Err(why) = video_export::mf::probe() {
        assert!(!required("mf"), "Windows Media Foundation is required on this runner: {why}");
        println!("not run: Windows Media Foundation is unavailable: {why}");
        return;
    }
    let dir = scratch("mf");
    for (fps, audio) in [(30, None), (60, Some(AudioConfig::default()))] {
        let request = EncodeRequest { video: config(fps, BackendChoice::MediaFoundation), audio, worker: Some(worker("mf-worker")) };
        let (finished, selection) = encode_second(&request, &dir, &format!("mf{fps}"));
        assert_eq!(selection.backend, Backend::MediaFoundation);
        assert!(finished.backend.contains("Media Foundation"), "{}", finished.backend);
        check_clip(&finished, &request);
    }
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).filter(|n| !n.to_string_lossy().ends_with(".mp4.stage")).collect();
    assert!(leftovers.is_empty(), "probe or sidecar files left behind: {leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ffmpeg_encodes_one_second_clips_with_exact_counts_colour_and_fast_start() {
    let info = match ffmpeg::probe(None) {
        Ok(info) => info,
        Err(why) => {
            assert!(!required("ffmpeg"), "FFmpeg is required on this runner: {why}");
            println!("not run: {why}");
            return;
        }
    };
    let dir = scratch("ffmpeg");
    for (fps, audio) in [(30, None), (60, Some(AudioConfig::default()))] {
        let request = EncodeRequest { video: config(fps, BackendChoice::Ffmpeg), audio, worker: None };
        let (finished, selection) = encode_second(&request, &dir, &format!("ff{fps}"));
        assert_eq!(selection.backend, Backend::Ffmpeg);
        assert!(info.encoders.contains(&selection.ffmpeg.as_ref().unwrap().1));
        check_clip(&finished, &request);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pattern {
    Flat,
    Noisy,
    Moving,
}

fn encode_pattern(request: &EncodeRequest, dir: &Path, name: &str, pattern: Pattern) -> u64 {
    let control = EncoderControl::new();
    let selection = video_export::probe_encoders(request, &dir.join(format!("{name}.probe")), &control).unwrap_or_else(|refusal| panic!("{refusal}"));
    let stage = dir.join(format!("{name}.mp4.stage"));
    std::fs::File::create_new(&stage).unwrap();
    let mut sink = video_export::open_selected(request, &selection, &stage, &control).unwrap();
    let cfg = &request.video;
    let (w, h) = (cfg.width as usize, cfg.height as usize);
    let mut seed = 0x9e37_79b9_u32;
    let mut nv12 = Vec::new();
    for index in 0..cfg.fps as usize {
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|at| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let [r, g, b, _] = seed.to_le_bytes();
                let (x, y) = ((at % w + index * 3) % w, at / w);
                match pattern {
                    Pattern::Flat => [40, 90, 160, 255],
                    Pattern::Noisy => [r, g, b, 255],
                    Pattern::Moving => [(x * 255 / w) as u8 ^ (r & 15), (y * 255 / h) as u8 ^ (g & 15), ((x + y) % 64 * 4) as u8, 255],
                }
            })
            .collect();
        color::rgba_to_nv12_bt709_strided(&rgba, w, h, w, &mut nv12);
        sink.push_video_nv12(&Nv12Frame { width: cfg.width, height: cfg.height, stride: cfg.width, data: &nv12, color: ColorSignal::BT709_LIMITED }).unwrap();
    }
    let finished = sink.finish().unwrap();
    std::fs::metadata(&finished.path).unwrap().len()
}

#[test]
fn a_capped_software_encode_lands_under_its_limit_and_the_probe_s_constant_quality_follows_the_content() {
    use video_export::{Rate, size_plan};
    let mut backends = Vec::new();
    #[cfg(windows)]
    {
        if video_export::mf::probe().is_ok() {
            backends.push((BackendChoice::MediaFoundation, Some(worker("mf-worker"))));
        } else {
            assert!(!required("mf"), "Windows Media Foundation is required on this runner");
        }
    }
    if ffmpeg::probe(None).is_ok_and(|info| info.encoders.iter().any(|encoder| encoder == "libx264")) {
        backends.push((BackendChoice::Ffmpeg, None));
    } else {
        assert!(!required("ffmpeg"), "FFmpeg with libx264 is required on this runner");
    }
    let dir = scratch("capped");
    let (limit, seconds) = (0.08, 1.0);
    let rate = (limit * size_plan::MB * 8.0 - 4096.0 * 8.0) / (seconds + size_plan::VBV_SECONDS);
    assert!(size_plan::bounded_bytes(rate, seconds, 0.0, 4096.0) <= limit * size_plan::MB + 1e-6);
    for (at, (backend, worker)) in backends.into_iter().enumerate() {
        let capped = VideoConfig { rate: Rate::Capped(rate as u32), software: true, ..config(30, backend) };
        let bytes = encode_pattern(&EncodeRequest { video: capped, audio: None, worker: worker.clone() }, &dir, &format!("capped{at}"), Pattern::Moving);
        assert!(bytes as f64 <= limit * size_plan::MB, "{backend:?}: {bytes} bytes is over the {limit} MB limit at {rate} bps");
        let constant = VideoConfig { rate: Rate::Constant, software: true, ..config(30, backend) };
        let request = EncodeRequest { video: constant, audio: None, worker };
        let flat = encode_pattern(&request, &dir, &format!("flat{at}"), Pattern::Flat);
        let noisy = encode_pattern(&request, &dir, &format!("noisy{at}"), Pattern::Noisy);
        assert!(noisy > flat * 10, "{backend:?}: constant quality spends on content ({flat} flat, {noisy} noisy bytes), so it is not a fixed rate");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_or_unusable_encoders_are_refused_by_name() {
    let empty = OsString::new();
    let missing = ffmpeg::locate_in(None, Some(&empty)).unwrap_err().to_string();
    assert_eq!(missing, if cfg!(windows) { ffmpeg::MISSING_WINDOWS } else { ffmpeg::MISSING_LINUX });
    let dir = scratch("missing");
    let chosen = dir.join("no-such-ffmpeg");
    let explicit = ffmpeg::locate_in(Some(&chosen), Some(&empty)).unwrap_err().to_string();
    assert!(explicit.contains("no-such-ffmpeg") && explicit.contains("Settings → Export encoding"), "{explicit}");

    let mut cfg = config(30, BackendChoice::Ffmpeg);
    cfg.ffmpeg_path = Some(chosen.clone());
    let request = EncodeRequest { video: cfg, audio: None, worker: None };
    let refusal = video_export::probe_encoders(&request, &dir.join("probe"), &EncoderControl::new()).unwrap_err();
    assert_eq!(refusal.tried.len(), 1);
    assert_eq!(refusal.tried[0].0, Backend::Ffmpeg);
    assert!(refusal.to_string().contains("no-such-ffmpeg"), "{refusal}");

    let no_aac = ffmpeg::FfmpegInfo { path: chosen, version: String::new(), encoder: "libx264".into(), encoders: vec!["libx264".into()], has_aac: false };
    let refused = ffmpeg::FfmpegSink::open_with(&no_aac, "libx264", &request.video, Some(AudioConfig::default()), &dir.join("stage"), EncoderControl::new());
    assert_eq!(refused.err().unwrap().to_string(), ffmpeg::MISSING_AAC);

    let stage = dir.join("worker.stage");
    std::fs::File::create_new(&stage).unwrap();
    let opened = video_export::mf_worker::WorkerSink::open(&worker("exit-at-once"), &request.video, None, &stage, EncoderControl::new());
    let why = opened.err().unwrap().to_string();
    assert!(why.contains("worker refused to start") || why.contains("exited"), "{why}");
    assert!(!stage.exists(), "the stage of a worker that never started is removed");
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing is left behind");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_completes_while_a_pipe_write_is_blocked() {
    let (lines_tx, lines) = mpsc::channel();
    let mut child = OwnedChild::spawn(child_command("stall-after-one-byte"), ChildOptions { stdout: false, stderr_lines: Some(lines_tx) }).unwrap();
    let control = EncoderControl::new();
    control.adopt(child.killer()).unwrap();
    let (handed_tx, handed) = mpsc::channel();
    let pusher = std::thread::spawn(move || {
        let mut pushed = 0u64;
        while child.send(vec![7u8; 8 << 20]).is_ok() {
            pushed += 1;
            let _ = handed_tx.send(pushed);
        }
        (pushed, child.written(), child.wait())
    });
    assert_eq!(handed.recv().unwrap(), 1, "the first frame reached the writer");
    assert!(lines.iter().any(|line| line == "stalled"), "the child signals that it stopped reading");
    control.terminate();
    let (pushed, written, exit) = pusher.join().unwrap();
    assert!(pushed <= 1, "no frame after the first was accepted while the write was blocked");
    assert_eq!(written, 0, "the blocked write never completed");
    assert!(exit.write_error.is_some(), "the writer woke with a broken pipe");
    assert!(!exit.success());
}

#[test]
fn cancel_completes_while_finalisation_is_blocked() {
    let (lines_tx, lines) = mpsc::channel();
    let mut child = OwnedChild::spawn(child_command("stall-after-eof"), ChildOptions { stdout: false, stderr_lines: Some(lines_tx) }).unwrap();
    let control = EncoderControl::new();
    control.adopt(child.killer()).unwrap();
    child.send(vec![1u8; 4096]).unwrap();
    let finaliser = std::thread::spawn(move || {
        child.close_input();
        child.wait()
    });
    assert!(lines.iter().any(|line| line == "input closed"), "the child read to the end and then hung");
    control.terminate();
    let exit = finaliser.join().unwrap();
    assert!(exit.write_error.is_none());
    assert!(!exit.success(), "the hung child was terminated");
}
