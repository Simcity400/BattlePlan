use shader_pipeline::gpu::stats::CountedPasses as _;
use std::cell::{Cell, RefCell};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use viewer_gpu::gpu_contract::DEPTH_FORMAT;

use wgpu;

use viewer_gpu::camera::{Camera, WATER_HEIGHT};
use viewer_gpu::frame::FrameConstants;
use viewer_gpu::gpu_contract::extent;
use viewer_gpu::textures::{Content, Sampled};

pub const DEPTH_MAP_SIZE: u32 = 2048;

pub const DEPTH_MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

pub const BUFFER_FORMAT: wgpu::TextureFormat = super::shadow_blur::COLOR_FORMAT;

pub const BUFFER_CLEAR: wgpu::Color = wgpu::Color {
    r: 1.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

const LIGHT_BOX_PAD: f32 = 10.0;
const LIGHT_BOX_BACKOFF: f32 = 30.0;

const DOWNWARD: f32 = 0.001;

const RAY_CAP: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub basis: [[f32; 3]; 3],
    pub eye: [f32; 3],
}

pub fn light_direction(camera: Camera, frame: &FrameConstants) -> [f32; 3] {
    let eye = camera.eye();
    let look = camera.look_direction();
    let reach = (eye[1] / look[1]).abs();
    let t = match camera.free() {
        None => reach,
        Some(_) => reach.min(eye[1] * RAY_CAP),
    };
    let ground = [eye[0] + t * look[0], 0.0, eye[2] + t * look[2]];
    let sun = frame.virtual_sun_pos;
    let moon = frame.virtual_moon_pos;
    let light = if distance2(eye, [moon[0], moon[1], moon[2]])
        <= distance2(eye, [sun[0], sun[1], sun[2]])
    {
        moon
    } else {
        sun
    };
    let width = camera.map.x();
    let x = [light[0] - width, light[0], light[0] + width]
        .into_iter()
        .min_by(|a, b| (a - ground[0]).abs().total_cmp(&(b - ground[0]).abs()))
        .unwrap_or(light[0]);
    normalize([ground[0] - x, -light[1], ground[2] - light[2]])
}

pub fn light_box(camera: Camera, viewport: [u32; 2], light: [f32; 3]) -> Option<LightBox> {
    let [a, b, c, d, middle] = footprint(camera, viewport)?;
    Some(light_box_from_footprint([a, b, c, d], middle, light))
}

fn footprint(camera: Camera, viewport: [u32; 2]) -> Option<[[f32; 3]; 5]> {
    let points = [
        [-1.0, 1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, -1.0],
        [0.0, 0.0],
    ]
    .map(|ndc| water_plane_point(camera, viewport, ndc));
    (!points.iter().flatten().any(|value| !value.is_finite())).then_some(points)
}

fn water_plane_point(camera: Camera, viewport: [u32; 2], ndc: [f32; 2]) -> [f32; 3] {
    let eye = camera.eye();
    let ray = camera.ray_at_ndc(ndc, viewport);
    let cap = eye[1] * RAY_CAP;
    let distance = if ray[1] < -DOWNWARD {
        (eye[1] - WATER_HEIGHT) / ray[1].abs()
    } else {
        cap
    };
    let distance = native_min(cap, native_max(0.0, distance));
    [
        ray[0] * distance + eye[0],
        WATER_HEIGHT,
        ray[2] * distance + eye[2],
    ]
}

fn light_box_from_footprint(corners: [[f32; 3]; 4], middle: [f32; 3], light: [f32; 3]) -> LightBox {
    let centre = [snap10(middle[0]), WATER_HEIGHT, snap10(middle[2])];
    let fit = normalize([light[0], 0.0, light[2]]);
    let fit_back = [-fit[0], -fit[1], -fit[2]];
    let forward = normalize(light);
    let back = [-forward[0], -forward[1], -forward[2]];
    let mut distance = dot(fit_back, subtract(corners[0], centre));
    for corner in &corners[1..] {
        distance = native_max(dot(fit_back, subtract(*corner, centre)), distance);
    }
    distance += LIGHT_BOX_BACKOFF;
    let eye = [
        centre[0] + back[0] * distance,
        centre[1] + back[1] * distance,
        centre[2] + back[2] * distance,
    ];
    let raw_forward = subtract(centre, eye);
    let raw_right = cross([0.0, 1.0, 0.0], raw_forward);
    let raw_up = cross(raw_forward, raw_right);
    let basis = [raw_right, raw_up, raw_forward].map(normalize);
    let translation = basis.map(|axis| -dot(axis, eye));

    let projected: [[f32; 3]; 4] = corners.map(|corner| {
        std::array::from_fn(|axis| {
            corner[1] * basis[axis][1]
                + corner[0] * basis[axis][0]
                + corner[2] * basis[axis][2]
                + translation[axis]
        })
    });
    let mut min = [0.0; 3];
    let mut max = [0.0; 3];
    for (axis, order) in [[0, 2, 3, 1], [2, 0, 3, 1], [2, 0, 3, 1]]
        .into_iter()
        .enumerate()
    {
        min[axis] = projected[order[0]][axis];
        max[axis] = min[axis];
        for index in &order[1..] {
            min[axis] = native_min(projected[*index][axis], min[axis]);
            max[axis] = native_max(projected[*index][axis], max[axis]);
        }
    }
    LightBox {
        min: min.map(|value| snap10(value - LIGHT_BOX_PAD)),
        max: max.map(|value| snap10(value + LIGHT_BOX_PAD)),
        basis,
        eye,
    }
}

fn native_min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

fn native_max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

fn snap10(value: f32) -> f32 {
    let integer = if (-2_147_483_648.0..2_147_483_648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    };
    (integer / 10 * 10) as f32
}

impl LightBox {
    pub fn view_projection(&self) -> [[f32; 4]; 4] {
        let [right, up, forward] = self.basis;
        let view = [
            [right[0], up[0], forward[0], 0.0],
            [right[1], up[1], forward[1], 0.0],
            [right[2], up[2], forward[2], 0.0],
            [
                -dot(right, self.eye),
                -dot(up, self.eye),
                -dot(forward, self.eye),
                1.0,
            ],
        ];
        let (l, r) = (self.min[0], self.max[0]);
        let (b, t) = (self.min[1], self.max[1]);
        let (n, f) = (self.min[2], self.max[2]);
        let ortho = [
            [2.0 / (r - l), 0.0, 0.0, 0.0],
            [0.0, 2.0 / (t - b), 0.0, 0.0],
            [0.0, 0.0, 1.0 / (f - n), 0.0],
            [(l + r) / (l - r), (t + b) / (b - t), -n / (f - n), 1.0],
        ];
        multiply(view, ortho)
    }

    pub fn texture_matrix(&self) -> [[f32; 4]; 4] {
        let bias = [
            [0.5, 0.0, 0.0, 0.0],
            [0.0, -0.5, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.5, 0.5, 0.0, 1.0],
        ];
        multiply(self.view_projection(), bias)
    }
}

pub fn draws_shadows(camera: &Camera) -> bool {
    camera.height < camera.defines.shadows[0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Half,
    Full,
}

impl Screen {
    pub fn size(self, view: [u32; 2]) -> [u32; 2] {
        match self {
            Self::Half => view.map(|side| side.div_ceil(2)),
            Self::Full => view,
        }
    }
}

pub fn bytes(size: [u32; 2], screen: Screen) -> u64 {
    use viewer_gpu::gpu_contract::{pixels, texel_bytes};
    let buffers = pixels(screen.size(size)) * (2 * texel_bytes(BUFFER_FORMAT) + texel_bytes(super::shadow_blur::DEPTH_FORMAT));
    buffers + pixels([DEPTH_MAP_SIZE; 2]) * (texel_bytes(DEPTH_MAP_FORMAT) + texel_bytes(DEPTH_FORMAT))
}

pub fn texel_reads(
    compiled: &shader_pipeline::Compiled,
    slot: u32,
    technique: &str,
) -> Option<String> {
    let why = shader_pipeline::texel::by_texel(
        &compiled.pixel.wgsl,
        shader_pipeline::binding(slot, content_reader_gui::pdxshader::program::Stage::Pixel),
        "shadow buffer",
    )?;
    Some(format!(
        "half-size shadow buffer not used: the {technique} technique {why}"
    ))
}

pub fn stages(camera: &Camera, shadows_enabled: bool) -> [bool; 2] {
    let casters = shadows_enabled && draws_shadows(camera);
    [casters, casters || camera.height < camera.defines.fog[0]]
}

struct Buffers {
    depth_map: Option<wgpu::TextureView>,
    depth_map_depth: Option<wgpu::TextureView>,
    buffer: wgpu::TextureView,
    buffer_depth: wgpu::TextureView,
    scratch: wgpu::TextureView,
    size: [u32; 2],
    screen: Screen,
    content: Cell<Content>,
    cleared: Cell<bool>,
    depth_map_held: RefCell<Held>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CasterId(u64);

impl CasterId {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CasterKey {
    light: [[u32; 4]; 4],
    camera: Camera,
    viewport: [u32; 2],
    offsets: Vec<u32>,
    casters: Vec<CasterId>,
    arrows: bool,
}

impl CasterKey {
    pub fn new(
        light: [[f32; 4]; 4],
        camera: Camera,
        viewport: [u32; 2],
        offsets: &[f32],
        casters: Vec<CasterId>,
        arrows: bool,
    ) -> Self {
        Self {
            light: light.map(|row| row.map(f32::to_bits)),
            camera,
            viewport,
            offsets: offsets.iter().map(|offset| offset.to_bits()).collect(),
            casters,
            arrows,
        }
    }
}

#[expect(clippy::large_enum_variant, reason = "one value per shadow pass, held in place in its cell and never moved in bulk")]
#[derive(Debug, Default, PartialEq)]
enum Held {
    #[default]
    Unknown,
    Clear,
    Drawn(CasterKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ready {
    Draw,
    Keep,
    Clear,
    Nothing,
}

impl Held {
    fn ready(&mut self, casters: Option<(CasterKey, bool)>) -> Ready {
        match casters {
            None if *self == Held::Clear => Ready::Nothing,
            None => {
                *self = Held::Clear;
                Ready::Clear
            }
            Some((key, true)) if matches!(self, Held::Drawn(held) if *held == key) => Ready::Keep,
            Some((key, _)) => {
                *self = Held::Drawn(key);
                Ready::Draw
            }
        }
    }
}

impl Buffers {
    fn new(device: &wgpu::Device, size: [u32; 2], screen: Screen) -> Self {
        let target = |label, format, extent, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let attachment =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let screen_extent = extent(screen.size(size));
        Self {
            depth_map: None,
            depth_map_depth: None,
            buffer: target("shadow buffer", BUFFER_FORMAT, screen_extent, attachment),
            buffer_depth: target(
                "shadow buffer (z)",
                super::shadow_blur::DEPTH_FORMAT,
                screen_extent,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ),
            scratch: target(
                "shadow buffer (blur)",
                BUFFER_FORMAT,
                screen_extent,
                attachment,
            ),
            size,
            screen,
            content: Cell::new(Content::next()),
            cleared: Cell::new(false),
            depth_map_held: RefCell::default(),
        }
    }

    fn prepare_casters(&mut self, device: &wgpu::Device, [casters, receivers]: [bool; 2]) {
        let target = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent([DEPTH_MAP_SIZE; 2]),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            }).create_view(&Default::default())
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if casters || receivers {
            self.depth_map.get_or_insert_with(|| target(
                "shadow depth map", DEPTH_MAP_FORMAT, attachment | wgpu::TextureUsages::TEXTURE_BINDING,
            ));
        }
        if casters {
            self.depth_map_depth.get_or_insert_with(|| target(
                "shadow depth map (z)", DEPTH_FORMAT, attachment,
            ));
        }
    }

    fn depth_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        load: wgpu::LoadOp<f32>,
    ) -> Option<wgpu::RenderPass<'a>> {
        let color = self.depth_map.as_ref()?;
        Some(encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shadow depth map"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: match load {
                        wgpu::LoadOp::Clear(_) => wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        wgpu::LoadOp::Load => wgpu::LoadOp::Load,
                        wgpu::LoadOp::DontCare(value) => wgpu::LoadOp::DontCare(value),
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: self.depth_map_depth.as_ref().map(|view| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }))
    }

    fn buffer_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        load: wgpu::LoadOp<f32>,
        query_set: Option<&'a wgpu::QuerySet>,
    ) -> wgpu::RenderPass<'a> {
        encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shadow buffer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.buffer,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: match load {
                        wgpu::LoadOp::Clear(_) => wgpu::LoadOp::Clear(BUFFER_CLEAR),
                        wgpu::LoadOp::Load => wgpu::LoadOp::Load,
                        wgpu::LoadOp::DontCare(value) => wgpu::LoadOp::DontCare(value),
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.buffer_depth,
                depth_ops: Some(wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: query_set,
            multiview_mask: None,
        })
    }

    fn changed(&self) {
        self.content.set(Content::next());
        self.cleared.set(false);
    }

    fn clear_buffer(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.cleared.replace(true) {
            drop(self.buffer_pass(encoder, wgpu::LoadOp::Clear(1.0), None));
            self.content.set(Content::next());
        }
    }

    fn ready_depth_map(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        casters: Option<(CasterKey, bool)>,
    ) -> bool {
        if self.depth_map.is_none() {
            return false;
        }
        let ready = self.depth_map_held.borrow_mut().ready(casters);
        if matches!(ready, Ready::Draw | Ready::Clear) {
            drop(self.depth_pass(encoder, wgpu::LoadOp::Clear(1.0)));
        }
        let record = |name| viewer_runtime::view_record::add("map scene", name, 1);
        match ready {
            Ready::Draw => record("shadow_casters_drawn"),
            Ready::Keep => record("shadow_casters_kept"),
            Ready::Clear | Ready::Nothing => {}
        }
        ready == Ready::Draw
    }
}

#[derive(Clone, Copy)]
pub struct Prepared {
    pub texture_matrix: [[f32; 4]; 4],
    pub view_projection: [[f32; 4]; 4],
}

pub struct ShadowPass {
    clear_view: wgpu::TextureView,
    compiled_blur: super::shadow_blur::Blur,
    buffers: Option<Buffers>,
    drawn: Cell<bool>,
}

impl ShadowPass {
    pub fn new(
        device: &wgpu::Device,
        effect: &Arc<shader_pipeline::library::Effect>,
    ) -> io::Result<Self> {
        if !device
            .features()
            .contains(wgpu::Features::FLOAT32_FILTERABLE)
        {
            return Err(io::Error::other(
                "Map shader shadow receivers: 1 refused pass: native R32Float linear sampling requires FLOAT32_FILTERABLE",
            ));
        }
        let clear = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow buffer (clear value)"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: BUFFER_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let clear_view = clear.create_view(&Default::default());
        Ok(Self {
            clear_view,
            compiled_blur: super::shadow_blur::Blur::new(device, effect)?,
            buffers: None,
            drawn: Cell::new(false),
        })
    }

    pub fn release(&mut self) {
        self.buffers = None;
    }

    pub fn sized(&self, size: [u32; 2], screen: Screen, [casters, receivers]: [bool; 2]) -> bool {
        self.buffers.as_ref().is_some_and(|b| {
            b.size == size && b.screen == screen
                && (!(casters || receivers) || b.depth_map.is_some())
                && (!casters || b.depth_map_depth.is_some())
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2], screen: Screen, stages: [bool; 2]) {
        if self.buffers.as_ref().is_none_or(|b| b.size != size || b.screen != screen) {
            self.buffers = Some(Buffers::new(device, size, screen));
        }
        self.buffers.as_mut().expect("shadow screen targets").prepare_casters(device, stages);
    }

    pub fn screen(&self) -> Option<Screen> {
        self.buffers.as_ref().map(|buffers| buffers.screen)
    }

    pub fn texel_reads(&self) -> impl Iterator<Item = &str> {
        self.compiled_blur.texel_reads()
    }

    pub fn abandon(&self) {
        if let Some(buffers) = &self.buffers {
            buffers.changed();
            *buffers.depth_map_held.borrow_mut() = Held::Unknown;
        }
    }

    pub fn prepare(
        &self,
        frame: &FrameConstants,
        camera: Camera,
        viewport: [u32; 2],
    ) -> Option<Prepared> {
        self.buffers.as_ref()?;
        let direction = light_direction(camera, frame);
        let light = light_box(camera, viewport, direction)?;
        let matrix = light.texture_matrix();
        Some(Prepared {
            texture_matrix: matrix,
            view_projection: light.view_projection(),
        })
    }

    pub fn depth_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        load: wgpu::LoadOp<f32>,
    ) -> Option<wgpu::RenderPass<'a>> {
        self.buffers.as_ref()?.depth_pass(encoder, load)
    }

    pub fn ready_depth_map(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        casters: Option<(CasterKey, bool)>,
    ) -> bool {
        self.buffers
            .as_ref()
            .is_some_and(|buffers| buffers.ready_depth_map(encoder, casters))
    }

    pub fn prepass_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        load: wgpu::LoadOp<f32>,
        query: Option<(&'a wgpu::QuerySet, u32)>,
    ) -> Option<crate::shader_scene::SurfacePass<'a>> {
        let pass = self
            .buffers
            .as_ref()?
            .buffer_pass(encoder, load, query.map(|(set, _)| set));
        Some(crate::shader_scene::SurfacePass::new(
            pass,
            query.map(|(_, index)| index),
        ))
    }

    pub fn blur(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        height: f32,
        mark: &mut impl FnMut(&mut wgpu::CommandEncoder, &'static str),
    ) -> io::Result<()> {
        let Some(buffers) = &self.buffers else {
            return Ok(());
        };
        for (axis, (source, target, label)) in [
            (&buffers.buffer, &buffers.scratch, "shadow_blur_horizontal"),
            (&buffers.scratch, &buffers.buffer, "shadow_blur_vertical"),
        ]
        .into_iter()
        .enumerate()
        {
            let bindings = self.compiled_blur.bindings(
                arena,
                axis,
                &super::shadow_blur::constants(buffers.size[axis], height),
                source,
            )?;
            let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: (axis == 1).then_some(
                    wgpu::RenderPassDepthStencilAttachment {
                        view: &buffers.buffer_depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    },
                ),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.compiled_blur.render(&mut pass, axis, &bindings);
            drop(pass);
            mark(encoder, label);
        }
        self.drawn.set(true);
        buffers.changed();
        Ok(())
    }

    pub fn finish_receivers(&self) {
        self.drawn.set(true);
        if let Some(buffers) = &self.buffers {
            buffers.changed();
        }
    }

    pub fn clear_stand_in(&self, encoder: &mut wgpu::CommandEncoder) {
        self.drawn.set(false);
        if let Some(buffers) = &self.buffers {
            buffers.clear_buffer(encoder);
        }
        encoder
            .counted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow buffer (clear value)"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.clear_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(BUFFER_CLEAR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
    }

    pub fn caster_texture(&self) -> Option<&wgpu::TextureView> {
        self.buffers.as_ref()?.depth_map.as_ref()
    }

    pub fn lit_texture(&self) -> &wgpu::TextureView {
        match (self.drawn.get(), &self.buffers) {
            (true, Some(buffers)) => &buffers.buffer,
            _ => &self.clear_view,
        }
    }

    pub fn refraction_sampled(&self) -> Sampled<'_> {
        let buffers = self.buffers.as_ref().expect("resized before rendering");
        Sampled {
            view: &buffers.buffer,
            content: Some(buffers.content.get()),
        }
    }

    pub fn drawn(&self) -> bool {
        self.drawn.get()
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length == 0.0 {
        return v;
    }
    [v[0] / length, v[1] / length, v[2] / length]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn subtract(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = subtract(a, b);
    dot(d, d)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn multiply(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for (row, values) in out.iter_mut().enumerate() {
        for (column, value) in values.iter_mut().enumerate() {
            *value = a[row][1] * b[1][column]
                + a[row][0] * b[0][column]
                + a[row][2] * b[2][column]
                + a[row][3] * b[3][column];
        }
    }
    out
}

