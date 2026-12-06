# 0906. Modifier trees and descriptions

How recorded modifier sources become printable trees, and how modifier descriptions resolve from their recorded identity.

## Preserve modifier sources without repeating shared trees

Tree sources use table identities from tables the caller already has. A naval side normally visits country, weather, terrain and commander in native order. Screening correction uses country alone and the early defender term uses the opposing commander. Ship escape and carrier sortie visit the recorded weapon context, excluding the scopes that have no printable tree. The capture decides region and commander admission. An admitted source in a complete table without a row has no printable contribution and a zero root. A missing table cannot certify that. Capture can carry a country or commander tree across a quiet hour while writer observation proves it unchanged. Other reached kinds are refreshed with their combat.

Preserve the complete printable preorder at the game's requested depth. Keep nonzero leaves and their ancestors, with display bytes only for leaves. If all its children prune, keep one zero child so an internal root stays internal. Retain a genuine childless root's value and name. Root values still affect convoy escape and side totals. A key with zero root and no printable contribution can be omitted. Validate strictly ascending keys and complete trees. Source ordinals can recreate native traversal after identity sorting. A ship joins by combat, side and battle slot. The dedicated side slot sentinel retains the side's source order instead.

Keep reserve chance breakdowns only for the sources the hourly reserve set reaches. Country sources retain the raw link and commander sources retain the full handle and selected block kind. Read the commander's display name only for a nonzero root, which is the condition for showing its line. The attrition source packet keeps its independent order, depth and scaling. A local tree read failure keeps its key and reason without discarding other roots or scalar inputs. Native display bytes are usable in the recorded language. Legacy reserve and naval breakdowns retain framing for older files.

Power balance stores source occurrences in order, including repeats and empty sources. Its description derives from those static named modifiers and recorded content. Its older cached trees and diagnostic samples are witnesses only, and both must exist together. Naval diagnostic oracle rows similarly record the reached occurrence afresh and are empty in production. Their identity allows comparison with the shared captured tree. Production modifiers keep one printable tree per reached root and retain refusal separately for each root.

[Modifier rows](../../crates/replay-rows/src/modifier_breakdown_rows.rs) · [Naval tree joins](../../crates/replay-rows-land/src/naval_trees.rs) · [Production modifier rows](../../crates/replay-rows-economy/src/production_modifier_rows.rs)

## Resolve modifier descriptions from recorded identity

Modifier rows are sparse and keyed by recorded definition index. Resolve the latest registration for a token, identified by the highest index, through the sorted lexical token table. The lexer uses case-folded FNV-1a and case-insensitive comparison. Two distinct recorded tokens that fold to the same name violate the uniqueness the reader depends on, so describe the ambiguity by name. A missing definition, dictionary, required feature mask, or requested row also produces a named refusal. An authored name with no registered definition is dropped, as the loader drops it, and its absence determines whether the corresponding conditional block was skipped.

Cache the name index on the recording table identities. Comparing strong references by pointer equality lets shared frames reuse the index and keeps a later allocation from reusing the pointer while a dependent cache still holds it. Sorting by the native index preserves description order independently of gaps in the recorded table.

Apply eligibility before formatting an entry. An unselected feature admits the raw value, and a null selector callback makes a selected feature ineligible. The clamping flag limits effective values to zero through one. For duplicate authored entries, the last value wins. Preserve separate hidden values, the added-modifier marker, and custom tooltip keys. Weather-event eligibility scans even hidden entries for nonzero effective values in its included category. Displayed trait lines use precision two without colour, apply the caller's prefix, and keep explicit display-zero flags. Custom keys are emitted by hash-table slot, skipping empty keys. Copies rebuild the key table in source slot order.

Resolve names and substitutions through localisation, honoring the definition's optional argument and keeping an absent key's own text visible. The caller can cap precision, force a sign, and invert positive and negative colour roles. Report invalid encoded definition text by field.

[Modifier description](../../crates/viewer-combat/src/modifier_text.rs) · [Modifier tests](../../crates/viewer-combat/src/modifier_text/tests.rs)
