# ADR 1451: Format 5 compact row blobs and recovery-only carry tables

## Context

Format 4 measurements on live `md2000`, `early1936`, and `late1945` captures showed two large remaining sources of avoidable size in published `.battleplan` files:

1. Recorder-private recovery carry tables (`recorder.strings` and `recorder.texts`) were retained in finished run directories even though `rebuild_store` only resumes open runs. Across the measured captures, `recorder.strings` alone accounted for 6–10% of the entire `.battleplan` file (up to 1.05 MB in `md2000`).
2. Several high-volume opaque row payloads still used fixed-width little-endian `value_struct!` layouts:
   - `TemperatureFacts` (`TemperatureContent` ~210–250 KB compressed per capture, ~580 KB raw across 13,500+ provinces)
   - `FuelDemandPart` and nested `AirInputs` / `Modifier` (`FuelDemandParts` ~260–270 KB in short captures, multi-MB in long campaigns, including 24-slot fixed arrays `sums`, `context_counts`, and `context_thresholds`)
   - `LandCombatSideDetails` and nested commander presentation/traits (`LandCombatDetails`, hundreds of MB raw in multi-year wars)
   - `AirCombatRecord`, `AirCombatDamage`, and `AirCombatEquipment` (`AirRegionCombat`, hundreds of MB raw in multi-year wars)
   - `NavalResultSideDetails`, `NavalResultShip`, `NavalResultPlane`, `NavalCombatHit`, `NavalCombatAirHit`, `NavalShipModifierSource`, and `NavalShipModifierTerm` (`NavalCombatResultDetails`)
   - `CharacterPortrait` (`CharacterPortraits`)
   - `NameOperands`, `LandEquipmentLoss`, `DivisionAcclimatization`, `DivisionCamouflage`, `DivisionAttackStats`, `DivisionMovementStats`, `CommanderAttackStats`, `CommanderMovementStats`, `AttackStats`, `AttackTerrain`, `DivisionAttackInputs`, and `CommanderAttackInputs` (`DivisionStatus`, `DivisionPanelStats`, `DivisionMovement`)
3. Snapshot payloads for `ColumnKind::Bytes` columns containing fixed-width `u32` or `u64` sequences (`DivisionMovement.path`, `SupplyNodes.path`, `ProvinceUnitOrder.mixed`/`naval`, `ArmyOrderPlans.assigned_divisions`) stored raw interleaved words rather than byte-plane transposed lanes.
4. On live recording, frame-pool byte and parked-pack limits (`MAX_LIVE_BYTES = 260 MiB`, `LARGE_FRAME_PARK_BYTES = 88 MiB`, `LARGE_PARKED_DIRECT_RETIRE_BYTES = 16 MiB`, single-slot `parked_packs`) caused heavy frame eviction and synchronous rehydration thrashing on Millennium Dawn (`~92 MiB`/frame) and fast vanilla bursts (`early1936`), while spool conversion helpers were hard-clamped to 1 thread with an 80 ms activation threshold and `event_feed_provenance` re-read 9 scattered fields on each of the four sequential quiet decision passes inside `HourlyUpdate`.

## Decision

Bump `recording_format::FORMAT` from 4 to 5 and combine the lossless format compaction with the collector/spool runtime fixes:

1. **Drop recovery-only carry tables on run close:** `FileWriter::finish_run_dropping` and `close_run_dropping` skip settling and omit specified carry tables from the finished `RunDir`. Mid-run compaction keeps open-run `recorder.strings` and `recorder.texts` in `Role::Tail` so `table_droppable_above` and `cycles.end()` reclaim all earlier extents cleanly with zero superseded residue. `HourWriter::finish_run_inner` passes `recorder.strings` and `recorder.texts` when closing a run. Open runs continue to write both tables on `commit()` so crash recovery through `rebuild_store` is unchanged.
2. **Compact canonical lossless codecs for large opaque row blobs:**
   - Add shared helpers in `replay-rows::codec` for compact byte slices (`varint` length + bytes), split `(hi32, lo32)` varint `u64` handles, shared-prefix delta handle lists (`handle_list`), signed-delta `u32` lists (`u32_delta_list`), and sparse non-zero `i64` vectors (`sparse_i64_vec`), all with canonical decoding and pre-allocation bounds checks.
   - Replace fixed-width `value_struct!` encodings with bitmask + varint/zigzag + handle-split + sparse codecs for `TemperatureFacts` (and child structs), `AirCombatRecord`/`AirCombatDamage`/`AirCombatEquipment`, `Modifier`/`AirInputs`, `FuelDemandUnit`/`Group`/`Fleet`/`Wing`/`Site`/`Context`, `LandCombatSideDetails` (and commander presentation/trait structs), `NavalResultSideDetails` (and ship/plane/hit/modifier structs), `CharacterPortrait`, `NameOperands`, `LandEquipmentLoss`, `DivisionAcclimatization`, `DivisionCamouflage`, `DivisionAttackStats`, `DivisionMovementStats`, `CommanderAttackStats`, `CommanderMovementStats`, `AttackStats`, `AttackTerrain`, `DivisionAttackInputs`, and `CommanderAttackInputs`.
3. **Byte-plane lane transpose for `ColumnKind::Bytes` snapshots:** Add transparent `BYTES_SPLIT_4` and `BYTES_SPLIT_8` snapshot flags in `recording-format::epoch` that transpose predominantly zero-padded 4-byte or 8-byte aligned byte slices before Zstd compression without changing `ColumnKind` or public readers.
4. **Collector frame-pool, spool-helper parallelism, and `HourlyUpdate` quiet-pass caching:**
   - Raise `MAX_LIVE_BYTES` to `768 MiB`, `SURPLUS_CAP` to `STEADY + 5`, `LARGE_FRAME_PARK_BYTES` to `160 MiB`, `LARGE_PARKED_DIRECT_RETIRE_BYTES` to `128 MiB`, and `MAX_PARKED_PACKS` to `4` so Millennium Dawn and fast vanilla bursts keep steady frames hot without synchronous `VirtualAlloc`/`VirtualFree` thrashing while still draining to zero when idle.
   - Unlock multi-helper spool parallelism in `collector-workers::spool_helper` (`(cpus / 4).clamp(1, 3)` up to `ENCODING_HELPERS = 3`) and lower the `collector-spool` `heavy` helper activation threshold from 80 ms to 8 ms.
   - Cache the resolved `(status, country, owner, hour)` across sequential quiet decision passes inside a single `HourlyUpdate` scope in `collector-observers`, invalidated on any flush, script event, or non-quiet decision access.

## Consequences

- Published `.battleplan` files drop `recorder.strings` and `recorder.texts` completely (saving ~6–10% on short recordings and skipping their compression on close) while preserving full crash-recovery semantics for open runs.
- Every compacted opaque row payload and transposed byte snapshot round-trips losslessly with canonical decoding and smaller raw and Zstd-compressed footprints.
- Live recording eliminates frame-pool/parking thrashing across Millennium Dawn and vanilla scenarios, parallelizes spool conversion/columnar encoding across up to 3 helpers, and removes redundant SEH reads from quiet hourly decision passes.
- Pre-Format-5 recordings are refused cleanly under the pre-release format waiver.
