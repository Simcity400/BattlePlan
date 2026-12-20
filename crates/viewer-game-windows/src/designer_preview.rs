//! A still of the recorded unit in its authored idle pose. The dashboard can
//! open this window without loading a map, camera or a map render pass.
use content_reader_image::native::Decode;
use content_reader_layers::ResolvedLayers;
use dashboard_text::catalogue::CachedResult;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use content_reader_image::{Rgba8Image, dds::Texture, rgba::dds_base};
use content_reader_mesh::mesh::{self, MeshProducts, Transform};
use replay_country_names::equipment_countries;
use std::{io, sync::Mutex};
use viewer_unit_models::unit_models::candidates;

pub(super) struct Selection<'a> {
    pub model: &'a str,
    pub unit: &'a str,
    pub sprite: Option<&'a str>,
    pub owner: u32,
    pub tag: &'a str,
}

#[derive(Default)]
struct LastImage(Mutex<Option<(String, Texture)>>);

pub(super) fn roster(layers: &ResolvedLayers) -> io::Result<std::sync::Arc<mesh::Roster>> {
    layers.derived::<CachedResult<mesh::Roster>>().get_or_init(|| mesh::Roster::read(layers))
}

pub(super) fn image(layers: &ResolvedLayers, decode: Decode, frame: &DecodedFrame, key: Selection<'_>) -> io::Result<Texture> {
    let roster = roster(layers)?;
    let job = roster.descriptor_job();
    let view = job.view();
    let entity = if !key.model.is_empty() && view.has_entity(key.model) {
        key.model.to_owned()
    } else {
        let slot = frame.complete::<tables::CountryLinks>().ok().and_then(|links| links.iter().find(|row| row.id == key.owner)).map(|row| row.canonical_slot);
        let countries = equipment_countries::read(frame).ok();
        let country = countries.as_ref().and_then(|all| all.get(&slot?));
        let cosmetic = country.map(|c| c.cosmetic.as_str());
        let culture = country.and_then(|c| c.graphical_culture.as_deref());
        candidates(cosmetic, Some(key.tag), culture, key.unit, key.sprite)
            .into_iter()
            .find(|(_, name)| view.has_entity(name))
            .map(|(_, name)| name)
            .ok_or_else(|| io::Error::other(format!("No model for {} {}", key.tag, key.unit)))?
    };
    let cache = layers.derived::<LastImage>();
    let mut last = cache.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((name, texture)) = &*last && *name == entity {
        return Ok(texture.clone());
    }
    let mut parts = Vec::new();
    collect(layers, decode, view, &entity, Transform::IDENTITY, &mut Vec::new(), &mut parts)?;
    let texture = portrait(&parts, 512)?;
    *last = Some((entity, texture.clone()));
    Ok(texture)
}

pub(super) fn thumbnail(layers: &ResolvedLayers, decode: Decode, name: &str) -> io::Result<Texture> {
    let roster = roster(layers)?;
    let job = roster.descriptor_job();
    let mut parts = Vec::new();
    collect(layers, decode, job.view(), name, Transform::IDENTITY, &mut Vec::new(), &mut parts)?;
    portrait(&parts, 96)
}

struct Part {
    image: Rgba8Image,
    points: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

fn collect(layers: &ResolvedLayers, decode: Decode, view: mesh::DescriptorView<'_>, name: &str, parent: Transform, ancestors: &mut Vec<String>, parts: &mut Vec<Part>) -> io::Result<()> {
    if ancestors.iter().any(|ancestor| ancestor == name) {
        return Err(io::Error::other(format!("Cyclic model attachment at {name}")));
    }
    let entity = view.resolve_entity(name).ok_or_else(|| io::Error::other(format!("No mesh for {name}")))?;
    let file = &entity.definition.file;
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    let tree = mesh::parse_in(layers, file)?;
    let model = mesh::read_tree(&tree)?;
    let idle = entity.animation.map(|animation| mesh::read_animation_in(layers, &animation.file)).transpose()?;
    let palette = idle.as_ref().map(|anim| model.palette(anim, 0)).unwrap_or_default();
    let placement = parent.compose(&Transform::from_trs([0.0; 3], [0.0, 0.0, 0.0, 1.0], entity.scale));
    for shape in model.lods().into_iter().next().unwrap_or_default() {
        for sub in &shape.meshes {
            let material = entity.definition.material(&shape.name, sub);
            if material.shader.as_deref() == Some("Collision") || material.diffuse.is_empty() || sub.uv0.len() != sub.positions.len() {
                continue;
            }
            let path = layers.texture_index()?.resolve(folder, &material.diffuse)?;
            let image = dds_base(viewer_gpu::textures::load_file(&path, &|path| layers.read_uncovered_path(path), decode)?)?;
            let points = sub.positions.iter().enumerate().map(|(at, &point)| {
                let mut posed = [0.0; 3];
                let mut total = 0.0;
                if let Some(skin) = &sub.skin {
                    for (joint, weight) in skin.influences(at) {
                        if let Some(transform) = palette.get(joint as usize) {
                            let p = transform.transform_point(point);
                            for i in 0..3 {
                                posed[i] += p[i] * weight;
                            }
                            total += weight;
                        }
                    }
                }
                let [x, y, z] = placement.transform_point(if total > 0.0 { posed.map(|v| v / total) } else { point });
                // Unit meshes face down the negative Z axis in the idle pose.
                let (sin, cos) = (std::f32::consts::PI + 0.46).sin_cos();
                let depth = z * cos + x * sin;
                [z * sin - x * cos, -y + depth * 0.16, depth + y * 0.16]
            }).collect();
            parts.push(Part { image, points, uv: sub.uv0.clone(), indices: sub.indices.clone() });
        }
    }
    ancestors.push(name.to_owned());
    for attachment in entity.attachments {
        let joint = idle.as_ref().and_then(|anim| model.pose(anim, 0, &attachment.joint)).or_else(|| model.bind_pose(&attachment.joint));
        if let Some(joint) = joint {
            collect(layers, decode, view, &attachment.entity, placement.compose(&joint), ancestors, parts)?;
        }
    }
    ancestors.pop();
    Ok(())
}

fn portrait(parts: &[Part], side: usize) -> io::Result<Texture> {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for p in parts.iter().flat_map(|part| &part.points) {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    let span = (high[0] - low[0]).max(high[1] - low[1]);
    if !span.is_finite() || span <= 0.0 {
        return Err(io::Error::other("Model has no drawable surface"));
    }
    let centre = [0, 1].map(|i| (low[i] + high[i]) * 0.5);
    let extent = side as f32 * 0.80;
    let scale = extent / span;
    let mut image = render(parts, side, centre, scale)?;
    // An attachment rig can have a tiny helper triangle far below its units.
    // Fit to painted pixels if that geometry displaced the visible model.
    let mut first = [side; 2];
    let mut last = [0; 2];
    for (at, pixel) in image.pixels.chunks_exact(4).enumerate() {
        if pixel[3] != 0 {
            for (axis, value) in [at % side, at / side].into_iter().enumerate() {
                first[axis] = first[axis].min(value);
                last[axis] = last[axis].max(value + 1);
            }
        }
    }
    if last[0] == 0 {
        return Err(io::Error::other("Model has no visible surface"));
    }
    let painted = (last[0] - first[0]).max(last[1] - first[1]) as f32;
    if painted + 1.0 < extent {
        let focus = [0, 1].map(|i| centre[i] + ((first[i] + last[i]) as f32 - side as f32) * 0.5 / scale);
        image = render(parts, side, focus, scale * extent / painted)?;
    }
    Ok(Texture::from_rgba8(image))
}

fn render(parts: &[Part], side: usize, centre: [f32; 2], scale: f32) -> io::Result<Rgba8Image> {
    let mut pixels = vec![0; side * side * 4];
    let mut depths = vec![f32::NEG_INFINITY; side * side];
    for part in parts {
        let projected: Vec<_> = part.points.iter().map(|p| {
            let project = |i: usize| (p[i] - centre[i]) * scale + side as f32 * 0.5;
            [project(0), project(1), p[2] * scale]
        }).collect();
        for tri in part.indices.chunks_exact(3) {
            let indices = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if indices.iter().any(|&i| i >= projected.len()) {
                return Err(io::Error::other("Model has an invalid triangle index"));
            }
            let [a, b, c] = indices.map(|i| projected[i]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            if area.abs() <= f32::EPSILON {
                continue;
            }
            let dz_dx = ((b[2] - a[2]) * (c[1] - a[1]) - (c[2] - a[2]) * (b[1] - a[1])) / area;
            let dz_dy = ((c[2] - a[2]) * (b[0] - a[0]) - (b[2] - a[2]) * (c[0] - a[0])) / area;
            let light = (0.6 + 0.4 * dz_dx + 0.7 * dz_dy) / (1.0 + dz_dx * dz_dx + dz_dy * dz_dy).sqrt();
            let shade = 0.73 + 0.53 * light.max(0.0);
            let range = |i: usize| (a[i].min(b[i]).min(c[i]) as usize)..(a[i].max(b[i]).max(c[i]).ceil() as usize).min(side);
            for y in range(1) {
                for x in range(0) {
                    let dx = x as f32 + 0.5 - a[0];
                    let dy = y as f32 + 0.5 - a[1];
                    let u = (dx * (c[1] - a[1]) - dy * (c[0] - a[0])) / area;
                    let v = (dy * (b[0] - a[0]) - dx * (b[1] - a[1])) / area;
                    let pos = y * side + x;
                    let depth = a[2] + dx * dz_dx + dy * dz_dy;
                    if u < 0.0 || v < 0.0 || u + v > 1.0 || depth <= depths[pos] {
                        continue;
                    }
                    let [ta, tb, tc] = indices.map(|i| part.uv[i]);
                    let sample = |i: usize, n: u32| {
                        let t = ta[i] * (1.0 - u - v) + tb[i] * u + tc[i] * v;
                        (t.rem_euclid(1.0) * n as f32) as usize % n as usize
                    };
                    let texel = sample(1, part.image.height) * part.image.width as usize + sample(0, part.image.width);
                    for channel in 0..3 {
                        pixels[4 * pos + channel] = (part.image.pixels[4 * texel + channel] as f32 * shade) as u8;
                    }
                    pixels[4 * pos + 3] = 255;
                    depths[pos] = depth;
                }
            }
        }
    }
    Ok(Rgba8Image { width: side as u32, height: side as u32, pixels })
}
