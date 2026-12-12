# 0803. Derived military measures

How derived writers compute deployed manpower, experience, naval control, end-screen score and garrison strength. Each keeps the game's arithmetic and withholds a term whose inputs were not read.

## Deployed manpower by canonical slot
The army total counts an ordinary division from the country's own roster only when that country also owns and logically owns it. A positive expeditionary owner takes precedence over the roster owner. Only the country's own entry among the division's manpower contributors is added; a contributor known to be absent adds zero. Sent expeditionary and volunteer lists also count the country's own entries in their live ordinary divisions, once per occurrence; invalidation lookups deduplicate references but the sum keeps repeats.

The navy assigns each ship to its fleet's owner and totals acquired and required crews separately. A fleet owner with no canonical link gives the ship no country. An unavailable task force or fleet can hide any country's contribution, so it withholds the navy columns for every country. In the air columns a wing adds to its owner's ordinary crews or to the exile country's crews; an unread exile field withholds the owner's ordinary total and every exile total.

Each part needs its own complete inputs once country identity is known. Unread contributions withhold the affected total; known contributions add with the game's 32-bit wrapping arithmetic. An absent land row, unknown ordinary-template flag or unread expeditionary list makes the army term unknown; an absent contributor in a recorded division row does not. Aliases map raw IDs to canonical slots; alias lists are sorted and raw ID zero never resolves. A fresh hour, resume, identity change or change in input completeness rebuilds from held tables; this writer persists no state.

[Writer](../../crates/recorder-derive-land/src/deployed.rs) · [Tests](../../crates/recorder-derive-land/src/deployed/tests.rs) · [Shared harness](../../crates/recorder-derive-framework/src/testing/deployed.rs)

## Experience windows need every hour
`CountryExperienceDaily` tracks army, navy and air experience by raw country ID. Banked change compares the current read with the read exactly 24 hours earlier. Gross gains use all 24 hours ending on the current read, and every hour needs exactly one complete gains interval for the country. An unavailable table or an ambiguous or incomplete interval starts a new window, so a partial sum is never shown as complete.

Rows publish at the `CountryExperience` sample hour; a changed banked cell without a read stamp writes no daily row. The first hour, and a return after an hour the writer did not run, start fresh, with today's values withheld unless that hour read the table. The writer blob keeps recent banked reads and runs of equal hourly gains.

[Writer](../../crates/recorder-derive-land/src/experience.rs)

## Naval control is cached per relevant viewer
The recorder evaluates the game's naval control rule when its inputs change, so viewer and dashboard answer from the same held operands. Raw share values are kept and the recorded region minimum is applied at reply time. Any viewer related to an owner can need a row: faction and subject members, wartime opponents, countries listing a relation, blockaded countries, and viewers with unknown rosters. One every-viewer row stands for otherwise unaffected viewers. All-zero rows are dropped; unavailable results stay identifiable. An unresolved owner of a nonzero current can withhold the region result for every viewer.

A `NavalSupremacy` change recomputes the affected regions; a changed or incomplete identity or diplomacy input can affect every current region. Reserved-country inputs are consulted when the reserved slot is involved, with their own status and named refusal. A supremacy read expires after its day even with no later row change. Resume restores the viewer index and recomputes from the recorded tables.

[Naval control writer](../../crates/recorder-derive-naval/src/naval_control.rs)

## Score keeps the game's fixed-point order
The end-screen score writer keeps the game's fixed-point operation order, including low-64-bit products before signed division, and narrows each factory term where the game does. The overall score uses the army, navy and air components. A country's air sum counts every occurrence of a wing in the registrations reachable from its first strategic-air list. All joins reached before an unavailable operand are tracked so a later change to that registration or wing triggers repair. A link or multiplier change, an availability change, or a resume rebuilds indexes and scores; other changes update only the countries that reached them, with named reasons for parts that could not be computed.

[Game score writer](../../crates/recorder-derive-politics/src/game_score.rs)

## Garrison strength is derived before playback
Garrison strength is derived in the recorder so playback reads the cell without decoding opaque equipment operands. Assigned manpower is summed with wrapping arithmetic over the occupation state's rows whose resolved controller and occupied country match the garrison. An incomplete assignment table or unresolved assignment identity in that state can make the sum unknown. Missing equipment operands and a refused capture stay distinct from zero assigned manpower and from an explicit game requirement failure. The game's low-64-bit products, signed division and sentinel handling apply. Each repeated fixed5 multiplication rounds separately, so exponentiation by squaring would change the result. The weaker of the manpower and equipment results sets the strength.

[Garrison strength writer](../../crates/recorder-derive-land/src/garrison_strength.rs)
