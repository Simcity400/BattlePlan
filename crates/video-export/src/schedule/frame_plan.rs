use crate::AUDIO_SAMPLE_RATE;
use crate::schedule::{
    CadenceInfo, CutNotice, FrameKind, FrameSchedule, Gap, GapKind, OwnedFrameCursor, Piece,
    ScheduleRequest, ScheduleSummary, ScheduledFrame, Span, build_schedule, cover,
};
use playback_clock::{Extent, Sample};
use recording::{Line, LineId, Revision};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

const GUI_CUT_MIN_SECONDS: f64 = 0.25;
const GUI_CUT_MAX_SECONDS: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TrackId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlacementKey(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Work {
    pub job: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FrameKeyKind {
    #[default]
    Screen,
    Recorded,
    GapCard,
    SkipCutCard,
    Still,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FrameKey {
    pub job: u64,
    pub generation: u64,
    pub frame_index: u64,
    pub kind: FrameKeyKind,
    pub axis_hour: Option<i32>,
    pub fraction_bits: u64,
}

impl FrameKey {
    pub fn new(work: Work, frame_index: u64, kind: FrameKeyKind, axis_hour: Option<i32>, fraction: f64) -> Self {
        Self {
            job: work.job,
            generation: work.generation,
            frame_index,
            kind,
            axis_hour,
            fraction_bits: canonical_fraction_bits(fraction),
        }
    }

    pub fn screen(frame_index: u64) -> Self {
        Self::new(Work::default(), frame_index, FrameKeyKind::Screen, None, 0.0)
    }

    pub fn work(self) -> Work {
        Work { job: self.job, generation: self.generation }
    }

    pub fn fraction(self) -> f64 {
        f64::from_bits(self.fraction_bits)
    }
}

pub fn canonical_fraction_bits(fraction: f64) -> u64 {
    if fraction == 0.0 {
        0.0_f64.to_bits()
    } else {
        fraction.to_bits()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HourWindow {
    pub first: i32,
    pub last: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OffsetWindow {
    pub first_offset: i32,
    pub last_offset: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewWindowPolicy {
    Moment,
    History { trailing_hours: Option<u32> },
    Map,
}

impl ViewWindowPolicy {
    pub fn interpolates(self) -> bool {
        matches!(self, Self::Moment | Self::Map)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinSpec {
    SourceWindow(HourWindow),
    NativeAxisHour(i32),
    NativeSourceHour(i32),
    BranchOffsets(OffsetWindow),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RangeSpec {
    SourceWindow(HourWindow),
    AxisWindow(HourWindow),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticipantTime {
    Follow,
    WholeCampaign { resolved: Option<HourWindow> },
    Pin { windows: Vec<(TrackId, PinSpec)> },
    Range(RangeSpec),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectiveTimeMode {
    Follow,
    WholeCampaign,
    Pin,
    Range,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTrack {
    pub id: TrackId,
    pub revision: Revision,
    pub line: Line,
    pub label: String,
    pub offset: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticipantBinding {
    pub placement: PlacementKey,
    pub label: String,
    pub tracks: Vec<TrackId>,
    pub visible: bool,
    pub policy: ViewWindowPolicy,
    pub time: ParticipantTime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverageScope {
    Page { fallback_tracks: Vec<TrackId> },
    SingleWidget { placement: PlacementKey },
    ExplicitTracks(Vec<TrackId>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValidationProfile {
    #[default]
    Cli,
    Gui,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoPlanRequest {
    pub schedule: ScheduleRequest,
    pub profile: ValidationProfile,
    pub reference_track: TrackId,
    pub coverage: CoverageScope,
    pub tracks: Vec<SourceTrack>,
    pub participants: Vec<ParticipantBinding>,
    pub follow_pinned: bool,
    pub reduced_motion: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StillPlanRequest {
    pub hour: i32,
    pub fraction: f64,
    pub hours_per_second: f64,
    pub reference_track: TrackId,
    pub coverage: CoverageScope,
    pub tracks: Vec<SourceTrack>,
    pub participants: Vec<ParticipantBinding>,
    pub follow_pinned: bool,
    pub reduced_motion: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewTarget {
    FrameIndex(u64),
    AxisHour(i32),
    AxisPosition { hour: i32, fraction: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlanError {
    InvalidRange {
        from_hour: i32,
        to_hour: i32,
    },
    InvalidFps {
        fps: u32,
        profile: ValidationProfile,
    },
    InvalidSpeed {
        hours_per_second: f64,
    },
    InvalidCutDuration {
        cut_card_seconds: f64,
        profile: ValidationProfile,
    },
    InvalidFraction {
        fraction: f64,
    },
    DuplicateTrack {
        track: TrackId,
    },
    DuplicatePlacement {
        placement: PlacementKey,
    },
    UnknownTrack {
        track: TrackId,
    },
    UnknownPlacement {
        placement: PlacementKey,
    },
    EmptyCoverage,
    EmptyParticipantTracks {
        placement: PlacementKey,
    },
    InvalidStretch {
        track: TrackId,
        first: i32,
        last: i32,
    },
    InvalidWindow {
        placement: PlacementKey,
        track: TrackId,
        first: i32,
        last: i32,
    },
    InvalidTrailingSpan {
        placement: PlacementKey,
    },
    MissingPinBinding {
        placement: PlacementKey,
        track: TrackId,
    },
    NoRecordedHours {
        label: String,
    },
    OffsetOverflow {
        label: String,
        base: i32,
        offset: i32,
    },
    ArithmeticOverflow {
        what: &'static str,
    },
    PreviewIndexOutOfRange {
        index: u64,
        total_frames: u64,
    },
    PreviewNotSupportedForStill,
    CursorModeMismatch {
        expected: &'static str,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRange { from_hour, to_hour } => {
                write!(f, "Export start hour {from_hour} cannot be after end hour {to_hour}")
            }
            Self::InvalidFps { fps, profile } => match profile {
                ValidationProfile::Cli => {
                    write!(f, "Unsupported CLI export frame rate: {fps} fps (supported 1..=240)")
                }
                ValidationProfile::Gui => {
                    write!(f, "Unsupported GUI export frame rate: {fps} fps (supported 24, 30, 60 or 120, or 10, 15, 20 or 25 for a loop)")
                }
            },
            Self::InvalidSpeed { hours_per_second } => {
                write!(f, "Export speed {hours_per_second} must be a finite positive number")
            }
            Self::InvalidCutDuration { cut_card_seconds, profile } => match profile {
                ValidationProfile::Cli => write!(
                    f,
                    "Export cut duration {cut_card_seconds} must be a finite nonnegative number"
                ),
                ValidationProfile::Gui => write!(
                    f,
                    "GUI export cut duration {cut_card_seconds} must be between 0.25 and 5 seconds"
                ),
            },
            Self::InvalidFraction { fraction } => {
                write!(f, "Fractional hour {fraction} must be finite and in [0, 1)")
            }
            Self::DuplicateTrack { track } => write!(f, "Duplicate source track {}", track.0),
            Self::DuplicatePlacement { placement } => {
                write!(f, "Duplicate participant placement {}", placement.0)
            }
            Self::UnknownTrack { track } => write!(f, "Unknown source track {}", track.0),
            Self::UnknownPlacement { placement } => {
                write!(f, "Unknown participant placement {}", placement.0)
            }
            Self::EmptyCoverage => write!(f, "Export has no coverage tracks"),
            Self::EmptyParticipantTracks { placement } => {
                write!(f, "Participant placement {} has no bound tracks", placement.0)
            }
            Self::InvalidStretch { track, first, last } => {
                write!(f, "Track {} has a stretch {first}..={last} that is inverted or out of order", track.0)
            }
            Self::InvalidWindow { placement, track, first, last } => write!(
                f,
                "Participant {} on track {} has inverted window {first}..={last}",
                placement.0, track.0
            ),
            Self::InvalidTrailingSpan { placement } => {
                write!(f, "Participant {} has zero trailing span hours", placement.0)
            }
            Self::MissingPinBinding { placement, track } => write!(
                f,
                "Pinned participant {} is missing a frozen window for track {}",
                placement.0, track.0
            ),
            Self::NoRecordedHours { label } => {
                write!(f, "No recorded hours are available for {label}")
            }
            Self::OffsetOverflow { label, base, offset } => {
                write!(f, "Hour arithmetic overflowed for {label} (base {base}, offset {offset})")
            }
            Self::ArithmeticOverflow { what } => write!(f, "Arithmetic overflowed while computing {what}"),
            Self::PreviewIndexOutOfRange { index, total_frames } => write!(
                f,
                "Preview frame index {index} is out of range for schedule of {total_frames} frames"
            ),
            Self::PreviewNotSupportedForStill => {
                write!(f, "Preview replay is only available for video frame plans")
            }
            Self::CursorModeMismatch { expected } => {
                write!(f, "Requested {expected} cursor does not match frame plan kind")
            }
        }
    }
}

impl std::error::Error for PlanError {}

impl From<PlanError> for io::Error {
    fn from(error: PlanError) -> Self {
        io::Error::new(io::ErrorKind::InvalidInput, error.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualTime {
    pub elapsed_seconds: f64,
    pub dt_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionIntent {
    pub playing: bool,
    pub reset_continuity: bool,
    pub hours_per_second: f64,
    pub reduced_motion: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParticipantSample {
    pub sample: Sample,
    pub source_hour: i32,
    pub requested_fraction: f64,
    pub requested_fraction_bits: u64,
    pub pose_fraction: f64,
    pub window: HourWindow,
    pub next_pose_hour: Option<i32>,
    pub generation: u64,
    pub stretch_index: Option<usize>,
    pub motion: MotionIntent,
    pub crossed_gap: Option<CutNotice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absence {
    Gap { first: i32, last: i32 },
    Outside { first: i32, last: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticipantAbsence {
    pub source_hour: i32,
    pub absence: Absence,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParticipantState {
    Ready(ParticipantSample),
    Absent(ParticipantAbsence),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedParticipant {
    pub placement: PlacementKey,
    pub track: TrackId,
    pub revision: Revision,
    pub line: LineId,
    pub policy: ViewWindowPolicy,
    pub effective_mode: EffectiveTimeMode,
    pub state: ParticipantState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedFrame {
    pub key: FrameKey,
    pub scheduled: ScheduledFrame,
    pub virtual_time: VirtualTime,
    pub is_still: bool,
    pub audio_active: bool,
    pub participants: Vec<PlannedParticipant>,
}

impl PlannedFrame {
    pub fn participant(&self, placement: PlacementKey) -> Option<&PlannedParticipant> {
        self.participants.iter().find(|entry| entry.placement == placement)
    }



}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanSummary {
    pub is_still: bool,
    pub schedule: ScheduleSummary,
    pub fps: u32,
    pub hours_per_second: f64,
    pub skip_gaps: bool,
    pub cut_frames: u32,
    pub total_audio_frames: u64,
    pub reference_track: TrackId,
    pub coverage_tracks: Vec<TrackId>,
    pub participant_count: usize,
    pub cadence: CadenceInfo,
}

#[derive(Clone, Debug)]
struct ResolvedTrack {
    id: TrackId,
    revision: Revision,
    line: LineId,
    label: String,
    offset: i32,
    extent: Extent,
    stretches: Vec<Piece>,
}

impl ResolvedTrack {
    fn last_recorded_hour(&self) -> Option<i32> {
        self.stretches.last().map(|stretch| stretch.last)
    }

    fn stretch_index_at(&self, hour: i32) -> Option<usize> {
        let idx = self.stretches.partition_point(|stretch| stretch.last < hour);
        self.stretches.get(idx).filter(|stretch| stretch.first <= hour).map(|_| idx)
    }

    fn overlaps_any_stretch(&self, first: i32, last: i32) -> bool {
        let idx = self.stretches.partition_point(|stretch| stretch.last < first);
        self.stretches.get(idx).is_some_and(|stretch| stretch.first <= last)
    }

    fn absence_at(&self, source_hour: i32) -> ParticipantAbsence {
        let next_idx = self.stretches.partition_point(|stretch| stretch.last < source_hour);
        let absence = match (next_idx.checked_sub(1).map(|idx| self.stretches[idx]), self.stretches.get(next_idx)) {
            (Some(before), Some(after)) if after.first > source_hour => Absence::Gap {
                first: before.last + 1,
                last: after.first - 1,
            },
            _ => Absence::Outside {
                first: self.extent.first,
                last: self.extent.last,
            },
        };
        ParticipantAbsence { source_hour, absence }
    }

    fn traversed_gap_notice(&self, prev_hour: i32, next_hour: i32) -> Option<CutNotice> {
        if next_hour <= prev_hour {
            return None;
        }
        let prev_idx = self.stretch_index_at(prev_hour)?;
        let next_idx = self.stretch_index_at(next_hour)?;
        let holes: Vec<(i64, i64)> = self.stretches.get(prev_idx..=next_idx)?
            .windows(2)
            .map(|pair| (i64::from(pair[0].last) + 1, i64::from(pair[1].first) - 1))
            .filter(|(first, last)| first <= last)
            .collect();
        let (first, last) = (holes.first()?.0, holes.last()?.1);
        let omitted: i64 = holes.iter().map(|(first, last)| last - first + 1).sum();
        Some(CutNotice {
            from_hour: (first - 1) as i32,
            to_hour: (last + 1) as i32,
            omitted_hours: omitted.clamp(0, i64::from(u32::MAX)) as u32,
            kind: GapKind::Recording,
        })
    }
}

#[derive(Clone, Debug)]
enum ResolvedSlotTime {
    Follow,
    Static {
        mode: EffectiveTimeMode,
        window: HourWindow,
    },
}

#[derive(Clone, Debug)]
struct ResolvedSlot {
    placement: PlacementKey,
    track_idx: usize,
    policy: ViewWindowPolicy,
    time: ResolvedSlotTime,
}

#[derive(Clone, Debug)]
pub struct FramePlan {
    summary: PlanSummary,
    schedule: FrameSchedule,
    axis_stretches: Vec<Span>,
    axis_gaps: Vec<Gap>,
    tracks: Vec<ResolvedTrack>,
    slots: Vec<ResolvedSlot>,
    reduced_motion: bool,
    still_hour: Option<(i32, f64)>,
}

pub fn validate_schedule_request(
    request: &ScheduleRequest,
    profile: ValidationProfile,
) -> Result<(), PlanError> {
    if request.from_hour > request.to_hour {
        return Err(PlanError::InvalidRange {
            from_hour: request.from_hour,
            to_hour: request.to_hour,
        });
    }
    let fps_ok = match profile {
        ValidationProfile::Cli => (1..=240).contains(&request.fps),
        ValidationProfile::Gui => matches!(request.fps, 24 | 30 | 60 | 120 | 10 | 15 | 20 | 25),
    };
    if !fps_ok {
        return Err(PlanError::InvalidFps {
            fps: request.fps,
            profile,
        });
    }
    if !request.hours_per_second.is_finite() || request.hours_per_second <= 0.0 {
        return Err(PlanError::InvalidSpeed {
            hours_per_second: request.hours_per_second,
        });
    }
    if !request.cut_card_seconds.is_finite() || request.cut_card_seconds < 0.0 {
        return Err(PlanError::InvalidCutDuration {
            cut_card_seconds: request.cut_card_seconds,
            profile,
        });
    }
    if profile == ValidationProfile::Gui {
        let in_gui_range =
            (GUI_CUT_MIN_SECONDS..=GUI_CUT_MAX_SECONDS).contains(&request.cut_card_seconds);
        let ok = if request.skip_gaps {
            in_gui_range
        } else {
            request.cut_card_seconds == 0.0 || in_gui_range
        };
        if !ok {
            return Err(PlanError::InvalidCutDuration {
                cut_card_seconds: request.cut_card_seconds,
                profile,
            });
        }
    }
    if request.cut_card_seconds > 0.0 {
        let raw = (request.cut_card_seconds * f64::from(request.fps)).round().max(1.0);
        if !raw.is_finite() || raw > f64::from(u32::MAX) {
            return Err(PlanError::ArithmeticOverflow {
                what: "cut card frame count",
            });
        }
    }
    Ok(())
}

impl FramePlan {
    pub fn build_video(request: VideoPlanRequest) -> Result<Self, PlanError> {
        validate_schedule_request(&request.schedule, request.profile)?;
        let (tracks, track_map) = resolve_tracks(request.tracks)?;
        if !track_map.contains_key(&request.reference_track) {
            return Err(PlanError::UnknownTrack {
                track: request.reference_track,
            });
        }
        let coverage_ids = select_coverage_tracks(
            &request.coverage,
            &request.participants,
            &tracks,
            &track_map,
            request.follow_pinned,
        )?;
        let slots = resolve_slots(
            &request.participants,
            &tracks,
            &track_map,
            request.follow_pinned,
            request.schedule.from_hour,
            request.schedule.to_hour,
        )?;
        let (axis_stretches, axis_gaps) = build_axis_coverage(
            &coverage_ids,
            &tracks,
            &track_map,
            request.schedule.from_hour,
            request.schedule.to_hour,
        )?;
        let schedule = build_schedule(&axis_stretches, &axis_gaps, &request.schedule).map_err(
            |err| {
                if err.to_string().contains("no recorded hours") {
                    PlanError::NoRecordedHours {
                        label: "selected time range".to_owned(),
                    }
                } else {
                    PlanError::ArithmeticOverflow {
                        what: "schedule frame count",
                    }
                }
            },
        )?;
        let total_audio_u128 = (u128::from(schedule.total_frames())
            * u128::from(AUDIO_SAMPLE_RATE))
            / u128::from(schedule.fps);
        let total_audio_frames = u64::try_from(total_audio_u128).map_err(|_| {
            PlanError::ArithmeticOverflow {
                what: "total scheduled audio frames",
            }
        })?;
        let summary = PlanSummary {
            is_still: false,
            cadence: schedule.summary.cadence.clone(),
            schedule: schedule.summary.clone(),
            fps: schedule.fps,
            hours_per_second: schedule.hours_per_second,
            skip_gaps: schedule.skip_gaps,
            cut_frames: schedule.cut_frames,
            total_audio_frames,
            reference_track: request.reference_track,
            coverage_tracks: coverage_ids,
            participant_count: slots.len(),
        };
        Ok(Self {
            summary,
            schedule,
            axis_stretches,
            axis_gaps,
            tracks,
            slots,
            reduced_motion: request.reduced_motion,
            still_hour: None,
        })
    }

    pub fn build_still(request: StillPlanRequest) -> Result<Self, PlanError> {
        if !request.fraction.is_finite() || !(0.0..1.0).contains(&request.fraction) {
            return Err(PlanError::InvalidFraction {
                fraction: request.fraction,
            });
        }
        if !request.hours_per_second.is_finite() || request.hours_per_second <= 0.0 {
            return Err(PlanError::InvalidSpeed {
                hours_per_second: request.hours_per_second,
            });
        }
        let (tracks, track_map) = resolve_tracks(request.tracks)?;
        if !track_map.contains_key(&request.reference_track) {
            return Err(PlanError::UnknownTrack {
                track: request.reference_track,
            });
        }
        let coverage_ids = select_coverage_tracks(
            &request.coverage,
            &request.participants,
            &tracks,
            &track_map,
            request.follow_pinned,
        )?;
        let slots = resolve_slots(
            &request.participants,
            &tracks,
            &track_map,
            request.follow_pinned,
            request.hour,
            request.hour,
        )?;
        let (axis_stretches, axis_gaps) = build_axis_coverage(
            &coverage_ids,
            &tracks,
            &track_map,
            request.hour,
            request.hour,
        )?;
        let covered = axis_stretches
            .iter()
            .any(|stretch| stretch.first <= request.hour && request.hour <= stretch.last);
        if !covered {
            return Err(PlanError::NoRecordedHours {
                label: format!("still hour {}", request.hour),
            });
        }
        let schedule =
            FrameSchedule::single_preview(request.hour, request.fraction, 60, request.hours_per_second);
        let summary = PlanSummary {
            is_still: true,
            cadence: schedule.summary.cadence.clone(),
            schedule: schedule.summary.clone(),
            fps: schedule.fps,
            hours_per_second: request.hours_per_second,
            skip_gaps: false,
            cut_frames: 0,
            total_audio_frames: 0,
            reference_track: request.reference_track,
            coverage_tracks: coverage_ids,
            participant_count: slots.len(),
        };
        Ok(Self {
            summary,
            schedule,
            axis_stretches,
            axis_gaps,
            tracks,
            slots,
            reduced_motion: request.reduced_motion,
            still_hour: Some((request.hour, request.fraction)),
        })
    }

    pub fn summary(&self) -> &PlanSummary {
        &self.summary
    }

    pub fn schedule(&self) -> &FrameSchedule {
        &self.schedule
    }

    pub fn axis_stretches(&self) -> &[Span] {
        &self.axis_stretches
    }

    pub fn axis_gaps(&self) -> &[Gap] {
        &self.axis_gaps
    }

    pub fn is_still(&self) -> bool {
        self.summary.is_still
    }

    pub fn video_cursor(&self, work: Work) -> Result<FramePlanCursor, PlanError> {
        if self.is_still() {
            return Err(PlanError::CursorModeMismatch { expected: "video" });
        }
        Ok(FramePlanCursor::new(self.clone(), work, None))
    }

    pub fn still_cursor(&self, work: Work) -> Result<FramePlanCursor, PlanError> {
        if !self.is_still() {
            return Err(PlanError::CursorModeMismatch { expected: "still" });
        }
        Ok(FramePlanCursor::new(self.clone(), work, None))
    }

    pub fn resolve_preview_index(&self, target: PreviewTarget) -> Result<u64, PlanError> {
        if self.is_still() {
            return Err(PlanError::PreviewNotSupportedForStill);
        }
        let total = self.schedule.total_frames();
        let idx = match target {
            PreviewTarget::FrameIndex(index) => {
                if index >= total {
                    return Err(PlanError::PreviewIndexOutOfRange {
                        index,
                        total_frames: total,
                    });
                }
                index
            }
            PreviewTarget::AxisHour(hour) => {
                let resolved = self.schedule.preview_frame(hour).frame.frame_index;
                resolved.min(total.saturating_sub(1))
            }
            PreviewTarget::AxisPosition { hour, fraction } => {
                if !fraction.is_finite() || !(0.0..1.0).contains(&fraction) {
                    return Err(PlanError::InvalidFraction { fraction });
                }
                self.schedule
                    .frame_index_for_position(hour, fraction)
                    .min(total.saturating_sub(1))
            }
        };
        Ok(idx)
    }


    pub fn preview_frame(&self, target: PreviewTarget, work: Work) -> Result<PlannedFrame, PlanError> {
        if self.is_still() {
            let mut plan = self.clone();
            if let PreviewTarget::AxisHour(hour) = target
                && plan.still_hour.is_none_or(|(held, _)| held != hour)
            {
                plan.still_hour = Some((hour, 0.0));
            }
            let mut cursor = FramePlanCursor::new(plan, work, None);
            return cursor.next_frame()?.ok_or(PlanError::PreviewIndexOutOfRange { index: 0, total_frames: 0 });
        }
        let scheduled = match target {
            PreviewTarget::AxisHour(hour) => self.schedule.preview_frame(hour).frame,
            PreviewTarget::FrameIndex(_) | PreviewTarget::AxisPosition { .. } => {
                let target_index = self.resolve_preview_index(target)?;
                self.schedule
                    .cursor()
                    .nth(target_index as usize)
                    .ok_or(PlanError::PreviewIndexOutOfRange {
                        index: target_index,
                        total_frames: self.schedule.total_frames(),
                    })?
            }
        };
        let mut cursor = FramePlanCursor::new(self.clone(), work, None);
        cursor.plan_scheduled(scheduled)
    }
}

#[derive(Clone, Debug, Default)]
struct SlotCursorState {
    generation: u64,
    last_present_stretch: Option<usize>,
    last_present_hour: Option<i32>,
    had_gap_or_absence: bool,
    initialized: bool,
}

#[derive(Clone, Debug)]
pub struct FramePlanCursor {
    plan: FramePlan,
    work: Work,
    schedule_cursor: OwnedFrameCursor,
    stop_after_index: Option<u64>,
    emitted: u64,
    cancelled: bool,
    slot_states: Vec<SlotCursorState>,
}

impl FramePlanCursor {
    fn new(plan: FramePlan, work: Work, stop_after_index: Option<u64>) -> Self {
        let schedule_cursor = plan.schedule.clone().into_cursor();
        let slot_states = vec![SlotCursorState::default(); plan.slots.len()];
        Self {
            plan,
            work,
            schedule_cursor,
            stop_after_index,
            emitted: 0,
            cancelled: false,
            slot_states,
        }
    }

    pub fn work(&self) -> Work {
        self.work
    }

    pub fn total_frames(&self) -> u64 {
        match self.stop_after_index {
            Some(stop) => stop.saturating_add(1).min(self.plan.schedule.total_frames()),
            None => self.plan.schedule.total_frames(),
        }
    }


    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn next_if_active(&mut self, cancel: &AtomicBool) -> Result<Option<PlannedFrame>, PlanError> {
        if cancel.load(Ordering::Acquire) {
            self.cancelled = true;
            return Ok(None);
        }
        self.next_frame()
    }

    pub fn next_frame(&mut self) -> Result<Option<PlannedFrame>, PlanError> {
        if self.cancelled {
            return Ok(None);
        }
        if let Some(stop) = self.stop_after_index
            && self.emitted > stop
        {
            return Ok(None);
        }
        let Some(scheduled) = self.schedule_cursor.next() else {
            return Ok(None);
        };
        self.plan_scheduled(scheduled).map(Some)
    }

    fn plan_scheduled(&mut self, mut scheduled: ScheduledFrame) -> Result<PlannedFrame, PlanError> {
        let is_still = self.plan.is_still();
        if is_still {
            let (hour, fraction) = self.plan.still_hour.unwrap_or((self.plan.summary.schedule.from_hour, 0.0));
            scheduled.presentation_time = 0.0;
            scheduled.audio_frames = 0;
            scheduled.kind = FrameKind::Recorded {
                hour,
                fraction,
                reset_continuity: true,
                cut_banner: None,
            };
        }
        let virtual_time = if is_still || scheduled.frame_index == 0 {
            VirtualTime {
                elapsed_seconds: 0.0,
                dt_seconds: 0.0,
            }
        } else {
            VirtualTime {
                elapsed_seconds: scheduled.presentation_time,
                dt_seconds: 1.0 / f64::from(self.plan.schedule.fps),
            }
        };
        let (key, audio_active, participants) = match &scheduled.kind {
            FrameKind::Recorded { hour, fraction, .. } => {
                let kind = if is_still {
                    FrameKeyKind::Still
                } else {
                    FrameKeyKind::Recorded
                };
                let key = FrameKey::new(self.work, scheduled.frame_index, kind, Some(*hour), *fraction);
                let participants = self.build_participants(*hour, *fraction, is_still)?;
                (key, !is_still, participants)
            }
            FrameKind::GapCard { hour, .. } => {
                self.mark_following_gap();
                let key = FrameKey::new(self.work, scheduled.frame_index, FrameKeyKind::GapCard, Some(*hour), 0.0);
                (key, false, Vec::new())
            }
            FrameKind::SkipCutCard(cut) => {
                self.mark_following_gap();
                let key = FrameKey::new(
                    self.work,
                    scheduled.frame_index,
                    FrameKeyKind::SkipCutCard,
                    Some(cut.from_hour.saturating_add(1)),
                    0.0,
                );
                (key, false, Vec::new())
            }
        };
        self.emitted = self.emitted.saturating_add(1);
        Ok(PlannedFrame {
            key,
            scheduled,
            virtual_time,
            is_still,
            audio_active,
            participants,
        })
    }

    fn mark_following_gap(&mut self) {
        for (slot, state) in self.plan.slots.iter().zip(&mut self.slot_states) {
            if matches!(slot.time, ResolvedSlotTime::Follow) {
                state.had_gap_or_absence = true;
            }
        }
    }

    fn build_participants(
        &mut self,
        axis_hour: i32,
        axis_fraction: f64,
        is_still: bool,
    ) -> Result<Vec<PlannedParticipant>, PlanError> {
        let mut out = Vec::with_capacity(self.plan.slots.len());
        let fps_f = f64::from(self.plan.schedule.fps);
        let hps = self.plan.summary.hours_per_second;
        let reduced = self.plan.reduced_motion;
        for (slot, state) in self.plan.slots.iter().zip(&mut self.slot_states) {
            let track = &self.plan.tracks[slot.track_idx];
            let (effective_mode, participant_state) = match &slot.time {
                ResolvedSlotTime::Follow => {
                    let source_hour = axis_hour.checked_add(track.offset).ok_or_else(|| {
                        PlanError::OffsetOverflow {
                            label: track.label.clone(),
                            base: axis_hour,
                            offset: track.offset,
                        }
                    })?;
                    match track.stretch_index_at(source_hour) {
                        None => {
                            state.had_gap_or_absence = true;
                            (
                                EffectiveTimeMode::Follow,
                                ParticipantState::Absent(track.absence_at(source_hour)),
                            )
                        }
                        Some(stretch_idx) => {
                            let stretch = &track.stretches[stretch_idx];
                            let (reset_continuity, crossed_gap) = if !state.initialized {
                                state.initialized = true;
                                state.generation = 1;
                                (true, None)
                            } else {
                                let crossed = state.had_gap_or_absence
                                    || state.last_present_stretch != Some(stretch_idx)
                                    || state
                                        .last_present_hour
                                        .is_some_and(|prev| source_hour < prev);
                                let notice = if crossed && !state.had_gap_or_absence {
                                    state
                                        .last_present_hour
                                        .and_then(|prev| track.traversed_gap_notice(prev, source_hour))
                                } else {
                                    None
                                };
                                if crossed {
                                    state.generation = state.generation.checked_add(1).ok_or(
                                        PlanError::ArithmeticOverflow {
                                            what: "participant generation",
                                        },
                                    )?;
                                }
                                (crossed, notice)
                            };
                            state.last_present_stretch = Some(stretch_idx);
                            state.last_present_hour = Some(source_hour);
                            state.had_gap_or_absence = false;

                            let can_interpolate = !reduced
                                && source_hour < stretch.last
                                && match slot.policy {
                                    ViewWindowPolicy::Map => true,
                                    ViewWindowPolicy::Moment => is_still || hps < fps_f,
                                    ViewWindowPolicy::History { .. } => false,
                                };
                            let pose_fraction = if can_interpolate { axis_fraction } else { 0.0 };
                            let next_pose_hour = if pose_fraction > 0.0 {
                                source_hour.checked_add(1).filter(|&next| next <= stretch.last)
                            } else {
                                None
                            };
                            let window = follow_window(slot.policy, track.extent, source_hour);
                            let position = if pose_fraction > 0.0 {
                                (f64::from(source_hour) + pose_fraction)
                                    .min(f64::from(source_hour + 1).next_down())
                            } else {
                                f64::from(source_hour)
                            };
                            let playing = !is_still && position < f64::from(track.extent.last);
                            let sample = Sample {
                                branch: track.line.0,
                                position,
                                playing,
                                hours_per_second: hps,
                                generation: state.generation,
                            };
                            let motion = MotionIntent {
                                playing,
                                reset_continuity,
                                hours_per_second: hps,
                                reduced_motion: reduced,
                            };
                            (
                                EffectiveTimeMode::Follow,
                                ParticipantState::Ready(ParticipantSample {
                                    sample,
                                    source_hour,
                                    requested_fraction: axis_fraction,
                                    requested_fraction_bits: canonical_fraction_bits(axis_fraction),
                                    pose_fraction,
                                    window,
                                    next_pose_hour,
                                    generation: state.generation,
                                    stretch_index: Some(stretch_idx),
                                    motion,
                                    crossed_gap,
                                }),
                            )
                        }
                    }
                }
                ResolvedSlotTime::Static { mode, window } => {
                    let effective_window = match slot.policy {
                        ViewWindowPolicy::Map => HourWindow {
                            first: window.last,
                            last: window.last,
                        },
                        ViewWindowPolicy::Moment | ViewWindowPolicy::History { .. } => *window,
                    };
                    let covered = match slot.policy {
                        ViewWindowPolicy::Map | ViewWindowPolicy::Moment => {
                            track.stretch_index_at(effective_window.last).is_some()
                        }
                        ViewWindowPolicy::History { .. } => {
                            track.overlaps_any_stretch(effective_window.first, effective_window.last)
                        }
                    };
                    if !covered {
                        (
                            *mode,
                            ParticipantState::Absent(track.absence_at(effective_window.last)),
                        )
                    } else {
                        let reset_continuity = if !state.initialized {
                            state.initialized = true;
                            state.generation = 1;
                            true
                        } else {
                            false
                        };
                        let source_hour = effective_window.last;
                        let stretch_index = track.stretch_index_at(source_hour);
                        let clamped_pos =
                            f64::from(source_hour.clamp(track.extent.first, track.extent.last));
                        let sample = Sample {
                            branch: track.line.0,
                            position: clamped_pos,
                            playing: false,
                            hours_per_second: hps,
                            generation: state.generation,
                        };
                        let motion = MotionIntent {
                            playing: false,
                            reset_continuity,
                            hours_per_second: hps,
                            reduced_motion: reduced,
                        };
                        (
                            *mode,
                            ParticipantState::Ready(ParticipantSample {
                                sample,
                                source_hour,
                                requested_fraction: 0.0,
                                requested_fraction_bits: canonical_fraction_bits(0.0),
                                pose_fraction: 0.0,
                                window: effective_window,
                                next_pose_hour: None,
                                generation: state.generation,
                                stretch_index,
                                motion,
                                crossed_gap: None,
                            }),
                        )
                    }
                }
            };
            out.push(PlannedParticipant {
                placement: slot.placement,
                track: track.id,
                revision: track.revision,
                line: track.line,
                policy: slot.policy,
                effective_mode,
                state: participant_state,
            });
        }
        Ok(out)
    }
}

impl Iterator for FramePlanCursor {
    type Item = Result<PlannedFrame, PlanError>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.next_frame() {
            Ok(Some(frame)) => Some(Ok(frame)),
            Ok(None) => None,
            Err(err) => Some(Err(err)),
        }
    }
}




fn resolve_tracks(
    input: Vec<SourceTrack>,
) -> Result<(Vec<ResolvedTrack>, HashMap<TrackId, usize>), PlanError> {
    let mut resolved = Vec::with_capacity(input.len());
    let mut map = HashMap::with_capacity(input.len());
    for track in input {
        if map.contains_key(&track.id) {
            return Err(PlanError::DuplicateTrack { track: track.id });
        }
        let mut stretches: Vec<Piece> = Vec::with_capacity(track.line.stretches.len());
        let mut previous: Option<&recording::Stretch> = None;
        for (index, stretch) in track.line.stretches.iter().enumerate() {
            if stretch.first > stretch.last && track.line.readings_from(index) == stretch.last {
                continue;
            }
            if stretch.first > stretch.last || previous.is_some_and(|before| stretch.first <= before.last) {
                return Err(PlanError::InvalidStretch {
                    track: track.id,
                    first: stretch.first,
                    last: stretch.last,
                });
            }
            stretches.push(Piece {
                first: stretch.first,
                last: stretch.last,
                joined: previous.is_some_and(|before| before.run != stretch.run),
            });
            previous = Some(stretch);
        }
        let (Some(head), Some(tail)) = (stretches.first(), stretches.last()) else {
            return Err(PlanError::NoRecordedHours { label: track.label });
        };
        let extent = Extent { first: head.first, last: tail.last };
        let idx = resolved.len();
        map.insert(track.id, idx);
        resolved.push(ResolvedTrack {
            id: track.id,
            revision: track.revision,
            line: track.line.id,
            label: track.label,
            offset: track.offset,
            extent,
            stretches,
        });
    }
    Ok((resolved, map))
}

fn select_coverage_tracks(
    scope: &CoverageScope,
    participants: &[ParticipantBinding],
    tracks: &[ResolvedTrack],
    track_map: &HashMap<TrackId, usize>,
    follow_pinned: bool,
) -> Result<Vec<TrackId>, PlanError> {
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    fn push_checked(
        track_map: &HashMap<TrackId, usize>,
        seen: &mut HashSet<TrackId>,
        selected: &mut Vec<TrackId>,
        id: TrackId,
    ) -> Result<(), PlanError> {
        if !track_map.contains_key(&id) {
            return Err(PlanError::UnknownTrack { track: id });
        }
        if seen.insert(id) {
            selected.push(id);
        }
        Ok(())
    }
    match scope {
        CoverageScope::Page { fallback_tracks } => {
            for &id in fallback_tracks {
                if !track_map.contains_key(&id) {
                    return Err(PlanError::UnknownTrack { track: id });
                }
            }
            for participant in participants {
                let advancing = participant.visible
                    && matches!(
                        participant.time,
                        ParticipantTime::Follow | ParticipantTime::Pin { .. }
                            if matches!(participant.time, ParticipantTime::Follow) || follow_pinned
                    );
                if advancing {
                    for &id in &participant.tracks {
                        push_checked(track_map, &mut seen, &mut selected, id)?;
                    }
                }
            }
            if selected.is_empty() {
                if !fallback_tracks.is_empty() {
                    for &id in fallback_tracks {
                        push_checked(track_map, &mut seen, &mut selected, id)?;
                    }
                } else {
                    for track in tracks {
                        push_checked(track_map, &mut seen, &mut selected, track.id)?;
                    }
                }
            }
        }
        CoverageScope::SingleWidget { placement } => {
            let participant = participants
                .iter()
                .find(|entry| entry.placement == *placement)
                .ok_or(PlanError::UnknownPlacement {
                    placement: *placement,
                })?;
            if participant.tracks.is_empty() {
                return Err(PlanError::EmptyParticipantTracks {
                    placement: participant.placement,
                });
            }
            for &id in &participant.tracks {
                push_checked(track_map, &mut seen, &mut selected, id)?;
            }
        }
        CoverageScope::ExplicitTracks(track_ids) => {
            for &id in track_ids {
                push_checked(track_map, &mut seen, &mut selected, id)?;
            }
        }
    }
    if selected.is_empty() {
        return Err(PlanError::EmptyCoverage);
    }
    Ok(selected)
}

fn build_axis_coverage(
    coverage_ids: &[TrackId],
    tracks: &[ResolvedTrack],
    track_map: &HashMap<TrackId, usize>,
    from_hour: i32,
    to_hour: i32,
) -> Result<(Vec<Span>, Vec<Gap>), PlanError> {
    let mut lines = Vec::with_capacity(coverage_ids.len());
    for &id in coverage_ids {
        let track = &tracks[track_map[&id]];
        let to_axis = |hour: i32| {
            hour.checked_sub(track.offset).ok_or_else(|| PlanError::OffsetOverflow {
                label: track.label.clone(),
                base: hour,
                offset: track.offset,
            })
        };
        let mut pieces = Vec::with_capacity(track.stretches.len());
        for stretch in &track.stretches {
            pieces.push(Piece {
                first: to_axis(stretch.first)?,
                last: to_axis(stretch.last)?,
                joined: stretch.joined,
            });
        }
        lines.push(pieces);
    }
    Ok(cover(&lines, from_hour, to_hour))
}

fn resolve_slots(
    participants: &[ParticipantBinding],
    tracks: &[ResolvedTrack],
    track_map: &HashMap<TrackId, usize>,
    follow_pinned: bool,
    from_hour: i32,
    to_hour: i32,
) -> Result<Vec<ResolvedSlot>, PlanError> {
    let mut seen_placements = HashSet::with_capacity(participants.len());
    let mut slots = Vec::new();
    for participant in participants {
        if !seen_placements.insert(participant.placement) {
            return Err(PlanError::DuplicatePlacement {
                placement: participant.placement,
            });
        }
        if participant.tracks.is_empty() {
            return Err(PlanError::EmptyParticipantTracks {
                placement: participant.placement,
            });
        }
        if matches!(participant.policy, ViewWindowPolicy::History { trailing_hours: Some(0) }) {
            return Err(PlanError::InvalidTrailingSpan {
                placement: participant.placement,
            });
        }
        for &track_id in &participant.tracks {
            let &track_idx = track_map
                .get(&track_id)
                .ok_or(PlanError::UnknownTrack { track: track_id })?;
            let track = &tracks[track_idx];
            let slot_time = match &participant.time {
                ParticipantTime::Follow => {
                    check_follow_bounds(track, from_hour, to_hour)?;
                    ResolvedSlotTime::Follow
                }
                ParticipantTime::Pin { .. } if follow_pinned => {
                    check_follow_bounds(track, from_hour, to_hour)?;
                    ResolvedSlotTime::Follow
                }
                ParticipantTime::Pin { windows } => {
                    let (_, pin_spec) = windows
                        .iter()
                        .find(|(id, _)| *id == track_id)
                        .ok_or(PlanError::MissingPinBinding {
                            placement: participant.placement,
                            track: track_id,
                        })?;
                    let window = resolve_pin_window(
                        participant.placement,
                        participant.policy,
                        track,
                        *pin_spec,
                    )?;
                    ResolvedSlotTime::Static {
                        mode: EffectiveTimeMode::Pin,
                        window,
                    }
                }
                ParticipantTime::WholeCampaign { resolved } => {
                    let window = match resolved {
                        Some(win) => {
                            validate_window(participant.placement, track.id, *win)?;
                            *win
                        }
                        None => {
                            let end = track.last_recorded_hour().ok_or_else(|| {
                                PlanError::NoRecordedHours {
                                    label: track.label.clone(),
                                }
                            })?;
                            match participant.policy {
                                ViewWindowPolicy::Moment | ViewWindowPolicy::Map => {
                                    HourWindow { first: end, last: end }
                                }
                                ViewWindowPolicy::History { .. } => HourWindow {
                                    first: track.extent.first,
                                    last: end,
                                },
                            }
                        }
                    };
                    ResolvedSlotTime::Static {
                        mode: EffectiveTimeMode::WholeCampaign,
                        window,
                    }
                }
                ParticipantTime::Range(spec) => {
                    let mut window = resolve_range_window(participant.placement, track, *spec)?;
                    if window.first <= track.extent.last {
                        window.last = window.last.min(track.extent.last);
                    }
                    ResolvedSlotTime::Static {
                        mode: EffectiveTimeMode::Range,
                        window,
                    }
                }
            };
            slots.push(ResolvedSlot {
                placement: participant.placement,
                track_idx,
                policy: participant.policy,
                time: slot_time,
            });
        }
    }
    Ok(slots)
}

fn check_follow_bounds(track: &ResolvedTrack, from_hour: i32, to_hour: i32) -> Result<(), PlanError> {
    if from_hour.checked_add(track.offset).is_none() {
        return Err(PlanError::OffsetOverflow {
            label: track.label.clone(),
            base: from_hour,
            offset: track.offset,
        });
    }
    if to_hour.checked_add(track.offset).is_none() {
        return Err(PlanError::OffsetOverflow {
            label: track.label.clone(),
            base: to_hour,
            offset: track.offset,
        });
    }
    Ok(())
}

fn validate_window(
    placement: PlacementKey,
    track: TrackId,
    window: HourWindow,
) -> Result<(), PlanError> {
    if window.first > window.last {
        return Err(PlanError::InvalidWindow {
            placement,
            track,
            first: window.first,
            last: window.last,
        });
    }
    Ok(())
}

fn follow_window(policy: ViewWindowPolicy, extent: Extent, source_hour: i32) -> HourWindow {
    match policy {
        ViewWindowPolicy::Moment | ViewWindowPolicy::Map => HourWindow {
            first: source_hour,
            last: source_hour,
        },
        ViewWindowPolicy::History { trailing_hours: Some(span) } => {
            let raw_first = i64::from(source_hour) - i64::from(span) + 1;
            let first = i32::try_from(raw_first.max(i64::from(extent.first)))
                .unwrap_or(extent.first)
                .min(source_hour);
            HourWindow {
                first,
                last: source_hour,
            }
        }
        ViewWindowPolicy::History { trailing_hours: None } => HourWindow {
            first: extent.first.min(source_hour),
            last: source_hour,
        },
    }
}

fn resolve_pin_window(
    placement: PlacementKey,
    policy: ViewWindowPolicy,
    track: &ResolvedTrack,
    spec: PinSpec,
) -> Result<HourWindow, PlanError> {
    match spec {
        PinSpec::SourceWindow(window) => {
            validate_window(placement, track.id, window)?;
            Ok(window)
        }
        PinSpec::NativeAxisHour(axis_hour) => {
            let source_hour = axis_hour.checked_add(track.offset).ok_or_else(|| {
                PlanError::OffsetOverflow {
                    label: track.label.clone(),
                    base: axis_hour,
                    offset: track.offset,
                }
            })?;
            Ok(follow_window(policy, track.extent, source_hour))
        }
        PinSpec::NativeSourceHour(source_hour) => {
            Ok(follow_window(policy, track.extent, source_hour))
        }
        PinSpec::BranchOffsets(offsets) => {
            if offsets.first_offset > offsets.last_offset {
                return Err(PlanError::InvalidWindow {
                    placement,
                    track: track.id,
                    first: offsets.first_offset,
                    last: offsets.last_offset,
                });
            }
            let first = track
                .extent
                .first
                .checked_add(offsets.first_offset)
                .ok_or_else(|| PlanError::OffsetOverflow {
                    label: track.label.clone(),
                    base: track.extent.first,
                    offset: offsets.first_offset,
                })?;
            let last = track
                .extent
                .first
                .checked_add(offsets.last_offset)
                .ok_or_else(|| PlanError::OffsetOverflow {
                    label: track.label.clone(),
                    base: track.extent.first,
                    offset: offsets.last_offset,
                })?;
            Ok(HourWindow { first, last })
        }
    }
}

fn resolve_range_window(
    placement: PlacementKey,
    track: &ResolvedTrack,
    spec: RangeSpec,
) -> Result<HourWindow, PlanError> {
    match spec {
        RangeSpec::SourceWindow(window) => {
            validate_window(placement, track.id, window)?;
            Ok(window)
        }
        RangeSpec::AxisWindow(window) => {
            validate_window(placement, track.id, window)?;
            let first = window.first.checked_add(track.offset).ok_or_else(|| {
                PlanError::OffsetOverflow {
                    label: track.label.clone(),
                    base: window.first,
                    offset: track.offset,
                }
            })?;
            let last = window.last.checked_add(track.offset).ok_or_else(|| {
                PlanError::OffsetOverflow {
                    label: track.label.clone(),
                    base: window.last,
                    offset: track.offset,
                }
            })?;
            Ok(HourWindow { first, last })
        }
    }
}
