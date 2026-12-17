
pub use crate::modifier_registry::Registry;
use crate::rows::ModifierBreakdownNode;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source<'a> {
    pub name: &'a [u8],
    pub auxiliary: bool,
    pub values: Vec<(&'a str, i64)>,
}

fn nonempty(source: &Source<'_>, registry: &Registry<'_>) -> Result<bool, String> {
    if source.auxiliary {
        return Ok(true);
    }
    for (name, _) in &source.values {
        if registry.eligible(registry.named(name)?)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn tree(
    key: u32,
    sources: &[Source<'_>],
    registry: &Registry<'_>,
) -> Result<Vec<ModifierBreakdownNode>, String> {
    let definition = registry.indexed(key)?;
    let mut nodes = vec![ModifierBreakdownNode::default()];
    for source in sources {
        if !nonempty(source, registry)? {
            continue;
        }
        let mut value = 0;
        for (name, raw) in &source.values {
            if registry.named(name)?.index != key {
                continue;
            }
            value = registry.effective(definition, *raw)?;
        }
        nodes.push(ModifierBreakdownNode {
            children: 0,
            value,
            name: source.name.to_vec(),
        });
    }
    nodes[0].children = u32::try_from(nodes.len() - 1)
        .map_err(|_| "power balance source count exceeds the tree's child count".to_owned())?;
    Ok(nodes)
}

pub fn witness_matches(
    witness: &[ModifierBreakdownNode],
    derived: &[ModifierBreakdownNode],
) -> bool {
    let (Some((root, leaves)), Some((derived_root, derived_leaves))) =
        (witness.split_first(), derived.split_first())
    else {
        return false;
    };
    root.children == derived_root.children
        && (root.children != 0 || root.value == derived_root.value)
        && leaves == derived_leaves
}
