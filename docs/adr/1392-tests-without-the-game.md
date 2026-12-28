# 1392. Test without an installed game

A test that opens the nearest installation can pass on one developer's mod stack and fail on another's. It can even reach the player's own folders.

## Decision

Give package tests just the vocabulary, files and rows they need. Build a small executable image when testing how a reader finds a table. Withhold a name or change a field to exercise the failure. Use made-up values. A list of the current game's identifiers or a digest of its files would test the installation.

Keep small cases beside the package in `*_tests.blood`. A regression that crosses the window or the command line belongs in [an end-to-end table](../../e2e/). A command case checks the answer. A picture case checks what appeared on screen.

Some comparisons need a real campaign and its artwork. Name the recording and stack in [the inputs](../../e2e/inputs.toml) and supply copies in a separate folder. A missing input must be reported by name. The test runner has no reason to search the player's folders.

## Checks

Run one command table with `python tools/blood.py asks SURFACE/CASE` or one picture script with `python tools/blood.py e2e SURFACE/CASE`. The first reads `e2e/SURFACE/asks/CASE.json`, the second `e2e/SURFACE/CASE.json`. Leave off the case to run the surface. [The list](../../e2e/tests.txt) gives each command case and its last result.

Point `python tools/blood.py inputs at DIR` at the collection. Run `python tools/blood.py inputs check` and `python tools/blood.py made --verify` to check the inputs and the [made-up worlds](../../e2e/made.json).

[Command tables](../../tools/blood/asks.py) · [Pictures](../../tools/blood/e2e.py) · [Inputs](../../tools/blood/inputs.py)
