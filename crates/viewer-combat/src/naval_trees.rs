use super::naval_labels::RecordedLabels;
use content_reader_localisation::localisation::Localisation;
use replay_data::{
    naval_trees, naval_trees::SideSource, naval_trees::Trees, rows::ModifierBreakdownNode,
    rows::ModifierDefinitionRow, rows::NavalCombatShipRow, rows::NavalCombatSideDetails,
    rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
use dashboard_text::table_access::{Available, rows};
use viewer_foundation::tooltip_text::TextIcons;
use viewer_foundation::tooltip_text::validate;

const ONE: i64 = 100_000;

pub(super) struct Sources<'a> {
    trees: Result<Trees<'a>, String>,
    definitions: Result<BTreeMap<u32, &'a ModifierDefinitionRow>, String>,
    labels: &'a RecordedLabels,
}

impl<'a> Sources<'a> {
    pub(super) fn read(frame: &'a DecodedFrame, labels: &'a RecordedLabels) -> io::Result<Self> {
        let layout = replay_derive::fixed_layout::validate_recording(
            frame,
            replay_derive::fixed_layout::NAVAL_TREES,
        );
        let trees = match rows::<tables::NavalModifierTrees>(frame)? {
            Available::Complete(rows) => layout.and_then(|()| {
                Trees::new(rows).ok_or_else(|| "NavalModifierTrees is out of key order".to_owned())
            }),
            Available::Truncated { missing, .. } => Err(format!(
                "NavalModifierTrees is truncated this hour ({missing} rows not reached)"
            )),
            Available::Unavailable { reason } => Err(format!(
                "the naval source trees are not available this hour (NavalModifierTrees: {reason})"
            )),
            Available::NotRecorded { mode } => Err(format!(
                "the naval source trees are not recorded in a {mode} recording"
            )),
        };
        let definitions = match rows::<tables::ModifierDefinitions>(frame)? {
            Available::Complete(rows) => Ok(rows.iter().map(|row| (row.index, row)).collect()),
            _ => Err("ModifierDefinitions is incomplete".to_owned()),
        };
        Ok(Self {
            trees,
            definitions,
            labels,
        })
    }

    fn trees(&self) -> Result<&Trees<'a>, String> {
        self.trees.as_ref().map_err(Clone::clone)
    }

    pub(super) fn definition(&self, key: u32) -> Result<&'a ModifierDefinitionRow, String> {
        self.definitions
            .as_ref()
            .map_err(Clone::clone)?
            .get(&key)
            .copied()
            .ok_or_else(|| format!("modifier {key:#x} has no recorded definition"))
    }

    pub(super) fn definitions(&self) -> Result<&BTreeMap<u32, &'a ModifierDefinitionRow>, String> {
        self.definitions.as_ref().map_err(Clone::clone)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the native call's side, key, prefix and output are separate operands"
    )]
    pub(super) fn side(
        &self,
        combat: u64,
        side: &NavalCombatSideDetails,
        opposing: &NavalCombatSideDetails,
        key: u32,
        prefix: &str,
        out: &mut String,
        icons: &dyn TextIcons,
        loc: &Localisation,
    ) -> Result<i64, String> {
        let trees = self.trees()?;
        let definition = self.definition(key)?;
        let mut total = 0_i64;
        for &source in naval_trees::side_sources(key) {
            let Some(owner) = naval_trees::side_source(combat, side, opposing, source) else {
                continue;
            };
            if source == SideSource::Weather && trees.row(owner).is_none() {
                continue;
            }
            let tree = trees.tree(owner, key);
            total = total.wrapping_add(tree.root());
            out.push_str(&breakdown(
                tree.nodes(),
                definition,
                ONE,
                prefix,
                self.labels,
                icons,
                loc,
                true,
            )?);
            if source != SideSource::Country {
                ensure_newline(out);
            }
        }
        Ok(total)
    }

    pub(super) fn ship(
        &self,
        row: &NavalCombatShipRow,
        key: u32,
        prefix: &str,
        out: &mut String,
        icons: &dyn TextIcons,
        loc: &Localisation,
    ) -> Result<(), String> {
        let trees = self.trees()?;
        let definition = self.definition(key)?;
        let context = &row.weapon_context;
        for source in &context.sources {
            let Some(owner) = naval_trees::ship_source(row.ship, context, source) else {
                continue;
            };
            if !super::naval_environment::breakdown_visible(
                context,
                key,
                source.scope,
                source.index,
            )
            .ok_or_else(|| {
                format!(
                    "side {} slot {} support source {}:{} selection is unavailable",
                    row.side, row.battle_slot, source.scope, source.index
                )
            })? {
                continue;
            }
            let scale =
                super::naval_environment::breakdown_scale(context, source.scope, source.index)
                    .ok_or_else(|| {
                        format!(
                            "side {} slot {} source {}:{} scale is unavailable",
                            row.side, row.battle_slot, source.scope, source.index
                        )
                    })?;
            out.push_str(&breakdown(
                trees.tree(owner, key).nodes(),
                definition,
                scale,
                prefix,
                self.labels,
                icons,
                loc,
                !matches!(source.scope, 12..=15),
            )?);
        }
        Ok(())
    }
}

fn ensure_newline(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Render recorded modifier trees with explicit scaling, label policy and text resources"
)]
pub(super) fn breakdown(
    nodes: &[ModifierBreakdownNode],
    definition: &ModifierDefinitionRow,
    scale: i64,
    prefix: &str,
    labels: &RecordedLabels,
    icons: &dyn TextIcons,
    loc: &Localisation,
    show_names: bool,
) -> Result<String, String> {
    if nodes.is_empty() {
        return Ok(String::new());
    }
    dashboard_text::modifier_text::breakdown(
        nodes,
        dashboard_text::modifier_text::Breakdown {
            depth: -1,
            prefix,
            suffix: "",
        },
        |node| {
            let mut text = if show_names {
                labels.text(loc, &node.name, "naval modifier source")?
            } else {
                String::new()
            };
            validate(icons, &text)
                .map_err(|reason| format!("naval modifier source holds {reason}"))?;
            if !text.is_empty() {
                text.push_str(": ");
            }
            text.push_str(
                &super::modifier_text::value_text(
                    definition,
                    super::fixed::mul(node.value, scale),
                    2,
                    false,
                    false,
                    icons,
                    loc,
                )
                .map_err(|reason| reason.to_string())?,
            );
            Ok(text)
        },
    )
}
