use super::*;
use content_reader_script::modifiers;
use content_reader_parser::parser::Item;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub struct Name {
    pub value: Vec<u8>,
    pub refusal: Option<String>,
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Definition,
    Mastery,
    Rewards,
    Reward,
    Milestone,
    TrackNames,
    Mtth,
    Modifier(modifiers::Node),
    Unit(crate::technology::units::Node),
    Effect,
}

fn append(database: &mut Database, bytes: &[u8], source: &str, kind: u8, names: &KeyNames) {
    let registry = crate::technology::units::Registry {
        units: names
            .sub_units
            .as_ref()
            .map(|units| {
                units
                    .registered()
                    .map(|name| name.to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default(),
        categories: names
            .sub_units
            .as_ref()
            .map(|units| units.categories().clone())
            .unwrap_or_default(),
        terrains: names.effects.terrains.clone(),
        equipment: names.effects.equipment.clone(),
    };
    let mut undecided = Vec::new();
    let mut refused = Vec::new();
    let read = native::read(
        bytes,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match (node, field.keyword().as_deref()) {
            (Node::File, _) => Shape::Object(Node::Definition),
            (Node::Definition, Some(b"name")) if kind == 2 => {
                content_reader_script::effect_keys::bound_localization_shape(field).map(|()| Node::Definition)
            }
            (Node::Definition, Some(b"name" | b"icon")) => Shape::One,
            (Node::Definition, Some(b"xp_type" | b"xp_cost")) if kind != 2 => Shape::One,
            (Node::Definition, Some(b"folder" | b"max_track_rows" | b"max_track_columns"))
                if kind == 0 =>
            {
                Shape::One
            }
            (
                Node::Definition,
                Some(b"progress_type" | b"background" | b"icon_frame" | b"background_offset"),
            ) if kind == 2 => Shape::One,
            (Node::Definition, Some(b"reward_gfx" | b"allow_in_multiple_tracks")) if kind == 1 => {
                Shape::One
            }
            (Node::Definition, Some(b"description")) if kind != 2 => {
                content_reader_script::effect_keys::bound_localization_shape(field).map(|()| Node::Definition)
            }
            (Node::Definition, Some(b"active")) if kind == 2 => Shape::Trigger,
            (Node::Definition, Some(b"visible" | b"available")) if kind != 2 => Shape::Trigger,
            (Node::Definition, Some(b"ai_will_do")) if kind != 2 => Shape::Object(Node::Mtth),
            (Node::Mtth, _) => native::mean_time_to_happen(field),
            (Node::Definition, Some(b"mastery")) if kind != 0 => Shape::Object(Node::Mastery),
            (Node::Definition, Some(b"track")) if kind == 1 && field.opens() => Shape::ValueList,
            (Node::Definition, Some(b"track")) if kind == 1 => Shape::One,
            (Node::Definition, Some(b"enable_tactic")) if kind != 2 => Shape::One,
            (Node::Reward | Node::Milestone, Some(b"enable_tactic")) => Shape::One,
            (Node::Definition, Some(b"xor")) if kind == 1 => Shape::RawList,
            (Node::Definition, Some(b"rewards")) if kind == 1 => Shape::Object(Node::Rewards),
            (Node::Rewards, _) => Shape::Object(Node::Reward),
            (Node::Reward, Some(b"mastery")) => Shape::One,
            (Node::Definition, Some(b"milestones")) if kind == 0 => {
                Shape::ObjectList(Node::Milestone)
            }
            (Node::Milestone, Some(b"required_progress")) => Shape::One,
            (Node::Definition, Some(b"tracks")) if kind == 0 => Shape::Statements(Node::TrackNames),
            (Node::TrackNames, _) if field.fresh || field.opens() => Shape::Skip,
            (Node::TrackNames, _) => Shape::One,
            (Node::Mastery, Some(b"multiplier")) => Shape::One,
            (Node::Mastery, Some(b"categories" | b"equipment" | b"sub_units")) => Shape::ValueList,
            (Node::Definition, Some(b"effect")) if kind != 2 => Shape::Object(Node::Effect),
            (Node::Reward | Node::Milestone, Some(b"effect")) => Shape::Object(Node::Effect),
            (Node::Effect, _) => {
                content_reader_script::effect_keys::shape(Some(names), field).map(|()| Node::Effect)
            }
            (Node::Definition, Some(b"modifier")) if kind != 2 => {
                Shape::Object(Node::Modifier(modifiers::Node::Modifier))
            }
            (Node::Reward | Node::Milestone, Some(b"modifier")) => {
                Shape::Object(Node::Modifier(modifiers::Node::Modifier))
            }
            (Node::Definition | Node::Reward | Node::Milestone, Some(b"equipment_bonus")) if kind != 2 => {
                Shape::Object(Node::Modifier(modifiers::Node::EquipmentBonuses))
            }
            (Node::Modifier(node), _) => modifiers::shape(
                node,
                field,
                &|key| modifiers::registered(key, Some(names)),
                &mut Vec::new(),
            )
            .map(Node::Modifier),
            (Node::Definition | Node::Reward | Node::Milestone, Some(key))
                if registry.units.contains(key) || registry.categories.contains(key) =>
            {
                Shape::Object(Node::Unit(crate::technology::units::Node::Stats))
            }
            (Node::Unit(node), _) => registry
                .shape(node, field, &mut undecided, &mut refused)
                .map(Node::Unit),
            (Node::Definition | Node::Reward | Node::Milestone, _) if kind != 2 => {
                modifiers::shape(
                    modifiers::Node::Modifier,
                    field,
                    &|key| modifiers::registered(key, Some(names)),
                    &mut undecided,
                )
                .map(Node::Modifier)
            }
            _ => Shape::Skip,
        },
    );
    database
        .notes
        .extend(undecided.iter().map(|why| format!("{source}: {why}")));
    database
        .notes
        .extend(refused.iter().map(|why| format!("{source}: {why}")));
    database
        .notes
        .extend(read.misreads.iter().map(|note| format!("{source}: {note}")));
    if let Some(why) = read.unsettled {
        database.unread = Some(format!("{source}: doctrine names unread: {why}"));
        let gap = match kind {
            0 => &mut database.tactic_sources.grand_unread,
            1 => &mut database.tactic_sources.sub_unread,
            _ => &mut database.tactic_sources.tracks_unread,
        };
        *gap = Some(format!("{source}: doctrine tactic sources unread: {why}"));
    }
    for item in &read.items {
        super::sources::append(&mut database.tactic_sources, item, kind, names);
    }
    let presentations = match kind {
        0 => &mut database.grand_presentations,
        1 => &mut database.sub_presentations,
        _ => &mut database.track_presentations,
    };
    for item in &read.items {
        let authored = parser::c_string(item.key.as_deref().unwrap_or_default());
        let presentation = presentations
            .entry(Token::c_str(authored))
            .or_insert_with(|| Presentation {
                token: authored.to_vec(),
                ..Default::default()
            });
        for field in item.value.items().unwrap_or_default() {
            if field.keyword_is("icon") {
                if let Some(value) = field.value.read_string() {
                    presentation.icon = value.to_vec();
                }
            } else if kind == 0
                && field.keyword_is("folder")
                && let Some(value) = field.value.scalar()
            {
                presentation.folder = Some(Token::c_str(value));
            }
        }
    }
    let destination = match kind {
        0 => &mut database.grand,
        1 => &mut database.sub,
        _ => &mut database.tracks,
    };
    for item in &read.items {
        let name = destination
            .entry(Token::c_str(item.key.as_deref().unwrap_or_default()))
            .or_default();
        for field in item
            .value
            .items()
            .unwrap_or_default()
            .iter()
            .filter(|field| field.keyword_is("name"))
        {
            set_name(name, field, kind == 2, source);
        }
    }
}

fn set_name(name: &mut Name, field: &Item, bound: bool, source: &str) {
    if let Some(value) = field.value.scalar() {
        name.value = if bound {
            parser::c_string(value)
        } else {
            parser::read_string(value)
        }
        .to_vec();
        name.refusal =
            if bound && (value.contains(&b'|') || value.windows(6).any(|part| part == b"token:")) {
                Some(format!(
                    "{source}: track name requires the core bound-localisation formatter"
                ))
            } else {
                None
            };
    } else {
        name.refusal = Some(format!(
            "{source}: track bound name requires the core bound-localisation formatter"
        ));
    }
}

pub(super) fn read(
    layers: &ResolvedLayers,
    names: &KeyNames,
    database: &mut Database,
) -> io::Result<()> {
    for (directory, kind) in [
        ("common/doctrines/tracks", 2),
        ("common/doctrines/grand_doctrines", 0),
    ] {
        for path in layers.directory_files(directory, ".txt")? {
            append(database, &path.read(layers)?, &path.text(), kind, names);
        }
    }
    let root = "common/doctrines/subdoctrines";
    let children: BTreeSet<Vec<u8>> = layers
        .descriptor_paths(root, &[".txt"])?
        .into_iter()
        .filter_map(|path| {
            let tail = path.as_bytes().strip_prefix(format!("{root}/").as_bytes())?;
            let end = tail.iter().position(|byte| *byte == b'/')?;
            tail[..end].is_ascii().then(|| tail[..end].to_vec())
        })
        .collect();
    for directory in children
        .into_iter()
        .map(|child| [format!("{root}/").into_bytes(), child].concat())
        .chain(std::iter::once(root.as_bytes().to_vec()))
    {
        for path in layers.directory_files(&directory, ".txt")? {
            append(database, &path.read(layers)?, &path.text(), 1, names);
        }
    }
    Ok(())
}
