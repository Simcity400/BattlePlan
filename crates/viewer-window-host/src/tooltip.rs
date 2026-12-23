use content_reader_gui::gui::native::{self, Element, Fields, fonts::TextColors};
use content_reader_localisation::localisation::Localisation;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use viewer_native_gui::{
    native_effects::Effect,
    native_gui::{self, Resources, Sheets, SpriteInfo, Texture, TextureFile, text_sprites},
    native_resources::{DEFAULT_SPRITE_EFFECT, GuiResources},
    native_text::Font,
    sprites::{Batch, SpriteSheet},
    tooltip_state::TooltipPosition,
};

const FALLBACK: &[u8] = b"defaultTextBox";
const NO_COUNTRIES: &str = "a tooltip of a game window names no country flag";

#[derive(Clone)]
pub struct TooltipArt {
    element: Element,
    icons: BTreeMap<Vec<u8>, (SpriteInfo, Option<SpriteSheet>)>,
    flags: BTreeMap<String, Texture>,
    font: Option<(Vec<u8>, Font)>,
    sprite: Option<SpriteInfo>,
    sheet: Option<SpriteSheet>,
    texture: Option<(Vec<u8>, TextureFile)>,
    text_colors: TextColors,
    text_effect: Result<Effect, String>,
    sprite_effect: Result<Effect, String>,
    localisation: Arc<Localisation>,
    wrap: f32,
}

pub struct Tip {
    pub batch: Batch,
    pub size: [u32; 2],
    wrap: f32,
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
            icons: BTreeMap::new(),
            flags: BTreeMap::new(),
            font: gui.font(&text.font).map(|font| (text.font.clone(), font.clone())),
            sprite: gui.sprite(name),
            sheet: Sheets::sheet(gui, name).cloned(),
            texture: (!text.texture.is_empty()).then(|| gui.texture_file(&text.texture).map(|file| (text.texture.clone(), file))).flatten(),
            text_colors: gui.text_colors().clone(),
            text_effect: gui.text_effect(),
            sprite_effect: gui.effect(DEFAULT_SPRITE_EFFECT),
            localisation,
            wrap: text.max_width as f32,
            element,
        })
    }

    pub fn with_icons(mut self, gui: &GuiResources, names: &BTreeSet<Vec<u8>>) -> Self {
        self.icons = names
            .iter()
            .filter(|name| name.as_slice() != self.element.name_bytes())
            .filter_map(|name| Some((name.clone(), (gui.sprite(name)?, Sheets::sheet(gui, name).cloned()))))
            .collect();
        self
    }

    pub fn with_flags(mut self, flags: BTreeMap<String, Texture>) -> Self {
        self.flags = flags;
        self
    }

    pub fn assets(guis: &native::Guis, localisation: &Localisation) -> native_gui::Assets {
        guis.template(text_sprites::TOOLTIP)
            .or_else(|| guis.template(FALLBACK))
            .map(|element| native_gui::assets_in(element, &|name| guis.template(name), localisation))
            .unwrap_or_default()
    }

    pub fn bake(&self, text: &str) -> Result<Tip, String> {
        let layout = text_sprites::tooltip(self, text, 0.0, !self.flags.is_empty()).map_err(|refusals| refusals.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))?;
        let failed: Vec<String> = layout
            .diagnostics
            .iter()
            .filter(|diagnostic| !matches!(diagnostic.kind, native_gui::DiagnosticKind::UndefinedTextIcon))
            .map(|diagnostic| format!("{}: {}", diagnostic.path, diagnostic.detail))
            .collect();
        if !failed.is_empty() {
            return Err(failed.join("; "));
        }
        let [Ok(width), Ok(height)] = layout.size.map(u32::try_from) else {
            return Err(format!("{} has no drawable size", self.element.path));
        };
        if width == 0 || height == 0 {
            return Err(format!("{} has no drawable size", self.element.path));
        }
        let mut batch = Batch::default();
        native_gui::draw(&layout, [0, 0], self, &mut batch).map_err(|refusal| refusal.to_string())?;
        Ok(Tip { batch, size: [width, height], wrap: self.wrap })
    }
}

impl Tip {
    pub fn placed(&self, position: TooltipPosition, screen: [f32; 2], margins: [i32; 4]) -> [f32; 2] {
        position.placed(self.size.map(|side| side as f32), screen, margins, self.wrap)
    }
}

impl Resources for TooltipArt {
    fn sprite(&self, name: &[u8]) -> Option<SpriteInfo> {
        if name == self.element.name_bytes() {
            return self.sprite.clone();
        }
        self.icons.get(name).map(|(info, _)| info.clone())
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

    fn resolved_text_flag(&self, key: &[u8]) -> Result<Option<Texture>, String> {
        Ok(std::str::from_utf8(key).ok().and_then(|key| self.flags.get(key)).copied())
    }

    fn resolved_text_flag_key(&self, text: &[char]) -> Option<usize> {
        let starts = |key: &&String| key.chars().count() <= text.len() && key.chars().zip(text).all(|(a, b)| a == *b);
        self.flags.keys().filter(starts).map(|key| key.chars().count()).max()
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
        if sprite == self.element.name_bytes() {
            return self.sheet.as_ref();
        }
        self.icons.get(sprite).and_then(|(_, sheet)| sheet.as_ref())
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
