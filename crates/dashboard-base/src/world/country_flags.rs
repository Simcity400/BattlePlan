use crate::catalogue::Catalogue;
use crate::flags::flag_cells;
use content_reader_gui::flags::FlagSet;
use content_reader_image::Rgba8Image;
use dashboard_core::invalid;
use std::io;

const TOP_BAR: &str = "topbar";
const PLAYER_FLAG: &str = "player_flag";

pub struct ShieldStyle {
    shield: crate::catalogue::MaskedShield,
    panel: crate::catalogue::MaskedShield,
    recorded: Option<content_reader_layers::ResolvedLayers>,
    decode: content_reader_image::native::Decode,
    pub warnings: Vec<String>,
}

impl ShieldStyle {
    pub fn load(catalogue: &Catalogue) -> io::Result<Self> {
        let decode = *catalogue.gui_decode.as_ref().map_err(|why| {
            invalid(format!(
                "the top bar's {PLAYER_FLAG} shield artwork is unavailable: {why}"
            ))
        })?;
        let layers = &catalogue.content.layers;
        let mut warnings = Vec::new();
        let (shield, recorded) = if !layers.presentation().shows_visual_mods() {
            (Self::shown(catalogue, decode, &mut warnings)?, None)
        } else {
            let (shown, noted) = crate::catalogue::capture_isolated(|| {
                content_reader_layers::content::strict(|| Self::shown(catalogue, decode, &mut warnings))
            });
            match shown {
                Ok(shield) => {
                    crate::catalogue::credit(&noted);
                    (shield, None)
                }
                Err(error) => {
                    let recorded = layers.recorded_only();
                    warnings.clear();
                    let name = content_reader_gui::gui::native::window_button_sprite_in_layers(
                        &recorded,
                        TOP_BAR,
                        PLAYER_FLAG,
                        &mut warnings,
                    )?;
                    recorded.release_caches();
                    let sprites = crate::catalogue::recorded_sprites(&recorded);
                    let sprites = (*sprites).as_ref().map_err(|why| invalid(why.clone()))?;
                    let sprite = crate::catalogue::created_gui_sprite(sprites, &name)?;
                    let shield = crate::catalogue::MaskedShield::load(&recorded, sprite, decode)?;
                    layers.note_overlay_refusal(format!("shield {PLAYER_FLAG} ({error})"));
                    (shield, Some(recorded))
                }
            }
        };
        let panel = match shield.overlay()? {
            Some(overlay) => shield.with_overlay(even_overlay(&overlay)),
            None => shield.clone(),
        };
        Ok(Self {
            shield,
            panel,
            recorded,
            decode,
            warnings,
        })
    }

    fn shown(
        catalogue: &Catalogue,
        decode: content_reader_image::native::Decode,
        warnings: &mut Vec<String>,
    ) -> io::Result<crate::catalogue::MaskedShield> {
        let layers = &catalogue.content.layers;
        let name = layers.artwork("interface windows", |stack| {
            content_reader_gui::gui::native::window_button_sprite_in_layers(
                stack,
                TOP_BAR,
                PLAYER_FLAG,
                warnings,
            )
        })?;
        layers.release_caches();
        let sprite = crate::catalogue::created_gui_sprite(&catalogue.sprites, &name)?;
        let shield = crate::catalogue::MaskedShield::load(layers.presentation(), sprite, decode)?;
        if layers.presentation().shows_visual_mods() {
            let cells = flag_cells(layers)?;
            let cell = cells[if shield.small() { 2 } else { 0 }];
            let probe = Rgba8Image {
                width: cell[0],
                height: cell[1],
                pixels: vec![255; (cell[0] * cell[1] * 4) as usize],
            };
            shield.draw(layers.presentation(), &[&probe], decode)?;
        }
        Ok(shield)
    }

    pub fn shield(&self) -> &crate::catalogue::MaskedShield {
        &self.shield
    }

    pub fn sets(&self) -> &'static [FlagSet] {
        if self.shield.small() {
            &[FlagSet::Small]
        } else {
            &[FlagSet::Normal]
        }
    }

    pub fn draw(
        &self,
        layers: &content_reader_layers::ResolvedLayers,
        flags: &[&Rgba8Image],
        panel: bool,
    ) -> io::Result<Vec<Rgba8Image>> {
        let stack = match &self.recorded {
            Some(recorded) => recorded,
            None => layers.presentation(),
        };
        let shield = if panel { &self.panel } else { &self.shield };
        shield.draw(stack, flags, self.decode)
    }
}

const EVEN_WINDOW_DIVISOR: u32 = 4;

fn even_overlay(overlay: &Rgba8Image) -> Rgba8Image {
    let (width, height) = (overlay.width as usize, overlay.height as usize);
    let radius = (overlay.width.min(overlay.height) / EVEN_WINDOW_DIVISOR).max(1) as usize;
    let mut sums = vec![0_u64; (width + 1) * (height + 1)];
    for y in 0..height {
        for x in 0..width {
            sums[(y + 1) * (width + 1) + x + 1] =
                u64::from(overlay.pixels[(y * width + x) * 4 + 3])
                    + sums[y * (width + 1) + x + 1]
                    + sums[(y + 1) * (width + 1) + x]
                    - sums[y * (width + 1) + x];
        }
    }
    let mean = |x: usize, y: usize| {
        let (left, top) = (x.saturating_sub(radius), y.saturating_sub(radius));
        let (right, bottom) = ((x + radius + 1).min(width), (y + radius + 1).min(height));
        let total = sums[bottom * (width + 1) + right] + sums[top * (width + 1) + left]
            - sums[top * (width + 1) + right]
            - sums[bottom * (width + 1) + left];
        total as f64 / ((right - left) * (bottom - top)) as f64
    };
    let centre = mean(width / 2, height / 2);
    let mut pixels = overlay.pixels.clone();
    for y in 0..height {
        for x in 0..width {
            let local = mean(x, y);
            if local > 0.0 {
                let alpha = &mut pixels[(y * width + x) * 4 + 3];
                *alpha = (f64::from(*alpha) * centre / local)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }
    Rgba8Image {
        width: overlay.width,
        height: overlay.height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_overlay_loses_its_edge_shading_and_keeps_its_texture() {
        let mut pixels = Vec::new();
        for y in 0..16_u32 {
            for x in 0..16_u32 {
                let edge = x.min(y).min(15 - x).min(15 - y) < 2;
                let alpha = if edge {
                    150
                } else if (x + y) % 2 == 0 {
                    40
                } else {
                    60
                };
                pixels.extend_from_slice(&[10, 10, 10, alpha]);
            }
        }
        let overlay = Rgba8Image {
            width: 16,
            height: 16,
            pixels,
        };
        let even = even_overlay(&overlay);
        let alpha = |image: &Rgba8Image, x: u32, y: u32| {
            u32::from(image.pixels[((y * 16 + x) * 4 + 3) as usize])
        };
        for (x, y) in [(0, 0), (0, 8), (15, 15)] {
            assert!(
                alpha(&even, x, y) * 5 < alpha(&overlay, x, y) * 3,
                "the dark edge at ({x}, {y}) is evened out"
            );
        }
        assert_eq!(
            (alpha(&even, 7, 8), alpha(&even, 8, 8)),
            (alpha(&overlay, 7, 8), alpha(&overlay, 8, 8)),
            "the centre's texture is unchanged"
        );
        assert!(
            alpha(&even, 5, 4) > alpha(&even, 4, 4),
            "the weave keeps its contrast"
        );
        assert_eq!(
            &even.pixels[..3],
            &overlay.pixels[..3],
            "colours are unchanged"
        );
    }

}
