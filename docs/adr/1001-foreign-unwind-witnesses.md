# 1001. Preserve outer witnesses while testing unwinds

Native unwind tests use independently authored fixture code and handlers outside the game. The test client assigns each native export its declared ABI and does not install a Rust catcher. Its entry and argument remain valid throughout normal and foreign dispatch. Native handlers catch exceptions before returning to the non-unwinding Rust wrapper. The test records actual native continuation state, including nonvolatiles before the wrapper restores its caller. Unexpected native exceptions become an oracle failure inside the fixture DLL.

[Native probe](../../tools/tap-foreign-unwind/probe.cpp) · [Probe wrapper](../../tools/tap-foreign-unwind/runtime.rs)

## Air bridge foreign-exception diagnostic

This diagnostic uses the shared, independently authored
[native probe DLL]. Its two ignored collector tests install the actual
production hooks over authored native frames and call the actual Air assembly
bridges. No game, recorder, copied emitter or Rust exception catcher is involved.
The `tap-foreign-probe` feature excludes the diagnostic from ordinary builds.

The air-loss case patches a five-byte CALL with `Hook::new_call` and invokes
`air_loss_entry`. The building case uses `Hook::new` to relocate the same
five-byte home-space store as the existing synthetic native fixture, then invokes
`building_damage_entry` and its real trampoline. Both reuse the existing
heap-owned `World` inputs and production guarded reads. The first normal call
must complete a real pending claim and publish an exact native event; a second
normal call leaves owned event storage in the ledger before the exception.

Each C++ and SEH case then raises from the authored native original, **after the
production pre callback has returned and before post**. The shared native handler
must certify the C++ destructor or SEH finally and expected handler continuation.
The production post callback and the caller's normal continuation must be skipped.
There is no Rust callback frame or Rust cleanup guard on this throwing path.

Skipping post intentionally leaves one active observer and its pending claim.
The tests require stranded/poisoned status, named drain refusal, lost-observation
accounting and unchanged claim/allocation across subsequent hourly boundaries.
A later normal hooked call must still return from the native original while
capture stays refused; it cannot release the stranded claim. Disabling restores
all sixteen sentinel bytes. The diagnostic keeps both executable ranges and
their bytes owned, then calls the restored native path and verifies its exact
return PC, arguments and result without another observer entry.

The final ledger reset is test teardown after every synthetic call and native
handler has returned and the hook has been removed. It is **not production
recovery**. Production `runtime::wait_quiet` continues to refuse quiescence while
the active observer is stranded and retains its owner. These tests do not invoke
that blocking runtime loop or certify DLL unload after a foreign exception.

The shared diagnostic runner also witnesses all eight general nonvolatiles,
XMM6..15 and RSP at the native handler's actual continuation. The Air fixtures
record their native-original return PC and exact bridge/caller RSP delta separately; the
building fixture changes its saved nonvolatiles before raising.

This proves only deliberate native-original C++/SEH exceptions through the two
authored callers. It does not certify exceptions inside the production pre/post
callbacks, asynchronous faults at arbitrary Rust instructions, game handler
scopes, every native patched site, live capture cost or actual detach/unload.
The synthetic building caller is intentionally classified as an unknown game
caller; native caller allow-list acceptance remains a separate live check.

### Run

Set
`BATTLEPLAN_TAP_UNWIND_PROBE` to the absolute path of that separately built DLL. Use the
same x64 MSVC `/EHa` build and chosen scratch directory as the shared guide.

From the repository root, run these focused diagnostics; do not replace them
with the virtual-unwind tests:

```powershell
$proofOutput = Join-Path $env:TEMP 'battleplan-tap-foreign-probe'
$env:BATTLEPLAN_TAP_UNWIND_PROBE = "$proofOutput/tap_foreign_probe.dll"
cargo test -p collector-observers --lib --features tap-foreign-probe foreign_unwind_retains_stranded_observation_and_restores_call -- --ignored --nocapture --test-threads=1
```

Require both tests to pass and four `PASS` case lines: air-loss C++/SEH and
building-bombing C++/SEH. A crash, missing cleanup/handler, register/RSP mismatch,
unexpected capture recovery, stale claim loss or failed restoration is a failure.
Record the exact integrated source, compiler versions/profile, executable and DLL
hashes, commands, output and exit status. Repeat in the final collector profile
if it differs. Inspect actual PE unwind entries and bridge/caller addresses in
the final artifact; keep binaries, logs and debugger evidence outside Git.

## LAND foreign-unwind fixtures

These diagnostic-only, independently authored native frames exercise production
LAND callbacks with the shared [probe DLL and client]. They run outside
the game and recorder. No Rust catcher, exception translation, copied emitter or
non-unwinding callback cast substitutes for actual foreign dispatch.

The shared Hook provides atomic publication and `new_indirect_call` owner safety.
LAND retains escaped flights. Cases and raise pointers remain inside the owning
loaded `Probe` lifetime.

### Covered production paths

- `production_land_detour_foreign_unwind` installs the real damage entry shim
  through `Hook::new`. An authored eight-slot native caller forwards four register
  and four stack arguments through the production shim, Rust body, pre observation,
  relocated original and post path. Native mutation precedes the real C++ throw
  or SEH raise. Foreign cleanup must retain ACTIVE while closing the observation,
  refusing the incomplete interval and retaining storage.
- `production_verdict_indirect_foreign_unwind` installs the real leader resolver
  stub at an authored six-byte indirect CALL. The relay returns to the padding after the five-byte CALL
  and continues after the six-byte CALL on normal return. Native resolver arguments, leader
  handle, continuation, nonvolatiles and registered frames are witnessed. Escaped
  unwind must leave the ASM-owned flight sticky, stop observation, refuse drain
  across load, retain the patch/log and fail restoration. A subsequent normal
  native call retires only its own flight. This is the production retention policy.
- `production_return_call_foreign_unwind` patches an authored five-byte CALL
  with the real HQ return wrapper. Its authenticated pre read establishes an
  unsettled source head before native reserve credit and the foreign raise.
  Cleanup must retain ACTIVE, refuse drain, keep the source unavailable across a
  gap until a load clears it, and retain charged storage. A load cannot prove that
  Windows has finished traversing the callback or permit unload.

Typed assignments require the actual Rust bodies and original entry declarations
to remain `system-unwind`; the former `system` types cannot satisfy them. The
shared DLL handler result proves the matching C++ destructor or SEH `__finally`
ran. Its common assembly witness checks all eight general nonvolatiles, XMM6..15
and actual RSP at native handler continuation. Each case also checks original
call/return counts, skipped continuation, native mutation, family counters,
refusal state, storage ownership and full-sentinel restoration. The verdict path
also checks that later normal work cannot retire an earlier escaped flight.

Each fixture's test-only reset occurs only after its authored single-thread native
catch and any later normal driver have returned with their complete witnesses.
No native return or observer frame remains in that isolated trace. Production has
no reset or completion API. This does not establish concurrent detach safety or
permit unloading a collector with an escaped flight.

These paths cover damage entry, verdict indirect call and accepted HQ return.
Other supplemental callbacks, native game handler scopes, asynchronous faults at
arbitrary Rust instructions, concurrent detach, actual unwind metadata/artifacts,
fresh saves, smoke and live cost require separate validation. The existing direct
Rust-panic policy regression is also separate; it is not foreign-unwind evidence.

### Build and run

Run from the repository root in an x64 MSVC developer environment. Keep
all DLLs, objects, logs, metadata and debugger dumps outside Git.

```powershell
$proofOutput = Join-Path $env:TEMP 'battleplan-land-foreign-proof'
New-Item -ItemType Directory -Force -Path $proofOutput | Out-Null
cl.exe /nologo /LD /O2 /EHa /W4 /WX tools/tap-foreign-unwind/probe.cpp "/Fo:$proofOutput/probe.obj" "/Fe:$proofOutput/tap_foreign_probe.dll" /link "/IMPLIB:$proofOutput/tap_foreign_probe.lib"
if ($LASTEXITCODE -ne 0) { throw 'Native probe build failed' }
$env:BATTLEPLAN_TAP_UNWIND_PROBE = "$proofOutput/tap_foreign_probe.dll"
$landProofs = @(
    @{ Crate = 'collector-equipment-destruction'; Filter = 'equipment_destruction::tests::foreign_unwind::production_land_detour_foreign_unwind' },
    @{ Crate = 'collector-land-events'; Filter = 'land_events::foreign_unwind::production_verdict_indirect_foreign_unwind' },
    @{ Crate = 'collector-equipment-destruction'; Filter = 'equipment_destruction::tests::foreign_unwind::production_return_call_foreign_unwind' }
)
foreach ($proof in $landProofs) {
    cargo test -p $proof.Crate --features tap-foreign-probe $proof.Filter -- --exact --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw "LAND foreign proof failed: $($proof.Filter)" }
}
```

Require exactly one selected test per command, exit zero and all nine case `PASS`
lines (normal/C++/SEH for each path). A skipped or absent test is unverified.
Run the existing four-check [generic Tap example]
separately. Repeat at the final collector profile if it differs from the test
profile; successful diagnostic builds alone do not certify a release artifact.

Record the exact merged head, compiler versions/profile, commands, exit codes,
output, executable/DLL hashes and unwind tables. Under a Windows debugger, capture
disassembly and registered runtime entries for the printed native site, production
stub/body and generated ranges while the DLL raise is active. Verify each actual
handler path and continuation; do not replace it with virtual-unwind reconstruction
or an earlier artifact.

## Naval foreign-unwind fixtures

The feature-gated `naval_original_cpp_seh_preserves_cleanup_storage_and_restores_hooks`
uses the existing [native probe and shared register witness]. It adds
no DLL loader, emitter or exception framework. Independently authored native
caller/original frames install the actual `constructor_entry`, `fill` and `merge`
bridges with the production Hook entry and 16/13-byte CALL APIs. Native original
code calls the real C++ throw or noncontinuable SEH raise directly, after the
diagnostic Rust helper returns. Native handlers, destructor/finally counts, all
eight general nonvolatiles, XMM6..15 and actual handler-continuation RSP remain
the shared probe's assertions.

Each path verifies normal arguments/return, original RSP's exact depth from that
invocation's measured caller RSP, alignment and registered return PC. C++ and SEH
have different outer native handler frames; their absolute stack addresses need
not agree. It also verifies skipped continuation, one actual `Call` cleanup, zero
ACTIVE, poison/unwind refusal, folded event bytes and the drain's storage
ownership. While native original code is active, a diagnostic-only flag change
isolates ACTIVE's release veto; it restores the flags before native dispatch.
After dispatch, the test-owned installed-site flag independently vetoes release.
A later normal call must preserve the poisoned observation and queued storage.
Disable restores the entire sentinel, retains the Hook's executable allocations
until its drop, and demonstrates native passthrough at the five-byte return point and the original
RSP. Storage release occurs only after native handlers have returned, ACTIVE is
zero and the single owned site is restored. No stranded counter is reset.

Naval's native original runs inside the unwind-capable Rust `Call` guard. This
fixture requires its cleanup on C++ and SEH; a stranded guard is a failure, not
accepted recovery. The constructor case authenticates the real shim return PC
as the load-factory path, which deliberately records no birth. The result cases
use owned synthetic game operands and confirm an actual emitted new/merge row
before retaining the next unpublished row. No fresh native result is invented.

The existing `native_foreign_unwind_probe` and its independently authored
`crates/collector-runtime/tests/naval_unwind_probe.cpp` remain unchanged. That narrower
C++ proof covers the constructor's unknown-caller path and both result CALLs.
Keep both checks: the shared proof adds SEH and complete continuation witnesses;
it does not replace those assertions.

This isolated single-hook diagnostic does not certify whole-family installation,
concurrent detach, persistent/transient constructor birth reads, game handler
scopes, asynchronous faults at arbitrary Rust instructions, or final artifact
unwind metadata. It introduces no production recovery/reset. Fresh-save, smoke,
live capture, cost and actual unload require separate validation.

### Build and run

Run from the repository root in an x64 MSVC developer environment. Keep
every artifact and log outside Git.

```powershell
$proofOutput = Join-Path $env:TEMP 'battleplan-naval-foreign-proof'
New-Item -ItemType Directory -Force -Path $proofOutput | Out-Null
cl.exe /nologo /LD /O2 /EHa /W4 /WX tools/tap-foreign-unwind/probe.cpp "/Fo:$proofOutput/probe.obj" "/Fe:$proofOutput/tap_foreign_probe.dll" /link "/IMPLIB:$proofOutput/tap_foreign_probe.lib"
if ($LASTEXITCODE -ne 0) { throw 'Shared native probe build failed' }
cl.exe /nologo /LD /O2 /EHa /W4 /WX crates/collector-runtime/tests/naval_unwind_probe.cpp "/Fo:$proofOutput/naval.obj" "/Fe:$proofOutput/naval_unwind_probe.dll" /link "/IMPLIB:$proofOutput/naval_unwind_probe.lib"
if ($LASTEXITCODE -ne 0) { throw 'Existing Naval C++ probe build failed' }
$env:BATTLEPLAN_TAP_UNWIND_PROBE = "$proofOutput/tap_foreign_probe.dll"
$env:BATTLEPLAN_NAVAL_UNWIND_PROBE = "$proofOutput/naval_unwind_probe.dll"
$navalProofFilters = @(
    'naval_result_sources::tests::native_foreign_unwind_probe',
    'naval_result_sources::tests::foreign_unwind::naval_original_cpp_seh_preserves_cleanup_storage_and_restores_hooks'
)
foreach ($proofFilter in $navalProofFilters) {
    cargo test -p collector-naval-results --features tap-foreign-probe $proofFilter -- --exact --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw "Naval foreign proof failed: $proofFilter" }
}
```

Require exactly one selected test per command, both passing test results, exit
zero, and six new `Naval <site> <C++|SEH> PASS` lines (new result, merge and load
constructor). Normal checks run inside each case. A missing/ignored selection,
crash, missing cleanup/handler, stranded counter, register/RSP/PC mismatch,
unexpected observation recovery or failed restoration is a failure.

Record exact source, Rust/MSVC versions/profile, commands, exit status, output
and executable/DLL hashes. Repeat with the final collector profile if it differs.
Inspect the actual PE unwind tables and, under a Windows debugger at each native
raise, the printed caller/site/bridge/original PCs and Hook-owned ranges. Keep
disassembly, registered runtime entries and handler evidence in the chosen proof
folder. Earlier artifacts or virtual-unwind reconstruction do not replace this
evidence.
