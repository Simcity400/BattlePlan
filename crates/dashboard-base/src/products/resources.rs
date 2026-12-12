use crate::catalogue::{self, Catalogue};
use std::{collections::BTreeMap, io};

const RESOURCE_ROW: &str = "resources_info_entry";
const RESOURCE_ICON: &str = "resources_icon";

pub struct ResourceIcons {
    sprite: content_reader_gfx::gfx::SpriteType,
    frames: Frames,
}

impl ResourceIcons {
    pub fn load(catalogue: &Catalogue) -> Result<Self, String> {
        icons(catalogue)
            .map(|(icons, _)| icons)
            .map_err(|error| format!("Resource icons are unavailable: {error}"))
    }

    pub fn resolve(
        &self,
        catalogue: &Catalogue,
        token: &str,
        ordinal: u32,
        max_edge: u32,
    ) -> Result<super::artwork::ArtResolution, String> {
        let frame = self
            .frames
            .of(token, ordinal)?
            .and_then(|frame| frame.checked_sub(1))
            .ok_or_else(|| format!("{token}: the recorded content gives no usable icon frame."))?;
        Ok(super::artwork::resolve_sprite_type(catalogue, &self.sprite, frame, max_edge))
    }
}

#[derive(Default)]
struct Frames {
    by_token: BTreeMap<String, Vec<Option<u32>>>,
    gap: Option<String>,
}

impl Frames {
    fn new(resources: &content_reader_key_names::resources::Resources) -> Self {
        let mut by_token: BTreeMap<String, Vec<Option<u32>>> = BTreeMap::new();
        for resource in resources.numbered() {
            by_token
                .entry(resource.token.clone())
                .or_default()
                .push(resource.icon_frame);
        }
        Self {
            by_token,
            gap: resources.gap().map(ToString::to_string),
        }
    }

    fn of(&self, token: &str, ordinal: u32) -> Result<Option<u32>, String> {
        let declared = ordinal
            .checked_sub(1)
            .and_then(|index| self.by_token.get(token)?.get(index as usize));
        match (declared, &self.gap) {
            (Some(frame), _) => Ok(*frame),
            (None, Some(gap)) if ordinal > 0 => Err(format!(
                "{token}: declaration {ordinal} has no known place in the content: {gap}"
            )),
            (None, _) => Ok(None),
        }
    }
}

fn icons(catalogue: &Catalogue) -> io::Result<(ResourceIcons, Vec<String>)> {
    let mut warnings = Vec::new();
    let name = catalogue.content.layers.artwork("interface windows", |stack| {
        content_reader_gui::gui::native::window_button_sprite_in_layers(
            stack,
            RESOURCE_ROW,
            RESOURCE_ICON,
            &mut warnings,
        )
    })?;
    let sprite = catalogue::created_gui_sprite(&catalogue.sprites, &name)?.clone();
    let (resources, notes) = content_reader_key_names::resources::read(&catalogue.content.layers)?;
    catalogue.content.layers.release_caches();
    warnings.extend(notes.into_iter().map(|(_, message)| message));
    Ok((
        ResourceIcons {
            sprite,
            frames: Frames::new(&resources),
        },
        warnings,
    ))
}
