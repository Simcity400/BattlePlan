# 0307. Doctrine and tactic unlocks

Doctrine rewards and tactic unlocks, read from the country state and presented in the dashboard.

## Resolve doctrine rewards at the requested hour

Doctrine products read the chosen country's folder and track rows, followed by their lexical tokens. Folder settings use the folder token's spelling to keep their choice stable over time. Content supplies names, sprites and thresholds. Track numbers come from `DoctrineTracks` and are live fixed5 cells keyed by folder and track ordinals. Keep rewards in authored order. When content specifies no mastery threshold, use its default reward define, parsed once per resolved content. Report content failures with their counts and reasons.

Describe a hovered reward for the tracked country at the requested hour. Authored effects and generated prose can reach any operand scope, including through scripted effects and localization, so load the description operand tables whole. Use the localized reward description when the benefit has no authored prose. Preserve missing names, thresholds and descriptions as missing. Tests exercise exactly the request's selected operands so a fully populated frame cannot conceal a missing dependency. An earlier or otherwise unlinked holder's doctrine slot cannot supply the selected country's status.

[Doctrine mastery](../../crates/dashboard-land/src/products/doctrine_mastery.rs) · [Reward descriptions](../../crates/dashboard-land/src/products/doctrine_mastery/rewards.rs) · [Doctrine product and tests](../../crates/dashboard-land/src/products/doctrines.rs)

## Read tactic unlocks for the full authenticated country census

Capture each country's unlock list every hour, including explicit empty lists. The game changes it through unlock effects, reward application and revocation, load and construction, moves and destruction. A reward can reach the list through a back-pointer away from the country object, so a witness covering only that object is insufficient. Acquisition takes no viewing-country or combat selection as input.

Look up country rows in their canonical slots and validate the row's own tag against that country. Preserve unlock vector order and repetitions. The native loader uses the authenticated null tactic at database id zero for unknown authored names. A null pointer has a separate meaning. Read the loaded tactic database once into an address-keyed table after authenticating each object's assigned index. Keep addresses only in acquisition scratch. The recorded value is the tactic's database identity, and content supplies its lexical name.

The database and country table roots and the country census headers must remain equal across the capture. One guarded copy spans the country row from its own raw reference through its list header. Use that list to look up database ids, preserving duplicate occurrences. Read each authenticated country's tactic list completely when staging can hold it. Insufficient fixed staging reports exact demand only after its end entries are readable, and an invalid list refuses the capture. Size the open-addressed table with at least two slots per entry. The load factor leaves an empty slot and the actual probe length depends on collisions. The list scratch fits the database entries or the largest reached list. Use the captured doctrine table for companion acquisition during the same pass.

The synthetic scale fixture places its loaded singleton in the simulated module range and reads through the same authenticated country roster as acquisition. The main loop copies one row and one list per country, and authenticates loaded tactic identities once.

[Tactic unlock reader](../../crates/engine-land-inputs/src/country_tactic_unlocks.rs)
