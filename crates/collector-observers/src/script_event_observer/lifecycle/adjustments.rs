use super::*;

fn values(
    memory: &impl Memory,
    base: usize,
    instance: usize,
    cooldown: bool,
    delta: Option<i32>,
) -> Result<(usize, i32), &'static str> {
    let (definition, days) = if cooldown {
        cooldown_result(memory, base, instance)?
    } else {
        let (definition, _) = selected(memory, base, instance, false)?;
        (
            definition,
            field(memory, instance, engine_decisions::ctimed_decision::DAYS)?,
        )
    };
    Ok((
        definition,
        delta.map_or(days, |delta| days.wrapping_add(delta)),
    ))
}
fn duration_script(days: i32) -> EventFeedScript {
    EventFeedScript {
        days: Some(days),
        ..Default::default()
    }
}
fn emit(instance: usize, tag: usize, cooldown: bool) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let stored = values(
        &memory,
        BASE.load(Ordering::Acquire),
        instance,
        cooldown,
        None,
    );
    if let Ok((_, days)) = stored
        && feed::decisions::write_result(
            instance,
            None,
            Some(days),
            EventFeedSource::DecisionDurationChanged,
        )
    {
        return;
    }
    feed::record_script(|world, memory, base| {
        let (definition, days) = values(memory, base, instance, cooldown, None)?;
        if engine_sites::at(base, engine_decisions::cdecision::VTABLE_RVA).is_none_or(|vtable| {
            engine_native_memory::read::<u64>(memory, definition) != Some(vtable as u64)
        }) {
            return Err("decision duration definition identity differs");
        }
        let token = Descriptor::read(
            memory,
            definition
                .checked_add(engine_decisions::cdecision::TOKEN)
                .ok_or("decision duration token overflow")?,
        )?;
        Ok(Some(ScriptFact {
            source: EventFeedSource::DecisionDurationChanged,
            actor: world.country_at(tag)?,
            target: world.country(0)?,
            token,
            scope: None,
            dispatch_frame: 0,
            dispatch_definition: 0,
            cause: crate::war_provenance::inside(),
            script: duration_script(days),
        }))
    });
}
pub(crate) fn extended(instance: usize, scope: usize, cooldown: bool) {
    match scope.checked_add(engine_events::cevent_scope::COUNTRY_TAG) {
        Some(tag) => emit(instance, tag, cooldown),
        None => feed::refuse("decision duration scope overflow"),
    }
}
pub(super) unsafe extern "system-unwind" fn display_duration(instance: usize, tag: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[3].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(instance, tag) });
    emit(instance, tag, false);
    flight.returned();
    result
}
