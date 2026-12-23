use super::*;
use content_reader_politics::occupation_modifiers::Definition;

pub fn occupation_modifier_description(
    definition: &Definition,
    context: &Context<'_, '_>,
    scopes: &mut EventScopes,
) -> Description {
    let mut renderer = Renderer {
        context,
        graph: Rc::new(RefCell::new(scopes.clone())),
        evaluator: OnceCell::new(),
        out: Description::default(),
        scripted: Default::default(),
        concise: None,
    };
    let localise = |key: &[u8]| {
        context
            .localisation
            .localise(key)
            .map_err(|why| why.to_string())
    };
    match localise(definition.token.as_bytes()) {
        Ok(name) => renderer.out.text = format!("\u{11}H{name}\u{11}!\n\n"),
        Err(why) => renderer.refuse("occupation modifier name", why),
    }
    if !definition.on_disable.is_empty() {
        let description = renderer.effect_section(&definition.on_disable, scopes);
        if renderer.scripted.exhausted.is_some() {
            return renderer.finish();
        }
        if !description.is_empty() {
            section_gap(&mut renderer.out.text);
            match localise(b"OCCUPATION_MODIFIERS_ON_DISABLE") {
                Ok(header) => {
                    renderer.out.text.push_str(&header);
                    renderer.out.text.push('\n');
                }
                Err(why) => renderer.refuse("occupation disable heading", why),
            }
            renderer.out.text.push_str(&description);
        }
    }
    let modifiers = (|| {
        let mut modifiers = content_reader_script::modifiers::values(&definition.state_modifier);
        filter_registered(&mut modifiers, context.content.key_names())?;
        Ok::<_, String>(modifiers)
    })();
    match modifiers.and_then(|modifiers| {
        let kept = renderer.char_trait_modifier_kept(&modifiers)?;
        Ok((modifiers, kept))
    }) {
        Ok((modifiers, true)) => {
            section_gap(&mut renderer.out.text);
            match localise(b"OCCUPATION_MODIFIERS_TOOLTIP") {
                Ok(header) => {
                    renderer.out.text.push_str(&header);
                    renderer.out.text.push('\n');
                }
                Err(why) => renderer.refuse("occupation modifiers heading", why),
            }
            match renderer.modifier_description_with(
                &modifiers,
                "",
                ModifierListOptions {
                    category_mask: u32::MAX,
                    ..Default::default()
                },
            ) {
                Ok(text) => renderer.out.text.push_str(&text),
                Err(why) => renderer.refuse("occupation modifiers", why),
            }
        }
        Ok((_, false)) => {}
        Err(why) => renderer.refuse("occupation modifiers", why),
    }
    match localise(definition.tooltip.as_bytes()) {
        Ok(text) if !text.is_empty() => {
            section_gap(&mut renderer.out.text);
            renderer.out.text.push_str(&text);
        }
        Ok(_) => {}
        Err(why) => renderer.refuse("occupation modifier tooltip", why),
    }
    renderer.finish()
}

fn section_gap(text: &mut String) {
    let held = text.bytes().rev().take_while(|byte| *byte == b'\n').count();
    text.extend(std::iter::repeat_n('\n', 2_usize.saturating_sub(held)));
}

fn filter_registered(
    modifiers: &mut content_reader_script::modifiers::Modifiers,
    names: Option<&content_reader_script::key_names::KeyNames>,
) -> Result<(), String> {
    let mut failure = None;
    modifiers.values.retain(|value| {
        match content_reader_script::modifiers::registered(value.name.as_bytes(), names) {
            Some(registered) => registered,
            None => {
                failure.get_or_insert_with(|| {
                    format!(
                        "occupation modifier {} registry is unavailable (1 modifier)",
                        value.key
                    )
                });
                false
            }
        }
    });
    if let Some(why) = failure {
        return Err(why);
    }
    for child in &mut modifiers.children {
        filter_registered(child, names)?;
    }
    Ok(())
}
