use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_script::key_names::KeyNames;
use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{crt, fields::{block, invalid}, fixed5::script_fixed5, parser::{Item, Value}};
use content_reader_script::native::{self, Shape};

pub const PATH: &str = "map/ambient_object.txt";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AmbientObject {
    pub name: String,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub always_queued: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AmbientObjectType {
    pub entity: String,
    pub scale: f32,
    pub use_animation: bool,
    pub always_visible: bool,
    pub duration: f32,
    pub max_visible: i32,
    pub dlc: Option<Vec<Item>>,
    pub objects: Vec<AmbientObject>,
}

impl Default for AmbientObjectType {
    fn default() -> Self {
        Self {
            entity: String::new(),
            scale: 1.,
            use_animation: true,
            always_visible: false,
            duration: 0.,
            max_visible: -1,
            dlc: None,
            objects: Vec::new(),
        }
    }
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<(Vec<AmbientObjectType>, Vec<String>)> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Type,
        Object,
    }
    let document = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(Node::File),
        Some(names),
        &mut |node, field| match (node, field.keyword().as_deref()) {
            (Node::File, Some(b"type")) => Shape::Object(Node::Type),
            (Node::Type, Some(b"object")) => Shape::Object(Node::Object),
            (Node::Type, Some(b"dlc_allowed")) => Shape::Trigger,
            (
                Node::Type,
                Some(
                    b"type" | b"animation" | b"scale" | b"use_animation" | b"always_visible"
                    | b"time_duration" | b"max_visible" | b"sound_effect",
                ),
            )
            | (Node::Object, Some(b"name")) => Shape::One,
            (Node::Object, Some(b"position" | b"rotation")) => Shape::BoundedList(3),
            _ => Shape::Skip,
        },
    );
    if let Some(cause) = document.unsettled {
        return Err(invalid(format!("ambient objects: {cause}")));
    }
    let refused = document
        .misreads
        .iter()
        .filter(|note| note.kind == content_reader_parser::DiagnosticKind::Refused)
        .map(ToString::to_string)
        .collect();
    let types = document
        .items
        .iter()
        .filter(|item| item.keyword_is("type"))
        .map(|item| parse_type(block(&item.value, "ambient object type")?))
        .collect::<io::Result<Vec<_>>>()?;
    Ok((types, refused))
}

fn parse_type(items: &[Item]) -> io::Result<AmbientObjectType> {
    let mut out = AmbientObjectType::default();
    for field in items {
        if field.keyword_is("type") {
            out.entity = field
                .value
                .read_str()
                .map_err(|e| invalid(format!("ambient entity: {e}")))?
                .into();
        } else if field.keyword_is("scale") {
            out.scale =
                crt::scan_f32(field.value.scalar().unwrap_or_default()).unwrap_or(out.scale);
            if !out.scale.is_finite() {
                return Err(invalid(format!(
                    "ambient {} scale is nonfinite",
                    out.entity
                )));
            }
        } else if field.keyword_is("use_animation") || field.keyword_is("always_visible") {
            let dst = if field.keyword_is("use_animation") {
                &mut out.use_animation
            } else {
                &mut out.always_visible
            };
            *dst = field
                .value
                .scalar()
                .and_then(content_reader_parser::parser::read_bool)
                .unwrap_or(*dst);
        } else if field.keyword_is("time_duration") {
            out.duration =
                crt::scan_f32(field.value.scalar().unwrap_or_default()).unwrap_or(out.duration);
        } else if field.keyword_is("max_visible") {
            if let crt::Scanned::Stored(value) =
                crt::scan_i32(field.value.scalar().unwrap_or_default())
            {
                out.max_visible = value;
            }
        } else if field.keyword_is("dlc_allowed") {
            out.dlc = Some(field.value.items().unwrap_or_default().to_vec());
        } else if field.keyword_is("object") {
            let mut object = AmbientObject {
                always_queued: out.always_visible,
                ..Default::default()
            };
            for field in block(&field.value, "ambient object")? {
                if field.keyword_is("name") {
                    object.name = field
                        .value
                        .read_str()
                        .map_err(|e| invalid(format!("ambient object name: {e}")))?
                        .into();
                } else if field.keyword_is("position") {
                    object.position = triple(&field.value)?;
                } else if field.keyword_is("rotation") {
                    object.rotation = triple(&field.value)?;
                }
            }
            out.objects.push(object);
        }
    }
    if out.entity.is_empty() {
        return Err(invalid("an ambient object type names no entity"));
    }
    Ok(out)
}

fn triple(value: &Value) -> io::Result<[f32; 3]> {
    let mut out = [0.0; 3];
    for (dst, item) in out.iter_mut().zip(block(value, "ambient vector")?) {
        *dst =
            script_fixed5(item.value.scalar().unwrap_or_default()).unwrap_or(0) as f32 / 100_000.0;
    }
    Ok(out)
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(Vec<AmbientObjectType>, Vec<String>)> {
    let path = content_reader_key_names::terrain::read_default_map(layers)?.file("ambient_object")?;
    parse(&layers.read(&path)?, &*layers.key_names()?)
        .map(|(types, refused)| (types, refused.into_iter().map(|note| format!("{path} {note}")).collect()))
        .map_err(|error| invalid(format!("{path}: {error}")))
}
