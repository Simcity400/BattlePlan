# 0607. Unit and equipment saves

Unit saves as projections of their owning writers, and equipment data projected from its literal save wrappers.

## Preserve unit save presence and ordering

### Decision

Treat each unit save as a projection of its owning writer. A full reference keeps both words, independently of enclosing roster country and logical owner. The unit and supply-consumer writers can emit the same reference twice. Accept equal repeats and reject conflicting ones. Preserve typed handles and ordering across rosters. A task force's own combat vector is not serialized, so naval combat membership comes from its side arrays. The railway gun's serialized combat references are its own ordered array and do not expose its separate unit-combat vector.

Retain the stored-length and writer-mode rules for text. Names generally appear for nonzero stored length outside checksum mode and end at the first NUL. A written empty prefix differs from an omitted stored-empty name. Preserve optional ship-name fields independently of empty, false and zero values. For a template composition keep the existing byte projection, plus independent presence of the name and localisation key. An unassigned division name group is omitted. Grid entries retain their authored kind, coordinates and literal unit names. Proven required restriction and equipment keys keep missing evidence rather than using a plausible default.

| Unit domain | Writer evidence |
|---|---|
| Movement | A nonnull target writes `support_attack`. Ordinary `path` and alternate `full_path` are written when their arrays are nonempty. Zero movement progress is omitted. The command list has one ordered entry of its type per queued action and absence is known empty. |
| Flags and references | Retreat, withdrawal, exile and separate-counter flags certify boolean truth only. A location, standard template or alternate template is written for a nonnull pointer. The exile country needs a signed-positive reference. `can_execute` is a signed byte spelling that preserves all stored bits. |
| Strength and supply | Strength is current absolute hit points in fixed5 units. Division XP is independent of exercise state and country XP. Fuel requested and stored fuel and days out of supply are omitted at zero. Maximum supply and ratio are unconditional. A missing disrupted supply amount proves nonpositive. |
| Priority and names | Priority one is omitted. The writer has separate keys for the documented priority values, and unknown words also take the front-order branch. A front-order key alone therefore cannot certify the exact stored word. Division names keep unconditional type, optional nonzero order, clear ordered flag, custom name presence and the set-only programmatic flag. |
| Viewer intel and acclimatization | Intel is a flat triple per viewer, containing signed viewer key, low 32 bits of decay accumulator and sign-extended level. Keep ordering and nonpositive levels. An empty intel array is omitted. Keep nonzero acclimatization weights in category-token order, followed by the progress fields. The maximum is omitted at 100. |
| Fleet, wings and participants | Ordered ship entries keep their positions. A critical-elements wrapper can be present when unnamed entries were omitted. The embedded pool wrapper is required. Ordinary unconditional wing bytes or text keep missing evidence separately. Wing mission flags preserve their positive and absent rules, and region changes carry signed fixed5 penalty. Relocation-only operands provide neither total distance nor destination registration order. Wing positions count across pools in file order within each country. Participant arrays retain direct side units independently of the front subset. Serialized naval transfers retain all slots, including zeros or stale handles. |

Keep the division's ordered career and medal lists from their actual serializer. Read no additional template, hint or membership from an omitted occurrence.

[Unit save reader and tests](../../crates/content-reader-save/src/units.rs)

## Project equipment data from its literal save wrappers

### Decision

Use the wrapper and subtype witnessed by a caller. A production line projection is not evidence that its manager census was complete. An absent full equipment registry, deployment wrapper, country roster or mandatory bank remains absent. A present wrapper can instead prove that its vector was empty. Search no alternate subsystem for an apparently matching pool. Keep stored line order, signed fixed5 values and subtype distinctions among military, naval, refit and railway-gun lines. For conditional fields that serialize only positive values, absence proves no more than nonpositive.

| Save structure | Writer evidence |
|---|---|
| Occupation and deployment selections | A missing occupation wrapper is distinct from its default priority of one. Defaults, group selections and explicit state overrides are separate scopes. An absent deployment wrapper differs from a present wrapper with an unset selection. Nonpositive order counters are omitted. The deployment wrapper also holds configuration, so only actual conveyor entries belong to the ordered queue. |
| Production history and stockpile | Stockpile entries come from `equipments`. Keep histories in table slot order. A history block names its variant and ordered date/units values. Units and other unconditional numeric writer fields preserve their own types. A saved scalar named `random` is also a stored variable even though loading reserves that name. |
| Licence and conveyor | Licence fields are unconditional and repeated variant handles remain distinct. The template is always present for a saved conveyor, and its role spelling comes from the lexer. Preserve a positive exile-reference emission even when its comparison is unavailable. A line without a deployment disappears. |
| Division name and queue | The type word is unconditional. Zero name order is omitted and `is_name_ordered=no` appears only when the ordered flag is clear. Keep custom name presence even when comparison lacks the corresponding recording field. Training, its max and max manpower are emitted only when positive. Equipment is absent unless an allocation row is nonzero. Halting reason has an explicit presence flag. Priority is omitted at one. |
| Equipment line | Only an all-zero MIO handle is omitted. Each counted Q15 factory efficiency serializes through division by 32768 in array order and a missing array is empty. `is_converting` is emitted when set. The required bank wrapper remains distinct from empty. Groups with no request or delivery entries have no serialized priority. |
| Equipment variant | Keep the literal enclosing definition key and explicit model entity. An active override icon emits its string with no kind. The optional version byte is zero-extended and constrains only that byte. Trait count is signed and omitted at zero. Required text such as name and icon can be emitted empty, while absence is malformed. |
| Line and pool values | Keep raw signed cost and exact unconditional priority and amount. Status is omitted at zero and only status one has serialized progress. The relevant fixed5 default 100000 is omitted. The produced pool wrapper is unconditional. Preserve both words of handles, including an ID of zero, and retain surviving repeated variant entries without inferring their native positions when zero entries were skipped. |

Persistent unit bonuses in `deployment.unit_modifiers` are read per country. A missing list is empty and a malformed list refuses only its owning country's result. Preserve saved list order and direct target keys, with exact targets written before categories and no serialized discriminator. Keep repeated targets, nonzero stats and ordered battalion multipliers. Preserve source kind and number, with absent ID for the `none` token and absent localisation key for an empty string. Requirements, terrain and other adjusters, priority and sprite fields do not certify corresponding recording rows. Refuse a new array in a wrapper whose expected arrays have been identified.

[Production save](../../crates/content-reader-save/src/production.rs) · [Persistent unit bonuses](../../crates/content-reader-save/src/production/unit_bonuses.rs)
