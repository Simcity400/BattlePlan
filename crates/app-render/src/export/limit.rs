use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use app_base::export_plan::{self, Estimate, Need};
use app_state::export::{Output, Phase, Progress};
use video_export::loops::{Encoder, Encoding};
use video_export::size_plan::{self, MB};
use video_export::{mp4_boxes, EncodeRequest, Rate, VideoConfig, VideoSink};

use super::{admission, ask, draw_nv12, freeze, loop_encoding, pipeline, plan, wake, Fault, Media, Painter, Recipe, Run, Stopped, Watch};
use crate::export_nv12::{nv12_frame, Nv12Converter};
use crate::publish::MediaStage;
use app_capture::capture::{unpack_rgba8, ReadbackSlot, Rgba8Layout};

pub(crate) const PROBE_EMPTY: &str = "The size probe drew no frames to measure";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    pub bps: u32,
    pub limit: f64,
}

pub fn windows(total: u64, fps: u32) -> Vec<Range<u64>> {
    let length = (size_plan::PROBE_SECONDS * f64::from(fps)).round().max(1.0) as u64;
    let samples = size_plan::PROBE_SAMPLES as u64;
    if total <= length * samples {
        return std::iter::once(0..total).collect();
    }
    (0..samples)
        .map(|sample| {
            let centre = total * (2 * sample + 1) / (2 * samples);
            let start = centre.saturating_sub(length / 2).min(total - length);
            start..start + length
        })
        .collect()
}

pub(crate) fn stream_bytes(path: &Path) -> std::io::Result<u64> {
    let summary = mp4_boxes::inspect_mp4(path)?;
    Ok(summary.boxes.iter().filter(|top| &top.kind == b"mdat").map(|top| top.size).sum())
}

pub(crate) fn video_over(limit: f64, size: [u32; 2]) -> String {
    format!("This video is over {} at {} × {} even after its retry", app_state::export::megabytes_label(limit), size[0], size[1])
}

pub fn megabytes(bytes: f64) -> String {
    format!("{:.1} MB", bytes / MB)
}

pub(super) fn need(run: &Run<'_>, watch: &mut dyn Watch) -> Result<Need, Stopped> {
    let config = run.recipe.inputs.job.config;
    let size = export_plan::probe_size(&config);
    let fps = export_plan::probe_fps(&config);
    let mut inputs = run.recipe.inputs.clone();
    (inputs.job.config.width, inputs.job.config.height) = (size[0], size[1]);
    let mut recipe = freeze(inputs, run.reader).map_err(Stopped::failed)?;
    if let Media::Video { schedule, .. } = &mut recipe.media {
        schedule.fps = fps;
    }
    let probing = Run { recipe: &recipe, reader: run.reader, device: run.device, text: Arc::clone(&run.text), art: run.art.clone(), published: run.published, worker: run.worker.clone(), control: run.control, work: run.work };
    let frame_plan = plan(&recipe, run.reader).map_err(Stopped::failed)?;
    let total = frame_plan.summary().schedule.total_frames;
    let samples = windows(total, fps);
    let looped = matches!(recipe.media, Media::Loop { .. });
    let mut painter = Painter::new(&probing, &frame_plan).map_err(|why| run.control.stopped(why))?;
    let stage = MediaStage::create(run.published, &run.recipe.inputs.destination).map_err(Stopped::failed)?;
    let sample_path = video_export::stage_sidecar(stage.path(), ".need.mp4");
    let request = EncodeRequest {
        video: VideoConfig { rate: Rate::Constant, software: true, ..VideoConfig::new(size, fps, size_plan::PROBE_QUALITY, run.recipe.inputs.backend, run.recipe.inputs.ffmpeg.clone()) },
        audio: None,
        worker: run.worker.clone(),
    };
    let selection = if looped {
        None
    } else {
        let check = video_export::stage_sidecar(stage.path(), ".probe.mp4");
        Some(video_export::probe_encoders(&request, &check, &run.control.encoder).map_err(|refusal| run.control.faulted(Fault::Encoder, format!("{}: {refusal}", video_export::NO_CONSTANT_QUALITY)))?)
    };
    let converter = (!looped).then(|| Nv12Converter::new(&run.device.device, &run.device.queue, size, run.device.format)).transpose().map_err(|error| Stopped::failed(format!("{error:?}")))?;
    let device = &run.device.device;
    let quality = export_plan::quality(config.quality);
    let webp = Encoding::Webp { quality: video_export::webp_loop::quality(quality), frame_bytes: None };
    let gif = Encoding::Gif { colours: size_plan::palette(quality) };
    let (loop_slots, threads) = admission::loop_share(&ask(&recipe), |threads| webp.held_bytes(size, threads) + gif.held_bytes(size, threads));
    let slots = (0..if looped { loop_slots } else { admission::admit(&ask(&recipe)).map_or(1, |admitted| admitted.frames_in_flight) }).map(|_| if looped { ReadbackSlot::for_rgba8(device, size, wake()) } else { ReadbackSlot::for_nv12(device, size, wake()) }).collect::<Result<Vec<_>, _>>().map_err(|error| Stopped::failed(format!("{error:?}")))?;
    let (padded, format) = (Rgba8Layout::checked(size).map_err(|error| Stopped::failed(format!("{error:?}")))?, painter.target.format());
    let pixels = f64::from(size[0]) * f64::from(size[1]);
    let (mut h264_bits, mut webp_bits, mut gif_bits, mut pixel_frames) = (0.0, 0.0, 0.0, 0.0);
    let mut sink: Option<Box<dyn VideoSink>> = None;
    let mut loop_sample = None;
    let mut cursor = frame_plan.video_cursor(run.work).map_err(|error| Stopped::failed(error.to_string()))?;
    let wanted: u64 = samples.iter().map(|window| window.end - window.start).sum();
    let mut drawn = 0u64;
    let fail = |error: std::io::Error| run.control.stopped(error.to_string());
    let encoder = |error: std::io::Error| run.control.faulted(Fault::Encoder, error.to_string());
    let mut take = |frame: &pipeline::Drawn, slot: &mut ReadbackSlot, watch: &mut dyn Watch| -> Result<(), Stopped> {
        let Some(window) = samples.iter().find(|window| window.contains(&frame.index)) else { return Ok(()) };
        if looped {
            let pixels = pipeline::read(slot, device, run.control, frame.key, |bytes| {
                let mut rgba = Vec::new();
                unpack_rgba8(bytes, padded, format, &mut rgba).map_err(|error| Stopped::failed(format!("{error:?}")))?;
                Ok(Arc::new(rgba))
            })?;
            let (webp, gif) = match &mut loop_sample {
                Some(writers) => writers,
                None => {
                    let open = |encoding| Encoder::new(std::io::sink(), size, fps, encoding, threads).map_err(fail);
                    loop_sample.insert((open(webp)?, open(gif)?))
                }
            };
            webp.push_rgba(Arc::clone(&pixels), &run.control.stop).map_err(fail)?;
            gif.push_rgba(pixels, &run.control.stop).map_err(fail)?;
        } else if let Some(converter) = &converter {
            pipeline::read(slot, device, run.control, frame.key, |planes| {
                if sink.is_none() {
                    let selected = selection.as_ref().ok_or_else(|| Stopped::failed(PROBE_EMPTY))?;
                    sink = Some(video_export::open_selected(&request, selected, &sample_path, &run.control.encoder).map_err(encoder)?);
                }
                sink.as_mut().map_or(Ok(()), |sink| sink.push_video_nv12(&nv12_frame(planes, converter.layout()))).map_err(encoder)
            })?;
        }
        drawn += 1;
        watch.progress(Progress { frame: u32::try_from(drawn).unwrap_or(u32::MAX), frames: u32::try_from(wanted).unwrap_or(u32::MAX), hour: frame.hour, phase: Phase::Preparing });
        if frame.index + 1 == window.end {
            let frames = (window.end - window.start) as f64;
            pixel_frames += pixels * frames;
            if let Some(open) = sink.take() {
                let finished = open.finish_cancellable(&run.control.stop).map_err(encoder)?;
                let streams = stream_bytes(&finished.path);
                video_export::remove_stage(&finished.path);
                h264_bits += streams.map_err(fail)? as f64 * 8.0;
            }
            if let Some((webp, gif)) = loop_sample.take() {
                webp_bits += webp.finish(&run.control.stop).map_err(fail)? as f64 * 8.0;
                gif_bits += gif.finish(&run.control.stop).map_err(fail)? as f64 * 8.0;
            }
        }
        Ok(())
    };
    let submit = |painter: &mut Painter, key, slot: &mut ReadbackSlot| match &converter {
        Some(converter) => draw_nv12(painter, run.device, converter, key, slot),
        None => painter.draw(run.device, key, Some(slot)),
    };
    pipeline::overlapped(&probing, &mut painter, &mut cursor, (slots, &|index| samples.iter().any(|window| window.contains(&index))), watch, submit, &mut take)?;
    run.control.check()?;
    if pixel_frames <= 0.0 {
        return Err(Stopped::failed(PROBE_EMPTY));
    }
    let per = |bits: f64| (bits > 0.0).then_some(bits / pixel_frames);
    Ok(if looped { Need { h264: None, webp: per(webp_bits), gif: per(gif_bits) } } else { Need { h264: per(h264_bits), webp: None, gif: None } })
}

pub(super) fn planned(run: &Run<'_>, watch: &mut dyn Watch) -> Result<Option<Recipe>, Stopped> {
    let config = run.recipe.inputs.job.config;
    if config.size_limit.is_none() || config.output == Output::Picture {
        return Ok(None);
    }
    let need = need(run, watch)?;
    let summary = super::output_summary(&config, &plan(run.recipe, run.reader).map_err(Stopped::failed)?);
    let frames = u32::try_from(summary.total_frames).unwrap_or(u32::MAX);
    let mut estimate = export_plan::estimate(&config, summary.output_seconds, frames, &need).ok_or_else(|| Stopped::failed(PROBE_EMPTY))?;
    let fits = if config.auto_size { super::admission::fitting(&super::ask(run.recipe).at(estimate.size())) } else { estimate.size() };
    if fits != estimate.size() {
        let fixed = app_state::export::ExportConfig { auto_size: false, width: fits[0], height: fits[1], ..config };
        estimate = export_plan::estimate(&fixed, summary.output_seconds, frames, &need).ok_or_else(|| Stopped::failed(PROBE_EMPTY))?;
    }
    if estimate.too_long() {
        return Err(run.control.stopped(estimate.too_long_reason()));
    }
    watch.note(&format!("Estimate {}", estimate.label()));
    let mut inputs = run.recipe.inputs.clone();
    let size = estimate.size();
    (inputs.job.config.width, inputs.job.config.height) = (size[0], size[1]);
    let mut recipe = freeze(inputs, run.reader).map_err(Stopped::failed)?;
    match (&mut recipe.media, estimate) {
        (Media::Video { schedule, cap, .. }, Estimate::Video { plan, limit, .. }) => {
            schedule.fps = plan.fps;
            *cap = Some(Cap { bps: plan.video_bps.round().max(1.0) as u32, limit });
        }
        (Media::Loop { encoding, .. }, Estimate::Loop { plan, .. }) => *encoding = loop_encoding(&config, Some(plan)),
        _ => {}
    }
    Ok(Some(recipe))
}
