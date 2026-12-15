use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::Shot;

pub const EXPORT_MEMORY_BUDGET_BYTES: u64 = 1_000_000_000;
pub const EXPORT_HEADROOM_BYTES: u64 = 64_000_000;
pub const UHD_4K_SIZE: [u32; 2] = [3840, 2160];
pub const MEDIA_FOUNDATION_4K_BYTES: u64 = 509_000_000;
pub const FFMPEG_4K_BYTES: u64 = 881_500_000;
pub const SCENE_RENDERER_4K_BYTES: u64 = 34_825_248;
pub const RGBA8_4K_TIGHT_BYTES: u64 = 33_177_600;
pub const NV12_4K_TIGHT_BYTES: u64 = 12_441_600;
pub const VIDEO_4K_BASE_GPU_BYTES: u64 = 58_060_800;
pub const STILL_4K_BASE_GPU_BYTES: u64 = 66_355_200;

pub use video_export::{FrameKey, FrameKeyKind, Work};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CaptureToken(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadbackState {
    Idle,
    InFlight { token: CaptureToken, frame: FrameKey },
    Cancelling { token: CaptureToken, frame: FrameKey },
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollMode {
    NonBlocking,
    Finite(Duration),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    EmptyDimensions { width: u32, height: u32 },
    DimensionBeyondDevice { width: u32, height: u32, max: u32 },
    OddNv12Dimensions { width: u32, height: u32 },
    BufferBeyondDevice { required: u64, limit: u64 },
    StagingTooSmall { required: u64, capacity: u64 },
    EmptyBuffer,
    Overflow(&'static str),
    UnsupportedTextureFormat(wgpu::TextureFormat),
    MissingCopySrc,
    InvalidLayout(String),
    SlotBusy(ReadbackState),
    SlotRetired,
    DeviceLost(String),
    Poll(String),
    Map(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDimensions { width, height } => write!(f, "target dimensions {width}x{height} must be non-zero"),
            Self::DimensionBeyondDevice { width, height, max } => write!(f, "target dimensions {width}x{height} exceed the graphics device limit of {max}"),
            Self::OddNv12Dimensions { width, height } => write!(f, "NV12 dimensions {width}x{height} must be even"),
            Self::BufferBeyondDevice { required, limit } => write!(f, "staging buffer of {required} bytes exceeds the graphics device limit of {limit} bytes"),
            Self::StagingTooSmall { required, capacity } => write!(f, "readback requires {required} bytes but staging slot holds {capacity} bytes"),
            Self::EmptyBuffer => write!(f, "staging buffer capacity must be non-zero"),
            Self::Overflow(what) => write!(f, "arithmetic overflow while computing {what}"),
            Self::UnsupportedTextureFormat(format) => write!(f, "unsupported capture texture format {format:?}"),
            Self::MissingCopySrc => write!(f, "capture texture was created without COPY_SRC usage"),
            Self::InvalidLayout(why) => write!(f, "invalid draw layout: {why}"),
            Self::SlotBusy(state) => write!(f, "readback slot is not idle ({state:?})"),
            Self::SlotRetired => write!(f, "readback slot has been retired"),
            Self::DeviceLost(why) => write!(f, "graphics device lost during readback: {why}"),
            Self::Poll(why) => write!(f, "graphics device poll failed: {why}"),
            Self::Map(why) => write!(f, "staging buffer mapping failed: {why}"),
        }
    }
}

impl std::error::Error for CaptureError {}

pub fn is_supported_capture_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm
            | wgpu::TextureFormat::Rgba8UnormSrgb
            | wgpu::TextureFormat::Bgra8Unorm
            | wgpu::TextureFormat::Bgra8UnormSrgb
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba8Layout {
    pub width: u32,
    pub height: u32,
    pub tight_row_bytes: u32,
    pub bytes_per_row: u32,
    pub tight_bytes: u64,
    pub padded_bytes: u64,
}

impl Rgba8Layout {
    pub fn checked(size: [u32; 2]) -> Result<Self, CaptureError> {
        let [width, height] = size;
        if width == 0 || height == 0 {
            return Err(CaptureError::EmptyDimensions { width, height });
        }
        let tight_row_bytes = width.checked_mul(4).ok_or(CaptureError::Overflow("RGBA8 row bytes"))?;
        let bytes_per_row = tight_row_bytes
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or(CaptureError::Overflow("RGBA8 aligned row stride"))?;
        let tight_bytes = u64::from(tight_row_bytes)
            .checked_mul(u64::from(height))
            .ok_or(CaptureError::Overflow("RGBA8 tight byte size"))?;
        let padded_bytes = u64::from(bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(CaptureError::Overflow("RGBA8 padded byte size"))?;
        Ok(Self { width, height, tight_row_bytes, bytes_per_row, tight_bytes, padded_bytes })
    }

    pub fn checked_for_device(device: &wgpu::Device, size: [u32; 2]) -> Result<Self, CaptureError> {
        let layout = Self::checked(size)?;
        let limits = device.limits();
        let max = limits.max_texture_dimension_2d;
        if layout.width > max || layout.height > max {
            return Err(CaptureError::DimensionBeyondDevice { width: layout.width, height: layout.height, max });
        }
        if layout.padded_bytes > limits.max_buffer_size {
            return Err(CaptureError::BufferBeyondDevice { required: layout.padded_bytes, limit: limits.max_buffer_size });
        }
        Ok(layout)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nv12Layout {
    pub width: u32,
    pub height: u32,
    pub tight_row_bytes: u32,
    pub bytes_per_row: u32,
    pub y_plane_bytes: u64,
    pub uv_plane_offset: u64,
    pub uv_plane_bytes: u64,
    pub tight_bytes: u64,
    pub padded_bytes: u64,
}

impl Nv12Layout {
    pub fn checked(size: [u32; 2]) -> Result<Self, CaptureError> {
        let [width, height] = size;
        if width == 0 || height == 0 {
            return Err(CaptureError::EmptyDimensions { width, height });
        }
        if width % 2 != 0 || height % 2 != 0 {
            return Err(CaptureError::OddNv12Dimensions { width, height });
        }
        let tight_row_bytes = width;
        let bytes_per_row = width
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or(CaptureError::Overflow("NV12 aligned row stride"))?;
        let half_height = height / 2;
        let tight_y = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(CaptureError::Overflow("NV12 tight Y plane"))?;
        let tight_uv = u64::from(width)
            .checked_mul(u64::from(half_height))
            .ok_or(CaptureError::Overflow("NV12 tight UV plane"))?;
        let tight_bytes = tight_y.checked_add(tight_uv).ok_or(CaptureError::Overflow("NV12 tight total"))?;
        let y_plane_bytes = u64::from(bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(CaptureError::Overflow("NV12 padded Y plane"))?;
        let uv_plane_bytes = u64::from(bytes_per_row)
            .checked_mul(u64::from(half_height))
            .ok_or(CaptureError::Overflow("NV12 padded UV plane"))?;
        let padded_bytes = y_plane_bytes
            .checked_add(uv_plane_bytes)
            .ok_or(CaptureError::Overflow("NV12 padded total"))?;
        Ok(Self {
            width,
            height,
            tight_row_bytes,
            bytes_per_row,
            y_plane_bytes,
            uv_plane_offset: y_plane_bytes,
            uv_plane_bytes,
            tight_bytes,
            padded_bytes,
        })
    }

    pub fn checked_for_device(device: &wgpu::Device, size: [u32; 2]) -> Result<Self, CaptureError> {
        let layout = Self::checked(size)?;
        let limits = device.limits();
        let max = limits.max_texture_dimension_2d;
        if layout.width > max || layout.height > max {
            return Err(CaptureError::DimensionBeyondDevice { width: layout.width, height: layout.height, max });
        }
        if layout.padded_bytes > limits.max_buffer_size {
            return Err(CaptureError::BufferBeyondDevice { required: layout.padded_bytes, limit: limits.max_buffer_size });
        }
        Ok(layout)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportOutputKind {
    StillRgba8,
    VideoNv12,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportBaseBytes {
    pub target_gpu_bytes: u64,
    pub conversion_gpu_bytes: u64,
    pub readback_gpu_bytes: u64,
    pub total_gpu_bytes: u64,
    pub host_shot_bytes: u64,
}

pub fn estimate_export_base_bytes(size: [u32; 2], kind: ExportOutputKind) -> Result<ExportBaseBytes, CaptureError> {
    let rgba = Rgba8Layout::checked(size)?;
    match kind {
        ExportOutputKind::StillRgba8 => {
            let total_gpu_bytes = rgba
                .tight_bytes
                .checked_add(rgba.padded_bytes)
                .ok_or(CaptureError::Overflow("still base GPU bytes"))?;
            Ok(ExportBaseBytes {
                target_gpu_bytes: rgba.tight_bytes,
                conversion_gpu_bytes: 0,
                readback_gpu_bytes: rgba.padded_bytes,
                total_gpu_bytes,
                host_shot_bytes: rgba.tight_bytes,
            })
        }
        ExportOutputKind::VideoNv12 => {
            let nv12 = Nv12Layout::checked(size)?;
            let total_gpu_bytes = rgba
                .tight_bytes
                .checked_add(nv12.padded_bytes)
                .and_then(|sum| sum.checked_add(nv12.padded_bytes))
                .ok_or(CaptureError::Overflow("video base GPU bytes"))?;
            Ok(ExportBaseBytes {
                target_gpu_bytes: rgba.tight_bytes,
                conversion_gpu_bytes: nv12.padded_bytes,
                readback_gpu_bytes: nv12.padded_bytes,
                total_gpu_bytes,
                host_shot_bytes: nv12.padded_bytes,
            })
        }
    }
}

pub struct RenderTarget {
    texture: wgpu::Texture,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    gpu_bytes: u64,
}

impl RenderTarget {
    pub fn new(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat, extra_usage: wgpu::TextureUsages) -> Result<Self, CaptureError> {
        if !is_supported_capture_format(format) {
            return Err(CaptureError::UnsupportedTextureFormat(format));
        }
        let layout = Rgba8Layout::checked_for_device(device, size)?;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING
            | extra_usage;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("battleplan export target"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        Ok(Self { texture, size, format, usage, gpu_bytes: layout.tight_bytes })
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub fn create_view(&self) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn usage(&self) -> wgpu::TextureUsages {
        self.usage
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.gpu_bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadbackLayout {
    Rgba8 { layout: Rgba8Layout, format: wgpu::TextureFormat },
    Nv12 { layout: Nv12Layout },
    Raw { byte_len: u64 },
}

impl ReadbackLayout {
    pub fn mapped_bytes(self) -> u64 {
        match self {
            Self::Rgba8 { layout, .. } => layout.padded_bytes,
            Self::Nv12 { layout } => layout.padded_bytes,
            Self::Raw { byte_len } => byte_len,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedReadback {
    pub layout: ReadbackLayout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedShot {
    pub token: CaptureToken,
    pub frame: FrameKey,
    pub shot: Shot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapturedBuffer {
    pub token: CaptureToken,
    pub frame: FrameKey,
    pub layout: ReadbackLayout,
    pub bytes_len: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadbackPoll<T> {
    Idle,
    Pending { token: CaptureToken, frame: FrameKey },
    Cancelling { token: CaptureToken, frame: FrameKey },
    Ready(T),
    Cancelled { token: CaptureToken, frame: FrameKey },
    Retired,
}

#[derive(Debug)]
struct Completion {
    token: CaptureToken,
    result: Result<(), String>,
}

#[derive(Default)]
struct CompletionInbox {
    arrived: VecDeque<Completion>,
}

struct HoldGate {
    holding: bool,
    held: VecDeque<(Completion, Arc<dyn Fn() + Send + Sync>)>,
    inbox: Arc<Mutex<CompletionInbox>>,
}

pub struct CompletionHold {
    gate: Arc<Mutex<HoldGate>>,
}

impl CompletionHold {
    pub fn held_count(&self) -> usize {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner).held.len()
    }

    pub fn release_one(&self) -> bool {
        let popped = {
            let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
            gate.held.pop_front().map(|(completion, wake)| (Arc::clone(&gate.inbox), completion, wake))
        };
        if let Some((inbox, completion, wake)) = popped {
            inbox.lock().unwrap_or_else(PoisonError::into_inner).arrived.push_back(completion);
            wake();
            true
        } else {
            false
        }
    }

    pub fn release_all(&self) -> usize {
        let (inbox, drained) = {
            let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
            gate.holding = false;
            (Arc::clone(&gate.inbox), gate.held.drain(..).collect::<Vec<_>>())
        };
        let count = drained.len();
        for (completion, wake) in drained {
            inbox.lock().unwrap_or_else(PoisonError::into_inner).arrived.push_back(completion);
            wake();
        }
        count
    }
}

impl Drop for CompletionHold {
    fn drop(&mut self) {
        let _ = self.release_all();
    }
}

enum SlotPhase {
    Idle,
    InFlight { token: CaptureToken, frame: FrameKey, submission: Option<wgpu::SubmissionIndex>, layout: ReadbackLayout },
    Cancelling { token: CaptureToken, frame: FrameKey, submission: Option<wgpu::SubmissionIndex> },
    Retired,
}

pub struct ReadbackSlot {
    buffer: Option<wgpu::Buffer>,
    byte_capacity: u64,
    charged_bytes: u64,
    next_token: u64,
    phase: SlotPhase,
    inbox: Arc<Mutex<CompletionInbox>>,
    hold: Option<Arc<Mutex<HoldGate>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    accepted_count: u64,
    cancelled_count: u64,
    late_callbacks_discarded: u64,
}

impl ReadbackSlot {
    pub fn new(device: &wgpu::Device, byte_capacity: u64, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, CaptureError> {
        if byte_capacity == 0 {
            return Err(CaptureError::EmptyBuffer);
        }
        let limit = device.limits().max_buffer_size;
        if byte_capacity > limit {
            return Err(CaptureError::BufferBeyondDevice { required: byte_capacity, limit });
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("battleplan export readback"),
            size: byte_capacity,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Self {
            buffer: Some(buffer),
            byte_capacity,
            charged_bytes: byte_capacity,
            next_token: 0,
            phase: SlotPhase::Idle,
            inbox: Arc::new(Mutex::new(CompletionInbox::default())),
            hold: None,
            wake,
            accepted_count: 0,
            cancelled_count: 0,
            late_callbacks_discarded: 0,
        })
    }

    pub fn for_rgba8(device: &wgpu::Device, size: [u32; 2], wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, CaptureError> {
        let layout = Rgba8Layout::checked_for_device(device, size)?;
        Self::new(device, layout.padded_bytes, wake)
    }

    pub fn for_nv12(device: &wgpu::Device, size: [u32; 2], wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, CaptureError> {
        let layout = Nv12Layout::checked_for_device(device, size)?;
        Self::new(device, layout.padded_bytes, wake)
    }

    pub fn state(&self) -> ReadbackState {
        match self.phase {
            SlotPhase::Idle => ReadbackState::Idle,
            SlotPhase::InFlight { token, frame, .. } => ReadbackState::InFlight { token, frame },
            SlotPhase::Cancelling { token, frame, .. } => ReadbackState::Cancelling { token, frame },
            SlotPhase::Retired => ReadbackState::Retired,
        }
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.byte_capacity
    }

    pub fn charged_bytes(&self) -> u64 {
        self.charged_bytes
    }

    pub fn accepted_count(&self) -> u64 {
        self.accepted_count
    }

    pub fn cancelled_count(&self) -> u64 {
        self.cancelled_count
    }

    pub fn late_callbacks_discarded(&self) -> u64 {
        self.late_callbacks_discarded
    }

    pub fn hold_completions(&mut self) -> CompletionHold {
        let gate = Arc::new(Mutex::new(HoldGate {
            holding: true,
            held: VecDeque::new(),
            inbox: Arc::clone(&self.inbox),
        }));
        self.hold = Some(Arc::clone(&gate));
        CompletionHold { gate }
    }

    fn ensure_idle(&self) -> Result<&wgpu::Buffer, CaptureError> {
        match self.state() {
            ReadbackState::Idle => self.buffer.as_ref().ok_or(CaptureError::SlotRetired),
            ReadbackState::Retired => Err(CaptureError::SlotRetired),
            busy => Err(CaptureError::SlotBusy(busy)),
        }
    }

    pub fn encode_texture_copy(&mut self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> Result<PreparedReadback, CaptureError> {
        let buffer = self.ensure_idle()?;
        if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return Err(CaptureError::MissingCopySrc);
        }
        let format = texture.format();
        if !is_supported_capture_format(format) {
            return Err(CaptureError::UnsupportedTextureFormat(format));
        }
        let layout = Rgba8Layout::checked([texture.width(), texture.height()])?;
        if layout.padded_bytes > self.byte_capacity {
            return Err(CaptureError::StagingTooSmall { required: layout.padded_bytes, capacity: self.byte_capacity });
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(layout.bytes_per_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d { width: layout.width, height: layout.height, depth_or_array_layers: 1 },
        );
        Ok(PreparedReadback { layout: ReadbackLayout::Rgba8 { layout, format } })
    }

    pub fn encode_buffer_copy(&mut self, encoder: &mut wgpu::CommandEncoder, source: &wgpu::Buffer, src_offset: u64, layout: ReadbackLayout) -> Result<PreparedReadback, CaptureError> {
        let buffer = self.ensure_idle()?;
        let byte_len = layout.mapped_bytes();
        if byte_len == 0 {
            return Err(CaptureError::EmptyBuffer);
        }
        if byte_len > self.byte_capacity {
            return Err(CaptureError::StagingTooSmall { required: byte_len, capacity: self.byte_capacity });
        }
        let end = src_offset.checked_add(byte_len).ok_or(CaptureError::Overflow("buffer copy end offset"))?;
        if end > source.size() {
            return Err(CaptureError::StagingTooSmall { required: end, capacity: source.size() });
        }
        encoder.copy_buffer_to_buffer(source, src_offset, buffer, 0, byte_len);
        Ok(PreparedReadback { layout })
    }

    pub fn begin_map_after_submit(&mut self, prepared: PreparedReadback, submission: Option<wgpu::SubmissionIndex>, frame: FrameKey) -> Result<CaptureToken, CaptureError> {
        let mapped_bytes = prepared.layout.mapped_bytes();
        if mapped_bytes > self.byte_capacity {
            return Err(CaptureError::StagingTooSmall { required: mapped_bytes, capacity: self.byte_capacity });
        }
        let buffer = self.ensure_idle()?.clone();
        self.next_token = self.next_token.saturating_add(1);
        let token = CaptureToken(self.next_token);
        let inbox = Arc::clone(&self.inbox);
        let hold = self.hold.clone();
        let wake = Arc::clone(&self.wake);
        buffer.slice(..mapped_bytes).map_async(wgpu::MapMode::Read, move |result| {
            let completion = Completion { token, result: result.map_err(|error| error.to_string()) };
            if let Some(gate) = &hold {
                let mut guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
                if guard.holding {
                    guard.held.push_back((completion, wake));
                    return;
                }
            }
            inbox.lock().unwrap_or_else(PoisonError::into_inner).arrived.push_back(completion);
            wake();
        });
        self.phase = SlotPhase::InFlight { token, frame, submission, layout: prepared.layout };
        Ok(token)
    }

    pub fn submit_texture_readback(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, frame: FrameKey) -> Result<CaptureToken, CaptureError> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan export readback copy") });
        let prepared = self.encode_texture_copy(&mut encoder, texture)?;
        let submission = queue.submit([encoder.finish()]);
        self.begin_map_after_submit(prepared, Some(submission), frame)
    }

    pub fn submit_buffer_readback(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, source: &wgpu::Buffer, src_offset: u64, layout: ReadbackLayout, frame: FrameKey) -> Result<CaptureToken, CaptureError> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan export buffer copy") });
        let prepared = self.encode_buffer_copy(&mut encoder, source, src_offset, layout)?;
        let submission = queue.submit([encoder.finish()]);
        self.begin_map_after_submit(prepared, Some(submission), frame)
    }

    pub fn cancel(&mut self) -> Option<CaptureToken> {
        match std::mem::replace(&mut self.phase, SlotPhase::Idle) {
            SlotPhase::InFlight { token, frame, submission, .. } => {
                self.phase = SlotPhase::Cancelling { token, frame, submission };
                Some(token)
            }
            SlotPhase::Cancelling { token, frame, submission } => {
                self.phase = SlotPhase::Cancelling { token, frame, submission };
                Some(token)
            }
            SlotPhase::Idle => {
                self.retire_buffer_now();
                None
            }
            SlotPhase::Retired => {
                self.phase = SlotPhase::Retired;
                None
            }
        }
    }

    pub fn retire(&mut self) -> bool {
        match self.phase {
            SlotPhase::Idle => {
                self.retire_buffer_now();
                true
            }
            SlotPhase::InFlight { .. } => {
                let _ = self.cancel();
                false
            }
            SlotPhase::Cancelling { .. } => false,
            SlotPhase::Retired => true,
        }
    }

    pub fn on_device_lost(&mut self, _why: impl Into<String>) -> Option<(CaptureToken, FrameKey)> {
        let active = match self.phase {
            SlotPhase::InFlight { token, frame, .. } | SlotPhase::Cancelling { token, frame, .. } => Some((token, frame)),
            SlotPhase::Idle | SlotPhase::Retired => None,
        };
        if active.is_some() {
            self.cancelled_count = self.cancelled_count.saturating_add(1);
        }
        self.retire_buffer_now();
        active
    }

    fn retire_buffer_now(&mut self) {
        if let Some(buffer) = self.buffer.take() {
            buffer.destroy();
        }
        self.charged_bytes = 0;
        self.phase = SlotPhase::Retired;
        let drained = self.inbox.lock().unwrap_or_else(PoisonError::into_inner).arrived.drain(..).count() as u64;
        self.late_callbacks_discarded = self.late_callbacks_discarded.saturating_add(drained);
    }

    fn take_completion(&mut self, expected: CaptureToken) -> Option<Completion> {
        let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(completion) = inbox.arrived.pop_front() {
            if completion.token == expected {
                return Some(completion);
            }
            self.late_callbacks_discarded = self.late_callbacks_discarded.saturating_add(1);
        }
        None
    }

    fn poll_device(device: &wgpu::Device, mode: PollMode, submission: Option<wgpu::SubmissionIndex>) -> Result<(), CaptureError> {
        let poll_type = match mode {
            PollMode::NonBlocking => wgpu::PollType::Poll,
            PollMode::Finite(timeout) => wgpu::PollType::Wait { submission_index: submission, timeout: Some(timeout) },
        };
        match device.poll(poll_type) {
            Ok(_) | Err(wgpu::PollError::Timeout) => Ok(()),
            Err(error) => Err(CaptureError::Poll(error.to_string())),
        }
    }

    pub fn poll_with<T>(
        &mut self,
        device: &wgpu::Device,
        mode: PollMode,
        consume: impl FnOnce(CaptureToken, FrameKey, ReadbackLayout, &[u8]) -> Result<T, CaptureError>,
    ) -> Result<ReadbackPoll<T>, CaptureError> {
        match &self.phase {
            SlotPhase::Idle => return Ok(ReadbackPoll::Idle),
            SlotPhase::Retired => {
                let drained = self.inbox.lock().unwrap_or_else(PoisonError::into_inner).arrived.drain(..).count() as u64;
                self.late_callbacks_discarded = self.late_callbacks_discarded.saturating_add(drained);
                return Ok(ReadbackPoll::Retired);
            }
            SlotPhase::InFlight { submission, .. } | SlotPhase::Cancelling { submission, .. } => {
                let sub = submission.clone();
                if let Err(error) = Self::poll_device(device, mode, sub) {
                    if let SlotPhase::Cancelling { token, frame, .. } = self.phase {
                        self.cancelled_count = self.cancelled_count.saturating_add(1);
                        self.retire_buffer_now();
                        return Ok(ReadbackPoll::Cancelled { token, frame });
                    }
                    self.retire_buffer_now();
                    return Err(error);
                }
            }
        }

        match self.phase {
            SlotPhase::InFlight { token, frame, layout, .. } => {
                let Some(completion) = self.take_completion(token) else {
                    return Ok(ReadbackPoll::Pending { token, frame });
                };
                if let Err(why) = completion.result {
                    self.phase = SlotPhase::Idle;
                    return Err(CaptureError::Map(why));
                }
                let buffer = self.buffer.as_ref().ok_or(CaptureError::SlotRetired)?;
                let slice = buffer.slice(..layout.mapped_bytes());
                let out = {
                    let mapped = slice.get_mapped_range().map_err(|error| CaptureError::Map(error.to_string()))?;
                    consume(token, frame, layout, &mapped)
                };
                buffer.unmap();
                self.phase = SlotPhase::Idle;
                let value = out?;
                self.accepted_count = self.accepted_count.saturating_add(1);
                Ok(ReadbackPoll::Ready(value))
            }
            SlotPhase::Cancelling { token, frame, .. } => {
                let Some(completion) = self.take_completion(token) else {
                    return Ok(ReadbackPoll::Cancelling { token, frame });
                };
                if completion.result.is_ok()
                    && let Some(buffer) = &self.buffer
                {
                    buffer.unmap();
                }
                self.late_callbacks_discarded = self.late_callbacks_discarded.saturating_add(1);
                self.cancelled_count = self.cancelled_count.saturating_add(1);
                self.retire_buffer_now();
                Ok(ReadbackPoll::Cancelled { token, frame })
            }
            SlotPhase::Idle => Ok(ReadbackPoll::Idle),
            SlotPhase::Retired => Ok(ReadbackPoll::Retired),
        }
    }

    pub fn poll_shot(&mut self, device: &wgpu::Device, mode: PollMode) -> Result<ReadbackPoll<CapturedShot>, CaptureError> {
        self.poll_with(device, mode, |token, frame, layout, bytes| {
            let ReadbackLayout::Rgba8 { layout, format } = layout else {
                return Err(CaptureError::InvalidLayout("readback slot does not hold an RGBA8 texture layout".to_owned()));
            };
            let mut rgba = Vec::new();
            unpack_rgba8(bytes, layout, format, &mut rgba)?;
            Ok(CapturedShot { token, frame, shot: Shot { width: layout.width, height: layout.height, rgba } })
        })
    }

    pub fn poll_bytes_into(&mut self, device: &wgpu::Device, mode: PollMode, dst: &mut Vec<u8>) -> Result<ReadbackPoll<CapturedBuffer>, CaptureError> {
        self.poll_with(device, mode, |token, frame, layout, bytes| {
            dst.clear();
            dst.extend_from_slice(bytes);
            Ok(CapturedBuffer { token, frame, layout, bytes_len: dst.len() })
        })
    }
}

pub fn unpack_rgba8(bytes: &[u8], layout: Rgba8Layout, format: wgpu::TextureFormat, dst: &mut Vec<u8>) -> Result<(), CaptureError> {
    if !is_supported_capture_format(format) {
        return Err(CaptureError::UnsupportedTextureFormat(format));
    }
    let needed = usize::try_from(layout.padded_bytes).map_err(|_| CaptureError::Overflow("padded readback length"))?;
    if bytes.len() < needed {
        return Err(CaptureError::StagingTooSmall { required: layout.padded_bytes, capacity: bytes.len() as u64 });
    }
    let tight = usize::try_from(layout.tight_bytes).map_err(|_| CaptureError::Overflow("tight RGBA8 length"))?;
    let row_bytes = layout.tight_row_bytes as usize;
    let stride = layout.bytes_per_row as usize;
    let bgra = matches!(format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    dst.clear();
    dst.resize(tight, 0);
    for (row_index, src_row) in bytes[..needed].chunks_exact(stride).take(layout.height as usize).enumerate() {
        let dst_row = &mut dst[row_index * row_bytes..(row_index + 1) * row_bytes];
        let src_pixels = &src_row[..row_bytes];
        if bgra {
            for (dst_px, src_px) in dst_row.chunks_exact_mut(4).zip(src_pixels.chunks_exact(4)) {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = u8::MAX;
            }
        } else {
            dst_row.copy_from_slice(src_pixels);
            for dst_px in dst_row.chunks_exact_mut(4) {
                dst_px[3] = u8::MAX;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExportPhase {
    Probe,
    RenderEncode,
    Finalise,
}

impl ExportPhase {
    pub const ALL: [Self; 3] = [Self::Probe, Self::RenderEncode, Self::Finalise];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::RenderEncode => "render/encode",
            Self::Finalise => "finalise",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GpuResourceKind {
    TargetSurface,
    ConversionBuffer,
    ReadbackStaging,
    Blur,
    Depth,
    PostFx,
    Msaa,
    Atlas,
    Retained,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AllocationId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocatorCommitment {
    pub allocated_bytes: u64,
    pub reserved_bytes: u64,
}

pub fn query_allocator_commitment(device: &wgpu::Device) -> Option<AllocatorCommitment> {
    device.generate_allocator_report().map(|report| AllocatorCommitment {
        allocated_bytes: report.total_allocated_bytes,
        reserved_bytes: report.total_reserved_bytes,
    })
}

#[derive(Clone, Debug, Default)]
pub struct GpuAllocationLedger {
    next_id: u64,
    by_id: BTreeMap<AllocationId, (GpuResourceKind, String, u64)>,
    named: BTreeMap<(GpuResourceKind, String), u64>,
    peak_tracked_bytes: u64,
}

impl GpuAllocationLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn charge(&mut self, kind: GpuResourceKind, label: impl Into<String>, bytes: u64) -> AllocationId {
        self.next_id = self.next_id.saturating_add(1);
        let id = AllocationId(self.next_id);
        self.by_id.insert(id, (kind, label.into(), bytes));
        self.refresh_peak();
        id
    }

    pub fn update(&mut self, id: AllocationId, bytes: u64) -> bool {
        let Some(entry) = self.by_id.get_mut(&id) else {
            return false;
        };
        entry.2 = bytes;
        self.refresh_peak();
        true
    }

    pub fn release(&mut self, id: AllocationId) -> u64 {
        self.by_id.remove(&id).map_or(0, |(_, _, bytes)| bytes)
    }

    pub fn set_named(&mut self, kind: GpuResourceKind, label: impl Into<String>, bytes: u64) {
        let key = (kind, label.into());
        if bytes == 0 {
            self.named.remove(&key);
        } else {
            self.named.insert(key, bytes);
        }
        self.refresh_peak();
    }

    pub fn remove_named(&mut self, kind: GpuResourceKind, label: &str) -> u64 {
        self.named.remove(&(kind, label.to_owned())).unwrap_or(0)
    }

    pub fn record_scene_renderer(&mut self, label: &str, mem: &scene_render::GpuMemory) {
        let blur = mem.backdrop.saturating_add(mem.live_blur);
        let atlas = mem.glyph_atlas.saturating_add(mem.art_atlas);
        let retained = mem
            .records
            .saturating_add(mem.order)
            .saturating_add(mem.slots)
            .saturating_add(mem.clips)
            .saturating_add(mem.widget_table)
            .saturating_add(mem.glyph_table)
            .saturating_add(mem.art_table)
            .saturating_add(mem.ramps)
            .saturating_add(mem.lenses)
            .saturating_add(mem.uniforms);
        self.set_named(GpuResourceKind::Blur, format!("{label}:blur"), blur);
        self.set_named(GpuResourceKind::Atlas, format!("{label}:atlas"), atlas);
        self.set_named(GpuResourceKind::Retained, format!("{label}:retained"), retained);
    }

    pub fn sync_render_target(&mut self, label: &str, target: Option<&RenderTarget>) {
        self.set_named(GpuResourceKind::TargetSurface, label, target.map_or(0, RenderTarget::gpu_bytes));
    }

    pub fn sync_readback_slot(&mut self, label: &str, slot: &ReadbackSlot) {
        self.set_named(GpuResourceKind::ReadbackStaging, label, slot.charged_bytes());
    }

    pub fn by_kind(&self) -> BTreeMap<GpuResourceKind, u64> {
        let mut map = BTreeMap::new();
        for (kind, _, bytes) in self.by_id.values() {
            if *bytes > 0 {
                let entry = map.entry(*kind).or_insert(0u64);
                *entry = entry.saturating_add(*bytes);
            }
        }
        for ((kind, _), bytes) in &self.named {
            if *bytes > 0 {
                let entry = map.entry(*kind).or_insert(0u64);
                *entry = entry.saturating_add(*bytes);
            }
        }
        map
    }

    pub fn tracked_total(&self) -> u64 {
        let mut total = 0u64;
        for (_, _, bytes) in self.by_id.values() {
            total = total.saturating_add(*bytes);
        }
        for bytes in self.named.values() {
            total = total.saturating_add(*bytes);
        }
        total
    }

    pub fn peak_tracked_bytes(&self) -> u64 {
        self.peak_tracked_bytes
    }

    fn refresh_peak(&mut self) {
        let total = self.tracked_total();
        if total > self.peak_tracked_bytes {
            self.peak_tracked_bytes = total;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseSample {
    pub phase: ExportPhase,
    pub label: String,
    pub app_private_bytes: u64,
    pub app_peak_private_bytes: u64,
    pub app_working_set_bytes: u64,
    pub children_private_bytes: u64,
    pub children_working_set_bytes: u64,
    pub live_children: usize,
    pub gpu_tracked_bytes: u64,
    pub gpu_by_kind: BTreeMap<GpuResourceKind, u64>,
    pub gpu_allocator: Option<AllocatorCommitment>,
    pub gpu_effective_bytes: u64,
    pub host_staging_bytes: u64,
    pub simultaneous_total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseHighWater {
    pub phase: ExportPhase,
    pub samples: usize,
    pub peak_app_private_bytes: u64,
    pub peak_children_private_bytes: u64,
    pub peak_gpu_tracked_bytes: u64,
    pub peak_gpu_allocator_allocated_bytes: Option<u64>,
    pub peak_gpu_allocator_reserved_bytes: Option<u64>,
    pub peak_gpu_effective_bytes: u64,
    pub peak_host_staging_bytes: u64,
    pub peak_simultaneous_total_bytes: u64,
    pub peak_gpu_by_kind: BTreeMap<GpuResourceKind, u64>,
}

impl PhaseHighWater {
    fn from_sample(sample: &PhaseSample) -> Self {
        Self {
            phase: sample.phase,
            samples: 1,
            peak_app_private_bytes: sample.app_private_bytes,
            peak_children_private_bytes: sample.children_private_bytes,
            peak_gpu_tracked_bytes: sample.gpu_tracked_bytes,
            peak_gpu_allocator_allocated_bytes: sample.gpu_allocator.map(|c| c.allocated_bytes),
            peak_gpu_allocator_reserved_bytes: sample.gpu_allocator.map(|c| c.reserved_bytes),
            peak_gpu_effective_bytes: sample.gpu_effective_bytes,
            peak_host_staging_bytes: sample.host_staging_bytes,
            peak_simultaneous_total_bytes: sample.simultaneous_total_bytes,
            peak_gpu_by_kind: sample.gpu_by_kind.clone(),
        }
    }

    fn absorb(&mut self, sample: &PhaseSample) {
        self.samples += 1;
        self.peak_app_private_bytes = self.peak_app_private_bytes.max(sample.app_private_bytes);
        self.peak_children_private_bytes = self.peak_children_private_bytes.max(sample.children_private_bytes);
        self.peak_gpu_tracked_bytes = self.peak_gpu_tracked_bytes.max(sample.gpu_tracked_bytes);
        if let Some(allocator) = sample.gpu_allocator {
            self.peak_gpu_allocator_allocated_bytes = Some(
                self.peak_gpu_allocator_allocated_bytes.unwrap_or(0).max(allocator.allocated_bytes),
            );
            self.peak_gpu_allocator_reserved_bytes = Some(
                self.peak_gpu_allocator_reserved_bytes.unwrap_or(0).max(allocator.reserved_bytes),
            );
        }
        self.peak_gpu_effective_bytes = self.peak_gpu_effective_bytes.max(sample.gpu_effective_bytes);
        self.peak_host_staging_bytes = self.peak_host_staging_bytes.max(sample.host_staging_bytes);
        if sample.simultaneous_total_bytes >= self.peak_simultaneous_total_bytes {
            self.peak_simultaneous_total_bytes = sample.simultaneous_total_bytes;
            self.peak_gpu_by_kind = sample.gpu_by_kind.clone();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetReport {
    pub fixture: String,
    pub adapter: String,
    pub output_size: [u32; 2],
    pub budget_bytes: u64,
    pub headroom_bytes: u64,
    pub phases: BTreeMap<ExportPhase, PhaseHighWater>,
    pub overall_peak_bytes: u64,
    pub limiting_phase: Option<ExportPhase>,
    pub samples: Vec<PhaseSample>,
}

impl BudgetReport {
    pub fn within_budget(&self) -> bool {
        self.overall_peak_bytes.saturating_add(self.headroom_bytes) <= self.budget_bytes
    }

    pub fn format_summary(&self) -> String {
        let mut out = format!(
            "fixture={} adapter={} size={}x{} peak={} budget={} headroom={}",
            self.fixture,
            self.adapter,
            self.output_size[0],
            self.output_size[1],
            self.overall_peak_bytes,
            self.budget_bytes,
            self.headroom_bytes,
        );
        if let Some(phase) = self.limiting_phase {
            out.push_str(&format!(" limiting_phase={}", phase.label()));
        }
        for (phase, hw) in &self.phases {
            out.push_str(&format!(
                "\n  phase={} total_peak={} app_private={} children_private={} gpu_tracked={} gpu_effective={} gpu_alloc={:?} gpu_reserved={:?} host_staging={}",
                phase.label(),
                hw.peak_simultaneous_total_bytes,
                hw.peak_app_private_bytes,
                hw.peak_children_private_bytes,
                hw.peak_gpu_tracked_bytes,
                hw.peak_gpu_effective_bytes,
                hw.peak_gpu_allocator_allocated_bytes,
                hw.peak_gpu_allocator_reserved_bytes,
                hw.peak_host_staging_bytes,
            ));
        }
        out
    }
}

pub struct BudgetLedger {
    fixture: String,
    adapter: String,
    output_size: [u32; 2],
    budget_bytes: u64,
    headroom_bytes: u64,
    pub gpu: GpuAllocationLedger,
    phases: BTreeMap<ExportPhase, PhaseHighWater>,
    samples: Vec<PhaseSample>,
}

impl BudgetLedger {
    pub fn new(fixture: impl Into<String>, adapter: impl Into<String>, output_size: [u32; 2], budget_bytes: u64, headroom_bytes: u64) -> Self {
        Self {
            fixture: fixture.into(),
            adapter: adapter.into(),
            output_size,
            budget_bytes,
            headroom_bytes,
            gpu: GpuAllocationLedger::new(),
            phases: BTreeMap::new(),
            samples: Vec::new(),
        }
    }

    pub fn record_sample(
        &mut self,
        phase: ExportPhase,
        label: impl Into<String>,
        census: &mut platform::meter::ChildCensus,
        device: Option<&wgpu::Device>,
        host_staging_bytes: u64,
    ) -> PhaseSample {
        let processes = census.sample();
        let gpu_by_kind = self.gpu.by_kind();
        let gpu_tracked_bytes = self.gpu.tracked_total();
        let gpu_allocator = device.and_then(query_allocator_commitment);
        let gpu_effective_bytes = gpu_tracked_bytes.max(gpu_allocator.map_or(0, |c| c.allocated_bytes));
        let simultaneous_total_bytes = processes.total_private.saturating_add(gpu_effective_bytes);
        let sample = PhaseSample {
            phase,
            label: label.into(),
            app_private_bytes: processes.app.private,
            app_peak_private_bytes: processes.app.peak_private,
            app_working_set_bytes: processes.app.working_set,
            children_private_bytes: processes.live_children_private,
            children_working_set_bytes: processes.live_children_working_set,
            live_children: processes.children.iter().filter(|child| child.alive).count(),
            gpu_tracked_bytes,
            gpu_by_kind,
            gpu_allocator,
            gpu_effective_bytes,
            host_staging_bytes,
            simultaneous_total_bytes,
        };
        self.record_manual_sample(sample.clone());
        sample
    }

    pub fn record_manual_sample(&mut self, sample: PhaseSample) {
        self.phases
            .entry(sample.phase)
            .and_modify(|hw| hw.absorb(&sample))
            .or_insert_with(|| PhaseHighWater::from_sample(&sample));
        self.samples.push(sample);
    }

    pub fn phase_high_water(&self, phase: ExportPhase) -> Option<&PhaseHighWater> {
        self.phases.get(&phase)
    }

    pub fn overall_peak_bytes(&self) -> u64 {
        self.phases.values().map(|hw| hw.peak_simultaneous_total_bytes).max().unwrap_or(0)
    }

    pub fn limiting_phase(&self) -> Option<ExportPhase> {
        self.phases
            .values()
            .max_by_key(|hw| hw.peak_simultaneous_total_bytes)
            .map(|hw| hw.phase)
    }

    pub fn report(&self) -> BudgetReport {
        BudgetReport {
            fixture: self.fixture.clone(),
            adapter: self.adapter.clone(),
            output_size: self.output_size,
            budget_bytes: self.budget_bytes,
            headroom_bytes: self.headroom_bytes,
            phases: self.phases.clone(),
            overall_peak_bytes: self.overall_peak_bytes(),
            limiting_phase: self.limiting_phase(),
            samples: self.samples.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseEstimate {
    pub phase: ExportPhase,
    pub app_private_bytes: u64,
    pub children_private_bytes: u64,
    pub gpu_bytes: u64,
    pub host_scratch_bytes: u64,
}

impl PhaseEstimate {
    pub fn simultaneous_total(self) -> u64 {
        self.app_private_bytes
            .saturating_add(self.children_private_bytes)
            .saturating_add(self.gpu_bytes)
            .saturating_add(self.host_scratch_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdmissionEstimate {
    pub phases: Vec<PhaseEstimate>,
}

impl AdmissionEstimate {
    pub fn limiting(&self) -> Option<(ExportPhase, u64)> {
        self.phases
            .iter()
            .map(|phase| (phase.phase, phase.simultaneous_total()))
            .max_by_key(|(_, total)| *total)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmissionDecision {
    Admitted {
        limiting_phase: ExportPhase,
        peak_bytes: u64,
        headroom_bytes: u64,
        remaining_bytes: u64,
    },
    Refused {
        limiting_phase: ExportPhase,
        required_bytes: u64,
        budget_bytes: u64,
        headroom_bytes: u64,
        excess_bytes: u64,
        suggested_size: Option<[u32; 2]>,
    },
}

pub fn check_admission(estimate: &AdmissionEstimate, budget_bytes: u64, headroom_bytes: u64) -> AdmissionDecision {
    let (limiting_phase, peak_bytes) = estimate.limiting().unwrap_or((ExportPhase::RenderEncode, 0));
    let required_bytes = peak_bytes.saturating_add(headroom_bytes);
    if required_bytes <= budget_bytes {
        AdmissionDecision::Admitted {
            limiting_phase,
            peak_bytes,
            headroom_bytes,
            remaining_bytes: budget_bytes.saturating_sub(required_bytes),
        }
    } else {
        AdmissionDecision::Refused {
            limiting_phase,
            required_bytes,
            budget_bytes,
            headroom_bytes,
            excess_bytes: required_bytes.saturating_sub(budget_bytes),
            suggested_size: None,
        }
    }
}

pub fn check_admission_with_fallback(
    requested_size: [u32; 2],
    candidates: &[[u32; 2]],
    budget_bytes: u64,
    headroom_bytes: u64,
    estimate_for: impl Fn([u32; 2]) -> AdmissionEstimate,
) -> AdmissionDecision {
    let requested = estimate_for(requested_size);
    match check_admission(&requested, budget_bytes, headroom_bytes) {
        admitted @ AdmissionDecision::Admitted { .. } => admitted,
        AdmissionDecision::Refused { limiting_phase, required_bytes, budget_bytes, headroom_bytes, excess_bytes, .. } => {
            let requested_pixels = u64::from(requested_size[0]).saturating_mul(u64::from(requested_size[1]));
            let suggested_size = candidates
                .iter()
                .copied()
                .filter(|&size| {
                    let pixels = u64::from(size[0]).saturating_mul(u64::from(size[1]));
                    pixels > 0 && pixels < requested_pixels
                })
                .filter(|&size| matches!(check_admission(&estimate_for(size), budget_bytes, headroom_bytes), AdmissionDecision::Admitted { .. }))
                .max_by_key(|size| u64::from(size[0]).saturating_mul(u64::from(size[1])));
            AdmissionDecision::Refused {
                limiting_phase,
                required_bytes,
                budget_bytes,
                headroom_bytes,
                excess_bytes,
                suggested_size,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportMedia {
    Picture,
    Loop,
    Video(video_export::Backend),
}

impl ExportMedia {
    fn output(self) -> ExportOutputKind {
        match self {
            Self::Video(_) => ExportOutputKind::VideoNv12,
            Self::Picture | Self::Loop => ExportOutputKind::StillRgba8,
        }
    }

    fn encoder_4k_bytes(self) -> u64 {
        match self {
            Self::Video(video_export::Backend::MediaFoundation) => MEDIA_FOUNDATION_4K_BYTES,
            Self::Video(video_export::Backend::Ffmpeg) => FFMPEG_4K_BYTES,
            Self::Picture | Self::Loop => 0,
        }
    }
}

pub fn at_size(bytes_4k: u64, size: [u32; 2]) -> u64 {
    let uhd = u128::from(UHD_4K_SIZE[0]) * u128::from(UHD_4K_SIZE[1]);
    let pixels = u128::from(size[0]) * u128::from(size[1]);
    u64::try_from(u128::from(bytes_4k) * pixels / uhd).unwrap_or(u64::MAX)
}

pub fn estimate_export(size: [u32; 2], media: ExportMedia, scene_renderers: u64, map_bytes: u64) -> AdmissionEstimate {
    let (base_gpu, frames) = estimate_export_base_bytes(size, media.output()).map_or((u64::MAX, 0), |base| (base.total_gpu_bytes, base.host_shot_bytes.saturating_mul(2)));
    let renderers = scene_renderers.saturating_mul(at_size(SCENE_RENDERER_4K_BYTES, size));
    AdmissionEstimate {
        phases: vec![PhaseEstimate {
            phase: ExportPhase::RenderEncode,
            app_private_bytes: 0,
            children_private_bytes: at_size(media.encoder_4k_bytes(), size),
            gpu_bytes: base_gpu.saturating_add(renderers).saturating_add(map_bytes),
            host_scratch_bytes: frames,
        }],
    }
}
