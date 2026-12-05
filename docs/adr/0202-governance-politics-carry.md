# 0202. Governance table carry

Carry of governance politics, party, party-leader and research tables across hours under writer certificates, and the political status observer behind it.

## Refresh governance tables from authenticated owner changes

### Cadence and assembly

Governance prepares each family's capacity from its own live headers. A sibling hint failure does not block that family, and capacity hints certify no data. Native readers belong to the owning acquisition thread. Research inputs, applied bonuses and modifiers run as a separate hourly job over an allocation-free loan, restored before the frame can be read or published. The host can delegate Focus for the same callback. Cases where the mode omits tables skip their native walks. Politics keeps the ActiveIdeas and PartyLeaders dependencies that certify its election cache. Accepted job failures withdraw partial rows, keep genuine cadence skips and preserve a separately delegated Focus payload.

An hourly research slice includes new or unpublished owners and writer-marked countries. It reads every country on a full or uncertified hour. Technology selection uses the same rule and publishes definitions for the templates its rosters reach. Focus reads every country after the daily tick and on full hours, and otherwise takes new, unpublished and marked owners. Owning a state determines whether an unmarked owner's daily progress can drift. Capture checks that at the slice or boundary and shares the result between readers. A carry reads only drift terms and reports the same failure a full walk would publish. It keeps a technology roster only with the corresponding complete research slot rows. Cost and modifier defines stay common to all research rows in a read, including their refusal outcomes.

The frozen serial drift oracle comes from `eafc953b4f`. It preserves full-walk ordering for status, roster headers, banked days and assigned technology progress. It deduplicates a technology assigned to multiple slots and associates each slot ordinal with its indexed output row. An incomplete or otherwise unholdable read drops its certificate. With relaxed read ordering, a refused advisory gather can fall back to a bounded serial read. A persistent fault still takes the first reason the serial walk would report. Tests compare transient and persistent outcomes, complete replacements and partial failures against the serial reader.

The acquisition thread owns definition selection and certificate checks. FIFO decode assembles already copied technology values while the frame retains their text. The spool thread owns portable conversion and variable-length copies. Shared-walk measurements are charged to the leading table once. Worker-grown storage remains demand for recycled frames, independently of hook sizing. Native power-balance modifier sources are recorded for replay derivation. An optional diagnostic samples native description trees for a differential check.

### Politics and dynamic modifiers

Politics takes writer marks before registering or reading any owner in the walk. A certified quiet hour can publish the preceding complete four-table walk without opening a new one. In other hours it authenticates the country and status and checks array and pointer identities. Per-country hold matches the status and array headers and the certificates of the listed parties and leader characters. Registration precedes reading each party or character, so replacing one at the same address invalidates its hold. Per-country party carry takes popularity and the ruling flag afresh. ActiveIdeas relies on the current epoch and unchanged array entries, whose database tokens are fixed for the session. Duplicate status entries and unavailable advisory storage cannot authorize carry. A complete table can retain its rows even when the sibling table's walk is incomplete. A failed job forgets the hold and the next walk reads afresh.

Dynamic modifiers join the container sequence to the country recalculation and appearance-reset observations. They refresh daily and when a writer marks an owner. A read can publish current data without entering the held store when a writer overlapped it. Each complete census drops departed countries, and a poisoned store discards the interrupted hold. Relative token and value offsets retain the source row spans when appended into the frame's arenas.

[Governance acquisition](../../crates/collector-governance/src/governance.rs) · [Serial drift oracle](../../crates/collector-governance/src/governance/drift_serial.rs) · [Party carry](../../crates/collector-governance/src/governance/party_store.rs) · [Leader carry](../../crates/collector-governance/src/governance/leader_store.rs) · [Modifier carry](../../crates/collector-governance/src/governance/modifier_store.rs)

## Carry governance rows under read certificates

A successful governance walk can retain Politics, PoliticalParties, ActiveIdeas and PartyLeaders as one set. Reuse avoids repeating the same country reads in quiet hours. The walk records the observation keys and scope before its first read or registration. The next hour must request all four tables, match the held census in order, match the structure, party and party-leader keys, and still hold the character certificate for each listed leader. The character domain changes frequently, so the walk checks certificates per character. Idea definition tokens are fixed within the session.

The political-status structure key covers capitals, election data, ruling party and the party and idea arrays. The separate popularity key covers the daily politics update and explicit popularity writes. A popularity change by itself triggers one guarded gather of the held parties' popularity. The gather updates the retained rows only when it succeeds. A failed gather, an incomplete walk, invalidated observations or a forced full read falls back to walking the affected tables. Capture accepts an authenticated census from the hourly boundary. Unrelated tables in the country loop still run.

The held copy is advisory and belongs to the party store. A failed governance job or candidate retention allocation discards its ability to serve a later quiet hour. Publishing a quiet hour leaves the party and party-leader stores' previous walk intact for later per-country reuse. The stored visit ranges identify each country's output rows and string arenas. A stored party row and the original party pointer must agree one for one so a later popularity gather updates the right row.

Party and party-leader observers record the duration of native writes in an allocation-free guard. A disabled or poisoned registry, refused registration, running writer or lost epoch forces a read. The hourly boundary invalidates observations on a load, gap or recovery. A full walk supplies the off-thread sizing demand for its registry. The first table can be installed as soon as it is offered. A replacement waits for an invalidating hour, and the worker frees the replaced allocation off the game thread. Party changes address watched parties and register political status for ActiveIdeas. The latter has no writer notification in this domain and is tied to the epoch. Party-leader changes also track the relevant character and forward the ruling-party leader observation to the stability inputs. A transfer invalidates both parties.

The `Hooks::drop` implementations in `party_changes` and `party_leader_changes` release their watch registries only for families that were never enabled or after removal and draining following the last capture. The same ownership boundary governs the hook relays, so no live callback still holds a watch table when it is freed.

Research and technology acquisition can reuse a certified roster on a scheduled slice while reading live progress and banked days. Research slots and technologies change their selection under separate writer marks. A technology slice must have the paired ResearchSlots data to certify its held roster. Without a complete hold or observer epoch, the next read covers every country. Changed roster data triggers a full read. Focus progress drifts on the daily tick only for countries that own a state. The daily boundary also reads owners that gained or lost their last state, and a writer mark causes a read within the next observation hour. Timed ideas remain on their own hourly cadence.

A carried research roster reads drift in the full walk's acquisition order, including one progress read for a technology assigned to multiple slots. Publication sorts slot rows by native slot index. A gather can consume a one-shot read fault. The fallback tries the original serial read once and may publish fresh rows if it succeeds. A persistent fault must give the full walk's unavailable outcome and reason. Tests compare emitted rows with an independent per-country walk into fresh buffers, using distinct values for each country to expose overwritten or misattributed output. A failure in the family or a separately loaned research part does not erase the other part's rows. The tests derive expected failure versus cadence skip from the actual cadence.

Power-balance capture reads the source roster. Playback derives the description trees from the recording, so an unreadable cached tree does not withhold a readable source roster. A `breakdown_witness` build additionally captures a native tree sample only when the record is in its selected slice.

The politics fixture reserves a distinct region for each country and starts with only two of three positive slots occupied, so tests can authenticate a new country without relying on a politics notification. The research fixture gives each country different technologies, progress, modifiers and bonuses, and enumerates slots in a different order from output. Its sparse module window shadows overlapping heap addresses, and scaled fixture objects skip that span. The `research_quiet_hours_bench` test belongs to `collector-governance`. It compares synthetic 446, 1,500 and 5,000 country worlds with all owners drifting, a one-sixth drift case, and the authenticated roster view. Each run measures one full hour and 24 unmarked hours.

[Quiet politics](../../crates/collector-governance/src/governance/politics_hour.rs) · [Party observation](../../crates/collector-governance/src/party_changes.rs) · [Leader observation](../../crates/collector-governance/src/party_leader_changes.rs) · [Governance tests](../../crates/collector-governance/src/governance/tests.rs) · [Research parity tests](../../crates/collector-governance/src/governance_research_tests.rs)

## Certify political structure separately from party popularity

The Politics walk carries the complete result only while structure and popularity certificates both match the last complete read. If structure holds but popularity changed, it refreshes only the held parties' popularity. A structure change forces a full read. This lets a daily update refresh its own fields. Both certificates use whole-domain tokens.

Appearance reset invalidates both domains. Capital assignment and the daily update can leave a structure operand unchanged, so compare the previous capitals or last election with the result and invalidate structure only if the values changed. The capital comparison reads both values together. An occupation can assign the capital the country already has. An unreadable initial operand covers the whole native call conservatively. The daily update holds the popularity guard through the structure comparison. The native owner forwards both shared sites and only an observed interval can certify reuse. These notifications also feed the stability and research input observer.

Forwarding statistics distinguish appearance reset, the daily update, and daily updates that change the last election. The capital setter counts changes to either capital. Tests that need exact tokens use separate watch domains. A test exercising the shared observer asserts movement because other tests can advance or withdraw the same token concurrently.

[Political status observer](../../crates/collector-observers/src/political_status_changes.rs)

### Callback operands and coverage

The `callback!` entries forward RCX through R9 and one stack word, cover the in-flight original, and return its RAX. `notify` receives the site's first operand. For `set_capital` that operand is the country.

| Entry | Operands | Domain |
| --- | --- | --- |
| `set_capital` | Country, state, preserve flag | Structure when a capital changes |
| `set_politics` | Status, party, allowed flag, frequency, date | Structure |
| `force_ruling_party` | Status, ideology group | Structure and popularity via the clamped setter |
| `set_ruling_party` | Status, group | Structure |
| `set_ideas` | Status, removed ideas, added ideas, flags | Structure |
| `add_popularity` | Party, amount | Popularity |
| `set_popularity_redistributing` | Party, popularity | Popularity |

`call_site!` replaces the clamped setter's CALL in the `set_political_party_popularity` and `set_popularities` effects. Each replacement calls the original setter with party and value. The relay then returns to the next native instruction. Both observe the popularity domain. `Hooks::drop` starts a new epoch for the two table-free domains after hook removal and drain.
