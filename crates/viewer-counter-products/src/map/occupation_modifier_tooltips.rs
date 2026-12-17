use dashboard_effects::ScriptedEffects;
use super::counter_content;
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScriptedText};
use content_reader_politics::occupation_modifiers::{Definition, Kind};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use viewer_foundation::tooltip_text::{self, Tooltip};

pub const TABLES: &[replay_data::rows::TableId] = &[
    replay_data::rows::TableId::States,
    replay_data::rows::TableId::StateResistance,
    replay_data::rows::TableId::CountryLinks,
    replay_data::rows::TableId::Countries,
    replay_data::rows::TableId::CountryAppearance,
    replay_data::rows::TableId::Politics,
    replay_data::rows::TableId::PoliticalParties,
    replay_data::rows::TableId::Autonomy,
    replay_data::rows::TableId::ReservedCountryNaming,
    replay_data::rows::TableId::LexicalTokens,
    replay_data::rows::TableId::ModifierDefinitions,
    replay_data::rows::TableId::SimulationFeatures,
];

pub fn build(
    content: &counter_content::Content,
    frame: &DecodedFrame,
    state: u32,
    definition: &Definition,
    viewer: u32,
) -> Tooltip {
    let mut out = Tooltip::default();
    let result = (|| {
        let mut scopes = recorded_scopes(frame, state, definition.kind)?;
        let controller_scope = usize::from(!definition.kind.is_core());
        let perspective = match scopes.scopes[controller_scope].this {
            EventObject::Country(country) => country,
            _ => return Err("occupation controller scope is not a country".into()),
        };
        let scripted = content.scripted.as_ref().as_ref().map_err(Clone::clone)?;
        let text = ScriptedText::new(frame, &content.localisation, scripted, perspective).viewing(viewer);
        let effects = scripted.effects()?;
        let context = dashboard_effects::effect_description::Context::new(
            &text,
            &content.localisation,
            perspective,
            "common/resistance_compliance_modifiers",
            effects.view(None),
        );
        Ok::<_, String>(
            dashboard_effects::effect_description::occupation_modifier_description(
                definition,
                &context,
                &mut scopes,
            ),
        )
    })();
    match result {
        Ok(description) => {
            out.line(
                false,
                0,
                "occupation modifier text",
                tooltip_text::displayable_flags(content.text_icons.as_ref(), description.text),
            );
            for (why, count) in description.refusals {
                *out.refused
                    .entry(format!("occupation modifier {}: {why}", definition.token))
                    .or_default() += count;
            }
        }
        Err(why) => out.refuse(&format!("occupation modifier {}", definition.token), why),
    }
    out
}

fn recorded_scopes(frame: &DecodedFrame, state: u32, kind: Kind) -> Result<EventScopes, String> {
    if kind == Kind::Invalid {
        return Err("occupation modifier has invalid type (1 definition)".into());
    }
    let state_row = frame
        .complete::<tables::States>()
        .map_err(|why| why.to_string())?
        .iter()
        .find(|row| row.id == state)
        .ok_or_else(|| format!("States lacks state {state}"))?;
    let resistance = frame
        .complete::<tables::StateResistance>()
        .map_err(|why| why.to_string())?
        .iter()
        .find(|row| row.state == state)
        .ok_or_else(|| format!("StateResistance lacks state {state}"))?;
    let occupied = if kind.is_core() {
        resistance
            .map
            .require("StateResistance.map")?
            .as_ref()
            .ok_or("StateResistance.map was unreadable when recorded")?
            .core_country
            .ok_or("occupation relation's occupied-country scope was not recorded")?
    } else {
        resistance.country
    };
    let links = dashboard_text::table_access::rows::<tables::CountryLinks>(frame)
        .map_err(|why| why.to_string())?;
    let slot = |raw| {
        dashboard_text::table_access::country_slot(&links, raw).map(|slot| slot.unwrap_or(0))
    };
    Ok(scopes(
        slot(state_row.controller)?,
        state,
        slot(occupied)?,
        kind.is_core(),
    ))
}

fn scopes(controller: u32, state: u32, occupied: u32, core: bool) -> EventScopes {
    let mut root = EventScope::of(if core {
        EventObject::Country(controller)
    } else {
        EventObject::State(state)
    });
    root.from = Link::Scope(1);
    let mut from = EventScope::of(EventObject::Country(if core {
        occupied
    } else {
        controller
    }));
    from.root = Link::Scope(0);
    if core {
        EventScopes::new(vec![root, from])
    } else {
        from.from = Link::Scope(2);
        let mut occupied = EventScope::of(EventObject::Country(occupied));
        occupied.root = Link::Scope(0);
        EventScopes::new(vec![root, from, occupied])
    }
}
