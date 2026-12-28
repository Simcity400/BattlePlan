# 1459. Keep expensive answers with the runs they describe

One look at a battle can take a few rows. Finding every battle a country fought in can take years of hours. A recording that kept only the answer would lose the facts needed to correct it. Keeping every possible answer would make the file too large to share.

## Decision

A finding is an optional table worked out from a run. Give it a name and a version. Read the ones the recording holds and work out what is missing in memory. A missing, damaged or out-of-date finding cannot stand for an empty answer. A missing observation in the underlying facts stays missing.

Spend space where it saves a long read. The event feed already gives the hours of its events. Keeping those hours again buys nothing. Temperatures alone would add about seven percent to a recording, so work them out when asked. The [writer](../../pkg/record/write/found.blood) budgets ten percent for extra data. Leave out findings when space runs short. Keep every recorded fact.

A view asking about one country needs only that country's rows. Include the selection in the identity of an answer so changing countries cannot fetch the previous one's values. When a chart is worked out from events, changes of identity and gaps in the recording matter as much as changes in the table. A range must give the same answer as asking for each hour separately.

[Findings](../../pkg/facts/all/findings.blood) · [Layout and space](../../pkg/record/write/treat.blood) · [One file](1458-one-recording-file.md)
