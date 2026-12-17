use engine_mutations::{
    world_input_mutations,
};

use crate::hook_inventory::{PATCH, patches};
use collector_hook_failures::Patch;

fn runtime_hook_families() -> std::collections::BTreeSet<&'static str> {
    crate::runtime::hook_patch_families().collect()
}

fn missing_runtime_families(patches: &[Patch]) -> Vec<&'static str> {
    let registered = patches.iter().map(|patch| patch.family).collect();
    runtime_hook_families()
        .difference(&registered)
        .copied()
        .collect()
}

fn assert_family_completeness(patches: &[Patch]) {
    let missing = missing_runtime_families(patches);
    assert!(
        missing.is_empty(),
        "runtime hook families missing from patch registry: {}",
        missing.join(", ")
    );
}

#[test]
fn no_two_hooks_share_a_site_or_overlap() {
    let mut patches = patches();
    for name in [
        "mio_queue_append",
        "mio_state_copy",
        "mio_allowed_policies",
        "mio_queue_move",
        "mio_read_state",
        "mio_queue_remove",
        "mio_queue_replace",
        "mio_unlock_trait",
        "design_mio_bonuses",
        "design_mio_link",
        "design_mio_move",
        "design_mio_clone",
        "design_mio_read",
        "mio_policy_score_refresh",
    ] {
        let (site, _) = world_input_mutations::MUTATIONS
            .iter()
            .find(|(site, _)| site.name == name)
            .expect("MIO site belongs to the world-input catalogue");
        let registered: Vec<_> = patches.iter().filter(|patch| patch.name == name).collect();
        assert_eq!(registered.len(), 1, "{name} needs one patch owner");
        assert_eq!(registered[0].family, "world_input_changes", "{name}");
        assert_eq!(
            (registered[0].rva, registered[0].len),
            (site.rva, Some(PATCH))
        );
    }
    assert_family_completeness(&patches);
    assert!(
        patches
            .iter()
            .all(|patch| patch.len.is_none_or(|len| len >= PATCH))
    );
    patches.sort_by_key(|patch| patch.rva);
    let collisions: Vec<String> = patches
        .windows(2)
        .filter(|pair| pair[0].rva.0 + pair[0].len.unwrap_or(PATCH) > pair[1].rva.0)
        .map(|pair| {
            format!(
                "{} {} at {:#x}+{:?} overlaps {} {} at {:#x}",
                pair[0].family,
                pair[0].name,
                pair[0].rva.0,
                pair[0].len,
                pair[1].family,
                pair[1].name,
                pair[1].rva.0
            )
        })
        .collect();
    assert!(collisions.is_empty(), "{collisions:#?}");
}
