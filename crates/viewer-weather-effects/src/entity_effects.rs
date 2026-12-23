use content_reader_mesh::mesh::MeshProducts as _;
use viewer_models::entity_animation::Event;
use viewer_scene_base::pointlights::Light;
use super::weather_effects::{Curve, block, get, text, tokens};
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser;
use std::{collections::BTreeMap, io};

struct Parameter {
    base: f32,
    curve: Option<String>,
}
impl Parameter {
    fn read(items: &[parser::Item], key: &str, default: f32) -> Self {
        let values = get(items, key).map(tokens).unwrap_or_default();
        let mut value = values.first().copied().unwrap_or("").split(',');
        let base = value.next().and_then(|s| s.parse().ok()).unwrap_or(default);
        let curve = value
            .next()
            .and_then(|name| {
                if name.is_empty() {
                    let index = items
                        .iter()
                        .position(|i| i.key.as_deref() == Some(key.as_bytes()))?;
                    items
                        .get(index + 1)
                        .filter(|i| i.key.is_none())?
                        .value
                        .scalar_str()
                } else {
                    Some(name)
                }
            })
            .map(str::to_owned);
        Self { base, curve }
    }
    fn at(&self, curves: &BTreeMap<String, Curve>, age: f32) -> f32 {
        let Some(c) = self.curve.as_ref().and_then(|name| curves.get(name)) else {
            return self.base;
        };
        c.apply(self.base, age)
    }
}

struct Definition {
    color: [Parameter; 3],
    position: [Parameter; 3],
    intensity: Parameter,
    radius: Parameter,
    falloff: Parameter,
    curves: BTreeMap<String, Curve>,
}
#[derive(Default)]
pub(crate) struct Lights {
    definitions: BTreeMap<String, Definition>,
}
impl Lights {
    pub fn load(layers: &ResolvedLayers, withheld: &mut Vec<String>) -> io::Result<Self> {
        let roster = layers.descriptor_roster()?;
        let mut definitions = BTreeMap::new();
        for v in roster.lights.values() {
            let light_name = text(v, "name");
            let mut curves = BTreeMap::new();
            let mut failed = false;
            for a in v
                .iter()
                .filter(|i| i.key.as_deref() == Some(b"animation"))
                .filter_map(|i| i.value.items())
            {
                match Curve::parse(a) {
                    Ok(curve) => {
                        curves.insert(text(a, "name").to_owned(), curve);
                    }
                    Err(error) => {
                        withheld.push(format!("entity light {light_name:?}: {error}"));
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                continue;
            }
            definitions.insert(
                light_name.to_owned(),
                Definition {
                    color: ["r", "g", "b"].map(|k| Parameter::read(block(v, "color"), k, 1.0)),
                    position: ["x", "y", "z"]
                        .map(|k| Parameter::read(block(v, "position"), k, 0.0)),
                    intensity: Parameter::read(v, "intensity", 1.0),
                    radius: Parameter::read(v, "radius", 1.0),
                    falloff: Parameter::read(v, "falloff", 1.0),
                    curves,
                },
            );
        }
        Ok(Self { definitions })
    }
    pub fn evaluate(&self, events: &[Event]) -> Vec<Light> {
        events
            .iter()
            .filter(|event| !event.hidden)
            .filter_map(|event| {
                let definition = self.definitions.get(event.definition.light.as_ref()?)?;
                let at = |p: &Parameter| p.at(&definition.curves, event.age);
                let intensity = at(&definition.intensity);
                if intensity <= 0.0 {
                    return None;
                }
                Some(Light {
                    position: event
                        .transform
                        .transform_point(definition.position.each_ref().map(at)),
                    color: definition.color.each_ref().map(at),
                    intensity,
                    radius: at(&definition.radius),
                    falloff: at(&definition.falloff),
                })
            })
            .collect()
    }
}
