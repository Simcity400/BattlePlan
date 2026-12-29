"""Checked paths through the projection writers that pass rows in buffers.

The endpoints are the methods in native_proofs.py. Each path names both
the game's serialization roles and the recorder operands. If a native
reader starts asking for a different position or width, its path closes.
"""
from dataclasses import replace


def projections(readers, Input):
    result = {}
    unknown = Input("unresolved reader", "", 0, 0)

    def sites(*names):
        found = set()
        for name in names:
            values = readers.inputs.get("engine." + name, ())
            found.update(values or [unknown])
        return found

    def methods(role, *entries):
        return {Input(role, "native method", entry, 0) for entry in entries}

    def word(token, name):
        return {Input(name, "save key", token, 0)}

    def operand(entry, name, offset, width):
        values = readers.inputs.get("engine." + name, ())
        expected = {(offset, width)}
        if width == "list":
            expected = {(offset, 8), (offset + 12, 4)}
        if {(v.offset, v.width) for v in values} != expected:
            return {unknown}
        return {replace(v, owner="path operand", site=entry) for v in values}

    def scalar(column, methods, entry, member, offset, width, token, name):
        result[column] = methods | operand(entry, member, offset, width) | word(token, name)

    game = sites("world.GameState.SINGLETON_RVA")
    saved = game | methods("CGameState save/load", 0x20ec3e0, 0x20ec5b0, 0x20eeaf0)
    date = sites("parts.GameDate.VTABLE_RVA", "parts.GameDate.PERSISTENT_VTABLE_RVA")
    hour = game | date | methods("date bases", 0x20dc345) | sites("world.GameState.CLOCK_CONSTRUCTION_RVA", "world.GameState.HOURLY_UPDATE_RVA")
    result["Clock.hour"] = hour | operand(0x20f7c10, "world.GameState.CURRENT_HOUR", 0x460, 4)
    session = saved | methods("session load and elapsed time", 0x20ec460, 0x215d2c0, 0x2157bb0)
    scalar("Clock.play_time", session, 0x2157bb0, "world.GameState.PLAY_TIME", 0x488, 8, 0x3682, "session")
    scalar("Clock.seed", saved | methods("seed store", 0x20dc5a9), 0x20ec5b0, "world.GameState.CAMPAIGN_SEED", 0x710, 4, 0x35a9, "game_unique_seed")
    scalar("Clock.speed", saved, 0x20ec5b0, "world.GameState.SPEED", 0x4b4, 4, 0x6e, "speed")
    campaign = saved | sites("world.GameState.CLOCK_CONSTRUCTION_RVA")
    scalar("Campaign.id", campaign, 0x20ec5b0, "world.GameState.CAMPAIGN_ID", 0x718, 0, 0x3b80, "game_unique_id")
    scalar("Campaign.start", saved | result["Clock.hour"] | methods("start date", 0x20dc37d), 0x20ec5b0, "world.GameState.START_DATE", 0x4a0, 4, 0x28e0, "start_date")

    ids = saved | methods("campaign allocation counters", 0x20dc5d9)
    scalar("Clock.navy_id", ids, 0x20ec5b0, "army.SaveAllocationCounters.NAVY_ID", 0x73c, 0, 0x34a5, "navy_id")
    scalar("Clock.land_combat_id", ids, 0x20ec5b0, "army.SaveAllocationCounters.LAND_COMBAT_ID", 0x738, 0, 0x34a6, "land_combat_id")

    # Country.walk checks the tag and link counts, resolves both the slot
    # and the object's own ID and requires the identical pointer on return.
    country = saved | word(0x2d49, "countries") | sites("country.Country.VTABLE_RVA")
    country |= methods("country registry", 0x20dc246, 0x20dc264, 0x2134ef0, 0xdaa9e0, 0x20dd3a0)
    country |= methods("country link lookup and insertion", 0xdaa230, 0xdaa3c0, 0x210df60)
    country |= operand(0x20ec5b0, "world.GameState.COUNTRIES", 0x310, "list")
    country |= operand(0xdaa230, "world.GameState.COUNTRY_LINKS", 0x340, "list")
    country |= operand(0xdaa9e0, "world.GameState.COUNTRY_TAGS", 0x358, "list")
    country |= operand(0x20ec5b0, "country.Country.ID", 8, 4)
    result["Countries.id"] = result["Countries.canonical_slot"] = result["Countries.tag"] = country
    country_values = methods("CCountry save/load", 0xd4d300, 0xd42c60)
    for column, member, offset, token, spelling in [
            ("command_power_raw", "COMMAND_POWER", 0x1f0, 0x3883, "command_power"),
            ("stability_raw", "STABILITY", 0x10a8, 0x2883, "stability"),
            ("war_support_raw", "WAR_SUPPORT", 0x10b0, 0x37fd, "war_support")]:
        scalar("Countries." + column, country_values, 0xd4d300, "country.Country." + member, offset, 8, token, spelling)
    manpower = country_values | methods("CCountryManpower save/load", 0x21e4ef0, 0x21e4f60) | word(0x283c, "manpower")
    manpower |= operand(0xd4d300, "parts.Country.MANPOWER", 0x328, 0)
    manpower |= operand(0x21e4ef0, "parts.CountryManpower.RESIDUAL", 0xc, 0)
    scalar("Countries.manpower_residual", manpower, 0x21e4ef0, "country.Country.MANPOWER_RESIDUAL", 0x334, 4,
           0x2b75, "current")
    politics = country_values | sites("parts.PoliticalStatus.VTABLE_RVA") | word(0x2ffa, "politics")
    politics |= methods("CPoliticalStatus save/load", 0xf377a0, 0xf36430)
    politics |= operand(0xd4d300, "country.Country.POLITICAL_STATUS", 0xf68, 8)
    politics |= operand(0xf36430, "parts.PoliticalStatus.COUNTRY", 0xc8, 8)
    scalar("Countries.political_power_raw", politics, 0xf377a0, "parts.PoliticalStatus.POLITICAL_POWER",
           0xe0, 8, 0x301e, "political_power")

    # State.walk checks the primary table and ID against the registry slot.
    state = saved | word(0x2e3b, "states") | sites("world.State.VTABLE_RVA")
    state |= methods("state registry", 0x20dc219, 0x20dd3a0)
    state |= operand(0x20ec5b0, "world.GameState.STATES", 0x2c8, "list")
    result["States.id"] = state | operand(0x20ec5b0, "world.State.ID", 0x48, 4)
    state_values = methods("CState save/load", 0xdbbaa0, 0xdbc0f0)
    for name, offset, key, setter in [("owner", 0xc8, 0x283e, 0xdbc900), ("controller", 0xcc, 0x283f, 0xdbd370)]:
        pair = state_values | methods("state tag conversion", 0xdaa9e0, setter)
        scalar("States." + name, pair, 0xdbbaa0, "world.State." + name.upper(), offset, 4, key, name)
    scalar("States.custom_name", state_values, 0xdbbaa0, "world.State.PRIMARY_DISPLAY_NAME", 0x28, 0, 0x1b, "name")
    scalar("States.marked_owners", state_values, 0xdbbaa0, "world.State.CONTESTED_OWNERS", 0xd0, "list", 0x27ac, "contested_owners")
    category = state_values | sites("world.State.CATEGORY_VTABLE_RVA") | methods("state category lookup", 0xdd49c0)
    category |= operand(0xdbbaa0, "world.CATEGORY_OF_STATE_TOKEN", 8, 0)
    scalar("States.category", category, 0xdbbaa0, "world.State.CATEGORY", 0x848, 8, 0x3618, "state_category")
    pool = state_values | methods("CStateManpower save/load", 0x23e10f0, 0x23e10a0) | word(0x3635, "manpower_pool")
    pool |= operand(0xdbbaa0, "world.State.MANPOWER", 0x7e8, 0)
    for column, member, offset, token, spelling in [
            ("manpower_available", "AVAILABLE", 0x10, 0x2fe8, "available"),
            ("manpower_locked", "LOCKED", 0x14, 0x2de4, "locked"),
            ("population", "POPULATION", 0x18, 0x2a12, "total")]:
        effective = operand(0xdbbaa0, "world.State." + column.upper(), 0x7e8 + offset, 4)
        scalar("States." + column, pool | effective, 0x23e10f0, "world.StateManpower." + member, offset, 4, token, spelling)

    # DivisionSeed gathers the primary and persistent headers. The base
    # serializes the handle, the derived object serializes the status.
    army = country | country_values | word(0x2faa, "units") | word(11, "id")
    army |= sites("army.Army.VTABLE_RVA", "army.Army.SECONDARY_VTABLE_RVA")
    army |= methods("CArmy and CUnit persistent bases", 0x1b65070, 0x1b64d10, 0x14275c0, 0x1425870)
    army |= operand(0xd4d300, "country.Country.DIVISIONS", 0x290, "list")
    army |= operand(0x1b65070, "army.Army.SECONDARY_BASE", 0x10, 8)
    result["DivisionStatus.division"] = army | operand(0x14275c0, "army.Unit.HANDLE", 0x18, 8)
    result["DivisionStatus.country_ordinal"] = army
    status = methods("CArmy save/load", 0x1b64d20, 0x1b640e0)
    for column, member, offset, key, name in [
            ("entrenchment", "ENTRENCHMENT", 0x458, 0x2ed7, "dig_in"),
            ("entrenchment_cap", "ENTRENCHMENT_CAP", 0x460, 0x34fa, "dig_in_cap"),
            ("supply_grace_maximum", "MAXIMUM_SUPPLY_GRACE", 0x600, 0x3a43, "max_supply"),
            ("experience", "EXPERIENCE", 0x430, 0x2e9a, "experience")]:
        scalar("DivisionStatus." + column, status, 0x1b64d20, "army.Army." + member, offset, 8, key, name)
    scalar("DivisionStatus.out_of_supply_days", status, 0x1b64d20, "army.Army.OUT_OF_SUPPLY_DAYS",
           0x498, 4, 0x335f, "out_of_supply_days")
    scalar("DivisionStatus.supply_grace_remaining", result["DivisionStatus.out_of_supply_days"],
           0x1b64d20, "army.Army.REMAINING_SUPPLY_GRACE", 0x610, 8, 0x4ced, "army_current_supply_ratio")
    result["DivisionStatus.supply_grace_exact"] = result["DivisionStatus.supply_grace_remaining"]

    # walk_slots checks both backlinks, index bounds and uniqueness. The
    # idle and occupied constructors both store the slot number.
    research = country | country_values | word(0x285f, "technology") | word(0x2e67, "slots")
    research |= sites("research.TechnologyStatus.VTABLE_RVA", "research.ResearchSlot.VTABLE_RVA")
    research |= methods("technology slot registry", 0x1285900, 0x12849e0, 0x1285c70, 0x12835b0, 0x12836e0)
    research |= operand(0xd4d300, "country.Country.TECHNOLOGY_STATUS", 0xf38, 8)
    research |= operand(0x1285c70, "parts.TechnologyStatus.COUNTRY", 0x130, 8)
    research |= operand(0x1285900, "parts.TechnologyStatus.RESEARCH_SLOTS_DATA", 0xa0, "list")
    research |= operand(0x12836e0, "parts.ResearchSlot.STATUS", 0x10, 8)
    result["ResearchSlots.country"] = research
    result["ResearchSlots.index"] = research | operand(0x12836e0, "research.ResearchSlot.INDEX", 0x40, 4)
    slot = methods("CResearchSlot save/load", 0x12838b0, 0x1283840)
    for column, member, offset, token, spelling in [
            ("banked_days_raw", "BANKED_DAYS", 0x20, 0x31de, "points"),
            ("applied_days_raw", "APPLIED_DAYS", 0x28, 0x34bb, "used_saved_points"),
            ("research_speed_raw", "RESEARCH_SPEED", 0x38, 0x3684, "points_factor")]:
        scalar("ResearchSlots." + column, slot, 0x12838b0, "research.ResearchSlot." + member, offset, 8, token, spelling)
    result["ResearchSlots.technology_handle"] = word(0x2a4e, "empty") | operand(0x1285900, "research.ResearchSlot.TECHNOLOGY_HANDLE", 8, 4)
    result["ResearchSlots.technology_present"] = operand(0x1285900, "parts.ResearchSlot.TECHNOLOGY", 0x18, 8)

    # read_line accepts exactly these four dynamic types. All four must
    # reach the same equipment and general-line helpers in both directions.
    line = country | country_values | word(0x2fb4, "production") | word(11, "id")
    line |= sites("equipment.ProductionStatus.VTABLE_RVA")
    line |= methods("CProductionLine persistent base", 0x2ef4ca0, 0x2ef4d10)
    line |= methods("production line registry", 0xfd9410, 0xfd63c0, 0xfa2740, 0xfa2220, 0xfab0a0, 0xfaafd0)
    for kind, key, name, save, load in [
            ("Military", 0x2fb0, "military_lines", 0x273c400, 0x273c410),
            ("Naval", 0x2fb1, "naval_lines", 0x273cca0, 0x273cd20),
            ("ShipRefit", 0x3b7f, "ship_refit_lines", 0xfab960, 0xfab9a0),
            ("RailwayGun", 0x2a1b, "railway_gun_lines", 0x273d840, 0x273d880)]:
        line |= sites("parts." + kind + "ProductionLine.VTABLE_RVA") | word(key, name)
        line |= methods(kind + " production line save/load", save, load)
    line |= operand(0xd4d300, "country.Country.PRODUCTION_STATUS", 0xf40, 8)
    line |= operand(0xfd63c0, "equipment.ProductionStatus.COUNTRY", 0x2a8, 8)
    line |= operand(0xfd9410, "equipment.ProductionStatus.LINES", 0x58, "list")
    line |= operand(0xfa2220, "equipment.LINE_STATUS", 0x20, 8)
    result["ProductionLines.handle"] = line | operand(0xfab0a0, "equipment.LINE_HANDLE", 8, 8)
    result["ProductionLines.country"] = result["ProductionLines.kind"] = line
    for column, member, offset, width, token, spelling in [
            ("active_factories", "ACTIVE", 0x14, 4, 0x35ce, "active_factories"),
            ("cost_raw", "COST", 0x28, 8, 0x2853, "cost"), ("speed_raw", "SPEED", 0x30, 8, 0x6e, "speed"),
            ("produced_raw", "PRODUCED", 0x38, 8, 0x2fac, "produced"), ("priority", "PRIORITY", 0x44, 4, 0x8d, "priority"),
            ("amount", "AMOUNT", 0x48, 4, 0x1a1, "amount")]:
        scalar("ProductionLines." + column, line, 0xfab0a0, "equipment.LINE_" + member, offset, width, token, spelling)
    equipment = "equipment.ProductionStatusEquipmentLine."
    scalar("ProductionLines.requested_factories", line, 0xfa2740, equipment + "REQUESTED_FACTORIES", 0xe8, 4, 0x35c9, "requested_factories")
    scalar("ProductionLines.mio", line, 0xfa2740, equipment + "INDUSTRIAL_ORGANISATION_CID", 0x90, 8, 0x4ad8, "industrial_manufacturer")

    # LandCombatReader.header checks the type and both side backlinks;
    # row reads the province, day and duration from one 16-byte buffer.
    battle = saved | word(0x2916, "combat") | word(0x2919, "land_combat") | word(11, "id")
    battle |= word(0x39a5, "border_war_combat") | word(0x291a, "naval_combat")
    battle |= methods("combat types", 0x1c060d0, 0x1b94ff0, 0x1ae7330, 0x1c021f0, 0x1b8e540, 0x1bec240)
    battle |= sites("ship.NavalCombat.VTABLE_RVA")
    battle |= sites("army.LandCombat.VTABLE_RVA", "army.LandCombat.BODY_VTABLE_RVA",
                    "parts.LandBorderWarCombat.VTABLE_RVA", "parts.LandBorderWarCombat.BODY_VTABLE_RVA")
    battle |= methods("combat registry and persistent base", 0x20dc1f4, 0x1c1aad0, 0x1c1ab50, 0x1c02350, 0x1c02330, 0x1bec790, 0x1bec450,
                      0x1b91c00, 0x1b91b70, 0x1c02340, 0x1b91ab0, 0x1c02320)
    battle |= operand(0x20ec5b0, "world.GameState.COMBATS", 0x260, 0)
    battle |= operand(0x1c02350, "army.LandCombat.BODY", 0x10, 8)
    result["LandCombats.id"] = battle | operand(0x1bec790, "army.LandCombat.HANDLE", 0x18, 8)
    province = sites("world.Province.VTABLE_RVA") | methods("combat province", 0x20dc20a, 0x1bed5a0, 0x2134eb0)
    province |= operand(0x2134eb0, "world.GameState.PROVINCES", 0x2b0, "list")
    province |= operand(0x1bec790, "world.Province.ID", 0xa4, 4)
    scalar("LandCombats.province", province, 0x1bec790, "army.LandCombat.PROVINCE", 0x38, 8, 0x286d, "location")
    ticks = methods("land and border war updates", 0x1c05f60, 0x1b90d10)
    scalar("LandCombats.duration", ticks | methods("duration check", 0x1c02530), 0x1bec790,
           "army.LandCombat.DURATION", 0x44, 4, 0x6d, "duration")
    scalar("LandCombats.day", ticks | methods("day update", 0x1c06050), 0x1bec790,
           "army.LandCombat.DAY", 0x40, 4, 0x7c, "day")

    # The side vector contains a heterogeneous CUnit*. Each of the three
    # accepted concrete types goes through the same base handle helpers.
    sides = word(0x28f5, "attacker") | word(0x28f6, "defender") | word(0x28a3, "unit")
    sides |= sites("army.LandCombatant.VTABLE_RVA", "parts.LandBorderWarCombatant.VTABLE_RVA")
    sides |= methods("combat participants", 0x1bf3590, 0x1bf2fc0, 0x1b90a20, 0x1b90020,
                     0x1bea7b0, 0x1bea5d0, 0x1bee7a0, 0x1beb3f0)
    sides |= operand(0x1bec790, "army.LandCombat.ATTACKER", 0x28, 8)
    sides |= operand(0x1bec790, "army.LandCombat.DEFENDER", 0x30, 8)
    sides |= operand(0x1beb3f0, "army.LandCombatant.COMBAT", 0x18, 8)
    sides |= operand(0x1beb3f0, "army.LandCombatant.IS_ATTACKER", 0xd0, 1)
    sides |= operand(0x1bea7b0, "army.LandCombatant.UNITS", 0x20, "list")
    for owner in ("army.Army", "ship.TaskForce", "parts.RailwayGun"):
        sides |= sites(owner + ".VTABLE_RVA", owner + ".SECONDARY_VTABLE_RVA")
    sides |= methods("participant identity", 0x1b65070, 0x1b64d10, 0x1b64d20, 0x1b640e0, 0x14275c0, 0x1425870,
                     0x1415ec0, 0x1415d10, 0x1415d20, 0x1415710, 0x24d4b90, 0x24d4530, 0x24d4540, 0x24d31c0)
    sides |= operand(0x1b65070, "army.Army.SECONDARY_BASE", 0x10, 8)
    sides |= operand(0x1bea7b0, "army.Unit.HANDLE", 0x18, 8)
    sides |= methods("CUnit class comparisons", 0x1427a70, 0x142b970)
    sides |= operand(0x1427a70, "army.Unit.CLASS", 0x08, 4)
    for name in ("attackers", "defenders", "attacker_classes", "defender_classes"):
        result["LandCombats." + name] = sides
    return result
