//! The rows of the unit as cells of a line. `rows.blood` holds the same fields in the same order.
use super::{Every, Put, Text};
use engine_native_memory::walk::Outcome;

impl Put for game_values::equipment::VariantStatEntry {
    fn put(&self, out: &mut String) {
        self.index.put(out);
        self.value.put(out);
    }
}
impl Put for game_values::equipment::VariantModuleMissionExclusion {
    fn put(&self, out: &mut String) {
        self.module_token.put(out);
        self.mask.put(out);
    }
}
impl Put for game_values::equipment::OrganisationBonus {
    fn put(&self, out: &mut String) {
        self.key.put(out);
        self.value_raw.put(out);
    }
}
impl Put for game_values::equipment::VariantMissionStats {
    fn put(&self, out: &mut String) {
        self.mask.put(out);
        Every(&self.stats).put(out);
    }
}
impl Put for game_values::equipment::VariantNamedBonus {
    fn put(&self, out: &mut String) {
        self.owner.put(out);
        self.handle.put(out);
        Text(&self.name).put(out);
        Text(&self.description).put(out);
    }
}
impl Put for game_values::equipment::VariantBonusSource {
    fn put(&self, out: &mut String) {
        self.named.put(out);
        self.idea.as_deref().map(Text).put(out);
        self.idea_token.put(out);
        Every(&self.stats).put(out);
        Every(&self.terrain_attrition).put(out);
        self.trait_name.as_deref().map(Text).put(out);
    }
}
impl Put for game_values::equipment::VariantDesignState {
    fn put(&self, out: &mut String) {
        self.parent.put(out);
        self.max_version.put(out);
        self.is_frame.put(out);
        self.manpower.put(out);
        self.auto_upgraded.put(out);
        self.highlight.put(out);
        self.can_upgrade_type.put(out);
        self.can_upgrade_variant.put(out);
        self.can_upgrade_modules.put(out);
        self.role_icon_index.put(out);
        self.division_names_group.as_deref().map(Text).put(out);
        self.pending_parent_version.put(out);
        self.module_priority_sum.put(out);
        Every(&self.module_mission_exclusions).put(out);
        Every(&self.terrain_attrition).put(out);
        Every(&self.niches).put(out);
        self.build_cost.put(out);
        Every(&self.build_resources).put(out);
        self.design_team.put(out);
        self.design_team_serialized.put(out);
        self.design_team_traits.put(out);
        Every(&self.design_team_bonus).put(out);
        Every(&self.named_bonuses).put(out);
        Every(&self.bonus_sources).put(out);
        Every(&self.named_sources).put(out);
        Every(&self.mission_stats).put(out);
        Every(&self.stat_cache).put(out);
    }
}
impl Put for engine_native::cadvisor::Row {
    fn put(&self, out: &mut String) {
        self.pointer.put(out);
        self.character.put(out);
        self.country.put(out);
        self.ordinal.put(out);
        self.key_start.put(out);
        self.key_len.put(out);
        self.idea_start.put(out);
        self.idea_len.put(out);
        self.slot_start.put(out);
        self.slot_len.put(out);
        self.modifier_start.put(out);
        self.modifier_len.put(out);
        self.modifier_recorded.put(out);
        self.modifier_failure.put(out);
        self.tooltip_start.put(out);
        self.tooltip_len.put(out);
        self.tooltip_recorded.put(out);
        self.tooltip_failure.put(out);
    }
}
impl Put for engine_native::cadvisor::DefinitionDemand {
    fn put(&self, out: &mut String) {
        self.characters.put(out);
        self.rows.put(out);
        self.bytes.put(out);
    }
}
impl Put for engine_native::cadvisor::ModifierDemand {
    fn put(&self, out: &mut String) {
        self.rows.put(out);
        self.bytes.put(out);
        self.tooltip_bytes.put(out);
    }
}
impl Put for engine_native::allocation_equipment_row::Row {
    fn put(&self, out: &mut String) {
        self.source_ordinal.put(out);
        self.archetype_id.put(out);
        self.amount_raw.put(out);
        self.archetype_pointer.put(out);
    }
}
impl Put for engine_native::ccharacter::Row {
    fn put(&self, out: &mut String) {
        self.id.put(out);
        self.country.put(out);
        self.name_token_id.put(out);
        self.gender.put(out);
        self.roster.put(out);
        self.ordinal.put(out);
        self.name_start.put(out);
        self.name_len.put(out);
        self.token_start.put(out);
        self.token_len.put(out);
        self.template.put(out);
        self.template_identity.put(out);
        self.template_file_start.put(out);
        self.template_file_len.put(out);
    }
}
impl Put for engine_native::ccharacter::Demand {
    fn put(&self, out: &mut String) {
        self.rows.put(out);
        self.bytes.put(out);
    }
}
impl Put for engine_native::ccharacter::NameWalk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.bytes_len.put(out);
        self.required_bytes.put(out);
    }
}
impl Put for engine_native::ccharacter::manager::Entry {
    fn put(&self, out: &mut String) {
        self.pointer.put(out);
        self.id.put(out);
        self.country.put(out);
        self.roster.put(out);
        self.ordinal.put(out);
    }
}
impl Put for engine_native::ccharacter::template::Identity {
    fn put(&self, out: &mut String) {
        self.tag.put(out);
        self.line.put(out);
        self.generated.put(out);
    }
}
impl Put for engine_native::equipment_entry::Row {
    fn put(&self, out: &mut String) {
        self.source_ordinal.put(out);
        self.variant_handle.put(out);
        self.amount_raw.put(out);
        self.variant_pointer.put(out);
    }
}
impl Put for engine_native::cequipment_variant::Row {
    fn put(&self, out: &mut String) {
        self.id.put(out);
        self.equipment_token.put(out);
        self.archetype_token.put(out);
        self.creator_link.put(out);
        self.origin_link.put(out);
        self.append_variant_name.put(out);
        self.obsolete.put(out);
        self.classifier_flags.put(out);
        self.mission_mask.put(out);
    }
}
impl Put for engine_native::cequipment_variant::TextSpan {
    fn put(&self, out: &mut String) {
        self.start.put(out);
        self.len.put(out);
    }
}
impl Put for engine_native::cequipment_variant::DefinitionRow<Option<game_values::equipment::VariantDesignState>> {
    fn put(&self, out: &mut String) {
        self.identity.put(out);
        self.archetype_pointer.put(out);
        self.organisation_pointer.put(out);
        self.source_links.put(out);
        self.display_name.put(out);
        self.variant_name.put(out);
        self.explicit_entity.put(out);
        self.icon_active.put(out);
        self.icon_kind.put(out);
        self.icon.put(out);
        self.version.put(out);
        self.design.put(out);
    }
}
impl Put for engine_native::cequipment_variant::TextOutcome {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.bytes_len.put(out);
        self.required_bytes.put(out);
    }
}
impl Put for engine_native::cequipment_variant::DesignSourceLinks {
    fn put(&self, out: &mut String) {
        Every(&self.direct).put(out);
        self.provider.put(out);
    }
}
impl Put for engine_native::cequipment_variant::pool::StockpileRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.ordinal.put(out);
        self.variant_handle.put(out);
        self.amount_raw.put(out);
    }
}
impl Put for engine_native::cequipment_variant::pool::DivisionRow {
    fn put(&self, out: &mut String) {
        self.division.put(out);
        self.template.put(out);
        self.country.put(out);
        self.ordinal.put(out);
        self.variant_handle.put(out);
        self.amount_raw.put(out);
    }
}
impl Put for engine_native::cequipment_variant::VerifiedStat {
    fn put(&self, out: &mut String) {
        self.variant_id.put(out);
        self.classifier_flags.put(out);
        self.value.put(out);
    }
}
impl Put for engine_native::cequipment_variant::VariantStatFingerprint {
    fn put(&self, out: &mut String) {
        self.upgrades.put(out);
        self.modules.put(out);
        self.bonus_sources.put(out);
        self.named_bonuses.put(out);
        self.org_bonuses.put(out);
        self.resource_build_cost.put(out);
        self.definition.put(out);
        self.classifier_flags.put(out);
        self.equipment_token.put(out);
        self.dlc_mask.put(out);
        self.thrust_factor.put(out);
    }
}
impl Put for engine_native::cequipment_variant::Organisation {
    fn put(&self, out: &mut String) {
        self.author.put(out);
        self.trait_count.put(out);
        Every(&self.bonuses).put(out);
    }
}
impl Put for engine_native::cequipment_variant::StatsRow {
    fn put(&self, out: &mut String) {
        self.variant.put(out);
        self.values.put(out);
        self.organisation.put(out);
    }
}
impl Put for engine_native::operation_assigned_operative::Row {
    fn put(&self, out: &mut String) {
        self.operation.put(out);
        self.ordinal.put(out);
        self.operative.put(out);
        self.selection.put(out);
    }
}
impl Put for engine_native::coperation_instance::EquipmentTotal {
    fn put(&self, out: &mut String) {
        self.archetype.put(out);
        self.amount.put(out);
    }
}
impl Put for engine_native::coperation_instance::Equipment {
    fn put(&self, out: &mut String) {
        self.variant.put(out);
        self.archetype.put(out);
        self.amount.put(out);
    }
}
impl Put for engine_native::coperation_instance::Requirement {
    fn put(&self, out: &mut String) {
        self.amount.put(out);
        self.days.put(out);
        self.archetype.put(out);
        self.equipment.put(out);
        self.uses_time.put(out);
    }
}
impl Put for engine_native::coperation_instance::Row {
    fn put(&self, out: &mut String) {
        self.id.put(out);
        self.owner.put(out);
        self.target.put(out);
        self.target_province.put(out);
        self.definition_token.put(out);
        self.preparation_current.put(out);
        self.preparation_required.put(out);
        self.flag_40.put(out);
        self.auto_repeat.put(out);
        self.terminal.put(out);
        self.bonus.put(out);
        self.detected.put(out);
        (self.effect_description.start, self.effect_description.len).put(out);
        self.start_hour.put(out);
        self.duration_days.put(out);
        self.phase_count.put(out);
        self.assigned_slots.put(out);
        self.parts_start.put(out);
        self.requirement_count.put(out);
        self.equipment_count.put(out);
        self.equipment_total_count.put(out);
        self.equipment_allow_zero.put(out);
    }
}
impl Put for engine_native::corder_instance::Row {
    fn put(&self, out: &mut String) {
        self.owner_group.put(out);
        self.instance.put(out);
        self.country.put(out);
        self.order_type.put(out);
        self.active.put(out);
        self.paradrop_target.put(out);
        self.path_start.put(out);
        self.path_len.put(out);
        self.target_start.put(out);
        self.target_len.put(out);
    }
}
impl Put for engine_native::corder_instance::Walk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        self.root_outcome.put(out);
        self.visited.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.geometry_len.put(out);
    }
}
impl Put for engine_native::corder_instance::child_fronts::Inputs {
    fn put(&self, out: &mut String) {
        self.area_province_count.put(out);
        self.count.put(out);
        self.group_child_count.put(out);
        self.sections.put(out);
    }
}
impl Put for engine_native::corder_instance::child_fronts::Section {
    fn put(&self, out: &mut String) {
        self.group.put(out);
        self.segment_start.put(out);
        self.segment_end.put(out);
    }
}
impl Put for engine_native::corder_instance::child_fronts::Walk {
    fn put(&self, out: &mut String) {
        self.sections.put(out);
        self.area_failures.put(out);
        self.header_failures.put(out);
        self.section_failures.put(out);
    }
}
impl Put for engine_native::corder_instance::PlanRow {
    fn put(&self, out: &mut String) {
        self.owner_group.put(out);
        self.instance.put(out);
        self.front.put(out);
        self.front_valid.put(out);
        self.section.put(out);
        self.segment_start.put(out);
        self.segment_end.put(out);
        self.blitz.put(out);
        self.withdraw.put(out);
        self.fallback.put(out);
        self.virtual_order.put(out);
        self.has_child.put(out);
        self.child_fronts.put(out);
        self.owner_override.put(out);
        self.invasion_transports.put(out);
        self.execution.put(out);
        self.assigned_start.put(out);
        self.assigned_len.put(out);
        self.predecessors_start.put(out);
        self.predecessors_len.put(out);
        self.successors_start.put(out);
        self.successors_len.put(out);
        self.names.put(out);
    }
}
impl Put for engine_native::corder_instance::PlanWalk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.assigned.put(out);
        self.links.put(out);
        self.names.put(out);
    }
}
impl Put for engine_native::corder_instance::ParadropPreparationTerms {
    fn put(&self, out: &mut String) {
        self.target.put(out);
        self.country_term.put(out);
        self.relation_term.put(out);
        self.leader_term.put(out);
        self.days_term.put(out);
    }
}
impl Put for engine_native::corder_instance::ParadropPreparationInputs {
    fn put(&self, out: &mut String) {
        self.progress.put(out);
        self.terms.put(out);
    }
}
impl Put for engine_native::corder_instance::OrderExecutionInputs {
    fn put(&self, out: &mut String) {
        self.route_is_ok.put(out);
        self.paradrop.put(out);
    }
}
impl Put for engine_native::cproduction_status::AvailableEquipmentRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.roster_kind.put(out);
        self.ordinal.put(out);
        self.variant.put(out);
    }
}
impl Put for engine_native::cproduction_status::LicenseRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.ordinal.put(out);
        self.variant.put(out);
    }
}
impl Put for engine_native::cproduction_status::design_templates::DesignTemplate {
    fn put(&self, out: &mut String) {
        self.uses.put(out);
        self.factor.put(out);
        Every(&self.equipment).put(out);
    }
}
impl Put for engine_native::cproduction_status::equipment_license::Row {
    fn put(&self, out: &mut String) {
        self.owner.put(out);
        self.ordinal.put(out);
        self.giver.put(out);
        self.lended_cic.put(out);
        self.required_cic.put(out);
        self.start_date.put(out);
        self.parent.put(out);
        self.operand_raw.put(out);
        self.equipment_start.put(out);
        self.equipment_len.put(out);
    }
}
impl Put for engine_native::cproduction_status::equipment_line::Row {
    fn put(&self, out: &mut String) {
        self.handle.put(out);
        self.country.put(out);
        self.kind.put(out);
        self.variant.put(out);
        self.mio.put(out);
        self.active_factories.put(out);
        self.requested_factories.put(out);
        self.cost_raw.put(out);
        self.speed_raw.put(out);
        self.produced_raw.put(out);
        self.priority.put(out);
        self.amount.put(out);
        self.max_factories.put(out);
        self.efficiency_raw.put(out);
    }
}
impl Put for engine_native::cproduction_status::equipment_modules::Unlocks {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        Every(&self.unlocked).put(out);
        Every(&self.newest).put(out);
    }
}
impl Put for engine_native::cproduction_status::FactoryGroup {
    fn put(&self, out: &mut String) {
        self.levels.put(out);
        self.total_raw.put(out);
        self.controlled_raw.put(out);
        self.owned_raw.put(out);
        self.damaged_raw.put(out);
        self.used.put(out);
        self.unavailable.put(out);
        self.from_subjects.put(out);
        self.to_overlord.put(out);
        self.from_others.put(out);
        self.to_others.put(out);
    }
}
impl Put for engine_native::cproduction_status::FactoryRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.military.put(out);
        self.naval.put(out);
        self.civilian.put(out);
        self.civilian_license_exports.put(out);
        self.civilian_trade_exports.put(out);
        self.consumer_goods.put(out);
        self.special_projects.put(out);
        self.license_imports.put(out);
        self.trade_imports.put(out);
        self.contract_payments.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::Span {
    fn put(&self, out: &mut String) {
        self.start.put(out);
        self.len.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::Row {
    fn put(&self, out: &mut String) {
        self.template.put(out);
        self.owner.put(out);
        self.name.put(out);
        self.name_key.put(out);
        self.unit_type.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::Walk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.bytes_len.put(out);
        self.required_bytes.put(out);
        self.required_name_bytes.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::SubunitCount {
    fn put(&self, out: &mut String) {
        self.width.put(out);
        self.token.put(out);
        self.local.put(out);
        self.count.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::RosterDigest {
    fn put(&self, out: &mut String) {
        self.roster.put(out);
        self.countries.put(out);
        self.icon_count.put(out);
        self.country_count.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::DisplayName {
    fn put(&self, out: &mut String) {
        self.literal.put(out);
        self.fallback_key.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::Settings {
    fn put(&self, out: &mut String) {
        self.roster_ordinal.put(out);
        self.priority.put(out);
        self.is_army_hq.put(out);
        self.locked.put(out);
        self.obsolete.put(out);
        self.obsolete_change_date.put(out);
        self.force_allow_recruiting.put(out);
        self.allow_new_equipment.put(out);
        self.allow_foreign_equipment.put(out);
        self.parent.put(out);
        self.creator_country.put(out);
        self.origin_type.put(out);
        self.fake_intel.put(out);
        self.division_cap.put(out);
        self.equipment_niche.put(out);
        self.role.put(out);
        self.ai_role.put(out);
        self.ai_role_fallback.put(out);
        self.total_manpower.put(out);
        self.command_power_cost.put(out);
        self.training_time.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::IconRow {
    fn put(&self, out: &mut String) {
        self.manpower_exile.put(out);
        self.names_group.put(out);
        self.template.put(out);
        self.pointer.put(out);
        self.owner.put(out);
        self.unit_type.put(out);
        self.unit_type_failure.put(out);
        self.priority_unit.put(out);
        self.priority_unit_name.put(out);
        self.custom_icon.put(out);
        self.custom_icon_nato.put(out);
        self.formation_division_count.put(out);
        self.display_name.put(out);
        self.name_key.put(out);
        self.representative.put(out);
        self.counts.put(out);
        self.grids.put(out);
        self.cells.put(out);
        self.grid_dimensions.put(out);
        self.details_fresh.put(out);
        self.details_failure.put(out);
        self.settings.put(out);
        self.forbidden_equipment.put(out);
        self.equipment_failure.put(out);
        self.country.put(out);
        self.foreign_country.put(out);
        self.model_category.put(out);
        self.model_entity.put(out);
        self.excluded_variants.put(out);
        self.model_failure.put(out);
    }
}
impl Put for engine_native::creferenced_division_template::IconWalk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.name_bytes_len.put(out);
        self.bytes_len.put(out);
        self.counts_len.put(out);
        self.variants_len.put(out);
    }
}
impl Put for engine_native::ctechnology_sharing_faction::Snapshot {
    fn put(&self, out: &mut String) {
        self.base_raw.put(out);
        Every(&self.countries).put(out);
        Every(&self.bonuses).put(out);
    }
}
impl Put for engine_native::cvariables::Row {
    fn put(&self, out: &mut String) {
        self.name_start.put(out);
        self.name_len.put(out);
        self.value_raw.put(out);
    }
}
impl Put for engine_native::cvariables::NameWalk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.bytes_len.put(out);
        self.required_bytes.put(out);
    }
}
impl Put for engine_native::cvariables::ScopeRow {
    fn put(&self, out: &mut String) {
        self.scope.put(out);
        self.entries_start.put(out);
        self.entries_len.put(out);
        self.seed.put(out);
    }
}
impl Put for engine_native::cvariables::ScopeWalk {
    fn put(&self, out: &mut String) {
        self.outcome.put(out);
        if matches!(self.outcome, Outcome::Unavailable { .. }) { return }
        self.entries_len.put(out);
        self.required_entries.put(out);
        self.bytes_len.put(out);
        self.required_bytes.put(out);
    }
}
impl Put for engine_native::cvariables::Store {
    fn put(&self, out: &mut String) {
        self.scope.put(out);
        self.container.put(out);
        Text(&self.header).put(out);
        self.seed.put(out);
    }
}
