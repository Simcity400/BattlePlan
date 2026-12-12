pub use app_capture::capture::{
    CaptureError, CaptureToken, FrameKey, PollMode, ReadbackPoll, ReadbackSlot, ReadbackState, RenderTarget,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelClip {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelClip {
    pub fn full(target_size: [u32; 2]) -> Option<Self> {
        (target_size[0] > 0 && target_size[1] > 0).then_some(Self {
            x: 0,
            y: 0,
            width: target_size[0],
            height: target_size[1],
        })
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.x.saturating_add(self.width).min(other.x.saturating_add(other.width));
        let y1 = self.y.saturating_add(self.height).min(other.y.saturating_add(other.height));
        (x1 > x0 && y1 > y0).then(|| Self { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
    }

    pub fn intersect_target(self, target_size: [u32; 2]) -> Option<Self> {
        Self::full(target_size).and_then(|full| self.intersect(full))
    }

    pub fn from_points(rect: scene_marks::Rect, scale: f32) -> Self {
        let (x0, y0) = ((rect.x0 * scale).floor().max(0.0), (rect.y0 * scale).floor().max(0.0));
        let (x1, y1) = ((rect.x1 * scale).ceil().max(x0), (rect.y1 * scale).ceil().max(y0));
        Self { x: x0 as u32, y: y0 as u32, width: (x1 - x0) as u32, height: (y1 - y0) as u32 }
    }

    pub fn union(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(a), Some(b)) => {
                let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                let (x1, y1) = ((a.x + a.width).max(b.x + b.width), (a.y + a.height).max(b.y + b.height));
                Some(Self { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
            }
            (one, None) | (None, one) => one,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawLayout {
    pub target_size: [u32; 2],
    pub logical_size: [f32; 2],
    pub pixels_per_point: f32,
    pub content_rect: scene_marks::Rect,
    pub scroll_offset: [f32; 2],
}

impl DrawLayout {
    pub fn screen(target_size: [u32; 2], pixels_per_point: f32) -> Result<Self, CaptureError> {
        Self::viewport(target_size, pixels_per_point, [0.0, 0.0])
    }

    pub fn viewport(target_size: [u32; 2], pixels_per_point: f32, scroll_offset: [f32; 2]) -> Result<Self, CaptureError> {
        if target_size[0] == 0 || target_size[1] == 0 {
            return Err(CaptureError::EmptyDimensions { width: target_size[0], height: target_size[1] });
        }
        if !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
            return Err(CaptureError::InvalidLayout(format!("pixels_per_point must be finite and positive, got {pixels_per_point}")));
        }
        if !scroll_offset[0].is_finite() || !scroll_offset[1].is_finite() {
            return Err(CaptureError::InvalidLayout(format!("scroll_offset must be finite, got {scroll_offset:?}")));
        }
        let logical_size = [target_size[0] as f32 / pixels_per_point, target_size[1] as f32 / pixels_per_point];
        let content_rect = scene_marks::Rect::new(0.0, 0.0, target_size[0] as f32, target_size[1] as f32);
        Ok(Self { target_size, logical_size, pixels_per_point, content_rect, scroll_offset })
    }

    pub fn letterboxed(target_size: [u32; 2], logical_canvas: [f32; 2]) -> Result<Self, CaptureError> {
        if target_size[0] == 0 || target_size[1] == 0 {
            return Err(CaptureError::EmptyDimensions { width: target_size[0], height: target_size[1] });
        }
        if !logical_canvas[0].is_finite() || !logical_canvas[1].is_finite() || logical_canvas[0] <= 0.0 || logical_canvas[1] <= 0.0 {
            return Err(CaptureError::InvalidLayout(format!("logical_canvas must be finite and positive, got {logical_canvas:?}")));
        }
        let scale_x = target_size[0] as f32 / logical_canvas[0];
        let scale_y = target_size[1] as f32 / logical_canvas[1];
        let pixels_per_point = scale_x.min(scale_y);
        let draw_w = logical_canvas[0] * pixels_per_point;
        let draw_h = logical_canvas[1] * pixels_per_point;
        let x0 = ((target_size[0] as f32 - draw_w) * 0.5).max(0.0);
        let y0 = ((target_size[1] as f32 - draw_h) * 0.5).max(0.0);
        let content_rect = scene_marks::Rect::new(x0, y0, (x0 + draw_w).min(target_size[0] as f32), (y0 + draw_h).min(target_size[1] as f32));
        Ok(Self {
            target_size,
            logical_size: logical_canvas,
            pixels_per_point,
            content_rect,
            scroll_offset: [0.0, 0.0],
        })
    }

    pub fn validate(&self, actual_target: [u32; 2]) -> Result<(), CaptureError> {
        if actual_target[0] == 0 || actual_target[1] == 0 {
            return Err(CaptureError::EmptyDimensions { width: actual_target[0], height: actual_target[1] });
        }
        if self.target_size != actual_target {
            return Err(CaptureError::InvalidLayout(format!(
                "layout target_size {:?} does not match texture size {:?}",
                self.target_size, actual_target
            )));
        }
        if !self.pixels_per_point.is_finite() || self.pixels_per_point <= 0.0 {
            return Err(CaptureError::InvalidLayout(format!("pixels_per_point must be finite and positive, got {}", self.pixels_per_point)));
        }
        if !self.logical_size[0].is_finite() || !self.logical_size[1].is_finite() || self.logical_size[0] <= 0.0 || self.logical_size[1] <= 0.0 {
            return Err(CaptureError::InvalidLayout(format!("logical_size must be finite and positive, got {:?}", self.logical_size)));
        }
        if !self.scroll_offset[0].is_finite() || !self.scroll_offset[1].is_finite() {
            return Err(CaptureError::InvalidLayout(format!("scroll_offset must be finite, got {:?}", self.scroll_offset)));
        }
        let r = self.content_rect;
        if !r.x0.is_finite() || !r.y0.is_finite() || !r.x1.is_finite() || !r.y1.is_finite() || r.x1 < r.x0 || r.y1 < r.y0 {
            return Err(CaptureError::InvalidLayout(format!("content_rect is invalid: {r:?}")));
        }
        Ok(())
    }

    pub fn to_pixel_clip(&self, logical_rect: scene_marks::Rect) -> Option<PixelClip> {
        if !logical_rect.x0.is_finite() || !logical_rect.y0.is_finite() || !logical_rect.x1.is_finite() || !logical_rect.y1.is_finite() {
            return None;
        }
        let px0 = self.content_rect.x0 + (logical_rect.x0 - self.scroll_offset[0]) * self.pixels_per_point;
        let py0 = self.content_rect.y0 + (logical_rect.y0 - self.scroll_offset[1]) * self.pixels_per_point;
        let px1 = self.content_rect.x0 + (logical_rect.x1 - self.scroll_offset[0]) * self.pixels_per_point;
        let py1 = self.content_rect.y0 + (logical_rect.y1 - self.scroll_offset[1]) * self.pixels_per_point;
        let cx0 = px0.max(self.content_rect.x0).max(0.0);
        let cy0 = py0.max(self.content_rect.y0).max(0.0);
        let cx1 = px1.min(self.content_rect.x1).min(self.target_size[0] as f32);
        let cy1 = py1.min(self.content_rect.y1).min(self.target_size[1] as f32);
        let x0 = cx0.floor().max(0.0) as u32;
        let y0 = cy0.floor().max(0.0) as u32;
        let x1 = (cx1.ceil().max(0.0) as u32).min(self.target_size[0]);
        let y1 = (cy1.ceil().max(0.0) as u32).min(self.target_size[1]);
        (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
    }
}

pub trait PreparedPass {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_size: [u32; 2],
        layout: &DrawLayout,
    ) -> Vec<wgpu::CommandBuffer>;

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: [u32; 2],
        clip: Option<PixelClip>,
    );
}

pub struct MapApart<'a>(pub &'a mut crate::map::MapView);

impl PreparedPass for MapApart<'_> {
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], _layout: &DrawLayout) -> Vec<wgpu::CommandBuffer> {
        self.0.prepare_apart(encoder, target_size)
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, _target_size: [u32; 2], _clip: Option<PixelClip>) {
        self.0.render_apart(encoder, target);
    }
}

impl PreparedPass for crate::map::MapView {
    fn prepare(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_size: [u32; 2],
        _layout: &DrawLayout,
    ) -> Vec<wgpu::CommandBuffer> {
        crate::map::MapView::prepare(self, encoder, target_size)
    }

    fn render(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        _target_size: [u32; 2],
        clip: Option<PixelClip>,
    ) {
        crate::map::MapView::render(self, encoder, target, clip.map(|clip| viewer::embed::Area { x: clip.x, y: clip.y, width: clip.width, height: clip.height }));
    }
}


pub enum Layer<'a> {
    Backdrop { renderer: usize },
    Page { renderer: usize, clip: PixelClip },
    Above { renderer: usize },
    Scene { renderer: usize, backdrop: bool, only: Option<Vec<scene_render::WidgetId>>, clip: Option<PixelClip> },
    Map { pass: &'a mut dyn PreparedPass, clip: Option<PixelClip> },
    Sprite { pass: &'a mut dyn PreparedPass, clip: Option<PixelClip> },
    Chrome(&'a mut dyn PreparedPass),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    Backdrop { renderer: usize },
    Page { renderer: usize, clip: PixelClip },
    Above { renderer: usize },
    Scene { renderer: usize, widgets: Option<Vec<scene_render::WidgetId>>, clip: PixelClip },
    Map(PixelClip),
    Sprite(PixelClip),
    Chrome,
}

#[derive(Default)]
pub struct DrawPasses<'a> {
    pub canvas_clear: Option<scene_style::Colour>,
    pub renderers: Vec<&'a mut scene_render::Renderer>,
    pub layers: Vec<Layer<'a>>,
}

pub const CHROME_LAST: &str = "the chrome layer must be the last layer of a frame";
pub const BACKDROP_FIRST: &str = "only the first layer of a frame may paint a backdrop";

pub struct DrawTarget<'a> {
    pub texture: &'a wgpu::Texture,
    pub layout: DrawLayout,
    pub frame: FrameKey,
}

pub struct EncodedDraw {
    pub frame: FrameKey,
    pub size: [u32; 2],
    pub layout: DrawLayout,
    pub extra_buffers: Vec<wgpu::CommandBuffer>,
    pub drawn: Vec<Drawn>,
    pub map_passes_drawn: usize,
    pub map_passes_clipped_out: usize,
}

#[derive(Debug)]
pub struct DrawReceipt {
    pub frame: FrameKey,
    pub size: [u32; 2],
    pub layout: DrawLayout,
    pub submission: wgpu::SubmissionIndex,
    pub drawn: Vec<Drawn>,
    pub map_passes_drawn: usize,
    pub map_passes_clipped_out: usize,
}

fn resolved(clip: Option<PixelClip>, size: [u32; 2]) -> Option<PixelClip> {
    match clip {
        Some(clip) => clip.intersect_target(size),
        None => PixelClip::full(size),
    }
}

fn checked(layers: &[Layer<'_>], renderers: usize) -> Result<(), CaptureError> {
    let last = layers.len().saturating_sub(1);
    for (at, layer) in layers.iter().enumerate() {
        match layer {
            Layer::Chrome(_) if at != last => return Err(CaptureError::InvalidLayout(CHROME_LAST.into())),
            Layer::Scene { backdrop: true, .. } | Layer::Backdrop { .. } if at != 0 => return Err(CaptureError::InvalidLayout(BACKDROP_FIRST.into())),
            Layer::Backdrop { renderer } | Layer::Above { renderer } | Layer::Page { renderer, .. } if *renderer >= renderers => {
                return Err(CaptureError::InvalidLayout(format!("layer {at} names renderer {renderer}, but the frame has {renderers}")));
            }
            Layer::Scene { renderer, .. } if *renderer >= renderers => {
                return Err(CaptureError::InvalidLayout(format!("scene layer {at} names renderer {renderer}, but the frame has {renderers}")));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn encode_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    target: &DrawTarget<'_>,
    passes: DrawPasses<'_>,
) -> Result<EncodedDraw, CaptureError> {
    let size = [target.texture.width(), target.texture.height()];
    target.layout.validate(size)?;
    let DrawPasses { canvas_clear, mut renderers, mut layers } = passes;
    checked(&layers, renderers.len())?;

    let mut extra_buffers = Vec::new();
    let mut clips: Vec<Option<PixelClip>> = Vec::with_capacity(layers.len());
    let mut map_passes_drawn = 0usize;
    let mut map_passes_clipped_out = 0usize;
    let mut used = vec![false; renderers.len()];
    for layer in &mut layers {
        let clip = match layer {
            Layer::Backdrop { renderer } | Layer::Above { renderer } => {
                used[*renderer] = true;
                PixelClip::full(size)
            }
            Layer::Page { renderer, clip } => {
                let clip = resolved(Some(*clip), size);
                used[*renderer] |= clip.is_some();
                clip
            }
            Layer::Scene { renderer, clip, .. } => {
                let clip = resolved(*clip, size);
                used[*renderer] |= clip.is_some();
                clip
            }
            Layer::Map { pass, clip } | Layer::Sprite { pass, clip } => {
                let clip = resolved(*clip, size);
                if clip.is_some() {
                    extra_buffers.extend(pass.prepare(device, queue, encoder, size, &target.layout));
                    map_passes_drawn += 1;
                } else {
                    map_passes_clipped_out += 1;
                }
                clip
            }
            Layer::Chrome(pass) => {
                extra_buffers.extend(pass.prepare(device, queue, encoder, size, &target.layout));
                PixelClip::full(size)
            }
        };
        clips.push(clip);
    }
    for (renderer, used) in renderers.iter_mut().zip(&used) {
        if *used {
            renderer.prepare(device, queue);
        }
    }

    let view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
    let base_clears = matches!(layers.first(), Some(Layer::Scene { backdrop: true, only: None, .. } | Layer::Backdrop { .. }));
    if !base_clears
        && let Some(colour) = canvas_clear
    {
        clear(encoder, &view, colour);
    }
    let scene_target = |backdrop: bool| scene_render::Target { view: &view, texture: Some(target.texture), size: (size[0], size[1]), backdrop };
    let mut drawn = Vec::with_capacity(layers.len());
    let mut iter = layers.into_iter().zip(clips).peekable();
    while let Some((layer, clip)) = iter.next() {
        let Some(clip) = clip else { continue };
        match layer {
            Layer::Backdrop { renderer } => {
                if let Some((Layer::Page { renderer: page_r, .. }, Some(page_clip))) = iter.peek()
                    && *page_r == renderer
                {
                    let page_clip = *page_clip;
                    let _ = iter.next();
                    renderers[renderer].render_backdrop_and_page(
                        device,
                        queue,
                        encoder,
                        &scene_target(true),
                        [page_clip.x, page_clip.y, page_clip.x + page_clip.width, page_clip.y + page_clip.height],
                    );
                    drawn.push(Drawn::Backdrop { renderer });
                    drawn.push(Drawn::Page { renderer, clip: page_clip });
                } else {
                    renderers[renderer].render_backdrop(device, queue, encoder, &scene_target(true));
                    drawn.push(Drawn::Backdrop { renderer });
                }
            }
            Layer::Above { renderer } => {
                renderers[renderer].render_above_page(device, queue, encoder, &scene_target(false));
                drawn.push(Drawn::Above { renderer });
            }
            Layer::Page { renderer, .. } => {
                renderers[renderer].render_page(device, queue, encoder, &scene_target(false), [clip.x, clip.y, clip.x + clip.width, clip.y + clip.height]);
                drawn.push(Drawn::Page { renderer, clip });
            }
            Layer::Scene { renderer, backdrop, only: None, .. } => {
                renderers[renderer].render(device, queue, encoder, &scene_target(backdrop));
                drawn.push(Drawn::Scene { renderer, widgets: None, clip });
            }
            Layer::Scene { renderer, only: Some(widgets), .. } => {
                let scissor = [clip.x, clip.y, clip.x + clip.width, clip.y + clip.height];
                renderers[renderer].render_widgets(device, queue, encoder, &scene_target(false), &widgets, Some(scissor));
                drawn.push(Drawn::Scene { renderer, widgets: Some(widgets), clip });
            }
            Layer::Map { pass, .. } => {
                let dirty = [clip.x, clip.y, clip.x.saturating_add(clip.width), clip.y.saturating_add(clip.height)];
                for renderer in &mut renderers {
                    renderer.mark_external_dirty(dirty);
                }
                pass.render(device, queue, encoder, &view, size, Some(clip));
                drawn.push(Drawn::Map(clip));
            }
            Layer::Sprite { pass, .. } => {
                let dirty = [clip.x, clip.y, clip.x.saturating_add(clip.width), clip.y.saturating_add(clip.height)];
                for renderer in &mut renderers {
                    renderer.mark_external_dirty(dirty);
                }
                pass.render(device, queue, encoder, &view, size, Some(clip));
                drawn.push(Drawn::Sprite(clip));
            }
            Layer::Chrome(pass) => {
                pass.render(device, queue, encoder, &view, size, Some(clip));
                drawn.push(Drawn::Chrome);
            }
        }
    }

    Ok(EncodedDraw { frame: target.frame, size, layout: target.layout, extra_buffers, drawn, map_passes_drawn, map_passes_clipped_out })
}

pub struct GpuFrameTimer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period: f64,
    pending: bool,
}

impl GpuFrameTimer {
    pub fn requested() -> bool {
        std::env::var_os("BATTLEPLAN_GPU_TIMESTAMPS").is_some_and(|value| !value.is_empty() && value != "0")
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !Self::requested() || !device.features().contains(wanted) {
            return None;
        }
        Some(Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("battleplan gpu frame time"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("battleplan gpu frame time resolve"),
                size: wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("battleplan gpu frame time readback"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period: f64::from(queue.get_timestamp_period()),
            pending: false,
        })
    }

    fn begin(&mut self, device: &wgpu::Device) -> Option<wgpu::CommandBuffer> {
        if self.pending {
            return None;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan gpu time start") });
        encoder.write_timestamp(&self.set, 0);
        Some(encoder.finish())
    }

    fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.set, 1);
        encoder.resolve_query_set(&self.set, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, 16);
        self.pending = true;
    }

    pub fn take(&mut self, device: &wgpu::Device) -> Option<f64> {
        if !self.pending {
            return None;
        }
        self.pending = false;
        let (tx, rx) = std::sync::mpsc::channel();
        self.read.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let ok = rx.recv().ok().and_then(Result::ok).is_some();
        if ok {
            let ms = self.read.slice(..).get_mapped_range().ok().and_then(|view| {
                let start = u64::from_le_bytes(view[0..8].try_into().ok()?);
                let end = u64::from_le_bytes(view[8..16].try_into().ok()?);
                (end >= start).then(|| (end - start) as f64 * self.period / 1e6)
            });
            self.read.unmap();
            ms
        } else {
            None
        }
    }
}

pub fn draw_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &DrawTarget<'_>,
    passes: DrawPasses<'_>,
) -> Result<DrawReceipt, CaptureError> {
    draw_frame_timed(device, queue, target, passes, None)
}

pub fn draw_frame_timed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &DrawTarget<'_>,
    passes: DrawPasses<'_>,
    mut timer: Option<&mut GpuFrameTimer>,
) -> Result<DrawReceipt, CaptureError> {
    let start_cmd = timer.as_mut().and_then(|t| t.begin(device));
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan frame") });
    let encoded = encode_frame(device, queue, &mut encoder, target, passes)?;
    if start_cmd.is_some()
        && let Some(t) = timer.as_mut()
    {
        t.end(&mut encoder);
    }
    let submission = queue.submit(start_cmd.into_iter().chain(encoded.extra_buffers).chain([encoder.finish()]));
    Ok(DrawReceipt {
        frame: encoded.frame,
        size: encoded.size,
        layout: encoded.layout,
        submission,
        drawn: encoded.drawn,
        map_passes_drawn: encoded.map_passes_drawn,
        map_passes_clipped_out: encoded.map_passes_clipped_out,
    })
}

pub fn draw_and_submit_readback(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &DrawTarget<'_>,
    passes: DrawPasses<'_>,
    slot: &mut ReadbackSlot,
) -> Result<(DrawReceipt, CaptureToken), CaptureError> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan export frame") });
    let encoded = encode_frame(device, queue, &mut encoder, target, passes)?;
    let prepared = slot.encode_texture_copy(&mut encoder, target.texture)?;
    let submission = queue.submit(encoded.extra_buffers.into_iter().chain([encoder.finish()]));
    let token = slot.begin_map_after_submit(prepared, Some(submission.clone()), encoded.frame)?;
    let receipt = DrawReceipt {
        frame: encoded.frame,
        size: encoded.size,
        layout: encoded.layout,
        submission,
        drawn: encoded.drawn,
        map_passes_drawn: encoded.map_passes_drawn,
        map_passes_clipped_out: encoded.map_passes_clipped_out,
    };
    Ok((receipt, token))
}

fn clear(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, colour: scene_style::Colour) {
    let channel = |value: u8| f64::from(value) / f64::from(u8::MAX);
    let color = if colour.alpha <= 0.0 { wgpu::Color::TRANSPARENT } else { wgpu::Color { r: channel(colour.srgb.r), g: channel(colour.srgb.g), b: channel(colour.srgb.b), a: 1.0 } };
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("canvas"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
}
