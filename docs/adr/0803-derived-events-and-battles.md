# 0803. Derived events, battles and leader history

How derived writers turn witnessed observations into division events, balance drops, event feed cards, land and naval battles, and leader history. An event exists only where consecutive observations or a named witness prove it.

## Division events come from census and deletion witnesses
The division log's first complete census is its baseline. A real division first sighted after that can be a sighting. A changed deletion witness gives a loss or transfer. A real division gone from the census without a witness is a vanishing. Intel reveal copies are excluded. A witness is deduplicated by country, expeditionary owner, disposition and cause, comparing the witnesses written this hour, or all held witnesses after an hour the writer did not run.

Events live for the observation hour and carry prior province, template, naming and icon operands, so playback needs no full tables from the preceding read. Deleted row cells are preferred while available, with their original sample hours. A removal is dated exactly and names its killer only when one matching death is held within a certified complete `LandEventCoverage` span from the previous census through the current hour; `DestroyedDivisions` can supply that death before the removal appears. Still-listed deaths from the preceding census are kept across a resume. An absent or ambiguous death leaves an undated removal, which is still a usable event for recordings without death evidence.

[Division event writer](../../crates/recorder-derive-land/src/division_events.rs) · [Inputs](../../crates/recorder-derive-land/src/division_events/inputs.rs)

## Balance drops compare consecutive complete hours
`BalanceDrops` compares known political and command power across consecutive complete hours only, and starts a new baseline after a gap or an incomplete country table. A drop is keyed by kind, raw country ID and observation hour, and its row is discarded when the next hour runs. On resume the balances and living drop keys are primed from the commit, not persisted again, so a drop right after a resume matches the uninterrupted run.

[Balance drops](../../crates/recorder-derive-world/src/drops.rs)

## Feed cards are witnessed occurrences
`FeedEvents` gives each captured occurrence its own row by generation and sequence, using the canonical country slots witnessed at the read. Typed script operands and scopes are kept so the reply renders localised titles, bodies, options and icons; scoped strings are not persisted. Registry updates are not occurrences. An incomplete read gets a coverage row even without occurrences. An absent captured token is unknown; a captured empty token means the occurrence has no script. Occurrences come from the current `EventFeedHistory` input for its stamped interval, not a carried list. Feed rows live for their read hour.

[Writer](../../crates/recorder-derive-world/src/feed.rs) · [Captured operands](../../crates/recorder-derive-world/src/feed/inputs.rs)

## Open cards close on a witnessed choice
An event dispatch stays open until its choice, matched by native event, instance and receiving country. A negative option ordinal records immediate effects without closing it. A decision's selection or activation is matched by country, token and targets; an activation without a witnessed selection opens its own episode (a mission, or a selection made before the recording). Open tables store changes once at the end of a read, so a card opened and closed within one read leaves no open row. A missing or discontinuous read drops decision links. A new generation closes every opening.

Each currency of a decision's charge is shown only when its own captured power stream proves changes under the execution or timeout key for that hour and country, from a complete read holding that one execution. An unproven currency is not recorded.

Open cards and guarantee state are restored from the writer's own tables; resume keeps the generation, cursors and last complete counter evidence.

[Open cards](../../crates/recorder-derive-world/src/feed/open.rs) · [Writer](../../crates/recorder-derive-world/src/feed.rs)

## Last-state losses and guarantees after the first hour
After the first hour the feed writer also derives:
- a country losing its last owned state, by comparing owned states with the last complete counter read;
- a new guarantee, when a complete relations read first shows it uncancelled. A guarantee is retained while any relation row holds it, including cancelled rows and occurrences listed under both countries, so moving ordinals or being relisted by the other country cannot duplicate it. Guarantees existing at the first hour are baseline.

[Writer](../../crates/recorder-derive-world/src/feed.rs)

## Land battles need consecutive observations
A land battle is a combat handle read at consecutive hours at one province with a duration counter that does not fall. A reused handle at another province or a reset duration starts a new battle. A gap in the census leaves the prior battle's end unknown. Side unit counts are read only when the roster is witnessed. A side's whole country list is withheld when the source row is unavailable, has no country, or holds an unresolved reference.

A finalizer closes a land battle only from a whole land event drain, with matching combat and province, and a date that fits both the drain and the battle's bounds; an event between two samples can carry the earlier sample's stamp. A just-closed battle is matched before its replacement. A result with no matching battle is a result-only row with unobserved roster and counter columns unavailable. Several results for one combat in one hour keep only their agreeing result cells and equipment operands. A battle exists without a complete result. End rows live for their hour; resume primes live battles and end keys from the commit.

[Land battle writer](../../crates/recorder-derive-land/src/land_battles.rs) · [Inputs](../../crates/recorder-derive-land/src/land_battles/inputs.rs)

## Naval battles and their results
A naval battle is the same combat handle and province in consecutive samples. Counts track peak ships and floors on losses; participants can detach, so summing sunk counts across hours would double losses. A zero ship handle marks a convoy. A count whose member inputs were unavailable is a named unknown.

A naval result joins only through a persistent `NavalResultSources` witness, using the combat sample at or immediately before the source's game hour. An out-of-order source, duplicate result or linked combat, persistent merge, battle begun after the source, or missing combat sample is a named refusal. Transient strikes cannot witness a battle. For a duplicate result in one hour, the later refused source supplies the single observation row, as for a later hour. Resume rebuilds live battles and participants from their tables and restores the last source, previous links and not-yet-listed results from the writer blob.

[Naval battle writer](../../crates/recorder-derive-naval/src/naval_battles.rs)

## Leader participation and results
A leader's first observed participation in a land or naval combat and its final result are recorded, including commanders from live side details and leaders named only in the result. Commanders are kept through the following hour to attach a result read just after the combat ends; naval links wait at most one day for their result row. Disagreeing results leave the winners unknown. The first hour is a baseline. The leaderboard counts participations and witnessed wins and losses, and drops a leader's totals when its `UnitLeaders` row is removed.

[Leader battles](../../crates/recorder-derive-land/src/leader_battles.rs)

## Command spans
A command span starts when an orders group or fleet first names the leader and records the formation kind and stored name at the start. It ends at the last hour the old assignment was known, before a change, removal or break in observation. After a gap, all held spans close at the last writer hour and new ones start from the recorded formations. Open rows carry current spans; end rows live through their writer hour.

[Command spans](../../crates/recorder-derive-land/src/leader_commands.rs)

## Trait gains
Trait history compares a leader's complete old and new trait lists, using retained cells from deleted or changed rows. A change in list position is not a gain. Baseline traits, traits absent from the immediately preceding complete read, and traits first seen after a gap or when a leader appears are kept distinct. A repeated first observation does not replace a known gain. `LeaderTraitDates` keeps the first observation and last gain, even after the trait is lost, until the leader is removed. Gain rows keep the recorded spelling and are published for the read hour.

[Trait gains and dates](../../crates/recorder-derive-land/src/leader_traits.rs)
