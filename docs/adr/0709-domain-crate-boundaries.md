# 0709. Domain crate boundaries

Crate layering for native memory readers and for derived recorder writers, so that a change in one domain does not rebuild the others.

## Native reader crate layers

Native readers were built and tested as one crate. A change to a domain reader rebuilt the layouts and readers for other domains through the same dependency.

- `engine-native-memory` owns guarded reads, the Windows exception handler, read plans, buffers, and acquisition counters. `engine-native` forwards the features that control shared memory instrumentation.
- `engine-native-parts` owns independent native layouts and identity readers. It depends on the memory crate.
- `engine-native` owns the mutually dependent layouts. The core keeps the game’s pointer graph in one crate so collectors can follow it through the existing reader types. Splitting the cycle would require typed addresses in place of reader types across the collectors. State and theatre readers share those layout dependencies and live in the core.
- `engine-native-air`, `engine-native-intelligence`, `engine-native-land`, `engine-native-naval`, and `engine-native-politics` own the domain readers. Layouts sit below the derivations that read them. A derived result or walk belongs in its domain crate, and collectors and playback consumers import from the crate that defines the item.

[Memory](../../crates/engine-native-memory/src/lib.rs) · [Parts](../../crates/engine-native-parts/src/lib.rs) · [Layout core](../../crates/engine-native/src/lib.rs)

## Compose derived writers at the recorder

The derivation framework owns the writer contract, scheduling, recorded definitions and helpers shared across domains. The land, equipment, air, naval, economy, politics and world crates own their writers and their tests. The recorder's registry assembles those writers in the same order, preserving their input dependencies and journal behaviour. Replay accepts the writers from its caller so a domain change does not rebuild replay and the crates that read recordings. Journal encoding and recording fixtures supply the same registry at their entry points. Journal multiplication and change digests identify derived tables from the recording schema. The registry tests check table ownership and scheduling across the combined set.

[Framework](../../crates/recorder-derive-framework/src/framework.rs) ? [Writer registry](../../crates/recorder-derive/src/lib.rs) ? [Live writer](../../crates/replay/src/campaign/live.rs)
