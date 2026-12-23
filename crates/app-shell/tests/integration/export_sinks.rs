use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use app_capture::capture::{
    BudgetLedger, EXPORT_MEMORY_BUDGET_BYTES, ExportPhase, FrameKey, GpuResourceKind, MEDIA_FOUNDATION_4K_BYTES, NV12_4K_TIGHT_BYTES, PollMode, ReadbackPoll,
    ReadbackSlot, RenderTarget, UHD_4K_SIZE,
};
use app_shell::export_nv12::{Nv12Converter, nv12_frame};
use app_shell::publish::{FAILED_WRITE, MediaStage, Overwrite, Protection, Published, STOPPED};
use video_export::{AudioConfig, Backend, BackendChoice, ColorSignal, EncodeRequest, EncoderControl, Quality, Selection, VideoConfig, WorkerCommand, color, mp4_boxes};

const ROLE: &str = "BATTLEPLAN_EXPORT_SINKS_TEST_ROLE";
const UHD_FRAMES: u64 = 20;

#[test]
fn child_role_entry() {
    if std::env::var_os(ROLE).is_some_and(|role| role == "mf-worker") {
        std::process::exit(video_export::mf_worker::run_worker());
    }
}

fn worker() -> WorkerCommand {
    WorkerCommand {
        program: std::env::current_exe().unwrap(),
        args: ["--exact", "export_sinks::child_role_entry", "--test-threads=1", "--quiet"].map(OsString::from).to_vec(),
        env: vec![(ROLE.into(), "mf-worker".into())],
    }
}

fn gpu() -> app_shell::shell::Gpu {
    app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bp-export-sinks-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pattern(width: u32, height: u32, solid: Option<[u8; 3]>) -> Vec<u8> {
    let special = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    (0..width * height)
        .flat_map(|i| {
            let [r, g, b] = solid.unwrap_or_else(|| {
                if i % 7 < special.len() as u32 {
                    special[(i % 7) as usize]
                } else {
                    [(i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 13 % 256) as u8]
                }
            });
            [r, g, b, 255]
        })
        .collect()
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8], size: [u32; 2], format: wgpu::TextureFormat) -> RenderTarget {
    let target = RenderTarget::new(device, size, format, wgpu::TextureUsages::COPY_DST).unwrap();
    let texels: Vec<u8> = match format {
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        _ => rgba.to_vec(),
    };
    queue.write_texture(
        target.texture().as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None },
        wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
    );
    target
}

fn convert(device: &wgpu::Device, queue: &wgpu::Queue, converter: &Nv12Converter, slot: &mut ReadbackSlot, target: &RenderTarget, index: u64, out: &mut Vec<u8>) {
    converter.submit_readback(device, queue, target.texture(), slot, FrameKey::screen(index)).unwrap();
    loop {
        match slot.poll_bytes_into(device, PollMode::Finite(Duration::from_secs(30)), out).unwrap() {
            ReadbackPoll::Ready(captured) => {
                assert_eq!(captured.frame, FrameKey::screen(index));
                return;
            }
            ReadbackPoll::Pending { .. } => {}
            other => panic!("NV12 readback ended as {other:?}"),
        }
    }
}

fn wake() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(|| {})
}

#[test]
fn frames_are_read_back_on_one_thread_while_another_one_keeps_submitting_to_the_same_device() {
    struct Ended<'a>(&'a AtomicBool);
    impl Drop for Ended<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    const SIZE: [u32; 2] = [64, 64];
    let gpu = gpu();
    let (device, queue) = (&gpu.map.device, &gpu.map.queue);
    let target = upload(device, queue, &pattern(64, 64, None), SIZE, wgpu::TextureFormat::Rgba8Unorm);
    let converter = Nv12Converter::new(device, queue, SIZE, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut slot = ReadbackSlot::for_nv12(device, SIZE, wake()).unwrap();
    let ended = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ended.load(Ordering::Acquire) {
                queue.submit(std::iter::empty::<wgpu::CommandBuffer>());
            }
        });
        let _ended = Ended(&ended);
        let mut planes = Vec::new();
        for index in 0..1_000 {
            converter.submit_readback(device, queue, target.texture(), &mut slot, FrameKey::screen(index)).unwrap();
            while let ReadbackPoll::Pending { .. } = slot.poll_bytes_into(device, PollMode::Finite(Duration::from_micros(1)), &mut planes).unwrap() {}
        }
    });
    assert_eq!(slot.accepted_count(), 1_000, "every frame came back");
}

#[test]
fn gpu_bt709_nv12_matches_the_cpu_reference_and_its_row_pitch() {
    let gpu = gpu();
    let (device, queue) = (&gpu.map.device, &gpu.map.queue);
    for (size, format, slack) in [
        ([34u32, 18u32], wgpu::TextureFormat::Rgba8Unorm, 0i16),
        ([34, 18], wgpu::TextureFormat::Bgra8Unorm, 0),
        ([256, 144], wgpu::TextureFormat::Bgra8Unorm, 0),
        ([66, 10], wgpu::TextureFormat::Bgra8UnormSrgb, 1),
    ] {
        let rgba = pattern(size[0], size[1], None);
        let target = upload(device, queue, &rgba, size, format);
        let converter = Nv12Converter::new(device, queue, size, format).unwrap();
        let layout = converter.layout();
        assert_eq!(layout.bytes_per_row % 256, 0);
        let mut slot = ReadbackSlot::for_nv12(device, size, wake()).unwrap();
        let mut gpu_planes = Vec::new();
        convert(device, queue, &converter, &mut slot, &target, 0, &mut gpu_planes);
        assert_eq!(gpu_planes.len() as u64, layout.padded_bytes);
        let mut cpu = Vec::new();
        color::rgba_to_nv12_bt709_strided(&rgba, size[0] as usize, size[1] as usize, layout.bytes_per_row as usize, &mut cpu);
        let stride = layout.bytes_per_row as usize;
        for row in 0..(size[1] + size[1] / 2) as usize {
            for col in 0..size[0] as usize {
                let (got, want) = (gpu_planes[row * stride + col], cpu[row * stride + col]);
                assert!((i16::from(got) - i16::from(want)).abs() <= slack, "{format:?} {size:?} row {row} col {col}: GPU {got}, CPU {want}");
            }
        }
        let frame = nv12_frame(&gpu_planes, layout);
        assert_eq!((frame.stride, frame.color), (layout.bytes_per_row, ColorSignal::BT709_LIMITED));
        frame.validate(size).unwrap();
    }
    assert!(Nv12Converter::new(device, queue, [33, 18], wgpu::TextureFormat::Rgba8Unorm).is_err(), "odd sizes are refused");
}

fn existing_files(dir: &Path) -> (PathBuf, PathBuf, Published) {
    let destination = dir.join("clip.mp4");
    let recording = dir.join("campaign.battleplan");
    std::fs::write(&destination, b"existing export bytes").unwrap();
    std::fs::write(&recording, b"recording bytes").unwrap();
    let published = Published::default();
    published.set(Protection { open: vec![recording.clone()], ..Protection::default() });
    (destination, recording, published)
}

fn assert_untouched(dir: &Path, destination: &Path, recording: &Path) {
    assert_eq!(std::fs::read(destination).unwrap(), b"existing export bytes");
    assert_eq!(std::fs::read(recording).unwrap(), b"recording bytes");
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["campaign.battleplan", "clip.mp4"], "every owned stage and sidecar is gone");
}

#[test]
fn cancellation_and_injected_disk_failure_preserve_existing_output_and_recording_bytes() {
    let dir = scratch("preserve");
    let (destination, recording, published) = existing_files(&dir);
    let verified = |_: &Path| Ok(());

    assert!(MediaStage::create(&published, &recording).is_err(), "the open recording is never a destination");
    assert!(MediaStage::create(&published, &dir.join("other.battleplan")).is_err(), "no recording name is a destination");

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"half an export").unwrap();
    std::fs::write(video_export::stage_sidecar(stage.path(), video_export::AUDIO_SIDECAR), b"pcm").unwrap();
    let stopped = AtomicBool::new(true);
    let why = stage.publish(&published, Overwrite::Confirmed, &stopped, verified).unwrap_err();
    assert!(why.contains(STOPPED), "{why}");
    assert_untouched(&dir, &destination, &recording);

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"a whole export").unwrap();
    published.fail_next(1);
    let why = stage.publish(&published, Overwrite::Confirmed, &AtomicBool::new(false), verified).unwrap_err();
    assert!(why.contains(FAILED_WRITE), "{why}");
    assert_untouched(&dir, &destination, &recording);

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"a broken export").unwrap();
    let why = stage.publish(&published, Overwrite::Confirmed, &AtomicBool::new(false), |_| Err("holds 3 video frames; 30 were scheduled".to_owned())).unwrap_err();
    assert!(why.contains("30 were scheduled"), "{why}");
    assert_untouched(&dir, &destination, &recording);

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"a new export").unwrap();
    let why = stage.publish(&published, Overwrite::CreateOnly, &AtomicBool::new(false), verified).unwrap_err();
    assert!(why.contains("clip.mp4 already exists"), "{why}");
    assert_untouched(&dir, &destination, &recording);

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"a verified prefix").unwrap();
    let partial = stage.publish_partial(&published, &destination, verified).unwrap();
    assert_eq!(partial.path, dir.join("clip (1).mp4"));
    assert_eq!(std::fs::read(&partial.path).unwrap(), b"a verified prefix");
    std::fs::remove_file(&partial.path).unwrap();
    assert_untouched(&dir, &destination, &recording);

    let stage = MediaStage::create(&published, &destination).unwrap();
    std::fs::write(stage.path(), b"the confirmed export").unwrap();
    let saved = stage.publish(&published, Overwrite::Confirmed, &AtomicBool::new(false), verified).unwrap();
    assert_eq!(saved.path, destination);
    assert_eq!(std::fs::read(&destination).unwrap(), b"the confirmed export");
    assert_eq!(std::fs::read(&recording).unwrap(), b"recording bytes");
    let _ = std::fs::remove_dir_all(&dir);
}

fn mf_available() -> bool {
    #[cfg(windows)]
    {
        video_export::mf::probe().is_ok()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn encoder_request(size: [u32; 2], fps: u32, audio: bool) -> Option<EncodeRequest> {
    let backend = if mf_available() {
        BackendChoice::MediaFoundation
    } else if video_export::ffmpeg::probe(None).is_ok() {
        BackendChoice::Ffmpeg
    } else {
        println!("not run: no system encoder on this machine");
        return None;
    };
    Some(EncodeRequest {
        video: VideoConfig::new(size, fps, Quality::High, backend, None),
        audio: audio.then(AudioConfig::default),
        worker: Some(worker()),
    })
}

#[test]
#[cfg_attr(not(windows), ignore = "needs FFmpeg on PATH, which tools/linux-setup.sh does not install; run with --run-ignored where it is installed")]
fn gpu_nv12_frames_encode_through_an_owned_encoder_and_publish_over_the_existing_file() {
    let Some(request) = encoder_request([256, 144], 30, true) else { return };
    let dir = scratch("publish");
    let (destination, recording, published) = existing_files(&dir);
    let gpu = gpu();
    let (device, queue) = (&gpu.map.device, &gpu.map.queue);
    let control = EncoderControl::new();
    let selection = video_export::probe_encoders(&request, &dir.join("probe.mp4"), &control).unwrap_or_else(|refusal| panic!("{refusal}"));
    let stage = MediaStage::create(&published, &destination).unwrap();
    let mut sink = video_export::open_selected(&request, &selection, stage.path(), &control).unwrap();
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let converter = Nv12Converter::new(device, queue, [256, 144], format).unwrap();
    let mut slot = ReadbackSlot::for_nv12(device, [256, 144], wake()).unwrap();
    let mut planes = Vec::new();
    for index in 0..30u64 {
        let colour = [[0, 0, 0], [255, 255, 255], [220, 30, 40]][(index / 10) as usize];
        let target = upload(device, queue, &pattern(256, 144, Some(colour)), [256, 144], format);
        convert(device, queue, &converter, &mut slot, &target, index, &mut planes);
        sink.push_video_nv12(&nv12_frame(&planes, converter.layout())).unwrap();
        sink.push_audio_stereo_i16(&vec![0i16; video_export::schedule::audio_frames_for_index(index, 30) * 2]).unwrap();
    }
    let finished = sink.finish().unwrap();
    assert_eq!((finished.frames, finished.audio_frames), (30, 44_100));
    let expect = mp4_boxes::MediaExpectation { frames: 30, fps: 30, width: 256, height: 144, audio_frames: Some(44_100), color: ColorSignal::BT709_LIMITED };
    let saved = stage.publish(&published, Overwrite::Confirmed, &AtomicBool::new(false), |path| mp4_boxes::verify_media(path, &expect).map(|_| ())).unwrap();
    assert_eq!(saved.path, destination);
    let tables = mp4_boxes::verify_media(&destination, &expect).unwrap();
    assert_eq!(tables.video.unwrap().sample_count, 30);
    assert_eq!(std::fs::read(&recording).unwrap(), b"recording bytes");
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["campaign.battleplan", "clip.mp4"]);
    println!("published {} with {}", destination.display(), selection.report());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg_attr(not(windows), ignore = "needs FFmpeg on PATH, which tools/linux-setup.sh does not install; run with --run-ignored where it is installed")]
fn cancelling_a_running_encode_preserves_the_existing_output() {
    let Some(request) = encoder_request([256, 144], 30, false) else { return };
    let dir = scratch("cancel");
    let (destination, recording, published) = existing_files(&dir);
    let control = EncoderControl::new();
    let selection = Selection { backend: if request.video.backend == BackendChoice::MediaFoundation { Backend::MediaFoundation } else { Backend::Ffmpeg }, ffmpeg: None, label: String::new(), skipped: Vec::new() };
    let stage = MediaStage::create(&published, &destination).unwrap();
    let mut sink = video_export::open_selected(&request, &selection, stage.path(), &control).unwrap();
    let mut nv12 = Vec::new();
    color::rgba_to_nv12_bt709(&pattern(256, 144, Some([10, 200, 30])), 256, 144, &mut nv12);
    let frame = video_export::Nv12Frame { width: 256, height: 144, stride: 256, data: &nv12, color: ColorSignal::BT709_LIMITED };
    for _ in 0..5 {
        sink.push_video_nv12(&frame).unwrap();
    }
    sink.control().expect("an owned encoder exposes its control").terminate();
    let pushed = sink.push_video_nv12(&frame);
    let finished = sink.finish();
    assert!(pushed.is_err() || finished.is_err(), "a terminated encoder never finishes");
    assert_eq!(finished.map(|_| ()).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    drop(stage);
    assert_untouched(&dir, &destination, &recording);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uhd_conversion_and_encoder_child_peaks_are_measured_through_finalisation() {
    let gpu = gpu();
    let (device, queue) = (&gpu.map.device, &gpu.map.queue);
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let converter = Nv12Converter::new(device, queue, UHD_4K_SIZE, format).unwrap();
    assert_eq!(converter.layout().padded_bytes, NV12_4K_TIGHT_BYTES);
    let mut slot = ReadbackSlot::for_nv12(device, UHD_4K_SIZE, wake()).unwrap();
    assert_eq!(slot.charged_bytes(), NV12_4K_TIGHT_BYTES);
    let target = upload(device, queue, &pattern(UHD_4K_SIZE[0], UHD_4K_SIZE[1], None), UHD_4K_SIZE, format);
    let mut ledger = BudgetLedger::new("synthetic 4K pattern", gpu.map.adapter.get_info().name, UHD_4K_SIZE, EXPORT_MEMORY_BUDGET_BYTES, 0);
    ledger.gpu.sync_render_target("export target", Some(&target));
    converter.charge(&mut ledger.gpu);
    ledger.gpu.sync_readback_slot("export readback", &slot);
    assert_eq!(ledger.gpu.by_kind().get(&GpuResourceKind::ConversionBuffer).copied(), Some(converter.gpu_bytes()));
    let mut planes = Vec::with_capacity(NV12_4K_TIGHT_BYTES as usize);
    convert(device, queue, &converter, &mut slot, &target, 0, &mut planes);
    assert_eq!(planes.len() as u64, NV12_4K_TIGHT_BYTES);
    assert_eq!(planes.capacity() as u64, NV12_4K_TIGHT_BYTES, "the host plane buffer is reused, not regrown");
    let mut census = platform::meter::ChildCensus::new();
    ledger.record_sample(ExportPhase::RenderEncode, "4K conversion", &mut census, Some(device), planes.capacity() as u64);

    let mut backends = Vec::new();
    if mf_available() {
        backends.extend([(Backend::MediaFoundation, false), (Backend::MediaFoundation, true)]);
    }
    if video_export::ffmpeg::probe(None).is_ok() {
        backends.push((Backend::Ffmpeg, false));
    }
    let dir = scratch("uhd");
    for (backend, software) in backends {
        let choice = if backend == Backend::MediaFoundation { BackendChoice::MediaFoundation } else { BackendChoice::Ffmpeg };
        let request = EncodeRequest {
            video: VideoConfig { software, ..VideoConfig::new(UHD_4K_SIZE, 30, Quality::High, choice, None) },
            audio: Some(AudioConfig::default()),
            worker: Some(worker()),
        };
        let control = EncoderControl::new();
        let selection = Selection { backend, ffmpeg: None, label: String::new(), skipped: Vec::new() };
        let stage = dir.join("uhd.mp4.stage");
        std::fs::File::create_new(&stage).unwrap();
        let mut sink = video_export::open_selected(&request, &selection, &stage, &control).unwrap();
        let child = census.track_pid("encoder", sink.child_pid().expect("the encoder runs as an owned child")).unwrap();
        let mut encoding = Vec::new();
        for index in 0..UHD_FRAMES {
            sink.push_video_nv12(&nv12_frame(&planes, converter.layout())).unwrap();
            sink.push_audio_stereo_i16(&vec![0i16; video_export::schedule::audio_frames_for_index(index, 30) * 2]).unwrap();
            if index % 5 == 4 {
                let sample = ledger.record_sample(ExportPhase::RenderEncode, format!("{} 4K frame {index}", backend.name()), &mut census, Some(device), planes.capacity() as u64);
                encoding.push(sample.children_private_bytes);
            }
        }
        let finished = sink.finish().unwrap();
        let exited = census.prune_exited();
        let encoder_peak = exited.iter().find(|entry| entry.id == child).map_or(0, |entry| entry.observed_peak_private);
        let final_sample = ledger.record_sample(ExportPhase::Finalise, format!("{} after finalise", backend.name()), &mut census, Some(device), 0);
        let expect = mp4_boxes::MediaExpectation { frames: UHD_FRAMES, fps: 30, width: 3840, height: 2160, audio_frames: Some(finished.audio_frames), color: ColorSignal::BT709_LIMITED };
        mp4_boxes::verify_media(&finished.path, &expect).unwrap();
        println!("4K_ENCODER_REPORT backend={} encoder_child_peak_private={encoder_peak} while_encoding={encoding:?} final={final_sample:?}", finished.backend);
        if cfg!(windows) {
            assert!(encoder_peak > 0, "the encoder child's lifetime peak, finalisation included, was observed");
        }
        if backend == Backend::MediaFoundation {
            assert!(encoder_peak <= MEDIA_FOUNDATION_4K_BYTES, "{}'s 4K peak of {encoder_peak} bytes is over the {MEDIA_FOUNDATION_4K_BYTES} export admission counts for it", finished.backend);
        }
        let (settled, last) = (encoding[1], *encoding.last().unwrap());
        assert!(last.saturating_sub(settled) < 64 << 20, "{} grew from {settled} to {last} bytes between frames 9 and 19: frames are piling up", finished.backend);
        video_export::remove_stage(&stage);
    }
    println!("4K_CONVERSION_REPORT {:?}", ledger.report());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_webp_loop_that_slowly_darkens_stays_close_to_what_was_drawn_and_a_still_one_repeats_its_first_frame() {
    use video_export::loops::{Encoder, Encoding, Lanes};

    const SIZE: [u32; 2] = [100, 60];
    const FRAMES: u32 = 40;
    const MILLISECONDS: i32 = 100;
    let drawn = |at: u32| -> Vec<u8> {
        (0..SIZE[1])
            .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let far_corner = x >= 92 && y >= 52 && at % 2 == 1;
                let moving = far_corner || (2..12).contains(&y) && (at * 2..at * 2 + 14).contains(&x);
                let [r, g, b] = if moving { [220, 40, 60] } else { [90 + x, 120 + y, 150].map(|level| level.saturating_sub(at * 2) as u8) };
                [r, g, b, 255]
            })
            .collect()
    };
    let film = |frames: &[Vec<u8>], quality: f32| -> Vec<Vec<u8>> {
        let (mut file, stop) = (Vec::new(), AtomicBool::new(false));
        let mut encoder = Encoder::new(&mut file, SIZE, 10, Encoding::Webp { quality, frame_bytes: None }, Lanes::apart(3).next().unwrap()).unwrap();
        for frame in frames {
            encoder.push_rgba(Arc::new(frame.clone()), &stop).unwrap();
        }
        encoder.finish(&stop).unwrap();
        let decoded: Vec<(i32, Vec<u8>)> = webp_animation::Decoder::new(&file).unwrap().into_iter().map(|frame| (frame.timestamp(), frame.data().to_vec())).collect();
        if let [(_, only)] = &decoded[..] {
            return vec![only.clone(); frames.len()];
        }
        (0..frames.len() as i32).map(|at| decoded.iter().find(|(end, _)| *end > at * MILLISECONDS).expect("a frame is on screen at every moment").1.clone()).collect()
    };
    let farthest_block = |seen: &[u8], drawn: &[u8]| {
        let mut sums = std::collections::BTreeMap::<(usize, usize, usize), (i32, i32)>::new();
        for (at, (seen, drawn)) in seen.iter().zip(drawn).enumerate() {
            let (pixel, channel) = (at / 4, at % 4);
            let block = sums.entry((pixel % SIZE[0] as usize / 8, pixel / SIZE[0] as usize / 8, channel)).or_default();
            *block = (block.0 + i32::from(*seen) - i32::from(*drawn), block.1 + 1);
        }
        sums.values().map(|(sum, count)| (sum / count).abs()).max().unwrap_or_default()
    };
    let dusk: Vec<Vec<u8>> = (0..FRAMES).map(drawn).collect();
    let still = vec![drawn(0); FRAMES as usize];
    for quality in [60.0, 75.0, 90.0] {
        for (at, (seen, drawn)) in film(&dusk, quality).iter().zip(&dusk).enumerate() {
            let far = farthest_block(seen, drawn);
            assert!(far <= 40, "quality {quality}: a block of frame {at} is {far} levels from what was drawn, so the film kept an older picture there");
        }
        let seen = film(&still, quality);
        assert!(seen.iter().all(|frame| *frame == seen[0]), "quality {quality}: nothing moves, so every frame shows the first");
    }
}

fn moving(size: [u32; 2], at: u32, nudge: u8) -> Vec<u8> {
    let [width, height] = size;
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let inside = (at * 5..at * 5 + 14).contains(&x) && (8..24).contains(&y);
            let [r, g, b] = if inside { [220, 40, 60] } else { [(x * 3) as u8, (y * 4) as u8, 90] };
            [r.saturating_add(nudge), g, b, 255]
        })
        .collect()
}

#[test]
fn a_webp_loop_encoded_in_runs_is_the_file_libwebp_writes_in_one_piece_and_a_loop_is_the_same_on_every_number_of_lanes() {
    use video_export::loops::{Encoder, Encoding, Lanes, milliseconds};
    use webp_animation::{EncoderOptions, EncodingConfig, EncodingType, LossyEncodingConfig};

    const SIZE: [u32; 2] = [64, 48];
    const FPS: u32 = 15;
    const NEAR: &str = "near repeats across runs";
    let written = |frames: &[Vec<u8>], encoding, lanes| {
        let mut file = Vec::new();
        let (stop, mut encoder) = (AtomicBool::new(false), Encoder::new(&mut file, SIZE, FPS, encoding, lanes).unwrap());
        for frame in frames {
            encoder.push_rgba(Arc::new(frame.clone()), &stop).unwrap();
        }
        let bytes = encoder.finish(&stop).unwrap();
        assert_eq!(bytes, file.len() as u64);
        file
    };
    let one_piece = |frames: &[Vec<u8>], quality| {
        let real = EncodingConfig { encoding_type: EncodingType::Lossy(LossyEncodingConfig { pass: 1, ..LossyEncodingConfig::default() }), quality, method: 4 };
        let mut encoder = webp_animation::Encoder::new_with_options((SIZE[0], SIZE[1]), EncoderOptions { encoding_config: Some(real), ..EncoderOptions::default() }).unwrap();
        let mut at = 0;
        for (index, frame) in frames.iter().enumerate() {
            encoder.add_frame(frame, at).unwrap();
            at += milliseconds(index as u32, FPS) as i32;
        }
        encoder.finalize(at).unwrap().to_vec()
    };
    let one_lane = Lanes::apart(1).next().unwrap();
    let ways = || Lanes::apart(5).take(1).chain(Lanes::in_place());
    let of = |shown: &[(u32, u8)]| shown.iter().map(|&(at, nudge)| moving(SIZE, at, nudge)).collect::<Vec<_>>();
    let cases = [
        ("one frame", of(&[(0, 0)])),
        ("nothing moves", of(&[(1, 0), (1, 0), (1, 0)])),
        ("two frames", of(&[(0, 0), (1, 0)])),
        ("exactly one run", of(&[(0, 0), (1, 0), (2, 0), (3, 0)])),
        ("one frame past a run", of(&[(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)])),
        ("repeats across runs", of(&[(0, 0), (0, 0), (1, 0), (2, 0), (3, 0), (3, 0), (4, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (8, 0)])),
        (NEAR, of(&[(0, 0), (0, 0), (1, 0), (2, 0), (3, 0), (3, 1), (3, 2), (3, 9), (4, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (8, 3), (8, 6), (8, 6)])),
    ];
    for (name, frames) in &cases {
        for quality in [60.0, 75.0, 90.0] {
            let of_lanes = |lanes| written(frames, Encoding::Webp { quality, frame_bytes: None }, lanes);
            let alone = of_lanes(one_lane);
            for lanes in ways() {
                assert!(of_lanes(lanes) == alone, "{name}: a WebP of quality {quality} is another file with {lanes:?}");
            }
            assert!(*name == NEAR || alone == one_piece(frames, quality), "{name}: quality {quality} is not the file libwebp writes in one piece");
        }
        for colours in [256, 64] {
            let alone = written(frames, Encoding::Gif { colours }, one_lane);
            for lanes in ways() {
                assert!(written(frames, Encoding::Gif { colours }, lanes) == alone, "{name}: a GIF of {colours} colours is another file with {lanes:?}");
            }
        }
    }
}
