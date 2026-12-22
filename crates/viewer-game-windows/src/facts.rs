pub use viewer_window_host::facts::*;
use viewer_window_host::{GameWindowError, Service};

#[derive(Hash)]
pub struct Defined {
    pub frames: Reads,
    pub definitions: super::division_designer::Defs,
}

pub(crate) fn context_of<'a>(service: &Service, art: &'a Art, facts: &'a Facts) -> Result<super::equipment_designer::RenderContext<'a>, GameWindowError> {
    let (frames, definitions) = match facts.get::<Defined>() {
        Ok(defined) => (&defined.frames.0, defined.definitions.0.as_deref()),
        Err(_) => (&facts.get::<Reads>()?.0, None),
    };
    let mut extra_warnings = art.warnings.clone();
    extra_warnings.extend(facts.notes().iter().cloned());
    Ok(super::equipment_designer::RenderContext {
        frames,
        definitions,
        content: &art.content,
        layers: &art.layers,
        resolve: &art.resolve,
        visual_revision: &art.visual_revision,
        language: &art.language,
        decode: art.decode,
        admitted_gen: service.capture_generation(&facts.asked().recording),
        extra_warnings,
    })
}
