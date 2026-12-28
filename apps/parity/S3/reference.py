"""Add the extra effect lists and rendered cards to reference 7270d3776a after S1/reference.py.

Run with a scratch copy of the Rust sources as the only argument. Build reference
with tools/boat.py and ask for texts --full on. For another language pass
--stack USER --language LANGUAGE (recordings only keep their own language).
"""
from pathlib import Path
import sys


source = Path(sys.argv[1]) / "crates/reference/src/texts.rs"
main = source.with_name("main.rs")
entry = main.read_text(encoding="utf8")
start = "texts::write(&out, &texts::Wanted {"
if entry.count(start) != 1:
    sys.exit(f"missing texts command in {main}")
entry = entry.replace(start, start + '''
                stack: asked.named("stack").map(PathBuf::from),
                language: asked.named("language"),''')
text = source.read_text(encoding="utf8")
changes = [
    ('KINDS: [&str; 3] = ["localisation", "triggers", "effects"]',
     'KINDS: [&str; 6] = ["localisation", "triggers", "effects", "extra", "cards", "ranges"]'),
    ("    pub game: PathBuf,", """    pub game: PathBuf,
    pub stack: Option<PathBuf>,
    pub language: Option<&'a str>,"""),
    ("    effects: Vec<Block>,", "    effects: Vec<Block>,\n    extra: Vec<Block>,\n    joint: Vec<Block>,"),
    ("            if is(&EFFECTS) {", '''            if is(&["completion_reward_joint_originator", "completion_reward_joint_member"]) {
                self.joint.push(Block { name, items: inside.to_vec() });
            } else if is(&["on_research_complete", "on_activate", "on_deactivate"]) {
                // The first limit gates the whole completion list. It is not an effect.
                let items = if key.eq_ignore_ascii_case("on_research_complete")
                    && inside.first().is_some_and(|first| first.keyword_is("limit"))
                {
                    &inside[1..]
                } else {
                    inside
                };
                self.extra.push(Block { name, items: items.to_vec() });
            } else if is(&EFFECTS) {'''),
    ("for block in blocks.effects.iter()", '''let lists = match kind {
                    "extra" => &blocks.extra,
                    "cards" => {
                        let rows = frame.complete::<tables::TechnologyDefinitions>().map_err(|why| why.to_string())?;
                        for row in rows.iter() {
                            let token = String::from_utf8_lossy(&row.id);
                            let name = format!("technology/{}/{token}", row.database_index);
                            if !asked_for(&name, wanted.only) { continue; }
                            let context = Context::new(&shown, localisation, country, "technology effects", cache.view(None)).with_entity_links();
                            let result = effect_description::technology_description(&token, Some(row.database_index), &context, country);
                            let ended = if result.refusals.is_empty() { "said" } else { "partly" };
                            line(&mut out, wanted.full, &name, country, ended, &with_refusals(result.text, &result.refusals));
                        }
                        &blocks.joint
                    }
                    _ => &blocks.effects,
                };
                for block in lists.iter()'''),
    ("use app_details::details::game_text::{self, Text};", """use app_details::details::game_text;
use std::sync::Arc;
use content_reader_layers::content::{GatherOptions, ResolvedContent, gather};
use content_reader_localisation::localisation::{self, Localisation};
use dashboard_text::scripted_text::ScriptedContent;"""),
    ("text: &Text, blocks: &Blocks", "localisation: &Localisation, scripted: &ScriptedContent, blocks: &Blocks"),
    ('''    let catalogue = &text.catalogue;
    let (localisation, scripted) = (&catalogue.localisation, catalogue.scripted_content()?);
''', ""),
    ("fn countries(frame: &DecodedFrame)", "fn countries(frame: &DecodedFrame, every: bool)"),
    ("    all.dedup();", "    all.dedup();\n    if every { return Ok(all); }"),
    ("for country in countries(frame)?", 'for country in countries(frame, kind == "ranges")?'),
    ('            "localisation" => {', '''            "ranges" => {
                for key in ["GetActiveRangeActivationEffect", "GetActiveRangeDeactivationEffect"] {
                    if !asked_for(key, wanted.only) { continue; }
                    let raw = format!("[ROOT.{key}]");
                    let (ended, said) = shown.expand(&raw).map_or_else(|why| ("refused", why), |said| ("said", said));
                    line(&mut out, wanted.full, key, country, ended, &said);
                }
            }
            "localisation" => {'''),
    ("        let text = game_text::of(handle.facts())?;", '''        let text = game_text::of(handle.facts())?;
        let catalogue = &text.catalogue;
        let content = if let Some(user) = &wanted.stack {
            let gathered = gather(&GatherOptions {
                game_dir: wanted.game.clone(), user_dir: user.clone(), cache_dir: wanted.cache.join("stack"), dlc_order: None,
            }).map_err(|why| why.to_string())?;
            Arc::new(ResolvedContent { layers: gathered.layers, stats: gathered.stats, changed: gathered.changed, notes: gathered.notes })
        } else {
            Arc::clone(&catalogue.content)
        };
        let installed;
        let words = if wanted.stack.is_some() || wanted.language.is_some() {
            installed = localisation::read(&content.layers, wanted.language.unwrap_or(&catalogue.recorded_language)).map_err(|e| e.to_string())?;
            &installed
        } else {
            catalogue.localisation.as_ref()
        };
        let scripts;
        let scripted = if wanted.stack.is_some() {
            scripts = game_text::scoped(&text, || effect_description::read_scripted_content(Arc::clone(&content), catalogue.recorded_language.clone()))?;
            &scripts
        } else {
            game_text::scoped(&text, || catalogue.scripted_content())?
        };'''),
    ("Blocks::read(&text.catalogue.content.layers)", "Blocks::read(&content.layers)"),
    ("hour_of(kind, wanted, &text, blocks, &frame)", "hour_of(kind, wanted, words, scripted, blocks, &frame)"),
]
for old, new in changes:
    if text.count(old) != 1:
        sys.exit(f"expected one occurrence of {old!r} in {source}")
    text = text.replace(old, new)
main.write_text(entry, encoding="utf8", newline="\n")
source.write_text(text, encoding="utf8", newline="\n")
