use super::{Dice, Read, chosen, lay, made_parts, made_texts, of_windows, windows};
use crate::tell::{Teller, word};
use std::{fs, io, sync::Arc};
use viewer_gpu::gpu_contract::{self, SeaBed, Targets};
use viewer_native_gui::{
    anchored,
    free_icons::Present,
    lazy_icons::LazyTextures,
    native_gui::{Part, Sheets as _},
    native_shader::draw,
    sprites::{self, Batch, IconTextures, Placed, SpritePass, Zoom},
};

pub struct Card { pub device: wgpu::Device, pub queue: wgpu::Queue }

pub fn open() -> io::Result<Card> {
    let instance = shader_pipeline::gpu::instance();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = gpu_contract::select_adapter(&adapters, None)?;
    eprintln!("{:?}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&gpu_contract::map_device_descriptor(&adapter))).map_err(io::Error::other)?;
    Ok(Card { device, queue })
}

/// What a picture is made of, as the other side reads it, and the batch that this side draws.
struct Scene { lines: Vec<String>, batch: Batch }

pub struct Group<'a> { read: &'a Read, pub gui: viewer_native_gui::native_resources::GuiResources, images: Vec<viewer_gpu::textures::GuiSource>, textures: IconTextures, pub pass: SpritePass, lazy: Arc<LazyTextures> }

impl<'a> Group<'a> {
    pub fn open(card: &Card, read: &'a Read, assets: &viewer_native_gui::native_gui::Assets) -> io::Result<Self> {
        let (gui, images) = read.load(assets)?;
        let textures = IconTextures::from_sources(&card.device, &card.queue, &images)?;
        let lazy = LazyTextures::new();
        let pass = SpritePass::new(&card.device, &card.queue, &textures, &lazy, gpu_contract::OUTPUT_FORMAT)?;
        Ok(Self { read, gui, images, textures, pass, lazy })
    }
    fn scene(&self) -> Scene { Scene { lines: Vec::new(), batch: Batch::default() } }
    fn teller(&self) -> Teller<'_> { Teller { images: &self.images, shift: 0 } }

    fn layer(&self, scene: &mut Scene, layer: u64) { scene.lines.push(format!("layer {layer}")); scene.batch.at_layer(layer) }
    fn parts(&self, scene: &mut Scene, origin: [i32; 2], parts: &[Part]) {
        scene.lines.push(format!("origin {} {}", origin[0], origin[1]));
        let assets = self.read.assets(&self.gui);
        for part in parts { scene.lines.push(self.teller().part(part)); if draw::emit(part, origin, &assets, &mut scene.batch).is_err() { scene.lines.push("refused".into()) } }
    }
    /// Pictures drawn without the game's shaders, by the app's own.
    fn plain(&self, scene: &mut Scene, names: &[Vec<u8>], dice: &mut Dice, count: usize) {
        let own = Batch::default();
        let mut own = own;
        own.at_layer(sprites::layer(1, 5, 1));
        for _ in 0..count {
            let Some(sheet) = self.gui.sheet(&names[dice.below(names.len() as u64) as usize]) else { continue };
            if sheet.texture == sprites::NO_TEXTURE { continue }
            let at = [dice.between(-20.0, 700.0), dice.between(-20.0, 500.0)];
            let size = [dice.between(3.0, 160.0), dice.between(3.0, 90.0)];
            let color = [dice.unit(), dice.unit(), dice.unit(), if dice.below(5) == 0 { -0.7 } else { dice.unit() }];
            let mut own_quad = None;
            match dice.below(4) {
                0 => own.scaled(sheet, dice.below(4) as u32, at, size, color),
                1 => own.bar(sheet, at, size, dice.between(0.0, 170.0), if dice.below(2) == 0 { 0.0 } else { dice.between(-3.0, 3.0) }, color),
                2 => own.cell(sheet.texture, at, size, [0.1, 0.2, 0.8, 0.9], color),
                _ => { own.scaled(sheet, 0, at, sheet.frame_size(), [1.0; 4]); own_quad = Some(dice.unit()) }
            }
            if let (Some(shade), Some(last)) = (own_quad, own.quads.last_mut()) { last.shade = shade }
        }
        for quad in &own.quads { scene.lines.push(self.teller().quad(quad)); let layer = quad.layer; scene.batch.at_layer(layer); scene.batch.push(quad.clone()) }
    }
    fn present(&self, scene: &mut Scene, from: usize, present: Present) {
        scene.lines.push(format!("present {from} {:08x} {:08x} {:08x} {:08x} {}", present.pivot[0].to_bits(), present.pivot[1].to_bits(), present.scale.to_bits(), present.alpha.to_bits(), present.rank));
        for quad in &mut scene.batch.quads[from..] { quad.present = Some(present) }
    }
    fn zoom(&self, scene: &mut Scene, from: usize, zoom: Zoom) {
        scene.lines.push(format!("zoom {from} {:08x} {:08x} {:08x} {:08x} {:08x}", zoom.pivot[0].to_bits(), zoom.pivot[1].to_bits(), zoom.scale.to_bits(), zoom.shift[0].to_bits(), zoom.shift[1].to_bits()));
        for quad in &mut scene.batch.quads[from..] { quad.zoom = Some(zoom) }
    }
    fn shift(&self, scene: &mut Scene, from: usize, step: [i32; 2]) {
        scene.lines.push(format!("shift {from} {} {}", step[0], step[1]));
        for quad in &mut scene.batch.quads[from..] { anchored::shift(quad, step) }
    }

    fn draw(&mut self, card: &Card, name: &str, scene: Scene, size: [u32; 2], scale: f32, mode: u32, raw: Option<&str>, out: &mut Vec<String>) -> io::Result<()> {
        let (device, queue) = (&card.device, &card.queue);
        let arena = shader_pipeline::gpu::Arena::new(device);
        self.pass.set_layer(mode != 0);
        self.pass.sync(device, queue);
        self.pass.upload(device, queue, &arena, &scene.batch, size, scale);
        arena.flush(queue);
        queue.submit(self.pass.bake_buffers());
        let mut encoder = device.create_command_encoder(&Default::default());
        let texture;
        let clear = |encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView| {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.2, g: 0.4, b: 0.6, a: 1.0 }), store: wgpu::StoreOp::Store } })], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None });
        };
        let own = |size: [u32; 2]| device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: gpu_contract::OUTPUT_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let mut shown = size;
        match mode {
            0 => {
                let targets = Targets::new(device, size, size, 1, SeaBed::Full);
                clear(&mut encoder, targets.output_view());
                self.pass.draw(&mut encoder, &targets);
                texture = targets.output().clone();
            }
            1 => { texture = own(size); self.pass.draw_layer(&mut encoder, &texture.create_view(&Default::default()), size).map_err(io::Error::other)? }
            _ => {
                shown = [size[0] + 40, size[1] + 10];
                texture = own(shown);
                let view = texture.create_view(&Default::default());
                clear(&mut encoder, &view);
                let placed = Placed { origin: [-13, 21], size, clip: [5, 9, size[0] - 60, size[1] - 33], target: shown };
                self.pass.draw_placed(&mut encoder, &view, placed).map_err(io::Error::other)?;
            }
        }
        queue.submit([encoder.finish()]);
        let pixels = gpu_contract::read_texture(device, queue, &texture, 4)?;
        out.push(format!("picture {name} {} {} {:08x} {mode} {} {}", size[0], size[1], scale.to_bits(), shown[0], shown[1]));
        out.extend(scene.lines);
        out.push(format!("pixels {}", super::digest(&pixels)));
        for (why, count) in &self.pass.native_refusals { out.push(format!("told {count} {}", word(why.as_bytes()))) }
        if let Some(folder) = raw { fs::write(format!("{folder}/{}.raw", name.replace(['/', ':'], "_")), &pixels)? }
        let _ = (&self.textures, &self.lazy);
        Ok(())
    }
}

fn random_present(dice: &mut Dice, rank: u32) -> Present { Present { pivot: [dice.between(0.0, 600.0), dice.between(0.0, 400.0)], scale: dice.between(0.6, 1.0), alpha: if dice.below(4) == 0 { 1.0 } else { dice.between(0.01, 1.0) }, rank } }

pub fn pictures(read: &Read, part: &str, raw: Option<&str>, out: &mut Vec<String>) -> io::Result<()> {
    let (at, of) = part.split_once('/').unwrap();
    let (at, of): (usize, usize) = (at.parse().unwrap(), of.parse().unwrap());
    let card = open()?;
    let roots: Vec<_> = windows(read, 1).into_iter().skip(at).step_by(of).collect();
    let mut dice = Dice(at as u64 + 99);
    let mut names = chosen(read, 12);
    for roots in roots.chunks(24) {
        let mut assets = of_windows(read, roots);
        let some: Vec<Vec<u8>> = (0..12).map(|_| names[dice.below(names.len() as u64) as usize].clone()).collect();
        assets.sprites.extend(some.iter().cloned());
        let fonts: Vec<Vec<u8>> = read.registry.fonts.fonts().iter().map(|font| font.facts.name.clone()).collect();
        let font = fonts[dice.below(fonts.len() as u64) as usize].clone();
        assets.fonts.insert(font.clone());
        out.push("group".into());
        for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
        let mut group = Group::open(&card, read, &assets)?;
        for (turn, root) in roots.iter().enumerate() {
            let layout = { let own = read.assets(&group.gui); lay(root, &own, 0.4 + turn as f32 * 0.17) };
            let Ok(layout) = layout else { continue };
            let mut scene = group.scene();
            group.layer(&mut scene, sprites::layer(2, turn as u32, 3));
            group.parts(&mut scene, [turn as i32 * 3 - 20, 4], &layout.parts);
            let scale = [1.0, 0.75, 1.5, 1.0][turn % 4];
            group.draw(&card, &format!("window/{}/{at}", word(root.path.as_bytes())), scene, [800, 600], scale, [0, 1, 0, 2][turn / 2 % 4], raw, out)?;
        }
        for turn in 0..4 {
            let mut scene = group.scene();
            let own = read.assets(&group.gui);
            let mut from = Vec::new();
            for (at, name) in some.iter().enumerate().take(6 + turn) {
                from.push(scene.batch.quads.len());
                group.layer(&mut scene, sprites::hovered_layer((at % 5) as i8 - 2, at % 3 == 0, at as u32, (at % 32) as u32));
                group.parts(&mut scene, [at as i32 * 40, 12], &made_parts(name, &own, &mut dice));
            }
            group.parts(&mut scene, [0, 0], &made_texts(&font, &own, Some(&some[0]), Some(&some[1]), &mut dice));
            if turn != 1 { group.plain(&mut scene, &some, &mut dice, 30) }
            drop(own);
            match turn {
                0 => {}
                1 | 2 => for (rank, &from) in from.iter().enumerate() { let present = random_present(&mut dice, (rank * 7 % 13) as u32); group.present(&mut scene, from, present) },
                _ => {
                    let zoom = Zoom { pivot: [dice.between(0.0, 600.0), 200.0], scale: dice.between(0.8, 1.3), shift: [dice.between(-9.0, 9.0), 3.5] };
                    group.zoom(&mut scene, from[2], zoom);
                    group.shift(&mut scene, from[4], [dice.below(30) as i32 - 9, 17]);
                }
            }
            group.draw(&card, &format!("made/{at}/{turn}/{}", out.len()), scene, [900, 640], [1.0, 1.0, 1.25, 0.8][turn], u32::from(turn == 1), raw, out)?;
        }
        names.rotate_left(5);
    }
    Ok(())
}
