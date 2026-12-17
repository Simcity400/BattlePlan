use super::*;
use content_reader_gui::gui::native::{resources::SHIELD_OVERLAY_EFFECT, sprites::SpriteKind};
use content_reader_image::dds;
use shader_pipeline::artwork::Draw;

#[derive(Clone)]
pub struct MaskedShield {
    name: String,
    small: bool,
    effect: Vec<u8>,
    mask: dds::Texture,
    overlay: Option<dds::Texture>,
}

const FLAG_CELL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl MaskedShield {
    pub fn load(
        layers: &ResolvedLayers,
        sprite: &content_reader_gfx::gfx::SpriteType,
        decode: Decode,
    ) -> io::Result<Self> {
        let name = &sprite.name;
        let SpriteKind::MaskedShield { shield, .. } = &sprite.facts.kind else {
            return Err(invalid(format!("{name} is not a maskedShieldType")));
        };
        for (field, value) in [
            ("effectFile", &shield.effect_file),
            ("textureFile2 (its mask)", &shield.texture2),
        ] {
            if value.is_empty() {
                return Err(invalid(format!("{name} declares no {field}")));
            }
        }
        let named = |why: io::Error| invalid(format!("{name}: {why}"));
        let overlay = if shield.texture1.is_empty() {
            None
        } else {
            sprite::optional(layers, &shield.texture1, decode).map_err(named)?
        };
        Ok(Self {
            name: name.clone(),
            small: shield.small,
            effect: shield.effect_file.clone(),
            mask: sprite::load(layers, &shield.texture2, decode).map_err(named)?,
            overlay,
        })
    }

    pub fn small(&self) -> bool {
        self.small
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn overlay(&self) -> io::Result<Option<Rgba8Image>> {
        self.overlay
            .clone()
            .map(content_reader_image::rgba::dds_base)
            .transpose()
    }

    pub fn with_overlay(&self, overlay: Rgba8Image) -> Self {
        Self {
            overlay: Some(dds::Texture::from_rgba8(overlay)),
            ..self.clone()
        }
    }

    pub fn prepare(&self, layers: &ResolvedLayers, decode: Decode) {
        let mut effects = vec![self.effect.as_slice()];
        if self.overlay.is_some() {
            effects.push(SHIELD_OVERLAY_EFFECT.as_bytes());
        }
        for effect in effects {
            let _ = shader_pipeline::artwork::prepare_sprite(layers, effect, decode);
        }
    }

    pub fn draw(
        &self,
        layers: &ResolvedLayers,
        flags: &[&Rgba8Image],
        decode: Decode,
    ) -> io::Result<Vec<Rgba8Image>> {
        let refuse = |why: String| invalid(format!("shield {}: {why}", self.name));
        shader_pipeline::artwork::flag_rectangle_mapped(layers, &self.effect, decode)
            .map_err(refuse)?;
        let drawables = flags
            .iter()
            .map(|flag| self.passes(&dds::Texture::from_rgba8((*flag).clone())))
            .collect();
        shader_pipeline::artwork::render_layers(layers, drawables, decode).map_err(refuse)
    }

    #[expect(clippy::single_range_in_vec_init, reason = "a draw lists the byte ranges of its constants, and each of these uploads one")]
    fn passes(&self, flag: &dds::Texture) -> Vec<Draw> {
        let overlay = self.overlay.as_ref().map_or([0.0; 2], |overlay| {
            [overlay.width, overlay.height].map(|edge| edge as f32)
        });
        let mask = [self.mask.width, self.mask.height].map(|edge| edge as f32);
        let half = [0, 1].map(|axis| (overlay[axis] - mask[axis]) * 0.5);
        let overlay_rect = [0.0, -1.0, overlay[0], overlay[1]];
        let flag_rect = [half[0], half[1] - 1.0, mask[0], mask[1]];
        let low = [0, 1].map(|axis| {
            let rects = [overlay_rect, flag_rect];
            rects
                .iter()
                .map(|rect| rect[axis])
                .fold(f32::INFINITY, f32::min)
                .floor()
        });
        let high = [0, 1].map(|axis| {
            [overlay_rect, flag_rect]
                .iter()
                .map(|rect| rect[axis] + rect[axis + 2])
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil()
        });
        let size = [0, 1].map(|axis| (high[axis] - low[axis]) as u32);
        let matrix = projection(size, low);
        let mut flag_constants = matrix.to_vec();
        flag_constants.extend(FLAG_CELL);
        flag_constants.extend([0.0; 4]);
        let mut passes = vec![Draw {
            effect: self.effect.clone(),
            defines: Vec::new(),
            size,
            vertices: quad(flag_rect),
            constants: vec![(0, flag_constants, vec![0..96])],
            pixel_constants: false,
            textures: vec![(0, Some(flag.clone())), (1, Some(self.mask.clone()))],
        }];
        if let Some(texture) = &self.overlay {
            let mut overlay_constants = matrix.to_vec();
            overlay_constants.extend([1.0; 4]);
            overlay_constants.resize(28, 0.0);
            passes.push(Draw {
                effect: SHIELD_OVERLAY_EFFECT.as_bytes().to_vec(),
                defines: Vec::new(),
                size,
                vertices: quad(overlay_rect),
                constants: vec![(0, overlay_constants, vec![0..104])],
                pixel_constants: true,
                textures: vec![(0, Some(texture.clone())), (1, Some(self.mask.clone()))],
            });
        }
        passes
    }
}

fn projection(size: [u32; 2], low: [f32; 2]) -> [f32; 16] {
    let [w, h] = size.map(|edge| edge as f32);
    [
        2.0 / w,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / h,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        -1.0 - 2.0 * low[0] / w,
        -1.0 - 2.0 * low[1] / h,
        -1.0,
        1.0,
    ]
}

fn quad([x, y, w, h]: [f32; 4]) -> [[f32; 5]; 4] {
    [
        [x, y, 1.0, 0.0, 1.0],
        [x, y + h, 1.0, 0.0, 0.0],
        [x + w, y, 1.0, 1.0, 1.0],
        [x + w, y + h, 1.0, 1.0, 0.0],
    ]
}
