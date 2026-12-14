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

    pub fn participant_track(
        &self,
        placement: PlacementKey,
        track: TrackId,
    ) -> Option<&PlannedParticipant> {
        self.participants
            .iter()
            .find(|entry| entry.placement == placement && entry.track == track)
    }

    pub fn participants_for(
        &self,
        placement: PlacementKey,
    ) -> impl Iterator<Item = &PlannedParticipant> {
        self.participants.iter().filter(move |entry| entry.placement == placement)
    }

    pub fn same_render_inputs(&self, other: &Self) -> bool {
        self.key.frame_index == other.key.frame_index
            && self.key.kind == other.key.kind
            && self.key.axis_hour == other.key.axis_hour
            && self.key.fraction_bits == other.key.fraction_bits
            && self.scheduled == other.scheduled
            && self.virtual_time == other.virtual_time
            && self.is_still == other.is_still
            && self.audio_active == other.audio_active
            && self.participants == other.participants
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

    pub fn preview_cursor(
        &self,
        target: PreviewTarget,
        work: Work,
    ) -> Result<PreviewPlanCursor, PlanError> {
        let target_index = self.resolve_preview_index(target)?;
        Ok(PreviewPlanCursor {
            target_index,
            inner: FramePlanCursor::new(self.clone(), work, Some(target_index)),
        })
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

    pub fn emitted_frames(&self) -> u64 {
        self.emitted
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

#[derive(Clone, Debug)]
pub struct PreviewPlanCursor {
    target_index: u64,
    inner: FramePlanCursor,
}

impl PreviewPlanCursor {
    pub fn work(&self) -> Work {
        self.inner.work()
    }

    pub fn target_frame_index(&self) -> u64 {
        self.target_index
    }

    pub fn total_replay_frames(&self) -> u64 {
        self.inner.total_frames()
    }

    pub fn emitted_frames(&self) -> u64 {
        self.inner.emitted_frames()
    }

    pub fn cancel(&mut self) {
        self.inner.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }

    pub fn next_frame(&mut self) -> Result<Option<PlannedFrame>, PlanError> {
        self.inner.next_frame()
    }

    pub fn next_if_active(&mut self, cancel: &AtomicBool) -> Result<Option<PlannedFrame>, PlanError> {
        self.inner.next_if_active(cancel)
    }
}

impl Iterator for PreviewPlanCursor {
    type Item = Result<PlannedFrame, PlanError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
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

#[cfg(test)]
mod tests {
    use super::*;
    use recording::{Join, RunId, Stretch};

    fn revision() -> Revision {
        Revision { number: 1, length: 0, root: [0; 16] }
    }

    fn line(id: u64, stretches: &[(u32, i32, i32)]) -> Line {
        let stretches: Vec<Stretch> = stretches
            .iter()
            .map(|&(run, first, last)| Stretch { run: RunId(run), first, last })
            .collect();
        let joins: Vec<Join> = stretches
            .windows(2)
            .filter(|pair| pair[0].run != pair[1].run)
            .map(|pair| Join { hour: pair[1].first, parent: pair[0].run, child: pair[1].run, carried: false, rereads: false })
            .collect();
        Line { id: LineId(id), stretches: stretches.into(), joins: joins.into() }
    }

    #[test]
    fn a_session_holding_only_the_hour_it_read_again_leaves_the_history_exportable() {
        let mut held = track(1, 0, &[(0, 0, 10), (2, 11, 20)]);
        let stretch = |run: u32, first, last| Stretch { run: RunId(run), first, last };
        held.line = Line {
            id: LineId(1),
            stretches: vec![stretch(0, 0, 10), stretch(1, 11, 10), stretch(2, 11, 20)].into(),
            joins: vec![
                Join { hour: 10, parent: RunId(0), child: RunId(1), carried: true, rereads: true },
                Join { hour: 11, parent: RunId(1), child: RunId(2), carried: true, rereads: false },
            ]
            .into(),
        };
        let (resolved, _) = resolve_tracks(vec![held]).expect("the empty stretch of a session that held only the hour it read again is no invalid stretch");
        assert_eq!(resolved[0].stretches.iter().map(|piece| (piece.first, piece.last, piece.joined)).collect::<Vec<_>>(), [(0, 10, false), (11, 20, true)]);
        let mut broken = track(2, 0, &[(0, 0, 10)]);
        broken.line = Line { id: LineId(2), stretches: vec![stretch(0, 0, 10), stretch(1, 12, 11)].into(), joins: Vec::new().into() };
        assert!(matches!(resolve_tracks(vec![broken]), Err(PlanError::InvalidStretch { .. })), "an empty stretch no join explains is still refused");
    }

    fn track(id: u64, offset: i32, stretches: &[(u32, i32, i32)]) -> SourceTrack {
        SourceTrack {
            id: TrackId(id),
            revision: revision(),
            line: line(id, stretches),
            label: format!("Track {id}"),
            offset,
        }
    }

    fn work(job: u64) -> Work {
        Work { job, generation: 1 }
    }

    fn ready(participant: &PlannedParticipant) -> &ParticipantSample {
        match &participant.state {
            ParticipantState::Ready(sample) => sample,
            ParticipantState::Absent(absent) => panic!("expected Ready, got Absent({absent:?})"),
        }
    }

    fn absent(participant: &PlannedParticipant) -> &ParticipantAbsence {
        match &participant.state {
            ParticipantState::Absent(absent) => absent,
            ParticipantState::Ready(sample) => panic!("expected Absent, got Ready({sample:?})"),
        }
    }

    #[test]
    fn inclusive_10_to_15_linear_skip_and_high_speed_counts_and_resets() {
        let base_track = || {
            track(1, 0, &[(0, 10, 12), (0, 14, 15)])
        };
        let binding = || ParticipantBinding {
            placement: PlacementKey(1),
            label: "Panel One".into(),
            tracks: vec![TrackId(1)],
            visible: true,
            policy: ViewWindowPolicy::Moment,
            time: ParticipantTime::Follow,
        };

        let linear_plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![base_track()],
            participants: vec![binding()],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        assert_eq!(linear_plan.summary().schedule.total_frames, 6);
        let linear_frames: Vec<_> = linear_plan
            .video_cursor(work(7))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(linear_frames.len(), 6);
        assert!(matches!(linear_frames[0].scheduled.kind, FrameKind::Recorded { hour: 10, .. }));
        assert!(matches!(linear_frames[1].scheduled.kind, FrameKind::Recorded { hour: 11, .. }));
        assert!(matches!(linear_frames[2].scheduled.kind, FrameKind::Recorded { hour: 12, .. }));
        assert!(matches!(
            &linear_frames[3].scheduled.kind,
            FrameKind::GapCard { hour: 13, gap_first: 13, gap_last: 13, kind: GapKind::Recording, .. }
        ));
        assert!(linear_frames[3].participants.is_empty());
        assert!(!linear_frames[3].audio_active);
        assert!(matches!(linear_frames[4].scheduled.kind, FrameKind::Recorded { hour: 14, .. }));
        assert!(matches!(linear_frames[5].scheduled.kind, FrameKind::Recorded { hour: 15, .. }));

        let p0 = ready(linear_frames[0].participant(PlacementKey(1)).unwrap());
        let p1 = ready(linear_frames[1].participant(PlacementKey(1)).unwrap());
        let p2 = ready(linear_frames[2].participant(PlacementKey(1)).unwrap());
        let p4 = ready(linear_frames[4].participant(PlacementKey(1)).unwrap());
        let p5 = ready(linear_frames[5].participant(PlacementKey(1)).unwrap());
        assert!((p0.generation, p0.motion.reset_continuity) == (1, true));
        assert!((p1.generation, p1.motion.reset_continuity) == (1, false));
        assert!((p2.generation, p2.motion.reset_continuity) == (1, false));
        assert!((p4.generation, p4.motion.reset_continuity) == (2, true));
        assert!((p5.generation, p5.motion.reset_continuity) == (2, false));

        let skip_plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: true,
                cut_card_seconds: 0.25,
            },
            profile: ValidationProfile::Gui,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![base_track()],
            participants: vec![binding()],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        assert_eq!(skip_plan.summary().schedule.total_frames, 13);
        let skip_frames: Vec<_> = skip_plan
            .video_cursor(work(8))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(skip_frames.len(), 13);
        let recorded_count = skip_frames
            .iter()
            .filter(|f| matches!(f.scheduled.kind, FrameKind::Recorded { .. }))
            .count();
        let card_count = skip_frames
            .iter()
            .filter(|f| matches!(f.scheduled.kind, FrameKind::SkipCutCard(_)))
            .count();
        assert_eq!(recorded_count, 5);
        assert_eq!(card_count, 8);
        assert!(skip_frames[3..11].iter().all(|f| !f.audio_active && f.participants.is_empty()));
        let after_cut = ready(skip_frames[11].participant(PlacementKey(1)).unwrap());
        assert_eq!(after_cut.source_hour, 14);
        assert_eq!(after_cut.generation, 2);
        assert!(after_cut.motion.reset_continuity);

        let fast_plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 150.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![base_track()],
            participants: vec![binding()],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        let fast_frames: Vec<_> = fast_plan
            .video_cursor(work(9))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(fast_frames.len(), 2);
        assert!(matches!(fast_frames[0].scheduled.kind, FrameKind::Recorded { hour: 10, .. }));
        assert!(matches!(
            &fast_frames[1].scheduled.kind,
            FrameKind::Recorded { hour: 15, reset_continuity: true, cut_banner: Some(cut), .. }
            if cut.from_hour == 12 && cut.to_hour == 14 && cut.omitted_hours == 1
        ));
        let fast_end = ready(fast_frames[1].participant(PlacementKey(1)).unwrap());
        assert_eq!(fast_end.generation, 2);
        assert!(fast_end.motion.reset_continuity);
        assert!(matches!(
            &fast_end.crossed_gap,
            Some(cut) if cut.from_hour == 12 && cut.to_hour == 14 && cut.omitted_hours == 1
        ));
    }

    #[test]
    fn fractional_60_fps_30_hps_positions_times_distinct_keys_and_next_pose() {
        let plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 11,
                fps: 60,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Gui,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![track(1, 0, &[(0, 10, 11)])],
            participants: vec![
                ParticipantBinding {
                    placement: PlacementKey(1),
                    label: "Moment Panel".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Moment,
                    time: ParticipantTime::Follow,
                },
                ParticipantBinding {
                    placement: PlacementKey(2),
                    label: "History Panel".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::History { trailing_hours: Some(24) },
                    time: ParticipantTime::Follow,
                },
                ParticipantBinding {
                    placement: PlacementKey(3),
                    label: "Map Surface".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Map,
                    time: ParticipantTime::Follow,
                },
            ],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        let frames: Vec<_> = plan
            .video_cursor(work(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(frames.len(), 3);

        let keys: HashSet<FrameKey> = frames.iter().map(|f| f.key).collect();
        assert_eq!(keys.len(), 3);
        assert_eq!(frames[0].scheduled.presentation_time, 0.0);
        assert!((frames[1].scheduled.presentation_time - (1.0 / 60.0)).abs() < 1e-12);
        assert!((frames[2].scheduled.presentation_time - (2.0 / 60.0)).abs() < 1e-12);
        assert_eq!(frames[0].virtual_time.dt_seconds, 0.0);
        assert!((frames[1].virtual_time.dt_seconds - (1.0 / 60.0)).abs() < 1e-12);
        assert!((frames[2].virtual_time.dt_seconds - (1.0 / 60.0)).abs() < 1e-12);

        let m0 = ready(frames[0].participant(PlacementKey(1)).unwrap());
        let m1 = ready(frames[1].participant(PlacementKey(1)).unwrap());
        let m2 = ready(frames[2].participant(PlacementKey(1)).unwrap());
        assert_eq!(m0.sample.position, 10.0);
        assert_eq!(m1.sample.position, 10.5);
        assert_eq!(m2.sample.position, 11.0);
        assert_eq!(m0.window, HourWindow { first: 10, last: 10 });
        assert_eq!(m1.window, HourWindow { first: 10, last: 10 });
        assert_eq!(m2.window, HourWindow { first: 11, last: 11 });
        assert_eq!(m0.next_pose_hour, None);
        assert_eq!(m1.next_pose_hour, Some(11));
        assert_eq!(m2.next_pose_hour, None);

        let h1 = ready(frames[1].participant(PlacementKey(2)).unwrap());
        assert_eq!(h1.window, HourWindow { first: 10, last: 10 });
        assert_eq!(h1.pose_fraction, 0.0);
        assert_eq!(h1.next_pose_hour, None);
        assert_eq!(h1.requested_fraction_bits, canonical_fraction_bits(0.5));

        let map1 = ready(frames[1].participant(PlacementKey(3)).unwrap());
        assert_eq!(map1.sample.position, 10.5);
        assert_eq!(map1.next_pose_hour, Some(11));

        let three_in_hour = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 11,
                fps: 30,
                hours_per_second: 10.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::ExplicitTracks(vec![TrackId(1)]),
            tracks: vec![track(1, 0, &[(0, 10, 11)])],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(1),
                label: "Moment Panel".into(),
                tracks: vec![TrackId(1)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Follow,
            }],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        let sub_frames: Vec<_> = three_in_hour
            .video_cursor(work(2))
            .unwrap()
            .take(3)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let frac_bits: HashSet<u64> = sub_frames.iter().map(|f| f.key.fraction_bits).collect();
        let sub_keys: HashSet<FrameKey> = sub_frames.iter().map(|f| f.key).collect();
        assert_eq!(frac_bits.len(), 3);
        assert_eq!(sub_keys.len(), 3);
    }

    #[test]
    fn shared_load_at_12_awards_later_run_and_resets_only_loaded_participant() {
        let plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 14,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![
                track(1, 0, &[(0, 10, 11), (1, 12, 14)]),
                track(2, 0, &[(0, 10, 14)]),
            ],
            participants: vec![
                ParticipantBinding {
                    placement: PlacementKey(1),
                    label: "Loaded Panel".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Moment,
                    time: ParticipantTime::Follow,
                },
                ParticipantBinding {
                    placement: PlacementKey(2),
                    label: "Continuous Panel".into(),
                    tracks: vec![TrackId(2)],
                    visible: true,
                    policy: ViewWindowPolicy::Moment,
                    time: ParticipantTime::Follow,
                },
            ],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        assert_eq!(plan.summary().schedule.total_frames, 5);
        assert_eq!(plan.summary().schedule.recorded_hours, 5);
        let frames: Vec<_> = plan
            .video_cursor(work(10))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(frames.len(), 5);
        let a_11 = ready(frames[1].participant(PlacementKey(1)).unwrap());
        let a_12 = ready(frames[2].participant(PlacementKey(1)).unwrap());
        let b_12 = ready(frames[2].participant(PlacementKey(2)).unwrap());
        assert_eq!(a_11.stretch_index, Some(0));
        assert_eq!(a_11.generation, 1);
        assert_eq!(a_12.source_hour, 12);
        assert_eq!(a_12.stretch_index, Some(1));
        assert!(a_12.motion.reset_continuity);
        assert_eq!(a_12.generation, 2);
        assert_eq!(b_12.source_hour, 12);
        assert!(!b_12.motion.reset_continuity);
        assert_eq!(b_12.generation, 1);
    }

    #[test]
    fn second_following_track_covering_13_gives_first_absence_and_reset_at_14() {
        let make_plan = |hps: f64| {
            FramePlan::build_video(VideoPlanRequest {
                schedule: ScheduleRequest {
                    from_hour: 10,
                    to_hour: 15,
                    fps: 30,
                    hours_per_second: hps,
                    skip_gaps: false,
                    cut_card_seconds: 0.0,
                },
                profile: ValidationProfile::Cli,
                reference_track: TrackId(1),
                coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
                tracks: vec![
                    track(1, 0, &[(0, 10, 12), (0, 14, 15)]),
                    track(2, 0, &[(0, 10, 15)]),
                ],
                participants: vec![
                    ParticipantBinding {
                        placement: PlacementKey(1),
                        label: "Panel Alpha".into(),
                        tracks: vec![TrackId(1)],
                        visible: true,
                        policy: ViewWindowPolicy::Moment,
                        time: ParticipantTime::Follow,
                    },
                    ParticipantBinding {
                        placement: PlacementKey(2),
                        label: "Panel Beta".into(),
                        tracks: vec![TrackId(2)],
                        visible: true,
                        policy: ViewWindowPolicy::Moment,
                        time: ParticipantTime::Follow,
                    },
                ],
                follow_pinned: false,
                reduced_motion: false,
            })
            .unwrap()
        };

        let frames: Vec<_> = make_plan(30.0)
            .video_cursor(work(11))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(frames.len(), 6);
        assert!(frames.iter().all(|f| matches!(f.scheduled.kind, FrameKind::Recorded { .. })));

        let a13 = absent(frames[3].participant(PlacementKey(1)).unwrap());
        assert_eq!(a13.source_hour, 13);
        assert_eq!(a13.absence, Absence::Gap { first: 13, last: 13 });
        let b13 = ready(frames[3].participant(PlacementKey(2)).unwrap());
        assert_eq!(b13.generation, 1);
        assert!(!b13.motion.reset_continuity);

        let a14 = ready(frames[4].participant(PlacementKey(1)).unwrap());
        let b14 = ready(frames[4].participant(PlacementKey(2)).unwrap());
        assert_eq!(a14.generation, 2);
        assert!(a14.motion.reset_continuity);
        assert_eq!(b14.generation, 1);
        assert!(!b14.motion.reset_continuity);

        let fast_frames: Vec<_> = make_plan(150.0)
            .video_cursor(work(12))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(fast_frames.len(), 2);
        let fast_a = ready(fast_frames[1].participant(PlacementKey(1)).unwrap());
        let fast_b = ready(fast_frames[1].participant(PlacementKey(2)).unwrap());
        assert_eq!(fast_a.generation, 2);
        assert!(fast_a.motion.reset_continuity);
        assert!(matches!(
            &fast_a.crossed_gap,
            Some(cut) if cut.from_hour == 12 && cut.to_hour == 14 && cut.omitted_hours == 1
        ));
        assert_eq!(fast_b.generation, 1);
        assert!(!fast_b.motion.reset_continuity);
        assert_eq!(fast_b.crossed_gap, None);
    }

    #[test]
    fn all_static_page_fallback_union_and_offset_translation_preserve_windows() {
        for offset_b in [0_i32, 100, -50] {
            let track_a = track(1, 0, &[(0, 10, 11), (0, 15, 16)]);
            let track_b = track(2, offset_b, &[(0, 12 + offset_b, 12 + offset_b), (0, 15 + offset_b, 16 + offset_b)]);
            let range = |key, first, last| ParticipantBinding {
                placement: PlacementKey(key),
                label: "Range cutoff".into(),
                tracks: vec![TrackId(2)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Range(RangeSpec::SourceWindow(HourWindow {
                    first: first + offset_b,
                    last: last + offset_b,
                })),
            };
            let plan = FramePlan::build_video(VideoPlanRequest {
                schedule: ScheduleRequest {
                    from_hour: 10,
                    to_hour: 16,
                    fps: 30,
                    hours_per_second: 30.0,
                    skip_gaps: false,
                    cut_card_seconds: 0.0,
                },
                profile: ValidationProfile::Cli,
                reference_track: TrackId(1),
                coverage: CoverageScope::Page {
                    fallback_tracks: vec![TrackId(1), TrackId(2)],
                },
                tracks: vec![track_a, track_b],
                participants: vec![
                    ParticipantBinding {
                        placement: PlacementKey(1),
                        label: "Pinned History".into(),
                        tracks: vec![TrackId(1)],
                        visible: true,
                        policy: ViewWindowPolicy::History { trailing_hours: Some(24) },
                        time: ParticipantTime::Pin {
                            windows: vec![(
                                TrackId(1),
                                PinSpec::SourceWindow(HourWindow { first: 10, last: 11 }),
                            )],
                        },
                    },
                    ParticipantBinding {
                        placement: PlacementKey(2),
                        label: "Fixed Range".into(),
                        tracks: vec![TrackId(2)],
                        visible: true,
                        policy: ViewWindowPolicy::History { trailing_hours: None },
                        time: ParticipantTime::Range(RangeSpec::AxisWindow(HourWindow {
                            first: 12,
                            last: 16,
                        })),
                    },
                    ParticipantBinding {
                        placement: PlacementKey(3),
                        label: "Whole Campaign".into(),
                        tracks: vec![TrackId(2)],
                        visible: true,
                        policy: ViewWindowPolicy::History { trailing_hours: None },
                        time: ParticipantTime::WholeCampaign { resolved: None },
                    },
                    ParticipantBinding {
                        placement: PlacementKey(4),
                        label: "Pinned Map".into(),
                        tracks: vec![TrackId(1)],
                        visible: true,
                        policy: ViewWindowPolicy::Map,
                        time: ParticipantTime::Pin {
                            windows: vec![(
                                TrackId(1),
                                PinSpec::SourceWindow(HourWindow { first: 10, last: 11 }),
                            )],
                        },
                    },
                    range(5, 15, 20),
                    range(6, 17, 20),
                    range(7, 9, 11),
                    range(8, 12, 14),
                ],
                follow_pinned: false,
                reduced_motion: false,
            })
            .unwrap();
            assert_eq!(plan.summary().schedule.total_frames, 7);
            let frames: Vec<_> = plan
                .video_cursor(work(20))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(frames.len(), 7);
            assert!(matches!(
                frames[3].scheduled.kind,
                FrameKind::GapCard { hour: 13, gap_first: 13, gap_last: 14, .. }
            ));
            assert!(matches!(
                frames[4].scheduled.kind,
                FrameKind::GapCard { hour: 14, gap_first: 13, gap_last: 14, .. }
            ));
            for &idx in &[0usize, 1, 2, 5, 6] {
                let pin = ready(frames[idx].participant(PlacementKey(1)).unwrap());
                assert_eq!(pin.window, HourWindow { first: 10, last: 11 });
                let range = ready(frames[idx].participant(PlacementKey(2)).unwrap());
                assert_eq!(
                    range.window,
                    HourWindow {
                        first: 12 + offset_b,
                        last: 16 + offset_b,
                    }
                );
                let whole = ready(frames[idx].participant(PlacementKey(3)).unwrap());
                assert_eq!(
                    whole.window,
                    HourWindow {
                        first: 12 + offset_b,
                        last: 16 + offset_b,
                    }
                );
                let map = ready(frames[idx].participant(PlacementKey(4)).unwrap());
                assert_eq!(map.window, HourWindow { first: 11, last: 11 });
                assert_eq!(map.source_hour, 11);
                let clipped = ready(frames[idx].participant(PlacementKey(5)).unwrap());
                assert_eq!(clipped.source_hour, 16 + offset_b);
                assert_eq!(clipped.window, HourWindow { first: 15 + offset_b, last: 16 + offset_b });
                for key in [6, 7] {
                    let outside = absent(frames[idx].participant(PlacementKey(key)).unwrap());
                    assert_eq!(outside.absence, Absence::Outside { first: 12 + offset_b, last: 16 + offset_b });
                }
                let gap = absent(frames[idx].participant(PlacementKey(8)).unwrap());
                assert_eq!(gap.absence, Absence::Gap { first: 13 + offset_b, last: 14 + offset_b });
            }
        }
    }

    #[test]
    fn follow_pinned_overrides_only_pin_and_single_widget_uses_bound_tracks() {
        let track_a = track(1, 0, &[(0, 10, 11), (0, 14, 15)]);
        let track_b = track(2, 10, &[(0, 20, 25)]);
        let overridden = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page {
                fallback_tracks: vec![TrackId(2)],
            },
            tracks: vec![track_a.clone(), track_b.clone()],
            participants: vec![
                ParticipantBinding {
                    placement: PlacementKey(1),
                    label: "Pinned Panel".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Moment,
                    time: ParticipantTime::Pin {
                        windows: vec![(TrackId(1), PinSpec::NativeSourceHour(10))],
                    },
                },
                ParticipantBinding {
                    placement: PlacementKey(2),
                    label: "Range Panel".into(),
                    tracks: vec![TrackId(2)],
                    visible: true,
                    policy: ViewWindowPolicy::History { trailing_hours: None },
                    time: ParticipantTime::Range(RangeSpec::SourceWindow(HourWindow {
                        first: 21,
                        last: 23,
                    })),
                },
            ],
            follow_pinned: true,
            reduced_motion: false,
        })
        .unwrap();
        assert_eq!(overridden.summary().coverage_tracks, vec![TrackId(1)]);
        let frames: Vec<_> = overridden
            .video_cursor(work(30))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(matches!(frames[2].scheduled.kind, FrameKind::GapCard { hour: 12, .. }));
        assert_eq!(
            frames[0].participant(PlacementKey(1)).unwrap().effective_mode,
            EffectiveTimeMode::Follow
        );
        assert_eq!(
            frames[0].participant(PlacementKey(2)).unwrap().effective_mode,
            EffectiveTimeMode::Range
        );
        assert_eq!(
            ready(frames[0].participant(PlacementKey(2)).unwrap()).window,
            HourWindow { first: 21, last: 23 }
        );

        let single_static = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::SingleWidget {
                placement: PlacementKey(2),
            },
            tracks: vec![track_a, track_b],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(2),
                label: "Single Static".into(),
                tracks: vec![TrackId(2)],
                visible: true,
                policy: ViewWindowPolicy::History { trailing_hours: None },
                time: ParticipantTime::Pin {
                    windows: vec![(
                        TrackId(2),
                        PinSpec::BranchOffsets(OffsetWindow {
                            first_offset: 0,
                            last_offset: 2,
                        }),
                    )],
                },
            }],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        assert_eq!(single_static.summary().coverage_tracks, vec![TrackId(2)]);
        let sframes: Vec<_> = single_static
            .video_cursor(work(31))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(sframes.len(), 6);
        assert_eq!(
            ready(sframes[0].participant(PlacementKey(2)).unwrap()).window,
            HourWindow { first: 20, last: 22 }
        );
    }

    #[test]
    fn preview_of_second_fractional_sample_replays_exact_sequential_descriptors() {
        let plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 12,
                fps: 60,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Gui,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![track(1, 0, &[(0, 10, 12)])],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(1),
                label: "Ranked Panel".into(),
                tracks: vec![TrackId(1)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Follow,
            }],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();
        let sequential: Vec<_> = plan
            .video_cursor(work(100))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(sequential.len(), 5);

        let mut preview_by_index = plan
            .preview_cursor(PreviewTarget::FrameIndex(1), work(200))
            .unwrap();
        assert_eq!(preview_by_index.target_frame_index(), 1);
        assert_eq!(preview_by_index.total_replay_frames(), 2);
        let replay_two: Vec<_> = preview_by_index.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(replay_two.len(), 2);
        assert!(sequential[0].same_render_inputs(&replay_two[0]));
        assert!(sequential[1].same_render_inputs(&replay_two[1]));
        assert_eq!(replay_two[1].key.job, 200);
        assert_ne!(replay_two[1].key, sequential[1].key);

        let replay_pos: Vec<_> = plan
            .preview_cursor(
                PreviewTarget::AxisPosition {
                    hour: 10,
                    fraction: 0.5,
                },
                work(201),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(replay_pos.len(), 2);
        assert!(sequential[0].same_render_inputs(&replay_pos[0]));
        assert!(sequential[1].same_render_inputs(&replay_pos[1]));

        let replay_three: Vec<_> = plan
            .preview_cursor(
                PreviewTarget::AxisPosition {
                    hour: 11,
                    fraction: 0.5,
                },
                work(202),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(replay_three.len(), 4);
        for idx in 0..4 {
            assert!(sequential[idx].same_render_inputs(&replay_three[idx]));
        }
    }

    #[test]
    fn single_fractional_still_has_zero_dt_and_exact_fraction_bits() {
        let build = |fraction: f64| {
            FramePlan::build_still(StillPlanRequest {
                hour: 10,
                fraction,
                hours_per_second: 24.0,
                reference_track: TrackId(1),
                coverage: CoverageScope::ExplicitTracks(vec![TrackId(1)]),
                tracks: vec![track(1, 0, &[(0, 10, 12)])],
                participants: vec![
                    ParticipantBinding {
                        placement: PlacementKey(1),
                        label: "Map Surface".into(),
                        tracks: vec![TrackId(1)],
                        visible: true,
                        policy: ViewWindowPolicy::Map,
                        time: ParticipantTime::Follow,
                    },
                    ParticipantBinding {
                        placement: PlacementKey(2),
                        label: "History Panel".into(),
                        tracks: vec![TrackId(1)],
                        visible: true,
                        policy: ViewWindowPolicy::History { trailing_hours: Some(12) },
                        time: ParticipantTime::Follow,
                    },
                ],
                follow_pinned: false,
                reduced_motion: false,
            })
            .unwrap()
        };

        let still_half = build(0.5);
        assert!(still_half.is_still());
        assert_eq!(still_half.summary().total_audio_frames, 0);
        assert!(still_half.video_cursor(work(1)).is_err());
        assert!(still_half.preview_cursor(PreviewTarget::FrameIndex(0), work(1)).is_err());

        let frames: Vec<_> = still_half
            .still_cursor(work(50))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(frames.len(), 1);
        let frame = &frames[0];
        assert!(frame.is_still);
        assert!(!frame.audio_active);
        assert_eq!(frame.scheduled.audio_frames, 0);
        assert_eq!(frame.virtual_time.elapsed_seconds, 0.0);
        assert_eq!(frame.virtual_time.dt_seconds, 0.0);
        assert_eq!(frame.key.kind, FrameKeyKind::Still);
        assert_eq!(frame.key.fraction_bits, 0.5_f64.to_bits());

        let map = ready(frame.participant(PlacementKey(1)).unwrap());
        assert_eq!(map.sample.position, 10.5);
        assert!(!map.sample.playing);
        assert!(map.motion.reset_continuity);
        assert_eq!(map.generation, 1);
        assert_eq!(map.next_pose_hour, Some(11));

        let hist = ready(frame.participant(PlacementKey(2)).unwrap());
        assert_eq!(hist.pose_fraction, 0.0);
        assert_eq!(hist.next_pose_hour, None);

        let key_zero = build(0.0)
            .still_cursor(work(50))
            .unwrap()
            .next_frame()
            .unwrap()
            .unwrap()
            .key;
        let key_quarter = build(0.25)
            .still_cursor(work(50))
            .unwrap()
            .next_frame()
            .unwrap()
            .unwrap()
            .key;
        let keys: HashSet<FrameKey> = [key_zero, key_quarter, frame.key].into_iter().collect();
        assert_eq!(keys.len(), 3);
    }

    #[test]
    fn cancellation_before_next_frame_stops_video_and_preview_cursors() {
        let plan = FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::ExplicitTracks(vec![TrackId(1)]),
            tracks: vec![track(1, 0, &[(0, 10, 15)])],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(1),
                label: "Panel One".into(),
                tracks: vec![TrackId(1)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Follow,
            }],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap();

        let mut cursor = plan.video_cursor(work(60)).unwrap();
        let cancel_flag = AtomicBool::new(false);
        assert!(cursor.next_if_active(&cancel_flag).unwrap().is_some());
        cancel_flag.store(true, Ordering::Release);
        assert!(cursor.next_if_active(&cancel_flag).unwrap().is_none());
        assert!(cursor.is_cancelled());
        assert!(cursor.next_frame().unwrap().is_none());
        assert_eq!(cursor.emitted_frames(), 1);

        let mut preview = plan
            .preview_cursor(PreviewTarget::FrameIndex(4), work(61))
            .unwrap();
        preview.cancel();
        assert!(preview.next_frame().unwrap().is_none());
        assert_eq!(preview.emitted_frames(), 0);
    }

    #[test]
    fn invalid_and_overflow_requests_are_refused_by_name() {
        let base_req = || VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 12,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps: false,
                cut_card_seconds: 0.0,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![track(1, 0, &[(0, 10, 12)])],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(1),
                label: "Panel One".into(),
                tracks: vec![TrackId(1)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Follow,
            }],
            follow_pinned: false,
            reduced_motion: false,
        };

        let mut inverted = base_req();
        inverted.schedule.from_hour = 15;
        inverted.schedule.to_hour = 10;
        assert!(matches!(FramePlan::build_video(inverted), Err(PlanError::InvalidRange { .. })));

        let mut cli_fps_low = base_req();
        cli_fps_low.schedule.fps = 0;
        assert!(matches!(FramePlan::build_video(cli_fps_low), Err(PlanError::InvalidFps { .. })));

        let mut cli_fps_high = base_req();
        cli_fps_high.schedule.fps = 241;
        assert!(matches!(FramePlan::build_video(cli_fps_high), Err(PlanError::InvalidFps { .. })));

        let mut gui_fps = base_req();
        gui_fps.profile = ValidationProfile::Gui;
        gui_fps.schedule.fps = 50;
        assert!(matches!(FramePlan::build_video(gui_fps.clone()), Err(PlanError::InvalidFps { .. })));
        gui_fps.schedule.fps = 15;
        assert!(FramePlan::build_video(gui_fps).is_ok(), "the dialog's loop rates plan too");

        let mut gui_cut_low = base_req();
        gui_cut_low.profile = ValidationProfile::Gui;
        gui_cut_low.schedule.skip_gaps = true;
        gui_cut_low.schedule.cut_card_seconds = 0.1;
        assert!(matches!(
            FramePlan::build_video(gui_cut_low),
            Err(PlanError::InvalidCutDuration { .. })
        ));

        let mut gui_cut_high = base_req();
        gui_cut_high.profile = ValidationProfile::Gui;
        gui_cut_high.schedule.skip_gaps = true;
        gui_cut_high.schedule.cut_card_seconds = 6.0;
        assert!(matches!(
            FramePlan::build_video(gui_cut_high),
            Err(PlanError::InvalidCutDuration { .. })
        ));

        let mut bad_speed = base_req();
        bad_speed.schedule.hours_per_second = f64::NAN;
        assert!(matches!(FramePlan::build_video(bad_speed), Err(PlanError::InvalidSpeed { .. })));

        let mut offset_overflow = base_req();
        offset_overflow.tracks[0].offset = i32::MAX;
        assert!(matches!(
            FramePlan::build_video(offset_overflow),
            Err(PlanError::OffsetOverflow { .. })
        ));

        let mut missing_pin = base_req();
        missing_pin.participants[0].time = ParticipantTime::Pin { windows: Vec::new() };
        assert!(matches!(
            FramePlan::build_video(missing_pin),
            Err(PlanError::MissingPinBinding {
                placement: PlacementKey(1),
                track: TrackId(1),
            })
        ));

        let mut zero_trailing = base_req();
        zero_trailing.participants[0].policy = ViewWindowPolicy::History {
            trailing_hours: Some(0),
        };
        assert!(matches!(
            FramePlan::build_video(zero_trailing),
            Err(PlanError::InvalidTrailingSpan { .. })
        ));

        let mut no_coverage = base_req();
        no_coverage.schedule.from_hour = 20;
        no_coverage.schedule.to_hour = 25;
        assert!(matches!(
            FramePlan::build_video(no_coverage),
            Err(PlanError::NoRecordedHours { .. })
        ));

        let valid = FramePlan::build_video(base_req()).unwrap();
        assert!(matches!(
            valid.preview_cursor(PreviewTarget::FrameIndex(99), work(1)),
            Err(PlanError::PreviewIndexOutOfRange { index: 99, total_frames: 3 })
        ));

        let bad_still = FramePlan::build_still(StillPlanRequest {
            hour: 10,
            fraction: 1.0,
            hours_per_second: 24.0,
            reference_track: TrackId(1),
            coverage: CoverageScope::ExplicitTracks(vec![TrackId(1)]),
            tracks: base_req().tracks,
            participants: base_req().participants,
            follow_pinned: false,
            reduced_motion: false,
        });
        assert!(matches!(bad_still, Err(PlanError::InvalidFraction { .. })));
    }

    #[test]
    fn scheduled_audio_frames_sum_to_44100_per_second_across_rates() {
        for fps in [1_u32, 24, 25, 29, 30, 48, 60, 120, 240] {
            let plan = FramePlan::build_video(VideoPlanRequest {
                schedule: ScheduleRequest {
                    from_hour: 10,
                    to_hour: 10 + (fps as i32) - 1,
                    fps,
                    hours_per_second: f64::from(fps),
                    skip_gaps: false,
                    cut_card_seconds: 0.0,
                },
                profile: ValidationProfile::Cli,
                reference_track: TrackId(1),
                coverage: CoverageScope::ExplicitTracks(vec![TrackId(1)]),
                tracks: vec![track(1, 0, &[(0, 10, 10 + (fps as i32) - 1)])],
                participants: vec![ParticipantBinding {
                    placement: PlacementKey(1),
                    label: "Map Surface".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Map,
                    time: ParticipantTime::Follow,
                }],
                follow_pinned: false,
                reduced_motion: false,
            })
            .unwrap();
            assert_eq!(plan.summary().schedule.total_frames, u64::from(fps));
            assert_eq!(plan.summary().total_audio_frames, 44_100);
            let frames: Vec<_> = plan
                .video_cursor(work(70))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(frames.len(), fps as usize);
            let total: usize = frames.iter().map(|f| f.scheduled.audio_frames).sum();
            assert_eq!(total, 44_100, "fps={fps}");
        }
    }

    fn reader_line(child_first: i32, loaded: i32) -> (Revision, Line) {
        use recording_format::{Evidence, FileWriter, Join as Joined, RunStart, StartReason};
        let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
        let join_hour = if loaded < child_first { loaded + 1 } else { child_first };
        let join = Joined { parent: RunId(0), hour: join_hour, evidence: Evidence::Process, carried: false };
        let runs = [
            (RunId(0), RunStart { first: 10, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }),
            (RunId(1), RunStart { first: child_first, reason: StartReason::Load, join: Some(join), candidates: Vec::new(), branch: None, loaded: Some(loaded) }),
        ];
        for (run, start) in runs {
            let first = start.first;
            {
                let _started = writer.begin_run(run, start).expect("a run begins");
            }
            for hour in first..=15 {
                writer.end_hour(run, hour).expect("an hour ends");
            }
            writer.finish_run(run).expect("the run finishes");
        }
        let reader = recording::Reader::open(std::sync::Arc::new(writer.into_sink()), recording::Limits::ASSIGNED)
            .expect("the reader opens the file");
        let line = reader.line(1, &recording::Choices::default()).expect("the child's branch resolves");
        (reader.revision(), line)
    }

    fn follow_plan(line: &Line, revision: Revision, skip_gaps: bool, cut_card_seconds: f64) -> Vec<PlannedFrame> {
        FramePlan::build_video(VideoPlanRequest {
            schedule: ScheduleRequest {
                from_hour: 10,
                to_hour: 15,
                fps: 30,
                hours_per_second: 30.0,
                skip_gaps,
                cut_card_seconds,
            },
            profile: ValidationProfile::Cli,
            reference_track: TrackId(1),
            coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
            tracks: vec![SourceTrack { id: TrackId(1), revision, line: line.clone(), label: "Loaded".into(), offset: 0 }],
            participants: vec![ParticipantBinding {
                placement: PlacementKey(1),
                label: "Panel One".into(),
                tracks: vec![TrackId(1)],
                visible: true,
                policy: ViewWindowPolicy::Moment,
                time: ParticipantTime::Follow,
            }],
            follow_pinned: false,
            reduced_motion: false,
        })
        .unwrap()
        .video_cursor(work(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    }

    #[test]
    fn the_parent_keeps_the_loaded_hour_and_the_hours_to_the_child_s_first_sample_are_a_gap() {
        let (revision, line) = reader_line(14, 12);
        let held: Vec<(u32, i32, i32)> = line.stretches.iter().map(|s| (s.run.0, s.first, s.last)).collect();
        assert_eq!(held, vec![(0, 10, 12), (1, 14, 15)]);

        let linear = follow_plan(&line, revision, false, 0.0);
        assert_eq!(linear.len(), 6);
        let at_12 = linear[2].participant(PlacementKey(1)).unwrap();
        assert_eq!((at_12.line, at_12.revision), (line.id, revision));
        assert_eq!((ready(at_12).source_hour, ready(at_12).stretch_index, ready(at_12).generation), (12, Some(0), 1));
        assert_eq!(
            linear[3].scheduled.kind,
            FrameKind::GapCard { hour: 13, gap_first: 13, gap_last: 13, kind: GapKind::Recording, crossed_gap: None }
        );
        assert_eq!(linear[3].key, FrameKey::new(work(3), 3, FrameKeyKind::GapCard, Some(13), 0.0));
        let at_14 = ready(linear[4].participant(PlacementKey(1)).unwrap());
        assert_eq!((at_14.source_hour, at_14.stretch_index, at_14.generation), (14, Some(1), 2));
        assert!(at_14.motion.reset_continuity);

        let skip = follow_plan(&line, revision, true, 0.25);
        assert_eq!(skip.len(), 13);
        let cut = CutNotice { from_hour: 12, to_hour: 14, omitted_hours: 1, kind: GapKind::Recording };
        assert!(skip[3..11].iter().all(|f| f.scheduled.kind == FrameKind::SkipCutCard(cut)));
        assert_eq!(skip[3].key, FrameKey::new(work(3), 3, FrameKeyKind::SkipCutCard, Some(13), 0.0));
        let after = ready(skip[11].participant(PlacementKey(1)).unwrap());
        assert_eq!((after.source_hour, after.generation), (14, 2));
        assert!(after.motion.reset_continuity);
    }

    #[test]
    fn a_child_whose_first_sample_is_the_loaded_hour_owns_that_hour() {
        let (revision, line) = reader_line(12, 12);
        let held: Vec<(u32, i32, i32)> = line.stretches.iter().map(|s| (s.run.0, s.first, s.last)).collect();
        assert_eq!(held, vec![(0, 10, 11), (1, 12, 15)]);
        let frames = follow_plan(&line, revision, false, 0.0);
        assert_eq!(frames.len(), 6);
        assert!(frames.iter().all(|f| matches!(f.scheduled.kind, FrameKind::Recorded { .. })));
        let at_11 = ready(frames[1].participant(PlacementKey(1)).unwrap());
        let at_12 = ready(frames[2].participant(PlacementKey(1)).unwrap());
        assert_eq!((at_11.stretch_index, at_11.generation), (Some(0), 1));
        assert_eq!((at_12.stretch_index, at_12.generation), (Some(1), 2));
        assert!(at_12.motion.reset_continuity);
        assert!(matches!(frames[2].scheduled.kind, FrameKind::Recorded { hour: 12, reset_continuity: true, .. }));
    }

    #[test]
    fn two_runs_of_one_plan_are_equal_and_each_frame_has_one_key() {
        let (revision, line) = reader_line(14, 12);
        let first = follow_plan(&line, revision, false, 0.0);
        let second = follow_plan(&line, revision, false, 0.0);
        assert_eq!(first, second);
        assert_eq!(first[1].key, FrameKey::new(work(3), 1, FrameKeyKind::Recorded, Some(11), 0.0));
        let keys: HashSet<FrameKey> = first.iter().map(|f| f.key).collect();
        assert_eq!(keys.len(), first.len());
        let later = FrameKey::new(Work { job: 3, generation: 2 }, 1, FrameKeyKind::Recorded, Some(11), 0.0);
        assert_ne!(first[1].key, later);
        assert_eq!(later.work(), Work { job: 3, generation: 2 });
    }

    #[test]
    fn preview_frame_matches_preview_cursor_for_recorded_hours_gaps_and_skip_cuts() {
        let (revision, line) = reader_line(14, 12);
        for skip_gaps in [false, true] {
            let cut = if skip_gaps { 0.25 } else { 0.0 };
            let plan = FramePlan::build_video(VideoPlanRequest {
                schedule: ScheduleRequest {
                    from_hour: 10,
                    to_hour: 15,
                    fps: 30,
                    hours_per_second: 30.0,
                    skip_gaps,
                    cut_card_seconds: cut,
                },
                profile: ValidationProfile::Cli,
                reference_track: TrackId(1),
                coverage: CoverageScope::Page { fallback_tracks: Vec::new() },
                tracks: vec![SourceTrack { id: TrackId(1), revision, line: line.clone(), label: "Loaded".into(), offset: 0 }],
                participants: vec![ParticipantBinding {
                    placement: PlacementKey(1),
                    label: "Panel One".into(),
                    tracks: vec![TrackId(1)],
                    visible: true,
                    policy: ViewWindowPolicy::Moment,
                    time: ParticipantTime::Follow,
                }],
                follow_pinned: false,
                reduced_motion: false,
            })
            .unwrap();
            for hour in [10, 11, 12, 13, 14, 15] {
                let target = PreviewTarget::AxisHour(hour);
                let expected = plan.preview_cursor(target, work(7)).unwrap().collect::<Result<Vec<_>, _>>().unwrap().pop().unwrap();
                let actual = plan.preview_frame(target, work(7)).unwrap();
                assert_eq!(actual.key, expected.key, "key mismatch at hour {hour} (skip_gaps={skip_gaps})");
                assert_eq!(actual.scheduled, expected.scheduled, "scheduled mismatch at hour {hour} (skip_gaps={skip_gaps})");
                assert_eq!(actual.virtual_time, expected.virtual_time, "virtual_time mismatch at hour {hour} (skip_gaps={skip_gaps})");
                assert_eq!(actual.participants.len(), expected.participants.len());
                for (a, e) in actual.participants.iter().zip(&expected.participants) {
                    assert_eq!((a.placement, a.track, a.revision, a.line, a.policy, a.effective_mode), (e.placement, e.track, e.revision, e.line, e.policy, e.effective_mode));
                    match (&a.state, &e.state) {
                        (ParticipantState::Ready(a), ParticipantState::Ready(e)) => {
                            assert_eq!(
                                (a.source_hour, a.requested_fraction_bits, a.pose_fraction.to_bits(), a.window, a.next_pose_hour, a.stretch_index),
                                (e.source_hour, e.requested_fraction_bits, e.pose_fraction.to_bits(), e.window, e.next_pose_hour, e.stretch_index),
                                "participant sample mismatch at hour {hour} (skip_gaps={skip_gaps})",
                            );
                        }
                        (ParticipantState::Absent(a), ParticipantState::Absent(e)) => assert_eq!(a, e),
                        other => panic!("participant state mismatch at hour {hour} (skip_gaps={skip_gaps}): {other:?}"),
                    }
                }
            }
        }
    }
}
