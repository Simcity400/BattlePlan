
use content_reader_localisation::localisation::Argument as Arg;
use content_reader_localisation::localisation::Localisation;
use content_reader_raids::{raids::tooltips::Formula, raids::tooltips::Modifier};
use viewer_foundation::tooltip_text::{ensure_newlines, localise};

pub fn mapped(m: &Modifier, raw: i64) -> Result<i64, String> {
    let denominator = m.reference.wrapping_sub(m.start_reference);
    let numerator = raw
        .wrapping_sub(m.start_reference)
        .wrapping_mul(m.weight.wrapping_sub(m.start_weight))
        / 100_000;
    let quotient = if denominator == 0 || !(-i64::MAX + 1..=i64::MAX - 1).contains(&numerator) {
        0xffff_ffff
    } else {
        numerator
            .wrapping_mul(100_000)
            .checked_div(denominator)
            .ok_or("native success mapping would overflow signed division")?
    };
    Ok(quotient
        .wrapping_add(m.start_weight)
        .clamp(m.start_weight.min(m.weight), m.start_weight.max(m.weight)))
}

pub struct Input {
    pub raw: Result<i64, String>,
    pub skip: Result<bool, String>,
    pub defender_can_affect: Result<bool, String>,
}

pub struct Evaluation {
    pub success: Result<i64, String>,
    pub counterplay: Vec<Result<String, String>>,
}

pub fn evaluate(
    loc: &Localisation,
    formula: &Formula,
    thresholds: Result<[i64; 2], String>,
    input: impl Fn(&Modifier) -> Input,
) -> Evaluation {
    let mut sum = Ok(formula.base);
    let mut counterplay = Vec::new();
    for modifier in &formula.modifiers {
        let input = input(modifier);
        let value = match &input.skip {
            Ok(true) => Ok(0),
            Ok(false) => input.raw.clone().and_then(|raw| mapped(modifier, raw)),
            Err(reason) => Err(reason.clone()),
        };
        sum = match (sum, value.clone()) {
            (Ok(sum), Ok(value)) => Ok(sum.wrapping_add(value)),
            (Err(reason), _) => Err(reason),
            (_, Err(reason)) => Err(format!("success modifier {}: {reason}", modifier.name)),
        };
        if matches!(input.defender_can_affect, Ok(false)) || matches!(input.skip, Ok(true)) {
            continue;
        }
        let line = (|| {
            input.defender_can_affect?;
            input.skip?;
            let value = value?;
            if value == modifier.weight.min(modifier.start_weight) {
                return Ok(None);
            }
            let raw = input.raw?;
            let thresholds = thresholds.clone()?;
            counterplay_text(loc, modifier, raw, value, thresholds).map(Some)
        })();
        match line {
            Ok(Some(line)) => counterplay.push(Ok(line)),
            Ok(None) => {}
            Err(reason) => counterplay.push(Err(format!(
                "success_modifier_{}_counterplay: {reason}",
                modifier.name
            ))),
        }
    }
    Evaluation {
        success: sum.map(|sum| 100_000 - sum.clamp(0, 100_000)),
        counterplay,
    }
}

fn effect(loc: &Localisation, value: i64, thresholds: [i64; 2]) -> Result<String, String> {
    let percent = value.wrapping_mul(10_000_000) / 100_000;
    let key = if percent < thresholds[0] {
        "RAID_SUCCESS_MODIFIER_VALUE_BAD"
    } else if percent < thresholds[1] {
        "RAID_SUCCESS_MODIFIER_VALUE_NEUTRAL"
    } else {
        "RAID_SUCCESS_MODIFIER_VALUE_GOOD"
    };
    localise(loc, key, &[("VAL", Arg::Fixed5(value))])
}

fn counterplay_text(
    loc: &Localisation,
    m: &Modifier,
    raw: i64,
    value: i64,
    thresholds: [i64; 2],
) -> Result<String, String> {
    let prefix = format!("success_modifier_{}", m.name);
    let choose = |preferred: &str, fallback: &str| {
        let key = format!("{prefix}{preferred}");
        if loc.get(&key).is_some() {
            key
        } else {
            format!("{prefix}{fallback}")
        }
    };
    let key = choose("_counterplay", "_improvement");
    let mut out = if loc.get(&key).is_some() {
        localise(loc, &key, &[])?
    } else {
        String::new()
    };
    let negative = |value: i64| value.wrapping_mul(-100_000) / 100_000;
    let maximum = negative(m.weight.min(m.start_weight));
    let value = negative(value);
    let endpoint = if m.weight <= m.start_weight {
        m.reference
    } else {
        m.start_reference
    };
    let source_key = choose("_source_counterplay", "_source");
    let source = if loc.get(&source_key).is_some() {
        localise(
            loc,
            &source_key,
            &[("VAL", Arg::Fixed5(raw)), ("MAX", Arg::Fixed5(endpoint))],
        )?
    } else {
        String::new()
    };
    let value = effect(loc, value, thresholds)?;
    let maximum = effect(loc, maximum, thresholds)?;
    let mut args = vec![("VALUE", Arg::Text(&value)), ("MAX", Arg::Text(&maximum))];
    let key = if source.is_empty() {
        "tooltip_raid_modifier_effect_improvement_no_source"
    } else {
        args.push(("SOURCE", Arg::Text(&source)));
        "tooltip_raid_modifier_effect_improvement"
    };
    let detail = localise(loc, key, &args)?;
    if !detail.is_empty() {
        ensure_newlines(&mut out, 1);
        out.push_str(&detail);
    }
    Ok(out)
}
