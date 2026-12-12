# 1115. Unit figures and ship rosters

Land unit figures and ship task-force rosters: placement on the frame, with model and roster resolution on workers.

## Place unit figures on the frame and resolve their models on workers

Land stacks use the same province, canonical owner and next two route hops as the direct viewer. The oldest member supplies placement and model-selection operands. A stack without a visible member has no figure. The layer uses the ordered vision product and will name a refusal if it is missing. A sight change updates just the affected divisions unless the perspective or the whole sight inputs changed. Vision changes remain available until their dependent layers settle.

The camera can defer re-keying divisions while neither the old nor the new stack location is visible. That work is reached when the province is admitted. Above the land cutoff, the layer drops its land stacks but retains their table declarations, so returning across the cutoff re-keys from the mirrors without a reset. Naval, raid and convoy models have the separate ship cutoff. When a figure is marked for replacement, the current field can draw and animate it at its last placement until its new placement is ready.

The mesh worker reads decoded views for the step, declaring equipment by keys of the oldest stack members and learning further tables read by content. The clock is always an input since a mod's graphics limits can compare dates. The worker preserves a chosen mesh while waiting on new input lanes and reuses answers until the announced dependency changes reach them. It drops results superseded by a reset and removes withdrawn asks from the wait set. A mesh can stand at a later hour without being rebuilt when no dependency changes.

A separate worker builds the remaining models from the newest decoded frame and finishes each started build. It reuses held output if the input tables and presentation request are unchanged, and learns further table reads without replacing the held models prematurely. On reset the old field can remain painted until the new generation is ready. A result for a different canonical perspective is withheld. The ships and convoys layers supply their own products when appropriate. Worker lag contributes to the model publication hour, while frame placement work is carried separately. A saved frame requires both workers and every outstanding model choice to be whole at its applied hour.

[Land figures](../../crates/viewer-layers-forces/src/units.rs) · [Meshes](../../crates/viewer-layers-forces/src/units/meshes.rs) · [Other models](../../crates/viewer-layers-forces/src/units/models.rs)

## Resolve ship rosters separately from frame placement

The ships layer keeps task forces by recording slot and orders them by task-force id, matching direct model selection. It places the visible figures on the frame and resolves their hulls on a worker over decoded rows. The camera warms rosters before the task force enters the picture, using its height as the world-space margin around the viewport so the margin scales with the view. Moving the camera within one side of the model cutoff leaves the declaration intact. A task force in battle or competing with a land occupant needs the full model builder instead. Vision changes invalidate only affected task forces unless the viewing perspective or a whole sight input changes.

A roster answer must come from the current seek and from rows at or after its request hour. A backward seek can otherwise reuse a result for a later hour and hide or draw the wrong ships indefinitely. The layer matches answers by the mirror slot, allowing the worker to answer a newly born task force before the frame has read its row. A stale roster is requested again, and a task force that leaves the roster set is forgotten so a later refresh cannot rebuild it needlessly. The worker compares dated graphics-pool decisions even when only the hour changes, because a mod can change a roster choice without changing any input row other than the clock. The worker also learns additional tables that its content scripts read and does not re-evaluate against an old frame missing those inputs.

The visible product stands at the newest hour all admitted figures can support. A pending roster bounds it by both the hour of the answered rows and the previous hour of the change that caused the pending request. Work asked before a figure arrived cannot make it older than the first hour the camera admitted it. Off-screen rosters cannot delay the picture. Worker requests count toward publication age, while frame placement marks count toward carried work. Hidden and refused layers draw nothing and carry nothing. A whole settle waits for rosters of the applied hour and names a refusal or timeout.

Regression tests step the head to a named hour and synchronize on roster worker handovers. This covers slot reuse, backward seeks, camera admission, and a second roster request outstanding after the first finishes. A stepper's newest buffered hour varies with scheduling and is unsuitable for an assertion about a particular hour.

[Ships layer](../../crates/viewer-layers-forces/src/ships.rs) · [Tests](../../crates/viewer-layers-forces/src/ships/tests.rs)
