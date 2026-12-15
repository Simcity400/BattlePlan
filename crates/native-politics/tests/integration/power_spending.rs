use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::parts::{NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::{Arg, COMPOSITION, Facts, Holds, Identities, Identity, NameSource, Names, Registration, Scope, ScriptedSource, State};
use native_politics::power_spending::{DATASET, GAINED, LAST, LOST_AT_CAP, POWER_SPENDING};
use native_politics::{power_spending_breakdown, power_spending_table};
use replay_data::rows::{
    CharacterRow, CountryAppearanceRow, CountryLinkRow, IndustrialOrganisationRow, LexicalTokenRow, ModifierDefinitionRow, PoliticalPartyRow, PowerAction, PowerCause, PowerCurrency, PowerDailyCostKind, PowerItemRow, PowerObjectKind, PowerSpendCoverageRow,
    PowerSpendDayRow, PowerSpendGainRow, PowerSpendPaymentRow, Recorded, TableId, TagHolderRow, TagNameRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, View};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Direction, Fixed, Text, TextValue, Value};
use widget_models::table::TableCell;

fn capture(campaign: &Campaign, currency: &str) -> BTreeMap<i32, State> {
    let params = POWER_SPENDING.params([("currency", currency)]).unwrap();
    let instance = POWER_SPENDING.instance(params);
    dataset_fixtures::states(campaign, Registration::Chain(&DATASET), &instance)
}

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [
        ("KRR", "Korr Republic", 0),
        ("QRR", "Qorr Union", 1),
        ("ZYY", "Zeyy Federation", 2),
    ] {
        ids.push(
            tag,
            0,
            Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) },
        );
    }
    ids
}

struct Localised(BTreeMap<&'static str, &'static str>);

impl NameSource for Localised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.get(key).map(|text| (*text).to_owned()))
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let Some(mut text) = self.lookup(key)? else { return Ok(None) };
        for (name, arg) in args {
            let Arg::Text(value) = arg else { return Err(format!("{key} takes text arguments")) };
            text = text.replace(&format!("${name}$"), value);
        }
        Ok(Some(text))
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

fn names() -> Names {
    Names::with_source(Arc::new(Localised(BTreeMap::from([
        ("synth_dec_bridge", "Bridge Program"),
        ("KRR_COS_synth_dec_bridge_zz_solar", "Solar Bridge Program"),
        ("synth_char_kestrel", "Maren Kestrel"),
        ("synth_focus_charter_title", "Grand Charter"),
        ("synth_dec_border", "Border Pact"),
        ("synth_trait_vanguard", "Vanguard Tactician"),
        ("KRR_synth_trait_vanguard", "Korr Vanguard Tactician"),
        ("SYNTH_ABILITY_FORCE_PUSH", "Force Push"),
        ("synth_cat_works", "Public Works"),
        ("synth_council", "Civic Council"),
        ("synth_cat_economy", "Economy Spirits"),
        ("synth_idea_mill_name", "Mill Spirit"),
        ("synth_law_open", "Open Ledger"),
        ("QRR_synth_law_open", "Qorr Open Ledger"),
        ("SYNTH_COST_MOD", "Upkeep of $ARG$"),
    ]))))
}

struct Content;

impl DefinitionSource for Content {
    fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
        let idea = |name_key: Option<&str>, law, slot: &str| Ok(Some(definitions::Idea { name_key: name_key.map(str::to_owned), law, slot: slot.to_owned() }));
        match token {
            "synth_idea_mill" => idea(Some("synth_idea_mill_name"), false, "synth_slot_economy"),
            "synth_law_open" => idea(None, true, "synth_slot_ledger"),
            "synth_idea_generated" => idea(None, false, "synth_seat_civic"),
            _ => Ok(None),
        }
    }

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        Ok(match slot {
            "synth_seat_civic" => Some("synth_council".to_owned()),
            "synth_slot_economy" => Some("synth_cat_economy".to_owned()),
            _ => None,
        })
    }

    fn decision(&self, token: &str) -> Result<Option<definitions::Decision>, String> {
        Ok(matches!(token, "synth_dec_bridge" | "synth_dec_border" | "synth_dec_rally" | "synth_dec_toll" | "synth_dec_sweep").then(|| definitions::Decision { category: "synth_cat_works".to_owned(), state_in_title: false, cost: None }))
    }

    fn focus(&self, token: &str) -> Result<Option<definitions::Focus>, String> {
        Ok((token == "synth_focus_charter").then(|| definitions::Focus { name_key: "synth_focus_charter_title".to_owned() }))
    }

    fn faction_template(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> {
        Ok(None)
    }

    fn idea_name(&self, query: definitions::IdeaNameQuery<'_>) -> Result<Option<definitions::IdeaName>, String> {
        Ok(match query.token {
            "synth_idea_mill" => Some(definitions::IdeaName::Key("synth_idea_mill_name".to_owned())),
            "synth_law_open" => Some(definitions::IdeaName::Key(
                if query.tag == "QRR" { "QRR_synth_law_open" } else { "synth_law_open" }.to_owned(),
            )),
            "synth_idea_generated" => Some(definitions::IdeaName::Generated("Tarin Vex".to_owned())),
            _ => None,
        })
    }

    fn leader_trait_name_key(&self, token: &str, tag: &str) -> Result<Option<String>, String> {
        Ok((token == "synth_trait_vanguard").then(|| {
            if tag == "KRR" { "KRR_synth_trait_vanguard" } else { "synth_trait_vanguard" }.to_owned()
        }))
    }

    fn decision_name_key(&self, token: &str, _tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        Ok(match token {
            "synth_dec_bridge" => Some(
                if cosmetic == "KRR_COS" && ruling_group == "zz_solar" {
                    "KRR_COS_synth_dec_bridge_zz_solar"
                } else {
                    "synth_dec_bridge"
                }
                .to_owned(),
            ),
            "synth_dec_border" | "synth_dec_rally" | "synth_dec_toll" | "synth_dec_sweep" => Some(token.to_owned()),
            _ => None,
        })
    }

    fn ability_name_key(&self, token: &str) -> Result<Option<String>, String> {
        Ok((token == "synth_ability_force").then(|| "SYNTH_ABILITY_FORCE_PUSH".to_owned()))
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn tag_name(number: u32, tag: &str) -> TagNameRow {
    TagNameRow { number, tag: tag.as_bytes().to_vec() }
}

fn cov(holder: u32, political: bool, command: bool, reason: u8) -> PowerSpendCoverageRow {
    PowerSpendCoverageRow {
        holder,
        political,
        command,
        reason,
        political_since: political.then_some(1),
        command_since: command.then_some(1),
        daily_mismatch: 0,
        input_reason: Vec::new(),
    }
}

fn item(holder: u32, ordinal: u32, currency: PowerCurrency, cause: PowerCause) -> PowerItemRow {
    PowerItemRow {
        holder,
        ordinal,
        kind: PowerItemRow::CHANGE,
        currency,
        cause,
        charged: true,
        action: PowerAction::Execute,
        ..PowerItemRow::default()
    }
}

fn synthetic_campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        let h = ord as i32;
        let tag_names: Vec<TagNameRow> = vec![tag_name(0, "KRR"), tag_name(1, "ZYY"), tag_name(2, "QRR")];
        let holders: Vec<TagHolderRow> = vec![
            if h < 5 { holder("KRR", 0, 0, 100) } else { holder("QRR", 2, 0, 100) },
            holder("ZYY", 1, 1, 200),
        ];
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(s, TableId::TagNames, &tag_names);

        snapshot(
            s,
            TableId::CountryLinks,
            &[
                CountryLinkRow { id: 100, canonical_slot: 0 },
                CountryLinkRow { id: 200, canonical_slot: 1 },
            ],
        );
        snapshot(
            s,
            TableId::CountryAppearance,
            &[
                CountryAppearanceRow { country: 100, cosmetic_tag: b"KRR_COS".to_vec(), ..CountryAppearanceRow::default() },
                CountryAppearanceRow { country: 200, ..CountryAppearanceRow::default() },
            ],
        );
        snapshot(
            s,
            TableId::PoliticalParties,
            &[
                PoliticalPartyRow { country: 100, id: 1, is_ruling: 1, token: b"zz_solar".to_vec(), ..PoliticalPartyRow::default() },
                PoliticalPartyRow { country: 200, id: 1, is_ruling: 1, token: b"zz_lunar".to_vec(), ..PoliticalPartyRow::default() },
            ],
        );
        snapshot(
            s,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 401, literal: b"synth_focus_charter".to_vec() },
                LexicalTokenRow { token: 402, literal: b"synth_trait_vanguard".to_vec() },
            ],
        );
        snapshot(
            s,
            TableId::Characters,
            &[CharacterRow {
                id: 7,
                country: 100,
                name_token_id: -1,
                token: b"synth_char_kestrel".to_vec(),
                ..CharacterRow::default()
            }],
        );
        let org_ref: u64 = 77_001;
        snapshot(
            s,
            TableId::IndustrialOrganisations,
            &[IndustrialOrganisationRow {
                organisation: org_ref,
                country: 200,
                ordinal: 0,
                owner: 200,
                token: 0,
                name: b"Ironworks Guild".to_vec(),
                icon: Vec::new(),
            }],
        );

        let items = vec![
            PowerItemRow { item_key: b"synth_dec_bridge".to_vec(), ..item(0, 1, PowerCurrency::Political, PowerCause::Decision) },
            PowerItemRow { character: Some(7), slot_key: b"synth_seat_civic".to_vec(), ..item(0, 2, PowerCurrency::Political, PowerCause::Advisor) },
            PowerItemRow { item_token: Some(401), ..item(0, 3, PowerCurrency::Political, PowerCause::Focus) },
            PowerItemRow {
                item_key: b"synth_dec_border".to_vec(),
                target_country: Some(200),
                ..item(0, 4, PowerCurrency::Political, PowerCause::TargetedDecision)
            },
            PowerItemRow {
                kind: PowerItemRow::COST,
                component: Some(PowerDailyCostKind::MioResearch as u32),
                object_kind: PowerObjectKind::Organisation,
                object_reference: Some(org_ref),
                ..item(1, 1, PowerCurrency::Political, PowerCause::DailyGain)
            },
            PowerItemRow { item_key: b"synth_mod_custom_dec".to_vec(), ..item(1, 2, PowerCurrency::Political, PowerCause::Decision) },
            PowerItemRow { item_token: Some(402), ..item(0, 10, PowerCurrency::Command, PowerCause::LeaderTrait) },
            PowerItemRow { item_key: b"synth_ability_force".to_vec(), ..item(0, 11, PowerCurrency::Command, PowerCause::AbilityActivation) },
            PowerItemRow { item_key: b"synth_idea_mill".to_vec(), ..item(0, 5, PowerCurrency::Political, PowerCause::Idea) },
            PowerItemRow { item_key: b"synth_law_open".to_vec(), ..item(0, 6, PowerCurrency::Political, PowerCause::Idea) },
            PowerItemRow {
                kind: PowerItemRow::COST,
                component: Some(PowerDailyCostKind::PoliticalPowerCostModifier as u32),
                ..item(0, 7, PowerCurrency::Political, PowerCause::DailyGain)
            },
            PowerItemRow { item_key: b"synth_idea_generated".to_vec(), ..item(0, 8, PowerCurrency::Political, PowerCause::Idea) },
        ];
        snapshot(s, TableId::PowerItems, &items);
        snapshot(s, TableId::ModifierDefinitions, &[ModifierDefinitionRow { index: 0x26, name_key: b"SYNTH_COST_MOD".to_vec(), argument: b"synth_quarry".to_vec(), ..ModifierDefinitionRow::default() }]);

        if h != 6 {
            let coverage = match h {
                0 | 10 => vec![
                    cov(0, false, false, PowerSpendCoverageRow::BACKLOG),
                    cov(1, false, false, PowerSpendCoverageRow::BACKLOG),
                ],
                4 => vec![
                    cov(0, true, true, PowerSpendCoverageRow::KNOWN),
                    cov(1, false, true, PowerSpendCoverageRow::CHANGES_UNREAD),
                ],
                _ => vec![
                    cov(0, true, true, PowerSpendCoverageRow::KNOWN),
                    cov(1, true, true, PowerSpendCoverageRow::KNOWN),
                ],
            };
            snapshot(s, TableId::PowerSpendCoverage, &coverage);
        }

        let mut payments: Vec<PowerSpendPaymentRow> = Vec::new();
        let mut days: Vec<PowerSpendDayRow> = Vec::new();
        let mut gains: Vec<PowerSpendGainRow> = Vec::new();

        match h {
            2 => {
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 1,
                    known: Recorded::Value(5_000_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(1),
                    latest_ordinal: Some(0),
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 1,
                    ordinal: 2,
                    known: Recorded::Value(15_000_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(2),
                    latest_ordinal: Some(0),
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 1,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 2,
                    known: Recorded::Value(1_000_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(3),
                    latest_ordinal: Some(0),
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 1,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 1,
                    ordinal: 99,
                    known: Recorded::Value(500_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(4),
                    latest_ordinal: Some(0),
                });
                days.push(PowerSpendDayRow {
                    holder: 1,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 1,
                    day: 0,
                    days: 1,
                    payments: 1,
                    charge: Recorded::Value(3_000_000),
                    unknown: 0,
                    uncovered: 0,
                    realized_gained: Recorded::Value(0),
                    realized_lost: Recorded::Value(-3_000_000),
                    realized_unknown: 0,
                    credits: 0,
                });
                days.push(PowerSpendDayRow {
                    holder: 1,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 1,
                    ordinal: 1,
                    day: 0,
                    days: 0,
                    payments: 0,
                    charge: Recorded::Value(0),
                    unknown: 0,
                    uncovered: 0,
                    realized_gained: Recorded::Value(0),
                    realized_lost: Recorded::Value(0),
                    realized_unknown: 0,
                    credits: 1,
                });
                gains.push(PowerSpendGainRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    event_hour: None,
                    gained: Recorded::Value(2_000_000),
                    capped: Recorded::Value(0),
                    days: 1,
                    unknown_days: 0,
                    unmatched: 0,
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Command as u8,
                    entry: 0,
                    ordinal: 10,
                    known: Recorded::Value(1_500_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(5),
                    latest_ordinal: Some(0),
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Command as u8,
                    entry: 1,
                    ordinal: 11,
                    known: Recorded::Value(2_500_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(6),
                    latest_ordinal: Some(0),
                });
                gains.push(PowerSpendGainRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Command as u8,
                    entry: 0,
                    event_hour: None,
                    gained: Recorded::Value(6_000_000),
                    capped: Recorded::Value(1_200_000),
                    days: 1,
                    unknown_days: 0,
                    unmatched: 0,
                });
            }
            3 => {
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 1,
                    known: Recorded::Value(2_500_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(7),
                    latest_ordinal: Some(0),
                });
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 1,
                    ordinal: 3,
                    known: Recorded::NotRecorded,
                    payments: 1,
                    unknown: 1,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(8),
                    latest_ordinal: Some(0),
                });
            }
            5 => {
                payments.push(PowerSpendPaymentRow {
                    holder: 1,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 2,
                    known: Recorded::Value(1_000_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(9),
                    latest_ordinal: Some(0),
                });
            }
            11 => {
                payments.push(PowerSpendPaymentRow {
                    holder: 0,
                    hour: h,
                    currency: PowerCurrency::Political as u8,
                    entry: 0,
                    ordinal: 4,
                    known: Recorded::Value(4_000_000),
                    payments: 1,
                    unknown: 0,
                    uncovered: 0,
                    latest_hour: Some(h),
                    latest_sequence: Some(10),
                    latest_ordinal: Some(0),
                });
            }
            12 => {
                for (entry, ordinal, known) in [(0, 5, 1_000_000), (1, 6, 2_000_000), (2, 7, 3_000_000), (3, 8, 500_000)] {
                    payments.push(PowerSpendPaymentRow {
                        holder: 0,
                        hour: h,
                        currency: PowerCurrency::Political as u8,
                        entry,
                        ordinal,
                        known: Recorded::Value(known),
                        payments: 1,
                        unknown: 0,
                        uncovered: 0,
                        latest_hour: Some(h),
                        latest_sequence: Some(11 + u64::from(entry)),
                        latest_ordinal: Some(0),
                    });
                }
            }
            _ => {}
        }

        snapshot(s, TableId::PowerSpendPayments, &payments);
        snapshot(s, TableId::PowerSpendDays, &days);
        snapshot(s, TableId::PowerSpendGains, &gains);
    });

    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (0, 10, 13)],
        span: Span::new(0, 13).unwrap(),
        facts: facts(),
        witnessed: BTreeMap::new(),
    }
}

fn facts() -> Facts {
    Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() }
}

fn loaded_spending(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[tag_name(0, "KRR")]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(s, TableId::PowerItems, &[PowerItemRow { item_key: b"synth_dec_bridge".to_vec(), ..item(0, 1, PowerCurrency::Political, PowerCause::Decision) }]);
        let backlog = ordinal == 0;
        snapshot(s, TableId::PowerSpendCoverage, &[if backlog { cov(0, false, false, PowerSpendCoverageRow::BACKLOG) } else { cov(0, true, true, PowerSpendCoverageRow::KNOWN) }]);
        let hour = i32::try_from(run * 5 + ordinal).unwrap();
        let paid = (!backlog).then(|| PowerSpendPaymentRow {
            holder: 0,
            hour,
            currency: PowerCurrency::Political as u8,
            entry: 0,
            ordinal: 1,
            known: Recorded::Value(100_000),
            payments: 1,
            unknown: 0,
            uncovered: 0,
            latest_hour: Some(hour),
            latest_sequence: Some(u64::from(ordinal)),
            latest_ordinal: Some(0),
        });
        snapshot(s, TableId::PowerSpendPayments, &paid.into_iter().collect::<Vec<_>>());
        snapshot(s, TableId::PowerSpendDays, &Vec::<PowerSpendDayRow>::new());
        snapshot(s, TableId::PowerSpendGains, &Vec::<PowerSpendGainRow>::new());
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

struct Decrees;

impl Decrees {
    fn text(key: &str) -> Option<&'static str> {
        match key {
            "synth_dec_rally" => Some("Rally the [ROOT.GetAdjective] Youth"),
            "synth_dec_toll" => Some("Levy a Toll on [FROM.GetNameDef]"),
            "synth_dec_sweep" => Some("Sweep [FROM.GetName]"),
            "synth_cat_works" => Some("[ROOT.GetAdjective] Works"),
            "synth_focus_charter_title" => Some("The [ROOT.GetAdjective] Charter"),
            _ => None,
        }
    }
}

impl NameSource for Decrees {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match Self::text(key) {
            Some(text) => Err(format!("localisation {key} holds the scripted expression \"{text}\"")),
            None => Ok(None),
        }
    }

    fn format(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn elided(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
        Self::text(key).and_then(content_reader_localisation::localisation::elide_scripted)
    }

    fn scripted(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
        Self::text(key).map(str::to_owned)
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

struct InScopes;

impl ScriptedSource for InScopes {
    fn expand(&self, scope: Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        if let Scope::Tag(tag) = scope {
            return Ok(text.replace("[ROOT.GetAdjective]", &format!("tag {tag} at hour {hour}")));
        }
        let Scope::Occurrence(fired) = scope else { return Err(format!("{key} was not given an occurrence")) };
        let name = |link: u32| match &fired.scopes.get(link as usize).ok_or("a link outside the graph")?.holds {
            Holds::Country(slot) => Ok(format!("slot {slot} at hour {hour}")),
            other => Err(format!("{key}: {other:?}")),
        };
        let this = &fired.scopes[0];
        let mut shown = text.to_owned();
        for (expression, link) in [("[ROOT.GetAdjective]", this.root), ("[FROM.GetNameDef]", this.from), ("[FROM.GetName]", this.from)] {
            if shown.contains(expression) {
                shown = shown.replace(expression, &name(link)?);
            }
        }
        Ok(shown)
    }
}

#[test]
fn a_decision_paid_for_is_named_in_its_country_and_recorded_target() {
    let recording = recording(1, |s, ordinal| {
        snapshot(s, TableId::TagNames, &[tag_name(0, "KRR"), tag_name(1, "ZYY")]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("ZYY", 1, 1, 200)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 200, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: 100, ..CountryAppearanceRow::default() }, CountryAppearanceRow { country: 200, ..CountryAppearanceRow::default() }]);
        snapshot(s, TableId::PoliticalParties, &[PoliticalPartyRow { country: 100, id: 1, is_ruling: 1, token: b"zz_solar".to_vec(), ..PoliticalPartyRow::default() }]);
        snapshot(
            s,
            TableId::PowerItems,
            &[
                PowerItemRow { item_key: b"synth_dec_rally".to_vec(), ..item(0, 1, PowerCurrency::Political, PowerCause::Decision) },
                PowerItemRow { item_key: b"synth_dec_toll".to_vec(), target_country: Some(200), ..item(0, 2, PowerCurrency::Political, PowerCause::TargetedDecision) },
                PowerItemRow { item_key: b"synth_dec_sweep".to_vec(), ..item(0, 3, PowerCurrency::Political, PowerCause::TargetedDecision) },
                PowerItemRow { item_key: b"synth_focus_charter".to_vec(), ..item(0, 4, PowerCurrency::Political, PowerCause::Focus) },
            ],
        );
        snapshot(s, TableId::PowerSpendCoverage, &[cov(0, true, true, PowerSpendCoverageRow::KNOWN)]);
        let hour = i32::try_from(ordinal).unwrap();
        let paid = |ordinal: u32| PowerSpendPaymentRow {
            holder: 0,
            hour,
            currency: PowerCurrency::Political as u8,
            entry: ordinal,
            ordinal,
            known: Recorded::Value(100_000),
            payments: 1,
            unknown: 0,
            uncovered: 0,
            latest_hour: Some(hour),
            latest_sequence: Some(u64::from(ordinal)),
            latest_ordinal: Some(0),
        };
        snapshot(s, TableId::PowerSpendPayments, &if ordinal == 1 { vec![paid(1), paid(2), paid(3), paid(4)] } else { Vec::new() });
        snapshot(s, TableId::PowerSpendDays, &Vec::<PowerSpendDayRow>::new());
        snapshot(s, TableId::PowerSpendGains, &Vec::<PowerSpendGainRow>::new());
    });
    let facts = Facts { names: Arc::new(Names::with_source(Arc::new(Decrees))), scripted: Arc::new(dataset::Scripted::with_source(Arc::new(InScopes))), ..facts() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let spent = capture(&campaign, "political");
    let names: Vec<TextValue> = rows_of_owner(&spent[&2], "KRR#0")
        .into_iter()
        .filter(|key| key.starts_with("KRR#0/decision:synth_cat_works/"))
        .filter_map(|key| match cell(&spent[&2], key, NAME.key) {
            Cell::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    let shown = |text: &str| names.iter().any(|name| name.text().is_some_and(|name| name.as_str() == text));
    assert!(shown("Rally the slot 0 at hour 1 Youth"), "a decision is named for the country that took it: {names:?}");
    assert!(shown("Levy a Toll on slot 1 at hour 1: Zeyy Federation"), "a targeted decision's FROM is its recorded target: {names:?}");
    assert!(
        names.iter().any(|name| matches!(name, TextValue::Partial { text, .. } if text.as_str() == "Sweep \u{2039}name\u{203a}")),
        "a target this record does not keep stays a part not recorded: {names:?}"
    );
    let named = |key: &str| match cell(&spent[&2], key, NAME.key) {
        Cell::Text(text) => text.text().map(|text| text.as_str().to_owned()),
        _ => None,
    };
    assert_eq!(named("KRR#0/decisions/decision:synth_cat_works").as_deref(), Some("slot 0 at hour 1 Works"), "a decision category is named for the country that paid");
    let focus = rows_of_owner(&spent[&2], "KRR#0").into_iter().find(|key| key.starts_with("KRR#0/focus/")).expect("focus row");
    assert_eq!(named(focus).as_deref(), Some("The tag KRR at hour 1 Charter"), "a focus is named in the country that paid, as the focus table names it");
}

#[test]
fn power_spending_carries_across_a_load() {
    let pp = |points: i64| Fixed::from_i64(points * 100_000, 5).unwrap();
    let carried = capture(&loaded_spending(false), "political");
    assert_eq!(cell(&carried[&4], "KRR#0", VALUE), &Cell::Value(Value::known(pp(4))), "before the load the run's own spending");
    assert_eq!(cell(&carried[&5], "KRR#0", VALUE), &Cell::Value(Value::known(pp(4))), "the new run's uncounted first hour is not a hole");
    assert_eq!(cell(&carried[&9], "KRR#0", VALUE), &Cell::Value(Value::known(pp(8))), "the branch's spending so far is carried on");
    let missed = capture(&loaded_spending(true), "political");
    let unread = format!("An hour on {} was not recorded, so anything in it is not counted", widget_data::date::format_day(4));
    assert!(
        matches!(cell(&missed[&9], "KRR#0", VALUE), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == pp(7) && reason.as_str() == unread),
        "hours missed at the load make the carried spending a lower bound that names them: {:?}",
        cell(&missed[&9], "KRR#0", VALUE)
    );
}

#[test]
fn power_spending_after_a_load_at_the_parents_last_hour_says_it_may_miss_what_was_done_while_the_game_was_paused() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[tag_name(0, "KRR")]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(s, TableId::PowerItems, &[PowerItemRow { item_key: b"synth_dec_bridge".to_vec(), ..item(0, 1, PowerCurrency::Political, PowerCause::Decision) }]);
        let first = ordinal == 0;
        snapshot(s, TableId::PowerSpendCoverage, &[if first { cov(0, false, false, PowerSpendCoverageRow::BACKLOG) } else { cov(0, true, true, PowerSpendCoverageRow::KNOWN) }]);
        let hour = i32::try_from(run * 4 + ordinal).unwrap();
        if run == 1 && first {
            s.unavailable_unwritten(&[TableId::PowerSpendPayments, TableId::PowerSpendDays, TableId::PowerSpendGains], b"politics observation restarted").unwrap();
            return;
        }
        let paid = (!first).then(|| PowerSpendPaymentRow {
            holder: 0,
            hour,
            currency: PowerCurrency::Political as u8,
            entry: 0,
            ordinal: 1,
            known: Recorded::Value(100_000),
            payments: 1,
            unknown: 0,
            uncovered: 0,
            latest_hour: Some(hour),
            latest_sequence: Some(u64::from(run * 10 + ordinal)),
            latest_ordinal: Some(0),
        });
        snapshot(s, TableId::PowerSpendPayments, &paid.into_iter().collect::<Vec<_>>());
        snapshot(s, TableId::PowerSpendDays, &Vec::<PowerSpendDayRow>::new());
        snapshot(s, TableId::PowerSpendGains, &Vec::<PowerSpendGainRow>::new());
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = POWER_SPENDING.instance(POWER_SPENDING.params([("currency", "political")]).unwrap());
    let reg = &native_politics::power_spending::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=3 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))), "the recorder hands the run the parent's state of the hour before the join");
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 4, handed: 3 });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in 4..=9 {
        next.hour(&cursor.at(hour, hour == 4));
        next.take(&mut Vec::new());
    }
    let paused = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert!(
        matches!(cell(next.shown(), "KRR#0", VALUE), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from_i64(800_000, 5).unwrap() && reason.as_str() == paused),
        "spending in the hour of the load, or done while the game sat paused there, is not in the recording, so the total is at least what was counted and says so with the load's date: {:?}",
        cell(next.shown(), "KRR#0", VALUE)
    );
}

#[test]
fn power_spending_handed_the_parents_reading_of_the_load_hour_counts_it_and_may_miss_only_the_pause() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[tag_name(0, "KRR")]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(s, TableId::PowerItems, &[PowerItemRow { item_key: b"synth_dec_bridge".to_vec(), ..item(0, 1, PowerCurrency::Political, PowerCause::Decision) }]);
        let first = ordinal == 0;
        snapshot(s, TableId::PowerSpendCoverage, &[if first { cov(0, false, false, PowerSpendCoverageRow::BACKLOG) } else { cov(0, true, true, PowerSpendCoverageRow::KNOWN) }]);
        let hour = i32::try_from(run * 4 + ordinal).unwrap();
        if run == 1 && first {
            s.unavailable_unwritten(&[TableId::PowerSpendPayments, TableId::PowerSpendDays, TableId::PowerSpendGains], b"politics observation restarted").unwrap();
            return;
        }
        let paid = (!first).then(|| PowerSpendPaymentRow {
            holder: 0,
            hour,
            currency: PowerCurrency::Political as u8,
            entry: 0,
            ordinal: 1,
            known: Recorded::Value(100_000),
            payments: 1,
            unknown: 0,
            uncovered: 0,
            latest_hour: Some(hour),
            latest_sequence: Some(u64::from(run * 10 + ordinal)),
            latest_ordinal: Some(0),
        });
        snapshot(s, TableId::PowerSpendPayments, &paid.into_iter().collect::<Vec<_>>());
        snapshot(s, TableId::PowerSpendDays, &Vec::<PowerSpendDayRow>::new());
        snapshot(s, TableId::PowerSpendGains, &Vec::<PowerSpendGainRow>::new());
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = POWER_SPENDING.instance(POWER_SPENDING.params([("currency", "political")]).unwrap());
    let reg = &native_politics::power_spending::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=4 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))), "the recorder hands the run the parent's reading of the hour of the load");
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 4, handed: 4 });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in 4..=9 {
        next.hour(&cursor.at(hour, hour == 4));
        next.take(&mut Vec::new());
    }
    let paused = format!("Anything done while the game was paused at the load on {} was not recorded", widget_data::date::format_day(4));
    assert!(
        matches!(cell(next.shown(), "KRR#0", VALUE), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from_i64(900_000, 5).unwrap() && reason.as_str() == paused),
        "spending in the hour of the load, or done while the game sat paused there, is not in the recording, so the total is at least what was counted and says so with the load's date: {:?}",
        cell(next.shown(), "KRR#0", VALUE)
    );
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    let c = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, c)
}

fn rows_of_owner<'a>(state: &'a State, owner: &str) -> Vec<&'a str> {
    let c = state.table.column(OWNER.key).unwrap();
    (0..state.table.len())
        .filter(|&i| matches!(state.table.cell(i, c), Cell::Text(t) if t.text().is_some_and(|s| s.as_str() == owner)))
        .map(|i| state.table.rows()[i].key.as_str())
        .collect()
}

#[test]
fn politics_power_spending_political_accumulates_payments_days_gains_names_holes_rekey_and_gaps() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "political");

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert!(matches!(cell(h0, "KRR#0", VALUE), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("first hour")));
    assert_eq!(rows_of_owner(h0, "KRR#0"), vec!["KRR#0"]);

    let h1 = &by_hour[&1];
    assert_eq!(cell(h1, "KRR#0", VALUE), &Cell::Value(Value::Zero));
    assert_eq!(cell(h1, "KRR#0", GAINED.key), &Cell::Value(Value::Zero));
    assert_eq!(rows_of_owner(h1, "KRR#0"), vec!["KRR#0"]);

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "KRR#0", VALUE), &Cell::Value(Value::known(Fixed::from_i64(20_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0", GAINED.key), &Cell::Value(Value::known(Fixed::from_i64(2_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0/decisions", VALUE), &Cell::Value(Value::known(Fixed::from_i64(5_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0/decisions", LAST.key), &Cell::Value(Value::known(Fixed::from(2i64))));
    assert!(matches!(cell(h2, "KRR#0/decisions", PAINT.key), Cell::Paint(Paint::Series(_))));
    assert_eq!(cell(h2, "KRR#0/advisors", VALUE), &Cell::Value(Value::known(Fixed::from_i64(15_000_000, 5).unwrap())));

    let krr_rows = rows_of_owner(h2, "KRR#0");
    let dec_child = krr_rows.iter().copied().find(|k| k.starts_with("KRR#0/decision:synth_cat_works/")).expect("decision child row");
    assert!(matches!(cell(h2, dec_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Solar Bridge Program"));
    let adv_child = krr_rows.iter().copied().find(|k| k.starts_with("KRR#0/advisor:synth_council/")).expect("advisor child row");
    assert!(matches!(cell(h2, adv_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Maren Kestrel"));

    assert_eq!(cell(h2, "ZYY#1", VALUE), &Cell::Value(Value::known(Fixed::from_i64(4_500_000, 5).unwrap())));
    assert_eq!(cell(h2, "ZYY#1/organisationUpkeep", VALUE), &Cell::Value(Value::known(Fixed::from_i64(3_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "ZYY#1/notIdentified", VALUE), &Cell::Value(Value::known(Fixed::from_i64(500_000, 5).unwrap())));
    assert_eq!(cell(h2, "ZYY#1/notIdentified", PAINT.key), &Cell::Empty);
    assert!(matches!(cell(h2, "ZYY#1/notIdentified", COMPOSITION.key), Cell::Text(t) if t.text().is_some_and(|s| s.as_str().contains("power items"))));
    let zyy_rows = rows_of_owner(h2, "ZYY#1");
    let mio_child = zyy_rows.iter().copied().find(|k| k.starts_with("ZYY#1/organisationUpkeep/")).expect("mio child row");
    assert!(matches!(cell(h2, mio_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Ironworks Guild"));
    let mod_child = zyy_rows.iter().copied().find(|k| k.starts_with("ZYY#1/decisions/")).expect("mod token child row");
    assert!(matches!(cell(h2, mod_child, NAME.key), Cell::Text(TextValue::NotRecorded(_))), "a decision the recording does not name is not recorded, never shown by its key");

    let h3 = &by_hour[&3];
    assert!(matches!(
        cell(h3, "KRR#0", VALUE),
        Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == Fixed::from_i64(22_500_000, 5).unwrap()
    ));
    assert_eq!(cell(h3, "KRR#0/decisions", VALUE), &Cell::Value(Value::known(Fixed::from_i64(7_500_000, 5).unwrap())));
    assert_eq!(cell(h3, "KRR#0/decisions", LAST.key), &Cell::Value(Value::known(Fixed::from(3i64))));
    assert!(matches!(cell(h3, "KRR#0/focus", VALUE), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("costs were not recorded")));
    let focus_child = rows_of_owner(h3, "KRR#0").into_iter().find(|k| k.starts_with("KRR#0/focus/")).expect("focus child row");
    assert!(matches!(cell(h3, focus_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Grand Charter"));

    let at_least = |state: &State, key: &str, points: i64, said: &str| matches!(cell(state, key, VALUE), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from_i64(points, 5).unwrap() && reason.as_str().contains(said));
    let h4 = &by_hour[&4];
    assert!(at_least(h4, "ZYY#1", 4_500_000, "Spending events were not recorded"), "after a hole the spending counted is a lower bound naming the hole: {:?}", cell(h4, "ZYY#1", VALUE));
    assert!(at_least(h4, "ZYY#1/organisationUpkeep", 3_000_000, "Spending events were not recorded"), "and so is every part");
    assert!(matches!(cell(h4, "KRR#0", VALUE), Cell::Value(Value::Partial { .. })));

    let h5 = &by_hour[&5];
    assert!(at_least(h5, "ZYY#1", 5_500_000, "Spending events were not recorded"), "spending after a hole goes on being counted: {:?}", cell(h5, "ZYY#1", VALUE));
    assert!(rows_of_owner(h5, "KRR#0").is_empty());
    assert_eq!(cell(h5, "QRR#0/decisions", VALUE), &Cell::Value(Value::known(Fixed::from_i64(7_500_000, 5).unwrap())));

    let h6 = &by_hour[&6];
    assert!(h6.missing.as_deref().is_some_and(|why| why.contains("Political power spending is")));

    let h7 = &by_hour[&7];
    assert_eq!(h7.missing, None);
    let before_gap = cell(h7, "QRR#0", VALUE).value().and_then(Value::measured).expect("the spending counted before the gap");
    let in_part = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(6));
    assert!(matches!(cell(h7, "QRR#0", VALUE), Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str().ends_with(&in_part)), "a hole names the hour it could not count: {:?}", cell(h7, "QRR#0", VALUE));

    let h8 = &by_hour[&8];
    assert!(h8.missing.is_some());

    let h11 = &by_hour[&11];
    assert_eq!(h11.missing, None);
    assert!(
        matches!(cell(h11, "QRR#0", VALUE), Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == before_gap.checked_add(Fixed::from_i64(4_000_000, 5).unwrap()).unwrap()),
        "the sums go on across a gap, and are at least that: {:?}",
        cell(h11, "QRR#0", VALUE)
    );
    let both = format!("2 hours between {} and {} were not recorded, so anything in them is not counted. {in_part}", widget_data::date::format_day(8), widget_data::date::format_day(9));
    assert!(matches!(cell(h11, "QRR#0", VALUE), Cell::Value(Value::Partial { reason, .. }) if reason.as_str().ends_with(&both)), "and the bound names every hour it could not count: {:?}", cell(h11, "QRR#0", VALUE));
    let targeted_child = rows_of_owner(h11, "QRR#0").into_iter().find(|k| k.starts_with("QRR#0/decision:synth_cat_works/")).expect("targeted decision child");
    assert!(matches!(cell(h11, targeted_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Border Pact: Zeyy Federation"));
}

#[test]
fn political_power_spending_table_view_shows_categories_children_share_last_summary_and_empty_states() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "political");
    let Program::Stamped(views::Stamped::Table(program)) = power_spending_table::POLITICAL.program else { panic!("political spending is a table") };
    let with = |tag: Option<&str>| {
        power_spending_table::POLITICAL
            .options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t))))))
            .unwrap()
    };

    assert!(program(&with(None), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap_err() == views::common::choose_country());
    assert!(program(&with(Some("XXX")), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap_err().to_string().contains("XXX"));

    let empty = program(&with(Some("KRR")), &by_hour[&1], &Population::default(), &Beside::NONE, 1).unwrap();
    assert_eq!(empty.rows().len(), 0);
    assert_eq!(empty.spec().empty.as_ref().map(|e| e.message.as_ref()), Some("Nothing Spent Yet"));

    let unread = program(&with(Some("KRR")), &by_hour[&0], &Population::default(), &Beside::NONE, 0).unwrap_err();
    assert!(unread.to_string().contains("first hour"), "spending the recording did not read is not recorded with why, never shown as not applicable: {unread}");
    let holed = program(&with(Some("ZYY")), &by_hour[&4], &Population::default(), &Beside::NONE, 4).unwrap();
    assert!(holed.spec().warnings.iter().any(|why| why.contains("Spending events were not recorded")), "after a hole the spending counted is shown, naming the hole");

    let model = program(&with(Some("KRR")), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap();
    assert_eq!(model.rows().len(), 6, "two categories, each with its kind and the item under it");
    let spent_col = model.columns().iter().position(|c| &*c.key == "spent").unwrap();
    let share_col = model.columns().iter().position(|c| &*c.key == "share").unwrap();
    let last_col = model.columns().iter().position(|c| &*c.key == "last").unwrap();
    assert_eq!(model.spec().sort, Some((spent_col as u16, Direction::Descending)));
    let total = model.spec().total.as_ref().expect("the foot gives the whole spent");
    assert_eq!((model.look(spent_col).unit.as_deref(), total.unit.as_deref(), total.value.measured()), (None, Some("PP"), Some(Fixed::from(200i64))), "the head says Spent once and the foot gives the total in PP");
    assert!(model.spec().title.as_deref().is_some_and(|t| t.contains("200 PP spent") && t.contains("20 PP gained")));

    let adv_row = model.rows().position(&RowKey::from("advisors")).unwrap();
    assert_eq!(model.rows().cell(adv_row, share_col).value().and_then(Value::measured), Some(Fixed::new(750_000, 6).unwrap()));
    assert_eq!(model.rows().cell(adv_row, last_col).value().and_then(Value::measured), Some(Fixed::from(2i64)));

    let dec_row = model.rows().position(&RowKey::from("decisions")).unwrap();
    assert_eq!(model.rows().cell(dec_row, share_col).value().and_then(Value::measured), Some(Fixed::new(250_000, 6).unwrap()));
    assert!(model.columns().iter().all(|c| &*c.key != "art"), "no Artwork column: art is not a reading of its own");
    let item_col = model.columns().iter().position(|c| &*c.key == "item").unwrap();
    assert!(matches!(model.rows().cell(dec_row, item_col), TableCell::Who(who) if who.art == Some(dataset::art::text_icon("decision_icon_small", "Decisions"))), "the category's art sits beside its name in Spent On");

    let child_rows: Vec<usize> = (0..model.rows().len())
        .filter(|&i| matches!(model.rows().cell(i, 0), TableCell::Info(info) if info.parent.is_some()))
        .collect();
    assert_eq!(child_rows.len(), 4);
    let item = model.rows().position(&RowKey::from("decisions/decision:synth_cat_works/")).map_or_else(
        || (0..model.rows().len()).find(|&i| matches!(model.rows().cell(i, 0), TableCell::Info(info) if info.parent.as_ref().is_some_and(|p| p.as_str() == "decisions/decision:synth_cat_works"))),
        Some,
    );
    assert!(item.is_some(), "an item sits under its kind, which sits under its category");
    for child in child_rows {
        assert!(model.rows().cell(child, share_col).value().and_then(Value::measured).is_some(), "a split has its share of the whole, as its category has");
    }

    let h3_model = program(&with(Some("KRR")), &by_hour[&3], &Population::default(), &Beside::NONE, 3).unwrap();
    let h3_dec = h3_model.rows().position(&RowKey::from("decisions")).unwrap();
    assert!(
        matches!(h3_model.rows().cell(h3_dec, share_col).value(), Some(Value::Partial { value, reason, bound: Bound::Partial }) if *value == Fixed::new(333_333, 6).unwrap() && reason.as_str() == "A share of the spending counted, not of all spending"),
        "beside a whole that is a lower bound, a category's share is of the spending counted, as the breakdown beside it shows, and says only that: {:?}",
        h3_model.rows().cell(h3_dec, share_col).value()
    );
    assert_eq!(h3_model.spec().warnings.iter().map(|why| why.as_ref()).collect::<Vec<&str>>(), ["Some payment costs were not recorded"], "the why is the whole's, said once by the table, not again by every share");
    let _ = (PART, PARENT, LOST_AT_CAP);
}

#[test]
fn politics_power_spending_political_stored_bytes_and_version_pin() {
    let campaign = synthetic_campaign();
    let params = POWER_SPENDING.params([("currency", "political")]).unwrap();
    let instance = POWER_SPENDING.instance(params);
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&DATASET), &instance, 16).unwrap();
}

#[test]
fn politics_power_spending_command_accumulates_command_items_and_lost_at_cap() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "command");

    let h0 = &by_hour[&0];
    assert!(matches!(cell(h0, "KRR#0", VALUE), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("first hour")));

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "KRR#0", VALUE), &Cell::Value(Value::known(Fixed::from_i64(4_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0", GAINED.key), &Cell::Value(Value::known(Fixed::from_i64(6_000_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0", LOST_AT_CAP.key), &Cell::Value(Value::known(Fixed::from_i64(1_200_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0/abilities", VALUE), &Cell::Value(Value::known(Fixed::from_i64(2_500_000, 5).unwrap())));
    assert_eq!(cell(h2, "KRR#0/traits", VALUE), &Cell::Value(Value::known(Fixed::from_i64(1_500_000, 5).unwrap())));
    let krr_rows = rows_of_owner(h2, "KRR#0");
    let ability_child = krr_rows.iter().copied().find(|k| k.starts_with("KRR#0/abilities/")).expect("ability child row");
    assert!(matches!(cell(h2, ability_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Force Push"), "an ability reads by its definition's name key, never its token: {:?}", cell(h2, ability_child, NAME.key));
    let trait_child = krr_rows.iter().copied().find(|k| k.starts_with("KRR#0/traits/")).expect("trait child row");
    assert!(matches!(cell(h2, trait_child, NAME.key), Cell::Text(TextValue::Known(t)) if t.as_str() == "Korr Vanguard Tactician"));

    let h4 = &by_hour[&4];
    assert_eq!(cell(h4, "ZYY#1", VALUE), &Cell::Value(Value::Zero));
}

#[test]
fn command_power_spending_table_view_shows_cp_unit_and_lost_at_cap_summary() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "command");
    let Program::Stamped(views::Stamped::Table(program)) = power_spending_table::COMMAND.program else { panic!("command spending is a table") };
    let with = |tag: Option<&str>| {
        power_spending_table::COMMAND
            .options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t))))))
            .unwrap()
    };

    assert!(program(&with(None), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap_err() == views::common::choose_country());
    let model = program(&with(Some("KRR")), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap();
    assert_eq!(model.rows().len(), 4);
    let spent_col = model.columns().iter().position(|c| &*c.key == "spent").unwrap();
    let share_col = model.columns().iter().position(|c| &*c.key == "share").unwrap();
    assert_eq!((model.look(spent_col).unit.as_deref(), model.spec().total.as_ref().and_then(|t| t.unit.as_deref())), (None, Some("CP")), "the head says Spent once and the foot gives the total in CP");
    assert!(
        model
            .spec()
            .title
            .as_deref()
            .is_some_and(|t| t.contains("40 CP spent") && t.contains("60 CP gained") && t.contains("12 CP lost at the cap"))
    );
    let abilities = model.rows().position(&RowKey::from("abilities")).unwrap();
    assert_eq!(model.rows().cell(abilities, share_col).value().and_then(Value::measured), Some(Fixed::new(625_000, 6).unwrap()));
    let traits = model.rows().position(&RowKey::from("traits")).unwrap();
    assert_eq!(model.rows().cell(traits, share_col).value().and_then(Value::measured), Some(Fixed::new(375_000, 6).unwrap()));
}

#[test]
fn politics_power_spending_command_stored_bytes_and_version_pin() {
    let campaign = synthetic_campaign();
    let params = POWER_SPENDING.params([("currency", "command")]).unwrap();
    let instance = POWER_SPENDING.instance(params);
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&DATASET), &instance, 16).unwrap();
}

#[test]
fn political_power_spending_breakdown_shows_whole_parts_and_children_in_every_view() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "political");
    let Program::Stamped(views::Stamped::Breakdown(program)) = power_spending_breakdown::RING.program else { panic!("political spending breakdown is a breakdown") };
    let with = |tag: Option<&str>| power_spending_breakdown::RING.options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))))).unwrap();

    assert!(program(&with(None), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap_err() == views::common::choose_country());
    assert!(program(&with(Some("XXX")), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap_err().to_string().contains("XXX"));

    let model = program(&with(Some("KRR")), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap();
    assert_eq!(model.spec.0.form, widget_models::breakdown::Form::Ring);
    assert_eq!((model.spec.0.label.as_ref(), model.spec.0.unit.as_deref()), ("Spent", Some("PP")));
    assert_eq!(model.spec.0.whole, Value::known(Fixed::from_i64(20_000_000, 5).unwrap()));
    assert_eq!(model.spec.0.since, None, "spending is carried across loads, so the foot names no start");
    assert_eq!(model.rows.len(), 4);
    let title = |key: &str| model.rows.position(&RowKey::from(key)).and_then(|i| model.rows.cell(i, model.rows.column(widget_models::breakdown::col::TITLE).unwrap()).text()).and_then(|t| t.text()).map(|t| t.as_str().to_owned());
    assert!(title("decisions").is_some_and(|t| t.ends_with("\u{b7} Political Power")), "a category drills to <Category> \u{b7} Political Power: {:?}", title("decisions"));

    let zero = program(&with(Some("KRR")), &by_hour[&1], &Population::default(), &Beside::NONE, 1).unwrap();
    assert_eq!((zero.spec.0.whole.clone(), zero.rows.len()), (Value::Zero, 0));

    let hole = program(&with(Some("ZYY")), &by_hour[&4], &Population::default(), &Beside::NONE, 4).unwrap();
    assert!(matches!(hole.spec.0.whole, Value::Partial { bound: Bound::AtLeast, .. }) && !hole.rows.is_empty(), "after a hole the whole is at least what was counted, with its parts");

    let partial = program(&with(Some("KRR")), &by_hour[&3], &Population::default(), &Beside::NONE, 3).unwrap();
    assert!(matches!(partial.spec.0.whole, Value::Partial { bound: Bound::AtLeast, .. }));
    assert!(partial.rows.position(&RowKey::from("focus")).is_some());

    assert_eq!(model.spec.0.format, widget_data::Format::Number(widget_data::NumberFormat::new(0)), "whole PP by default");
    let chosen = |view: &'static View, extra: Vec<(String, OptionValue)>| {
        let Program::Stamped(views::Stamped::Breakdown(program)) = view.program else { panic!("{} is a breakdown", view.view) };
        let mut options = vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))];
        options.extend(extra);
        program(&view.options(options).unwrap(), &by_hour[&2], &Population::default(), &Beside::NONE, 2).unwrap()
    };
    let plain = chosen(&power_spending_breakdown::RING, vec![("labels".to_owned(), OptionValue::Toggle(false)), ("decimals".to_owned(), OptionValue::Count(Some(2)))]);
    assert!(!plain.spec.0.labels);
    assert_eq!(plain.spec.0.format, widget_data::Format::Number(widget_data::NumberFormat::new(2)));
    for (view, form, label) in [(&power_spending_breakdown::PARTS, widget_models::breakdown::Form::Parts, "Parts"), (&power_spending_breakdown::MOSAIC, widget_models::breakdown::Form::Mosaic, "Mosaic")] {
        assert_eq!((view.kind, view.label), (power_spending_breakdown::RING.kind, label));
        let other = chosen(view, Vec::new());
        assert_eq!(other.spec.0.form, form);
        assert_eq!((other.spec.0.whole.clone(), other.rows.len()), (model.spec.0.whole.clone(), model.rows.len()), "{label} shows the ring's parts and whole");
    }
}

#[test]
fn politics_power_spending_groups_by_the_recorded_definitions_with_category_icons_and_filled_templates() {
    let campaign = synthetic_campaign();
    let by_hour = capture(&campaign, "political");
    let named = |state: &State, key: &str| match cell(state, key, NAME.key) {
        Cell::Text(text) => text.clone(),
        other => panic!("{key} has no name: {other:?}"),
    };
    let known = |text: &str| TextValue::Known(Text::new(text).unwrap());

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "KRR#0/decisions", dataset::parts::ART.key), &Cell::Art(dataset::art::text_icon("decision_icon_small", "Decisions")), "a category carries its text icon");
    assert_eq!(named(h2, "KRR#0/decisions/decision:synth_cat_works"), known("Public Works"), "a decision is grouped under its recorded category");
    assert_eq!(cell(h2, "KRR#0/decisions/decision:synth_cat_works", VALUE), &Cell::Value(Value::known(Fixed::from_i64(5_000_000, 5).unwrap())));
    assert_eq!(named(h2, "KRR#0/advisors/advisor:synth_council"), known("Civic Council"), "an advisor is grouped under the idea category of its seat");
    let zyy = rows_of_owner(h2, "ZYY#1");
    let undefined = zyy.iter().copied().find(|k| k.starts_with("ZYY#1/decisions/")).expect("the undefined decision stays under its category");
    assert!(matches!(cell(h2, undefined, COMPOSITION.key), Cell::Text(t) if t.text().is_some_and(|s| s.as_str().contains("not in the recording's game content"))), "and says why it is not grouped");

    let h3 = &by_hour[&3];
    let focus = rows_of_owner(h3, "KRR#0").into_iter().find(|k| k.starts_with("KRR#0/focus/")).expect("focus child row");
    assert_eq!(named(h3, focus), known("Grand Charter"), "a focus is named by its definition's name key");

    let h12 = &by_hour[&12];
    assert_eq!(named(h12, "QRR#0/ideas:synth_cat_economy"), known("Economy Spirits"), "an idea's category is the idea category of its slot");
    assert_eq!(cell(h12, "QRR#0/ideas:synth_cat_economy", dataset::parts::ART.key), &Cell::Art(dataset::art::text_icon("pol_idea", "Economy Spirits")));
    let mill = rows_of_owner(h12, "QRR#0").into_iter().find(|k| k.starts_with("QRR#0/ideas:synth_cat_economy/")).expect("idea row");
    assert_eq!(named(h12, mill), known("Mill Spirit"), "an idea with a name of its own is named by it");
    let law = rows_of_owner(h12, "QRR#0").into_iter().find(|k| k.starts_with("QRR#0/laws/")).expect("a law is filed under laws");
    assert_eq!(named(h12, law), known("Qorr Open Ledger"), "an idea with a country-specific name uses it");
    let generated = rows_of_owner(h12, "QRR#0").into_iter().find(|k| k.starts_with("QRR#0/ideas:synth_council/")).expect("generated advisor idea row");
    assert_eq!(named(h12, generated), known("Tarin Vex"), "a generated advisor idea uses its generated name");
    let upkeep = rows_of_owner(h12, "QRR#0").into_iter().find(|k| k.starts_with("QRR#0/dailyCosts/")).expect("daily cost row");
    assert_eq!(named(h12, upkeep), known("Upkeep of synth_quarry"), "a modifier's template is filled with its recorded argument");

    let mut unread = synthetic_campaign();
    unread.facts.definitions = Arc::default();
    let unread = capture(&unread, "political");
    let flat = rows_of_owner(&unread[&2], "KRR#0");
    assert!(flat.iter().any(|k| k.starts_with("KRR#0/decisions/") && !k.contains("decision:")), "without the recording's definitions an item stays under its category: {flat:?}");
    let focus = rows_of_owner(&unread[&3], "KRR#0").into_iter().find(|k| k.starts_with("KRR#0/focus/")).expect("focus child row");
    assert!(matches!(named(&unread[&3], focus), TextValue::NotRecorded(reason) if reason.as_str().contains("was not read")), "and a name its definition would give says why it is not given");
}

#[test]
fn a_built_in_spending_name_kept_by_an_older_recorder_reads_in_title_case_and_a_game_name_reads_as_written() {
    use dataset::keyed::{NameKey, Named};
    let facts = Facts::default();
    let said = |key: NameKey| match native_politics::power_spending::named(&facts, "", Some(&key), 0) {
        Some(Named::Cells(cells)) => cells[0].clone(),
        _ => panic!("a kept name reads as cells"),
    };
    let known = |text: &str| Cell::Text(TextValue::Known(Text::new(text).unwrap()));
    let kept = |text: &str| NameKey::List(vec![NameKey::Code(0), NameKey::Recorded(std::sync::Arc::from(text))]);
    assert_eq!(said(kept("Daily costs")), known("Daily Costs"), "Political Power Spending's own words are Title Case even where a recording kept them in sentence case");
    assert_eq!(said(kept("Organisation upkeep")), known("Organisation Upkeep"));
    assert_eq!(said(kept("the Volksgemeinschaft")), known("the Volksgemeinschaft"), "a name the game gives stays as the game writes it");
}

#[test]
fn power_spending_carry_v2_round_trips_and_refuses_older_v1_records() {
    use dataset::fold::Fold;
    use dataset::handover;

    let facts = facts();
    let fresh = native_politics::power_spending::PowerSpending::new(
        PowerCurrency::Political as u8,
        Arc::clone(&facts.names),
        Arc::clone(&facts.scripted),
        Arc::clone(&facts.definitions),
    );
    let mut v2_records = Vec::new();
    fresh.export_kept(&mut |k, v| v2_records.push((k, v.to_vec())));
    assert!(v2_records.iter().any(|(k, v)| handover::part(*k) == handover::OWN && v.first() == Some(&2)));

    let mut wrong_version = v2_records.clone();
    for (k, v) in &mut wrong_version {
        if handover::part(*k) == handover::OWN {
            v[0] = 1;
        }
    }
    let mut target = native_politics::power_spending::PowerSpending::new(
        PowerCurrency::Political as u8,
        Arc::clone(&facts.names),
        Arc::clone(&facts.scripted),
        Arc::clone(&facts.definitions),
    );
    let err = target.import_kept(&wrong_version).unwrap_err();
    assert!(err.contains("version 1") && err.contains("version 2"), "unexpected refusal: {err}");

    target.import_kept(&v2_records).expect("the current carry layout reads");
    let mut legacy_holders = v2_records;
    legacy_holders.push((handover::key(handover::OWN + 1, 0), vec![0, 0, 0, 0]));
    let mut target2 = native_politics::power_spending::PowerSpending::new(
        PowerCurrency::Political as u8,
        Arc::clone(&facts.names),
        Arc::clone(&facts.scripted),
        Arc::clone(&facts.definitions),
    );
    let err = target2.import_kept(&legacy_holders).unwrap_err();
    assert!(!err.is_empty(), "legacy HOLDERS carry part must be refused by name");
}
