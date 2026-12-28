use super::{Every, Put, Text};

impl Put for engine_research::ctechnology::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.technology_handle.put(out);
        self.database_index.put(out);
        self.applied_bonus_count.put(out);
        self.classifier.put(out);
        self.level.put(out);
        self.researched.put(out);
        self.progress_raw.put(out);
        self.ahead_reduction_years_raw.put(out);
    }
}

impl Put for engine_research::ctechnology_template::Row {
    fn put(&self, out: &mut String) {
        self.technology_handle.put(out);
        self.database_index.put(out);
        self.year.put(out);
        self.max_level.put(out);
        self.research_cost_raw.put(out);
        self.id_start.put(out);
        self.id_len.put(out);
    }
}

impl Put for engine_research::cresearch_slot::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.index.put(out);
        self.technology_handle.put(out);
        self.database_index.put(out);
        self.technology_present.put(out);
        self.research_speed_raw.put(out);
        self.banked_days_raw.put(out);
        self.applied_days_raw.put(out);
    }
}

impl Put for engine_research::climited_use_tech_bonus::Value {
    fn put(&self, out: &mut String) {
        self.id.put(out);
        Text(self.name.as_bytes()).put(out);
        self.ahead_reduction_raw.put(out);
        self.speed_bonus_raw.put(out);
    }
}

impl Put for engine_research::research_inputs::Row {
    fn put(&self, out: &mut String) {
        self.technology_pointer.put(out);
        self.template_pointer.put(out);
        self.status_pointer.put(out);
        self.template_year.put(out);
        self.template_index.put(out);
        self.template_max_level.put(out);
        self.slot.put(out);
        Text(self.token.as_bytes()).put(out);
        self.classifier.put(out);
        self.level.put(out);
        self.progress_raw.put(out);
        self.cost_raw.put(out);
        self.cost_scale_raw.put(out);
        self.cost_debug.put(out);
        self.ahead_reduction_raw.put(out);
        self.speed_bonus_raw.put(out);
        self.bonus_count.put(out);
    }
}

impl Put for engine_research::research_inputs::BonusRow {
    fn put(&self, out: &mut String) {
        self.source_pointer.put(out);
        self.country.put(out);
        self.index.put(out);
        self.ordinal.put(out);
        self.technology_handle.put(out);
        self.resolved.put(out);
        self.value.put(out);
        self.cost_reduction_raw.put(out);
    }
}

impl Put for engine_research::research_modifiers::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.index.put(out);
        self.ordinal.put(out);
        self.technology_handle.put(out);
        (self.kind as u32).put(out);
        self.raw.put(out);
        self.auxiliary.put(out);
        self.count.put(out);
        self.source_id.put(out);
        Text(self.name.as_bytes()).put(out);
    }
}

impl Put for engine_research::ctechnology_sharing_group::Row {
    fn put(&self, out: &mut String) {
        self.id.put(out);
        self.base_bonus.put(out);
        self.member_count.put(out);
    }
}

impl Put for engine_research::ctechnology_sharing_group::MemberRow {
    fn put(&self, out: &mut String) {
        self.group.put(out);
        self.ordinal.put(out);
        self.country.put(out);
        self.bonus.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::TemplateState {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.selected_staff.put(out);
        self.next_hq_order.put(out);
        self.lock_all.put(out);
        self.manager.put(out);
    }
}

impl Put for engine_deployment::cmilitary_deployment_conveyor::Row {
    fn put(&self, out: &mut String) {
        self.handle.put(out);
        self.country.put(out);
        self.ordinal.put(out);
        self.template.put(out);
        self.amount.put(out);
        self.location.put(out);
        self.priority.put(out);
        self.role_token.put(out);
        self.closed.put(out);
        self.name_start.put(out);
        self.name_len.put(out);
        self.exile_country.put(out);
    }
}

impl Put for engine_deployment::cmilitary_deployment_line::Row {
    fn put(&self, out: &mut String) {
        self.handle.put(out);
        self.conveyor.put(out);
        self.country.put(out);
        self.ordinal.put(out);
        self.name_order.put(out);
        self.amount.put(out);
        self.training_raw.put(out);
        self.max_training_raw.put(out);
        self.max_manpower.put(out);
        self.allow_zero_entries.put(out);
        self.equipment_allocations.put(out);
        self.distributable_priority.put(out);
        self.halting_reason_present.put(out);
        self.halting_reason.put(out);
        self.custom_name_start.put(out);
        self.custom_name_len.put(out);
        self.custom_flag_a.put(out);
        self.custom_flag_b.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::ManpowerRow {
    fn put(&self, out: &mut String) {
        self.line.put(out);
        self.side.put(out);
        self.ordinal.put(out);
        self.source_country.put(out);
        self.amount.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::EquipmentRow {
    fn put(&self, out: &mut String) {
        self.line.put(out);
        self.ordinal.put(out);
        self.variant_handle.put(out);
        self.amount_raw.put(out);
    }
}

impl Put for engine_deployment::carmy_upgrades_requests::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.army.put(out);
        self.priority.put(out);
    }
}

impl Put for engine_deployment::army_upgrade_request_row::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.army.put(out);
        self.ordinal.put(out);
        self.equipment.put(out);
        self.request_raw.put(out);
        self.total_raw.put(out);
    }
}

impl Put for engine_deployment::cupgrade_delivery::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.army.put(out);
        self.ordinal.put(out);
        self.status.put(out);
        self.progress_raw.put(out);
        self.total_progress_raw.put(out);
        self.allow_zero_entries.put(out);
    }
}

impl Put for engine_deployment::cupgrade_delivery::ProducedRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.army.put(out);
        self.delivery_ordinal.put(out);
        self.ordinal.put(out);
        self.equipment.put(out);
        self.amount_raw.put(out);
    }
}

impl Put for engine_deployment::unit_bonuses::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.ordinal.put(out);
        self.source_kind.put(out);
        self.source_id.put(out);
        self.source_number.put(out);
        self.label.put(out);
        self.targets.put(out);
    }
}

impl Put for engine_deployment::unit_bonuses::Target {
    fn put(&self, out: &mut String) {
        self.category.put(out);
        self.token.put(out);
        self.combat_width_raw.put(out);
        self.stats.put(out);
        self.grants.put(out);
    }
}

impl Put for engine_deployment::unit_bonuses::Grant {
    fn put(&self, out: &mut String) {
        self.category_token.put(out);
        self.add.put(out);
        self.display_as_percentage.put(out);
        self.stats.put(out);
    }
}

impl Put for engine_deployment::unit_bonuses::Stat {
    fn put(&self, out: &mut String) {
        self.selector.put(out);
        self.value_raw.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::LocalRequirement {
    fn put(&self, out: &mut String) {
        self.archetype_token.put(out);
        self.amount_raw.put(out);
    }
}

impl Put for engine_deployment::subunit_designs::ModuleNeed {
    fn put(&self, out: &mut String) {
        self.group.put(out);
        self.token.put(out);
        self.amount.put(out);
    }
}

impl Put for engine_deployment::subunit_designs::Row {
    fn put(&self, out: &mut String) {
        self.scope.put(out);
        self.token.put(out);
        self.stats.put(out);
        self.transport.put(out);
        self.fuel_factor.put(out);
        self.combat_width.put(out);
        self.group.put(out);
        self.types.put(out);
        self.affects_speed.put(out);
        self.requirements.put(out);
        self.essentials.put(out);
        self.categories.put(out);
        self.battalion_mults.put(out);
        self.weights.put(out);
        self.ordinal.put(out);
        self.unlocked.put(out);
        self.module_needs.put(out);
        self.cost_modifier.put(out);
        self.adjusters.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::LocalSubunitRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.token.put(out);
        self.requirements.put(out);
    }
}

impl Put for engine_deployment::cdeployment_status::Deployment {
    fn put(&self, out: &mut String) {
        self.status.put(out);
        self.clones.put(out);
    }
}

impl Put for engine_projects::nproject_sproject_context::Row {
    fn put(&self, out: &mut String) {
        self.province.put(out);
        self.progress.put(out);
        self.character_reference.put(out);
        self.country_present.put(out);
        self.country_reference.put(out);
        self.scientist_present.put(out);
        self.scientist_reference.put(out);
        self.state_present.put(out);
        self.state_reference.put(out);
    }
}

impl Put for engine_projects::nproject_sproject_history::Row {
    fn put(&self, out: &mut String) {
        self.owner.put(out);
        self.project.put(out);
        self.ordinal.put(out);
        self.prototype_reward_handle.put(out);
        self.option_handle.put(out);
        self.date.put(out);
        self.context.put(out);
    }
}

impl Put for engine_projects::nproject_cproject_state_machine::State {
    fn put(&self, out: &mut String) {
        self.current_offset.put(out);
        self.state_enums.put(out);
        self.not_completed.put(out);
        self.phase_progress.put(out);
        self.phase_target.put(out);
        self.prototype_progress.put(out);
        self.iterations.put(out);
    }
}

impl Put for engine_projects::nproject_cproject::Row {
    fn put(&self, out: &mut String) {
        self.source_pointer.put(out);
        self.owner.put(out);
        self.local_id.put(out);
        self.definition_id.put(out);
        self.program_reference.put(out);
        self.started.put(out);
        self.completed.put(out);
        self.state.put(out);
    }
}

impl Put for engine_projects::nproject_cbreakthrough_progress::Row {
    fn put(&self, out: &mut String) {
        self.owner.put(out);
        self.specialization.put(out);
        self.points.put(out);
    }
}

impl Put for engine_projects::special_facility_flags::Row {
    fn put(&self, out: &mut String) {
        self.province.put(out);
        self.flag.put(out);
    }
}

impl Put for engine_projects::nproject_cprogram::Assignment {
    fn put(&self, out: &mut String) {
        self.scientist.put(out);
        self.target.put(out);
        self.current.put(out);
        self.timed.put(out);
    }
}

impl Put for engine_projects::program_details::Operand {
    fn put(&self, out: &mut String) {
        self.kind.put(out);
        self.scientist.put(out);
        self.token.put(out);
        self.key.put(out);
        self.ordinal.put(out);
        self.assignment.put(out);
        self.raw.put(out);
    }
}

impl Put for engine_occupation::ccountry_occupation_status::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.garrison_template.put(out);
        self.default_law_present.put(out);
        self.law_start.put(out);
        self.law_len.put(out);
        self.occupied.put(out);
        self.occupied_reason.put(out);
    }
}

impl Put for engine_occupation::ccountry_occupation_data::LawRow {
    fn put(&self, out: &mut String) {
        self.controller.put(out);
        self.occupied.put(out);
        self.state.put(out);
        self.name_start.put(out);
        self.name_len.put(out);
    }
}

impl Put for engine_occupation::ccountry_occupation_data::GroupLawRow {
    fn put(&self, out: &mut String) {
        self.controller.put(out);
        self.occupied.put(out);
        self.scope_country.put(out);
        self.present.put(out);
        self.name_start.put(out);
        self.name_len.put(out);
    }
}

impl Put for engine_occupation::ccountry_occupation_status::ReserveManpowerRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.ordinal.put(out);
        self.source_country.put(out);
        self.amount.put(out);
    }
}

impl Put for engine_occupation::ccountry_occupation_status::TemplateSelection {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.occupied.put(out);
        self.state.put(out);
        self.template.put(out);
    }
}

impl Put for engine_occupation::cstate_garrison_data::Row {
    fn put(&self, out: &mut String) {
        self.controller.put(out);
        self.occupied.put(out);
        self.state.put(out);
        self.required_manpower.put(out);
        self.strength_ratio.put(out);
        self.garrison_required.put(out);
        self.serialized_flag.put(out);
        self.equipment.put(out);
        self.equipment_failure.put(out);
    }
}

impl Put for engine_occupation::cstate_garrison_data::ManpowerRow {
    fn put(&self, out: &mut String) {
        self.controller.put(out);
        self.occupied.put(out);
        self.state.put(out);
        self.ordinal.put(out);
        self.source_country.put(out);
        self.amount.put(out);
    }
}

impl Put for engine_occupation::cstate_garrison_data::equipment::Row {
    fn put(&self, out: &mut String) {
        self.equipment_token.put(out);
        self.archetype_token.put(out);
        self.archetype_active.put(out);
        self.required_raw.put(out);
        self.required_lookup_raw.put(out);
        self.allocated_raw.put(out);
        self.weight_raw.put(out);
    }
}

impl Put for engine_occupation::cresistance::Row {
    fn put(&self, out: &mut String) {
        self.state.put(out);
        self.country.put(out);
        self.level.put(out);
        self.speed.put(out);
        self.compliance.put(out);
        self.compliance_speed.put(out);
        self.active.put(out);
    }
}

impl Put for engine_occupation::cresistance::map_icons::Inputs {
    fn put(&self, out: &mut String) {
        self.markers.put(out);
        self.controller.put(out);
        self.receivers.put(out);
    }
}

impl Put for engine_occupation::cresistance::hover::Added {
    fn put(&self, out: &mut String) {
        self.value.put(out);
        self.controller.put(out);
        self.occupied.put(out);
        Text(&self.localisation).put(out);
    }
}

impl Put for engine_occupation::cresistance::hover::Inputs {
    fn put(&self, out: &mut String) {
        self.resistance.put(out);
        self.controller.put(out);
        self.exile_host.put(out);
        self.legitimacy.put(out);
        self.flow_from.put(out);
        self.flow.put(out);
        self.gain_ratio.put(out);
        Every(&self.added).put(out);
        self.sources.put(out);
        self.receivers.put(out);
        (Every(&self.effects[0]), Every(&self.effects[1])).put(out);
        self.effect_extras.put(out);
    }
}

impl Put for engine_characters::character_inputs::Trait {
    fn put(&self, out: &mut String) {
        self.token.put(out);
        self.ordinal.put(out);
    }
}

impl Put for engine_characters::character_inputs::TraitRow {
    fn put(&self, out: &mut String) {
        self.character.put(out);
        self.role.put(out);
        self.start.put(out);
        self.len.put(out);
    }
}

impl Put for engine_characters::character_inputs::Leader {
    fn put(&self, out: &mut String) {
        self.category.put(out);
        self.owner.put(out);
        self.skill_level.put(out);
    }
}

impl Put for engine_characters::character_inputs::OperativeRow {
    fn put(&self, out: &mut String) {
        self.character.put(out);
        self.reference.put(out);
        self.leader.put(out);
        self.start.put(out);
        self.len.put(out);
        self.name.put(out);
        self.codename.put(out);
        self.name_reason.put(out);
        self.codename_reason.put(out);
    }
}

impl Put for engine_characters::scientist_roster::Row {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.ordinal.put(out);
        self.character.put(out);
        self.trait_count.put(out);
        self.skill_count.put(out);
        self.active.put(out);
        self.injury_days.put(out);
        self.template_visibility.put(out);
        self.template_origin.put(out);
    }
}

impl Put for engine_characters::scientist_roster::SkillRow {
    fn put(&self, out: &mut String) {
        self.character.put(out);
        self.ordinal.put(out);
        self.token.put(out);
        self.level.put(out);
        self.experience_raw.put(out);
    }
}

impl Put for engine_visibility::unit_viewer_entry::Row {
    fn put(&self, out: &mut String) {
        self.unit.put(out);
        self.ordinal.put(out);
        self.viewer.put(out);
        self.level.put(out);
    }
}

impl Put for engine_visibility::visibility_inputs::CountryRow {
    fn put(&self, out: &mut String) {
        self.country.put(out);
        self.unit_modifier.put(out);
    }
}

impl Put for engine_visibility::visibility_inputs::StateRow {
    fn put(&self, out: &mut String) {
        self.state.put(out);
        self.country.put(out);
        self.network_modifier.put(out);
    }
}
