# 0903. Attack modifier operands

How combat attack modifiers are derived from recorded operands, with the modifier identities and day-night clock they depend on.

## Prove fixed modifier identities at the affected reading

Fixed modifier indices and lexer tokens are meaningful only under the verified executable definitions. The collector withholds dependent family tables when their identities cannot be authenticated. Playback checks complete ModifierDefinitions and LexicalTokens in the recording against the expected names in the same order, keeping the first relevant unavailable reason. Dynamic modifier identities are resolved through the recorded registry.

A guard whose failure applies to a suffix must keep the independent prefix. This includes fresh task-force ETA beside recorded motion, railway-gun ETA beside its raw counter row, selected-attack weather, night and fort operands, and the preparation and transport operands of airborne orders. Air map raw rows remain useful on an unproved modifier layout. The former speed graph, attrition breakdown and selected-transport preview tables no longer own active layout families; keys shared with current products remain validated under their active consumer families.

The registry joins a definition to the recorded lexical name and preserves the lexer case fold. An absent modifier entry is already known zero. A present entry uses its definition and the recorded DLC flags. A zero selector is eligible without a feature callback, and a nonzero selector with a null callback is ineligible. A missing mask for a reached gated definition leaves it unknown. An eligible value uses the stored amount, clamped to the fixed5 unit interval where the definition enables the clamp. The same eligibility applies to the emptiness test.

Derived power-balance description trees follow the recorded static-source roster. Rebuild after list changes preserves roster order. Adding a source appends the same child a rebuild would produce. A source with a custom tooltip or nested modifier is nonempty even without a qualifying value. Otherwise it needs an eligible stored entry. Each nonempty occurrence becomes a leaf, including repeats in the recorded roster, using the locally named effective value. The formatter does not display the root's value when it has children. An empty source roster produces a bare zero root. Witness comparison checks the displayed leaf names, order and values.

[Fixed families](../../crates/replay-derive/src/fixed_layout.rs) · [Modifier registry](../../crates/replay-derive/src/modifier_registry.rs) · [Power-balance tree](../../crates/replay-derive/src/power_balance_derive.rs)

## Derive the selected army's modifiers in native demand order

The attack preview takes the last two route provinces, using the division's province as the start when the route names one target. It ends before reading modifier entries when either controller is nonpositive, both resolve to the same country, or the division's logical owner has no direct war against the target. The recorded definition and DLC mask determine effective inputs. Each entry requests only its own reached operands, and a missing operand withholds that entry by name. This preserves other readable entries and does not show an unknown as zero.

Entries appear in terrain, river, fort, snow, region-weather, night and enemy-air order. The printed entry holds only its first value. The river, fort and region-weather eligibility still uses the second value. The terrain stat block uses the one-based content terrain index minus one and adds the terrain's authored attack adjustment. The commander uses the native terrain lookup, which falls back to the first entry when the index lies outside its vector. Missing stat block entries for a mod terrain withhold the terrain entry.

Only a direct neighbour supplies a directed crossing and effective snow. The small and large river kinds demand their own defines. The healthy active land-fort sum wraps as a signed 32-bit value. Its base uses the noncoastal controller and state terms, with the define alone for a null controller. Region-weather rows use the region's two attack and breakthrough terms times the division's acclimatization. Night requires a factor strictly above 0.8 and uses its own owner modifier, following the positive expeditionary source where present. Enemy air checks the logical owner's strategic-air entry in the division's own region. The marker can be present with a zero printed value.

Apply fixed5 products with wrapping 64-bit arithmetic and truncation toward zero. Row format 101 captured effective operands, including the per-terrain sum, and rows at that format can still answer those reads without applying the terrain adjustment twice. Current rows carry stat-block and other raw operands plus their recorded content metadata. Packet reads enforce their captured hour.

[Attack preview and operands](../../crates/replay-derive/src/attack_derive.rs) · [Attack tests](../../crates/replay-derive/src/attack_derive/tests.rs)

## Derive combat attack modifiers from independently recorded operands

Through row format 101, rows stored the combined native attack operands for each terrain and the sampled division, commander, province, region and country context. Keep their original layouts and recorded timestamps. From row format 102, store the inputs that neither the normal recording tables nor the recorded content can supply. Derive the displayed attack operands through those tables for current recordings. The optional `attack_witness` diagnostic can still record a native packet for comparison. Empty optional witness fields take no payload bytes; a current witness uses its host row's hour.

Keep complete division stat-block attack and movement words under the active-stat refresh certificate. A division's terrain adjuster uses the database index minus one, then adds the terrain's own attack term. Movement keeps its parallel terrain values, the authenticated river, fort and snow adjusters and exact fuel and anti-air words. Direct commanders use the database index itself; an out-of-range index selects the retained first entry, including a vector whose storage remains at count zero. No storage means no terrain adjustment can be read. Commander refresh incorporates the leader, field marshal and country effects. Preserve the full leader reference and distinguish an absent direct commander from a read refusal.

Store the raw accumulator entries the attack, movement and attrition calculations reach. An absent key differs from an unavailable source, and playback applies the recorded modifier definition to values that are present. Apply the division owner's night attack and the target controller's bunker term. Demand the state bunker factor only on a positive healthy fort sum. Weather attack and breakthrough apply the rebuilt region modifier, and movement scales the relevant regional speed word by acclimatization and admits attack speed only for hostile movement. The rest of the computation joins already recorded controllers, fort levels, snow, night factor, direct-war relations and enemy air superiority with the recorded terrain, crossings and defines.

The historical domain keeps ascending terrain indices and expresses a whole-terrain read failure separately from an individual missing term. Only a known null division template has a present zero handle. Retain fresh acclimatization and the native wrapping signed sum of healthy land fort levels.

[Attack row operands](../../crates/replay-rows-world/src/attack_inputs.rs) · [Compatibility formats](../../crates/replay-rows/src/rows/compatibility.rs)

## Replay province clocks with native arithmetic

The province tooltip, combat and air calculations share the game's local hour and night factor. Reconstruct their hourly update from the recorded content stack's typed `NGraphics` defines, integer province centroid and map dimensions. Defining longitude subtracts the GMT column in signed 32-bit arithmetic before widening. Preserve the game's signed wrapping products, fixed-point truncation and reserved division result, including a zero-width feather. The seasonal curve uses June and December turns and the native polynomial constants. The phase within a date selects one of the initialized solar vectors, while the date supplies the seasonal direction. Refuse a negative hour-index residue so it cannot index outside the vectors.

A recorded hour does not by itself prove that every province clock was updated. Both suspension gates must be open, slot zero is never updated, and newly allocated records keep hour zero and night factor 100000 until the first update. Preserve those held values in `DayNightClock`. An updated clock for a centroid inside the map uses 1-based local hours and clamps the night factor to zero through one in fixed5. The local-time tooltip follows the game's signed half-away rounding before choosing the icon frame.

Air fuel forecasts need all 24 factors under a single held seasonal direction. Reuse the initialized vectors independently of the most recent clock update or the mission's selected day/night period.

[Province clock calculation](../../crates/replay-rows-world/src/day_night.rs) · [Recorded clock states](../../crates/replay-rows-weather/src/naval_weather.rs)
