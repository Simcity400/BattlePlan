use content_reader_gui::gui::native::{self, Element, Fields, fonts::TextColors};
use content_reader_localisation::localisation::Localisation;
use std::sync::Arc;
use viewer_native_gui::{
    native_effects::Effect,
    native_gui::{self, Resources, Sheets, SpriteInfo, Texture, TextureFile, text_sprites},
    native_resources::{DEFAULT_SPRITE_EFFECT, GuiResources},
    native_text::Font,
    sprites::{Batch, SpriteSheet},
    tooltip_state::{Explicit, TooltipPosition},
};

const FALLBACK: &[u8] = b"defaultTextBox";
const NO_COUNTRIES: &str = "a tooltip of a game window names no country flag";

pub struct TooltipArt {
    element: Element,
    font: Option<(Vec<u8>, Font)>,
    sprite: Option<SpriteInfo>,
    sheet: Option<SpriteSheet>,
    texture: Option<(Vec<u8>, TextureFile)>,
    text_colors: TextColors,
    text_effect: Result<Effect, String>,
    sprite_effect: Result<Effect, String>,
    localisation: Arc<Localisation>,
}

pub struct Tip {
    pub batch: Batch,
    pub size: [u32; 2],
}

impl TooltipArt {
    pub fn read(gui: &GuiResources, guis: &native::Guis, localisation: Arc<Localisation>) -> Result<Self, String> {
        let element = guis
            .template(text_sprites::TOOLTIP)
            .or_else(|| guis.template(FALLBACK))
            .ok_or_else(|| "the interface declares neither the ToolTip nor the defaultTextBox text box".to_owned())?
            .clone();
        let Fields::TextSprite(text) = &element.fields else {
            return Err(format!("{} is not a textBoxType", element.path));
        };
        let name = element.name_bytes();
        Ok(Self {
            font: gui.font(&text.font).map(|font| (text.font.clone(), font.clone())),
            sprite: gui.sprite(name),
            sheet: Sheets::sheet(gui, name).cloned(),
            texture: (!text.texture.is_empty()).then(|| gui.texture_file(&text.texture).map(|file| (text.texture.clone(), file))).flatten(),
            text_colors: gui.text_colors().clone(),
            text_effect: gui.text_effect(),
            sprite_effect: gui.effect(DEFAULT_SPRITE_EFFECT),
            localisation,
            element,
        })
    }

    pub fn assets(guis: &native::Guis, localisation: &Localisation) -> native_gui::Assets {
        guis.template(text_sprites::TOOLTIP)
            .or_else(|| guis.template(FALLBACK))
            .map(|element| native_gui::assets_in(element, &|name| guis.template(name), localisation))
            .unwrap_or_default()
    }

    pub fn bake(&self, text: &str) -> Result<Tip, String> {
        let layout = text_sprites::tooltip(self, text, 0.0, false).map_err(|refusals| refusals.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))?;
        if !layout.diagnostics.is_empty() {
            return Err(layout.diagnostics.iter().map(|diagnostic| format!("{}: {}", diagnostic.path, diagnostic.detail)).collect::<Vec<_>>().join("; "));
        }
        let [Ok(width), Ok(height)] = layout.size.map(u32::try_from) else {
            return Err(format!("{} has no drawable size", self.element.path));
        };
        if width == 0 || height == 0 {
            return Err(format!("{} has no drawable size", self.element.path));
        }
        let mut batch = Batch::default();
        native_gui::draw(&layout, [0, 0], self, &mut batch).map_err(|refusal| refusal.to_string())?;
        Ok(Tip { batch, size: [width, height] })
    }
}

impl Tip {
    pub fn placed(&self, extent: [u32; 2], pointer: Option<[f32; 2]>, region: [f32; 4]) -> [f32; 2] {
        let [x, y, _, height] = region;
        let position = match pointer {
            Some(point) => TooltipPosition { point, anchor: None },
            None => TooltipPosition { point: [x, y], anchor: Some(Explicit::At { at: [x, y + height], below: true }) },
        };
        position.placed(self.size.map(|side| side as f32), extent.map(|side| side as f32), [0; 4], 0.0)
    }
}

impl Resources for TooltipArt {
    fn sprite(&self, name: &[u8]) -> Option<SpriteInfo> {
        (name == self.element.name_bytes()).then(|| self.sprite.clone()).flatten()
    }

    fn font(&self, name: &[u8]) -> Option<&Font> {
        self.font.as_ref().filter(|(named, _)| named == name).map(|(_, font)| font)
    }

    fn localisation(&self) -> &Localisation {
        &self.localisation
    }

    fn text_colors(&self) -> &TextColors {
        &self.text_colors
    }

    fn text_effect(&self) -> Result<Effect, String> {
        self.text_effect.clone()
    }

    fn effect(&self, file: &str) -> Result<Effect, String> {
        if file == DEFAULT_SPRITE_EFFECT { self.sprite_effect.clone() } else { Err(format!("effect {file} was not loaded for the tooltip")) }
    }

    fn shield_flag(&self, _small: bool, _index: i32) -> Result<Option<(Texture, [f32; 4])>, String> {
        Err(NO_COUNTRIES.to_owned())
    }

    fn text_flag(&self, _tag: &str) -> Result<Option<Texture>, String> {
        Err(NO_COUNTRIES.to_owned())
    }

    fn gui_type(&self, name: &[u8]) -> Option<&Element> {
        (name == self.element.name_bytes() || name == text_sprites::TOOLTIP).then_some(&self.element)
    }

    fn texture_file(&self, path: &[u8]) -> Option<TextureFile> {
        self.texture.as_ref().filter(|(named, _)| named == path).map(|(_, file)| file.clone())
    }
}

impl Sheets for TooltipArt {
    fn sheet(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.sheet.as_ref().filter(|_| sprite == self.element.name_bytes())
    }

    fn progress(&self, _sprite: &[u8]) -> Option<[&SpriteSheet; 2]> {
        None
    }

    fn masking(&self, _sprite: &[u8]) -> Option<&SpriteSheet> {
        None
    }

    fn mask(&self, _sprite: &[u8]) -> Option<&SpriteSheet> {
        None
    }
}
