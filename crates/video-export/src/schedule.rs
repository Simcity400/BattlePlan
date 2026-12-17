pub mod frame_plan;

use crate::AUDIO_SAMPLE_RATE;
use serde::{Deserialize, Serialize};
use std::io;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GapKind {
    Recording,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub first: i32,
    pub last: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub kind: GapKind,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRequest {
    pub from_hour: i32,
    pub to_hour: i32,
    pub fps: u32,
    pub hours_per_second: f64,
    pub skip_gaps: bool,
    pub cut_card_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutNotice {
    pub from_hour: i32,
    pub to_hour: i32,
    pub omitted_hours: u32,
    pub kind: GapKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameKind {
    Recorded {
        hour: i32,
        fraction: f64,
        reset_continuity: bool,
        cut_banner: Option<CutNotice>,
    },
    GapCard {
        hour: i32,
        gap_first: i32,
        gap_last: i32,
        kind: GapKind,
        crossed_gap: Option<CutNotice>,
    },
    SkipCutCard(CutNotice),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduledFrame {
    pub frame_index: u64,
    pub kind: FrameKind,
    pub presentation_time: f64,
    pub audio_frames: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CadenceInfo {
    pub hours_per_frame: f64,
    pub uneven: bool,
    pub suggested_hours_per_second: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleSummary {
    pub from_hour: i32,
    pub to_hour: i32,
    pub recorded_hours: u64,
    pub missing_hours: u64,
    pub gap_count: usize,
    pub total_frames: u64,
    pub output_seconds: f64,
    pub cadence: CadenceInfo,
    #[serde(skip)]
    stretches: Arc<[Span]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewFrame {
    pub frame: ScheduledFrame,
    pub seed_frames: Vec<ScheduledFrame>,
}

#[derive(Clone, Debug)]
pub struct FrameSchedule {
    pub fps: u32,
    pub hours_per_second: f64,
    pub skip_gaps: bool,
    pub cut_frames: u32,
    pub summary: ScheduleSummary,
    gaps: Vec<Gap>,
    single_fraction: Option<f64>,
}

impl FrameSchedule {
    pub fn total_frames(&self) -> u64 {
        self.summary.total_frames
    }

    pub fn first_recorded(&self) -> Option<(i32, f64)> {
        if let Some(frac) = self.single_fraction {
            return Some((self.summary.from_hour, frac));
        }
        if self.summary.stretches.is_empty() {
            return None;
        }
        if self.skip_gaps {
            return Some((self.summary.stretches[0].first, 0.0));
        }
        let step_hours = self.hours_per_second / f64::from(self.fps.max(1));
        let from = self.summary.from_hour;
        let to = self.summary.to_hour;
        let total_steps = steps_in_span(from, to, step_hours).ok()?;
        for stretch in self.summary.stretches.iter() {
            let start_delta = (f64::from(stretch.first) - f64::from(from)).max(0.0);
            let mut k = if start_delta == 0.0 {
                0u64
            } else {
                (start_delta / step_hours).floor() as u64
            };
            while k < total_steps {
                let pos = (f64::from(from) + k as f64 * step_hours).min(f64::from(to));
                let whole = pos.floor() as i32;
                if whole > stretch.last {
                    break;
                }
                if whole >= stretch.first {
                    let fraction = (pos - f64::from(whole)).clamp(0.0, 1.0 - f64::EPSILON);
                    return Some((whole, fraction));
                }
                k += 1;
            }
        }
        let last_step_hour = if total_steps > 0 {
            let last_pos = (f64::from(from) + (total_steps - 1) as f64 * step_hours).min(f64::from(to));
            last_pos.floor() as i32
        } else {
            from
        };
        if last_step_hour < to && stretch_at(&self.summary.stretches, to).is_some() {
            return Some((to, 0.0));
        }
        None
    }

    pub fn single_preview(hour: i32, fraction: f64, fps: u32, hours_per_second: f64) -> Self {
        let safe_fps = fps.max(1);
        let safe_hps = if hours_per_second.is_finite() && hours_per_second > 0.0 {
            hours_per_second
        } else {
            1.0
        };
        let clamped_frac = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0 - f64::EPSILON)
        } else {
            0.0
        };
        let summary = ScheduleSummary {
            from_hour: hour,
            to_hour: hour,
            recorded_hours: 1,
            missing_hours: 0,
            gap_count: 0,
            total_frames: 1,
            output_seconds: 1.0 / f64::from(safe_fps),
            cadence: cadence_info(safe_hps, safe_fps),
            stretches: Arc::from([Span { first: hour, last: hour }]),
        };
        Self {
            fps: safe_fps,
            hours_per_second: safe_hps,
            skip_gaps: false,
            cut_frames: 0,
            summary,

            gaps: Vec::new(),
            single_fraction: Some(clamped_frac),
        }
    }


    pub fn preview_frame(&self, target_hour: i32) -> PreviewFrame {
        self.preview_frame_with_history(target_hour, false)
    }

    pub fn preview_frame_with_history(
        &self,
        target_hour: i32,
        include_rank_markers: bool,
    ) -> PreviewFrame {
        let step_hours = self.hours_per_second / f64::from(self.fps.max(1));
        let target = target_hour.clamp(self.summary.from_hour, self.summary.to_hour);
        let mk_frame = |frame_index: u64, kind: FrameKind| ScheduledFrame {
            frame_index,
            presentation_time: frame_index as f64 / f64::from(self.fps.max(1)),
            audio_frames: audio_frames_for_index(frame_index, self.fps),
            kind,
        };
        if self.skip_gaps {
            let mut base_index: u64 = 0;
            for (idx, stretch) in self.summary.stretches.iter().enumerate() {
                if idx > 0 {
                    let prev = &self.summary.stretches[idx - 1];
                    let gap_first = i64::from(prev.last) + 1;
                    let gap_last = i64::from(stretch.first) - 1;
                    if gap_first <= gap_last && target > prev.last && target < stretch.first {
                        if self.cut_frames > 0 {
                            let omitted =
                                (gap_last - gap_first + 1).clamp(0, i64::from(u32::MAX)) as u32;
                            return PreviewFrame {
                                frame: mk_frame(
                                    base_index,
                                    FrameKind::SkipCutCard(CutNotice {
                                        from_hour: prev.last,
                                        to_hour: stretch.first,
                                        omitted_hours: omitted,
                                        kind: gap_at(&self.gaps, gap_first as i32).kind,
                                    }),
                                ),
                                seed_frames: Vec::new(),
                            };
                        }
                        return PreviewFrame {
                            frame: mk_frame(
                                base_index,
                                FrameKind::Recorded {
                                    hour: stretch.first,
                                    fraction: 0.0,
                                    reset_continuity: true,
                                    cut_banner: None,
                                },
                            ),
                            seed_frames: Vec::new(),
                        };
                    }
                    if gap_first <= gap_last {
                        base_index += u64::from(self.cut_frames);
                    }
                }
                let span_total = span_frame_count(stretch.first, stretch.last, step_hours).unwrap_or(1);
                if target <= stretch.last || idx + 1 == self.summary.stretches.len() {
                    let eff_target = target.clamp(stretch.first, stretch.last);
                    let (local, whole, fraction) =
                        select_span_sample(stretch.first, stretch.last, eff_target, step_hours);
                    let frame_index = base_index + local;
                    let reset_continuity = local == 0;
                    let seed_frames = if reset_continuity {
                        Vec::new()
                    } else {
                        build_ease_seeds(
                            base_index,
                            stretch.first,
                            stretch.last,
                            local,
                            whole,
                            step_hours,
                            &self.summary.stretches,
                            self.fps,
                            self.hours_per_second,
                            include_rank_markers,
                        )
                    };
                    return PreviewFrame {
                        frame: mk_frame(
                            frame_index,
                            FrameKind::Recorded {
                                hour: whole,
                                fraction,
                                reset_continuity,
                                cut_banner: None,
                            },
                        ),
                        seed_frames,
                    };
                }
                base_index += span_total;
            }
            return PreviewFrame {
                frame: mk_frame(
                    0,
                    FrameKind::Recorded {
                        hour: target,
                        fraction: 0.0,
                        reset_continuity: true,
                        cut_banner: None,
                    },
                ),
                seed_frames: Vec::new(),
            };
        }
        let from = self.summary.from_hour;
        let to = self.summary.to_hour;
        let (local, whole, fraction) = select_span_sample(from, to, target, step_hours);
        let prev_whole = if local > 0 {
            let (pw, _) = eval_span_step(from, to, local - 1, step_hours);
            Some(pw)
        } else {
            None
        };
        if stretch_at(&self.summary.stretches, whole).is_some() {
            let cut_banner = prev_whole
                .and_then(|prev| traversed_gap_notice(&self.gaps, prev, whole, &[]));
            let reset_continuity = prev_whole
                .is_none_or(|prev| has_discontinuity(&self.summary.stretches, prev, whole));
            let seed_frames = if reset_continuity {
                Vec::new()
            } else {
                build_ease_seeds(
                    0,
                    from,
                    to,
                    local,
                    whole,
                    step_hours,
                    &self.summary.stretches,
                    self.fps,
                    self.hours_per_second,
                    include_rank_markers,
                )
            };
            PreviewFrame {
                frame: mk_frame(
                    local,
                    FrameKind::Recorded {
                        hour: whole,
                        fraction,
                        reset_continuity,
                        cut_banner,
                    },
                ),
                seed_frames,
            }
        } else {
            let gap = gap_at(&self.gaps, whole);
            let crossed_gap = prev_whole
                .and_then(|prev| traversed_gap_notice(&self.gaps, prev, whole, &[gap.first]));
            PreviewFrame {
                frame: mk_frame(
                    local,
                    FrameKind::GapCard {
                        hour: whole,
                        gap_first: gap.first,
                        gap_last: gap.last,
                        kind: gap.kind,
                        crossed_gap,
                    },
                ),
                seed_frames: Vec::new(),
            }
        }
    }

    pub fn cursor(&self) -> FrameCursor<'_> {
        FrameCursor::new(self)
    }

    pub fn into_cursor(self) -> OwnedFrameCursor {
        OwnedFrameCursor::new(self)
    }

    pub fn shifted(&self, axis_offset: i32) -> Self {
        let mut next = self.clone();
        next.summary.from_hour = next.summary.from_hour.saturating_add(axis_offset);
        next.summary.to_hour = next.summary.to_hour.saturating_add(axis_offset);
        for stretch in Arc::make_mut(&mut next.summary.stretches) {
            stretch.first = stretch.first.saturating_add(axis_offset);
            stretch.last = stretch.last.saturating_add(axis_offset);
        }
        for gap in &mut next.gaps {
            gap.first = gap.first.saturating_add(axis_offset);
            gap.last = gap.last.saturating_add(axis_offset);
        }
        next
    }

    pub(crate) fn frame_index_for_position(&self, hour: i32, fraction: f64) -> u64 {
        if self.single_fraction.is_some() {
            return 0;
        }
        let step_hours = self.hours_per_second / f64::from(self.fps.max(1));
        let target_pos = f64::from(hour) + fraction.clamp(0.0, 1.0 - f64::EPSILON);
        let select_pos = |first: i32, last: i32| -> u64 {
            let clamped = target_pos.clamp(f64::from(first), f64::from(last));
            let span = f64::from(last) - f64::from(first);
            if span <= 0.0 || step_hours <= 0.0 {
                return 0;
            }
            let total = span_frame_count(first, last, step_hours).unwrap_or(1);
            let k_floor = ((clamped - f64::from(first)) / step_hours)
                .floor()
                .clamp(0.0, total.saturating_sub(1) as f64) as u64;
            let eval_pos = |k: u64| -> f64 {
                let (w, f) = eval_span_step(first, last, k, step_hours);
                f64::from(w) + f
            };
            let mut best_k = k_floor;
            let mut best_diff = (eval_pos(k_floor) - clamped).abs();
            for cand in [
                k_floor.saturating_sub(1),
                (k_floor + 1).min(total.saturating_sub(1)),
            ] {
                let diff = (eval_pos(cand) - clamped).abs();
                if diff < best_diff - 1e-12
                    || ((diff - best_diff).abs() <= 1e-12 && cand < best_k)
                {
                    best_k = cand;
                    best_diff = diff;
                }
            }
            best_k
        };
        if self.skip_gaps {
            let mut base_index = 0u64;
            for (idx, stretch) in self.summary.stretches.iter().enumerate() {
                if idx > 0 {
                    let prev = &self.summary.stretches[idx - 1];
                    let gap_first = i64::from(prev.last) + 1;
                    let gap_last = i64::from(stretch.first) - 1;
                    if gap_first <= gap_last
                        && target_pos > f64::from(prev.last)
                        && target_pos < f64::from(stretch.first)
                    {
                        return base_index;
                    }
                    if gap_first <= gap_last {
                        base_index = base_index.saturating_add(u64::from(self.cut_frames));
                    }
                }
                let span_total =
                    span_frame_count(stretch.first, stretch.last, step_hours).unwrap_or(1);
                if target_pos <= f64::from(stretch.last) || idx + 1 == self.summary.stretches.len() {
                    return base_index.saturating_add(select_pos(stretch.first, stretch.last));
                }
                base_index = base_index.saturating_add(span_total);
            }
            return 0;
        }
        select_pos(self.summary.from_hour, self.summary.to_hour)
    }
}

#[derive(Clone, Debug)]
enum CursorPhase {
    Single {
        hour: i32,
        fraction: f64,
    },
    Skip {
        stretch_idx: usize,
        cut_remaining: u32,
        pending_cut: Option<CutNotice>,
        local_idx: u64,
        stretch_count: u64,
        last_emitted_hour: Option<i32>,
        appending_end: bool,
    },
    Linear {
        local_idx: u64,
        total_steps: u64,
        last_emitted_hour: Option<i32>,
        prev_sampled_hour: Option<i32>,
        prev_recorded_hour: Option<i32>,
        disclosed_gaps: Vec<i32>,
        endpoint_done: bool,
    },
    Done,
}

#[derive(Clone, Debug)]
pub struct OwnedFrameCursor {
    schedule: FrameSchedule,
    step_hours: f64,
    frame_index: u64,
    phase: CursorPhase,
}

impl OwnedFrameCursor {
    fn new(schedule: FrameSchedule) -> Self {
        let step_hours = schedule.hours_per_second / f64::from(schedule.fps.max(1));
        let phase = initial_phase(&schedule, step_hours);
        Self {
            schedule,
            step_hours,
            frame_index: 0,
            phase,
        }
    }

    pub fn schedule(&self) -> &FrameSchedule {
        &self.schedule
    }
}

impl Iterator for OwnedFrameCursor {
    type Item = ScheduledFrame;

    fn next(&mut self) -> Option<Self::Item> {
        advance_cursor(
            &self.schedule,
            self.step_hours,
            &mut self.frame_index,
            &mut self.phase,
        )
    }
}

fn initial_phase(schedule: &FrameSchedule, step_hours: f64) -> CursorPhase {
    if let Some(fraction) = schedule.single_fraction {
        CursorPhase::Single {
            hour: schedule.summary.from_hour,
            fraction,
        }
    } else if schedule.summary.stretches.is_empty() {
        CursorPhase::Done
    } else if schedule.skip_gaps {
        let first = &schedule.summary.stretches[0];
        let stretch_count = steps_in_span(first.first, first.last, step_hours).unwrap_or(1);
        CursorPhase::Skip {
            stretch_idx: 0,
            cut_remaining: 0,
            pending_cut: None,
            local_idx: 0,
            stretch_count,
            last_emitted_hour: None,
            appending_end: false,
        }
    } else {
        let total_steps = steps_in_span(
            schedule.summary.from_hour,
            schedule.summary.to_hour,
            step_hours,
        )
        .unwrap_or(1);
        CursorPhase::Linear {
            local_idx: 0,
            total_steps,
            last_emitted_hour: None,
            prev_sampled_hour: None,
            prev_recorded_hour: None,
            disclosed_gaps: Vec::new(),
            endpoint_done: false,
        }
    }
}

fn make_frame(frame_index: &mut u64, fps: u32, kind: FrameKind) -> ScheduledFrame {
    let idx = *frame_index;
    *frame_index = frame_index.saturating_add(1);
    ScheduledFrame {
        frame_index: idx,
        kind,
        presentation_time: idx as f64 / f64::from(fps),
        audio_frames: audio_frames_for_index(idx, fps),
    }
}

fn emit_linear_sample(
    schedule: &FrameSchedule,
    whole: i32,
    fraction: f64,
    prev_sampled_hour: &mut Option<i32>,
    prev_recorded_hour: &mut Option<i32>,
    disclosed_gaps: &mut Vec<i32>,
) -> FrameKind {
    let prior_sample = *prev_sampled_hour;
    *prev_sampled_hour = Some(whole);
    if stretch_at(&schedule.summary.stretches, whole).is_some() {
        let cut_banner = prior_sample
            .and_then(|prev| traversed_gap_notice(&schedule.gaps, prev, whole, disclosed_gaps));
        let traversed_join = prev_recorded_hour
            .is_none_or(|prev| has_discontinuity(&schedule.summary.stretches, prev, whole));
        *prev_recorded_hour = Some(whole);
        disclosed_gaps.clear();
        FrameKind::Recorded {
            hour: whole,
            fraction,
            reset_continuity: traversed_join || cut_banner.is_some(),
            cut_banner,
        }
    } else {
        let Gap { first: gap_first, last: gap_last, kind } = *gap_at(&schedule.gaps, whole);
        let crossed_gap = prior_sample
            .and_then(|prev| traversed_gap_notice(&schedule.gaps, prev, gap_first, disclosed_gaps));
        if crossed_gap.is_some()
            && let Some(prev) = prior_sample
        {
            for gap in &schedule.gaps {
                if gap.first > prev && gap.last < gap_first && !disclosed_gaps.contains(&gap.first) {
                    disclosed_gaps.push(gap.first);
                }
            }
        }
        if !disclosed_gaps.contains(&gap_first) {
            disclosed_gaps.push(gap_first);
        }
        FrameKind::GapCard {
            hour: whole,
            gap_first,
            gap_last,
            kind,
            crossed_gap,
        }
    }
}

fn advance_cursor(
    schedule: &FrameSchedule,
    step_hours: f64,
    frame_index: &mut u64,
    phase: &mut CursorPhase,
) -> Option<ScheduledFrame> {
    loop {
        match phase {
            CursorPhase::Done => return None,
            CursorPhase::Single { hour, fraction } => {
                let h = *hour;
                let f = *fraction;
                *phase = CursorPhase::Done;
                return Some(make_frame(
                    frame_index,
                    schedule.fps,
                    FrameKind::Recorded {
                        hour: h,
                        fraction: f,
                        reset_continuity: true,
                        cut_banner: None,
                    },
                ));
            }
            CursorPhase::Skip {
                stretch_idx,
                cut_remaining,
                pending_cut,
                local_idx,
                stretch_count,
                last_emitted_hour,
                appending_end,
            } => {
                if *cut_remaining > 0 {
                    *cut_remaining -= 1;
                    let notice = pending_cut.clone().expect("pending cut set with counter");
                    if *cut_remaining == 0 {
                        *pending_cut = None;
                    }
                    return Some(make_frame(frame_index, schedule.fps, FrameKind::SkipCutCard(notice)));
                }
                let Some(stretch) = schedule.summary.stretches.get(*stretch_idx) else {
                    *phase = CursorPhase::Done;
                    return None;
                };
                if *local_idx < *stretch_count {
                    let local = *local_idx;
                    *local_idx += 1;
                    let pos = (f64::from(stretch.first) + local as f64 * step_hours)
                        .min(f64::from(stretch.last));
                    let whole = pos.floor() as i32;
                    let fraction = (pos - f64::from(whole)).clamp(0.0, 1.0 - f64::EPSILON);
                    *last_emitted_hour = Some(whole);
                    return Some(make_frame(
                        frame_index,
                        schedule.fps,
                        FrameKind::Recorded {
                            hour: whole,
                            fraction,
                            reset_continuity: local == 0,
                            cut_banner: None,
                        },
                    ));
                }
                if !*appending_end && last_emitted_hour.is_some_and(|h| h < stretch.last) {
                    *appending_end = true;
                    *last_emitted_hour = Some(stretch.last);
                    return Some(make_frame(
                        frame_index,
                        schedule.fps,
                        FrameKind::Recorded {
                            hour: stretch.last,
                            fraction: 0.0,
                            reset_continuity: false,
                            cut_banner: None,
                        },
                    ));
                }
                let prev_last = stretch.last;
                *stretch_idx += 1;
                let Some(next_stretch) = schedule.summary.stretches.get(*stretch_idx) else {
                    *phase = CursorPhase::Done;
                    return None;
                };
                *local_idx = 0;
                *stretch_count =
                    steps_in_span(next_stretch.first, next_stretch.last, step_hours).unwrap_or(1);
                *last_emitted_hour = None;
                *appending_end = false;
                let gap_first = i64::from(prev_last) + 1;
                let gap_last = i64::from(next_stretch.first) - 1;
                if gap_first <= gap_last && schedule.cut_frames > 0 {
                    let omitted = (gap_last - gap_first + 1).min(i64::from(u32::MAX)) as u32;
                    *pending_cut = Some(CutNotice {
                        from_hour: prev_last,
                        to_hour: next_stretch.first,
                        omitted_hours: omitted,
                        kind: gap_at(&schedule.gaps, gap_first as i32).kind,
                    });
                    *cut_remaining = schedule.cut_frames;
                }
            }
            CursorPhase::Linear {
                local_idx,
                total_steps,
                last_emitted_hour,
                prev_sampled_hour,
                prev_recorded_hour,
                disclosed_gaps,
                endpoint_done,
            } => {
                if *local_idx < *total_steps {
                    let local = *local_idx;
                    *local_idx += 1;
                    let pos = (f64::from(schedule.summary.from_hour)
                        + local as f64 * step_hours)
                        .min(f64::from(schedule.summary.to_hour));
                    let whole = pos.floor() as i32;
                    let fraction = (pos - f64::from(whole)).clamp(0.0, 1.0 - f64::EPSILON);
                    *last_emitted_hour = Some(whole);
                    let kind = emit_linear_sample(
                        schedule,
                        whole,
                        fraction,
                        prev_sampled_hour,
                        prev_recorded_hour,
                        disclosed_gaps,
                    );
                    return Some(make_frame(frame_index, schedule.fps, kind));
                }
                if !*endpoint_done
                    && last_emitted_hour.is_some_and(|h| h < schedule.summary.to_hour)
                {
                    *endpoint_done = true;
                    let whole = schedule.summary.to_hour;
                    *last_emitted_hour = Some(whole);
                    let kind = emit_linear_sample(
                        schedule,
                        whole,
                        0.0,
                        prev_sampled_hour,
                        prev_recorded_hour,
                        disclosed_gaps,
                    );
                    return Some(make_frame(frame_index, schedule.fps, kind));
                }
                *phase = CursorPhase::Done;
                return None;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct FrameCursor<'a> {
    schedule: &'a FrameSchedule,
    step_hours: f64,
    frame_index: u64,
    phase: CursorPhase,
}

impl<'a> FrameCursor<'a> {
    fn new(schedule: &'a FrameSchedule) -> Self {
        let step_hours = schedule.hours_per_second / f64::from(schedule.fps.max(1));
        let phase = initial_phase(schedule, step_hours);
        Self {
            schedule,
            step_hours,
            frame_index: 0,
            phase,
        }
    }
}

impl Iterator for FrameCursor<'_> {
    type Item = ScheduledFrame;

    fn next(&mut self) -> Option<Self::Item> {
        advance_cursor(
            self.schedule,
            self.step_hours,
            &mut self.frame_index,
            &mut self.phase,
        )
    }
}

impl ScheduleSummary {
    pub fn speed_for_frames(&self, frames: u64, fps: u32, skip_gaps: bool, cut_card_seconds: f64) -> Option<f64> {
        let full = [Span { first: self.from_hour, last: self.to_hour }];
        let (spans, cards) = if skip_gaps {
            let cut = cut_card_frames(cut_card_seconds, fps).ok()?;
            (&*self.stretches, u64::from(cut).checked_mul(self.gap_count as u64)?)
        } else {
            (full.as_slice(), 0)
        };
        let playing = frames.checked_sub(cards)?;
        let intervals = playing.checked_sub(spans.len() as u64)?;
        let hours = spans.iter().map(|span| f64::from(span.last) - f64::from(span.first));
        let moving = hours.clone().filter(|&length| length > 0.0).count();
        if moving == 0 || intervals < moving as u64 || fps == 0 {
            return None;
        }
        let fps = f64::from(fps);
        let mut slow = hours.clone().sum::<f64>() * fps / intervals as f64;
        let mut fast = hours.fold(0.0, f64::max) * fps;
        let count = |speed: f64| {
            spans.iter().try_fold(0u64, |total, span| {
                total.checked_add(span_frame_count(span.first, span.last, speed / fps).ok()?)
            })
        };
        let mut slower_frames = count(slow)?;
        if slower_frames <= playing {
            return Some(slow);
        }
        let mut faster_frames = count(fast)?;
        while faster_frames < playing {
            let speed = slow.midpoint(fast);
            if speed == slow || speed == fast {
                break;
            }
            let scheduled = count(speed)?;
            if scheduled > playing {
                slow = speed;
                slower_frames = scheduled;
            } else {
                fast = speed;
                faster_frames = scheduled;
            }
        }
        Some(if slower_frames.abs_diff(playing) < faster_frames.abs_diff(playing) { slow } else { fast })
    }
}

fn steps_in_span(first: i32, last: i32, step_hours: f64) -> io::Result<u64> {
    let span = i64::from(last) - i64::from(first);
    if span <= 0 {
        return Ok(1);
    }
    let raw = (span as f64 / step_hours).floor();
    if !raw.is_finite() || raw < 0.0 || raw >= (u64::MAX - 2) as f64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Export duration exceeds supported frame count",
        ));
    }
    Ok(raw as u64 + 1)
}

fn span_frame_count(first: i32, last: i32, step_hours: f64) -> io::Result<u64> {
    let count = steps_in_span(first, last, step_hours)?;
    let last_pos = (f64::from(first) + (count - 1) as f64 * step_hours).min(f64::from(last));
    let last_whole = last_pos.floor() as i32;
    let extra = u64::from(last_whole < last);
    count.checked_add(extra).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Export frame count overflowed",
        )
    })
}

pub fn audio_frames_for_index(frame_index: u64, fps: u32) -> usize {
    let fps = u128::from(fps.max(1));
    let rate = u128::from(AUDIO_SAMPLE_RATE);
    let idx = u128::from(frame_index);
    let prev = (idx * rate) / fps;
    let next = ((idx + 1) * rate) / fps;
    (next - prev) as usize
}

pub fn cadence_info(hours_per_second: f64, fps: u32) -> CadenceInfo {
    let fps_f = f64::from(fps.max(1));
    let hpf = hours_per_second / fps_f;
    if hpf >= 1.0 {
        let nearest = hpf.round();
        let uneven = (hpf - nearest).abs() > 1e-4;
        CadenceInfo {
            hours_per_frame: hpf,
            uneven,
            suggested_hours_per_second: uneven.then_some(nearest * fps_f),
        }
    } else if hpf > 0.0 {
        let frames_per_hour = 1.0 / hpf;
        let nearest = frames_per_hour.round().max(1.0);
        let uneven = (frames_per_hour - nearest).abs() > 1e-3;
        CadenceInfo {
            hours_per_frame: hpf,
            uneven,
            suggested_hours_per_second: uneven.then_some(fps_f / nearest),
        }
    } else {
        CadenceInfo {
            hours_per_frame: 0.0,
            uneven: false,
            suggested_hours_per_second: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub first: i32,
    pub last: i32,
    pub joined: bool,
}

fn union(mut intervals: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    intervals.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::with_capacity(intervals.len());
    for (first, last) in intervals {
        if let Some(prev) = merged.last_mut()
            && i64::from(first) <= i64::from(prev.1) + 1
        {
            prev.1 = prev.1.max(last);
            continue;
        }
        merged.push((first, last));
    }
    merged
}

pub fn cover(lines: &[Vec<Piece>], from_hour: i32, to_hour: i32) -> (Vec<Span>, Vec<Gap>) {
    let pieces = || lines.iter().flatten().filter(|piece| piece.first <= piece.last);
    let cuts: std::collections::BTreeSet<i32> =
        pieces().filter(|piece| piece.joined).map(|piece| piece.first).collect();
    let mut spans = Vec::new();
    for (first, last) in union(pieces().map(|piece| (piece.first, piece.last)).collect()) {
        let mut cursor = first;
        for &cut in cuts.range((std::ops::Bound::Excluded(first), std::ops::Bound::Included(last))) {
            spans.push(Span { first: cursor, last: cut - 1 });
            cursor = cut;
        }
        spans.push(Span { first: cursor, last });
    }
    let extents = union(
        lines
            .iter()
            .filter_map(|line| Some((line.first()?.first, line.last()?.last)))
            .collect(),
    );
    let mut gaps = Vec::new();
    let mut hole = |first: i64, last: i64| {
        let mut cursor = first;
        for &(lo, hi) in &extents {
            let (lo, hi) = (i64::from(lo).max(cursor), i64::from(hi).min(last));
            if lo > hi {
                continue;
            }
            if cursor < lo {
                gaps.push(Gap { first: cursor as i32, last: (lo - 1) as i32, kind: GapKind::Outside });
            }
            gaps.push(Gap { first: lo as i32, last: hi as i32, kind: GapKind::Recording });
            cursor = hi + 1;
        }
        if cursor <= last {
            gaps.push(Gap { first: cursor as i32, last: last as i32, kind: GapKind::Outside });
        }
    };
    let mut cursor = i64::from(from_hour.min(to_hour));
    let end = i64::from(from_hour.max(to_hour));
    for span in &spans {
        let (first, last) = (i64::from(span.first).max(cursor), i64::from(span.last).min(end));
        if first > last {
            continue;
        }
        if cursor < first {
            hole(cursor, first - 1);
        }
        cursor = last + 1;
    }
    if cursor <= end {
        hole(cursor, end);
    }
    (spans, gaps)
}

fn cut_card_frames(seconds: f64, fps: u32) -> io::Result<u32> {
    if seconds == 0.0 {
        return Ok(0);
    }
    let frames = (seconds * f64::from(fps)).round().max(1.0);
    if !frames.is_finite() || frames > f64::from(u32::MAX) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Export cut card frame count overflowed"));
    }
    Ok(frames as u32)
}

pub fn build_schedule(
    spans: &[Span],
    gaps: &[Gap],
    request: &ScheduleRequest,
) -> io::Result<FrameSchedule> {
    if request.from_hour > request.to_hour {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Export start hour cannot be after end hour",
        ));
    }
    if !(1..=240).contains(&request.fps) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Unsupported export frame rate: {} fps", request.fps),
        ));
    }
    if !request.hours_per_second.is_finite() || request.hours_per_second <= 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Export speed must be a finite positive number of hours per second",
        ));
    }
    if !request.cut_card_seconds.is_finite() || request.cut_card_seconds < 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Export cut card duration must be a finite nonnegative number of seconds",
        ));
    }
    let clip = |first: i32, last: i32| {
        (last >= request.from_hour && first <= request.to_hour)
            .then(|| (first.max(request.from_hour), last.min(request.to_hour)))
    };
    let clipped_stretches: Vec<Span> = spans
        .iter()
        .filter_map(|s| clip(s.first, s.last).map(|(first, last)| Span { first, last }))
        .collect();
    if clipped_stretches.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The selected time range holds no recorded hours to export",
        ));
    }
    let clipped_gaps: Vec<Gap> = gaps
        .iter()
        .filter_map(|g| clip(g.first, g.last).map(|(first, last)| Gap { first, last, kind: g.kind }))
        .collect();
    check_partition(&clipped_stretches, &clipped_gaps, request.from_hour, request.to_hour)?;
    let recorded_hours: u64 = clipped_stretches
        .iter()
        .map(|s| (i64::from(s.last) - i64::from(s.first) + 1) as u64)
        .sum();
    let total_span_hours = (i64::from(request.to_hour) - i64::from(request.from_hour) + 1) as u64;
    let missing_hours = total_span_hours.saturating_sub(recorded_hours);

    let fps_f = f64::from(request.fps);
    let step_hours = request.hours_per_second / fps_f;
    let cut_frames = cut_card_frames(request.cut_card_seconds, request.fps)?;

    let mut gap_count = 0usize;
    let total_frames: u64 = if request.skip_gaps {
        let mut total = 0u64;
        for (idx, stretch) in clipped_stretches.iter().enumerate() {
            if idx > 0 {
                let prev = &clipped_stretches[idx - 1];
                let gap_first = i64::from(prev.last) + 1;
                let gap_last = i64::from(stretch.first) - 1;
                if gap_first <= gap_last {
                    gap_count += 1;
                    total = total.checked_add(u64::from(cut_frames)).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Export frame count overflowed",
                        )
                    })?;
                }
            }
            let stretch_frames = span_frame_count(stretch.first, stretch.last, step_hours)?;
            total = total.checked_add(stretch_frames).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Export frame count overflowed",
                )
            })?;
        }
        total
    } else {
        gap_count = clipped_gaps.len();
        span_frame_count(request.from_hour, request.to_hour, step_hours)?
    };

    let summary = ScheduleSummary {
        from_hour: request.from_hour,
        to_hour: request.to_hour,
        recorded_hours,
        missing_hours,
        gap_count,
        total_frames,
        output_seconds: total_frames as f64 / fps_f,
        cadence: cadence_info(request.hours_per_second, request.fps),
        stretches: clipped_stretches.into(),
    };
    Ok(FrameSchedule {
        fps: request.fps,
        hours_per_second: request.hours_per_second,
        skip_gaps: request.skip_gaps,
        cut_frames,
        summary,
        gaps: clipped_gaps,
        single_fraction: None,
    })
}

fn check_partition(spans: &[Span], gaps: &[Gap], from: i32, to: i32) -> io::Result<()> {
    let mut pieces: Vec<(i32, i32)> = spans
        .iter()
        .map(|s| (s.first, s.last))
        .chain(gaps.iter().map(|g| (g.first, g.last)))
        .collect();
    pieces.sort_unstable();
    let mut next = i64::from(from);
    for (first, last) in pieces {
        if first > last || i64::from(first) != next {
            let (lo, hi) = if i64::from(first) > next { (next, i64::from(first) - 1) } else { (i64::from(first), i64::from(last)) };
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Hours {lo}..={hi} of the export are neither recorded nor a gap of the recording, or are both"),
            ));
        }
        next = i64::from(last) + 1;
    }
    if next <= i64::from(to) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Hours {next}..={to} of the export are neither recorded nor a gap of the recording"),
        ));
    }
    Ok(())
}

fn eval_span_step(first: i32, last: i32, local_idx: u64, step_hours: f64) -> (i32, f64) {
    let total_steps = steps_in_span(first, last, step_hours).unwrap_or(1);
    if local_idx >= total_steps {
        return (last, 0.0);
    }
    let pos = (f64::from(first) + local_idx as f64 * step_hours).min(f64::from(last));
    let whole = pos.floor() as i32;
    (whole, (pos - f64::from(whole)).clamp(0.0, 1.0 - f64::EPSILON))
}

fn select_span_sample(first: i32, last: i32, target: i32, step_hours: f64) -> (u64, i32, f64) {
    let clamped = target.clamp(first, last);
    let span = f64::from(last) - f64::from(first);
    if span <= 0.0 || step_hours <= 0.0 {
        return (0, first, 0.0);
    }
    let total_steps = steps_in_span(first, last, step_hours).unwrap_or(1);
    let last_step_hour = if total_steps > 0 {
        eval_span_step(first, last, total_steps - 1, step_hours).0
    } else {
        first
    };
    if clamped == last && last_step_hour < last {
        return (total_steps, last, 0.0);
    }
    let delta = (f64::from(clamped) - f64::from(first)).max(0.0);
    let k_floor = (delta / step_hours)
        .floor()
        .clamp(0.0, (total_steps.saturating_sub(1)) as f64) as u64;
    let mut k = k_floor;
    while k < total_steps && eval_span_step(first, last, k, step_hours).0 < clamped {
        k += 1;
    }
    if k < total_steps {
        let (w, f) = eval_span_step(first, last, k, step_hours);
        if w == clamped {
            return (k, w, f);
        }
    }
    let (w, f) = eval_span_step(first, last, k_floor, step_hours);
    (k_floor, w, f)
}

fn export_glide_duration_ms(hours_per_second: f64, fps: u32) -> f64 {
    let safe_fps = f64::from(fps.max(1));
    if !hours_per_second.is_finite() || hours_per_second <= 0.0 {
        return 0.0;
    }
    if hours_per_second < safe_fps {
        ((1000.0 / hours_per_second) * 0.85).round().clamp(24.0, 180.0)
    } else {
        ((1000.0 / safe_fps) * 3.0).round().clamp(36.0, 120.0)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "computes exact prior ease seed frames from span geometry and schedule parameters"
)]
fn build_ease_seeds(
    base_index: u64,
    span_first: i32,
    span_last: i32,
    selected_local: u64,
    selected_hour: i32,
    step_hours: f64,
    stretches: &[Span],
    fps: u32,
    hours_per_second: f64,
    include_rank_markers: bool,
) -> Vec<ScheduledFrame> {
    if selected_local == 0 || step_hours <= 0.0 {
        return Vec::new();
    }
    let safe_fps = fps.max(1);
    let mut history_ms = export_glide_duration_ms(hours_per_second, safe_fps);
    if include_rank_markers {
        let rank_hold_ms = if hours_per_second > 168.0 {
            1500.0
        } else {
            2500.0
        };
        history_ms = history_ms.max(rank_hold_ms);
    }
    let lookback = ((history_ms * f64::from(safe_fps)) / 1000.0).ceil().max(1.0) as u64;
    let window_min = selected_local.saturating_sub(lookback + 1);
    let mut start = selected_local;
    let mut probe = selected_local;
    while probe > window_min {
        let prev = probe - 1;
        let (h, _) = eval_span_step(span_first, span_last, prev, step_hours);
        if has_discontinuity(stretches, h, selected_hour) {
            break;
        }
        start = prev;
        probe = prev;
    }
    if start >= selected_local {
        return Vec::new();
    }
    let mk = |idx: u64, hour: i32, fraction: f64, reset_continuity: bool| ScheduledFrame {
        frame_index: idx,
        presentation_time: idx as f64 / f64::from(safe_fps),
        audio_frames: audio_frames_for_index(idx, safe_fps),
        kind: FrameKind::Recorded {
            hour,
            fraction,
            reset_continuity,
            cut_banner: None,
        },
    };
    let mut seeds = Vec::new();
    let mut last_hour: Option<i32> = None;
    for local in start..selected_local {
        let (h, f) = eval_span_step(span_first, span_last, local, step_hours);
        if last_hour != Some(h) {
            seeds.push(mk(base_index + local, h, f, seeds.is_empty()));
            last_hour = Some(h);
        }
    }
    seeds
}

fn stretch_at(stretches: &[Span], hour: i32) -> Option<&Span> {
    let idx = stretches.partition_point(|s| s.last < hour);
    stretches.get(idx).filter(|s| s.first <= hour)
}

fn has_discontinuity(stretches: &[Span], prev: i32, next: i32) -> bool {
    if next < prev {
        return true;
    }
    let Some(a) = stretch_at(stretches, prev) else {
        return true;
    };
    let Some(b) = stretch_at(stretches, next) else {
        return true;
    };
    a.first != b.first || a.last != b.last
}

fn traversed_gap_notice(
    gaps: &[Gap],
    prev: i32,
    next: i32,
    disclosed_gaps: &[i32],
) -> Option<CutNotice> {
    let mut first_gap: Option<&Gap> = None;
    let mut last_gap: Option<&Gap> = None;
    let mut omitted: u64 = 0;
    for gap in gaps {
        if gap.first > prev && gap.last < next && !disclosed_gaps.contains(&gap.first) {
            if first_gap.is_none() {
                first_gap = Some(gap);
            }
            last_gap = Some(gap);
            omitted = omitted.saturating_add((i64::from(gap.last) - i64::from(gap.first) + 1) as u64);
        }
    }
    let first = first_gap?;
    let last = last_gap?;
    Some(CutNotice {
        from_hour: first.first.saturating_sub(1),
        to_hour: last.last.saturating_add(1),
        omitted_hours: omitted.min(u64::from(u32::MAX)) as u32,
        kind: first.kind,
    })
}

fn gap_at(gaps: &[Gap], hour: i32) -> &Gap {
    let idx = gaps.partition_point(|g| g.last < hour);
    gaps.get(idx)
        .filter(|g| g.first <= hour)
        .expect("build_schedule checked that every unrecorded hour of the range is a gap")
}
