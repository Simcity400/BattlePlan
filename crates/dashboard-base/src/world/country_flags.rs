use crate::catalogue::Catalogue;
use crate::flags::flag_cells;
use content_reader_gui::flags::FlagSet;
use content_reader_image::Rgba8Image;
use dashboard_core::invalid;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagPlace {
    TopBar,
    NavalBattle,
}

impl FlagPlace {
    const fn window(self) -> &'static str {
        match self {
            Self::TopBar => "topbar",
            Self::NavalBattle => "navalcombatview",
        }
    }

    const fn button(self) -> &'static str {
        match self {
            Self::TopBar => "player_flag",
            Self::NavalBattle => "flag_attacker",
        }
    }
}

pub struct ShieldStyle {
    shield: crate::catalogue::MaskedShield,
    panel: crate::catalogue::MaskedShield,
    recorded: Option<content_reader_layers::ResolvedLayers>,
    decode: content_reader_image::native::Decode,
    pub warnings: Vec<String>,
}

impl ShieldStyle {
    pub fn load(catalogue: &Catalogue, place: FlagPlace) -> io::Result<Self> {
        let (window, button) = (place.window(), place.button());
        let decode = *catalogue.gui_decode.as_ref().map_err(|why| {
            invalid(format!(
                "{window}'s {button} shield artwork is unavailable: {why}"
            ))
        })?;
        let layers = &catalogue.content.layers;
        let mut warnings = Vec::new();
        let (shield, recorded) = if !layers.presentation().shows_visual_mods() {
            (Self::shown(catalogue, place, decode, &mut warnings)?, None)
        } else {
            let (shown, noted) = crate::catalogue::capture_isolated(|| {
                content_reader_layers::content::strict(|| Self::shown(catalogue, place, decode, &mut warnings))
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
                        window,
                        button,
                        &mut warnings,
                    )?;
                    recorded.release_caches();
                    let sprites = crate::catalogue::recorded_sprites(&recorded);
                    let sprites = (*sprites).as_ref().map_err(|why| invalid(why.clone()))?;
                    let sprite = crate::catalogue::created_gui_sprite(sprites, &name)?;
                    let shield = crate::catalogue::MaskedShield::load(&recorded, sprite, decode)?;
                    layers.note_overlay_refusal(format!("shield {button} ({error})"));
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
        place: FlagPlace,
        decode: content_reader_image::native::Decode,
        warnings: &mut Vec<String>,
    ) -> io::Result<crate::catalogue::MaskedShield> {
        let layers = &catalogue.content.layers;
        let name = layers.artwork("interface windows", |stack| {
            content_reader_gui::gui::native::window_button_sprite_in_layers(
                stack,
                place.window(),
                place.button(),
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
