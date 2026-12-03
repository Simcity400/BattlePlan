# 1001. Preserve outer witnesses while testing unwinds

Native unwind tests use independently authored fixture code and handlers outside the game. The test client assigns each native export its declared ABI and does not install a Rust catcher. Its entry and argument remain valid throughout normal and foreign dispatch. Native handlers catch exceptions before returning to the non-unwinding Rust wrapper. The test records actual native continuation state, including nonvolatiles before the wrapper restores its caller. Unexpected native exceptions become an oracle failure inside the fixture DLL.

[Native probe](../../tools/tap-foreign-unwind/probe.cpp) · [Probe wrapper](../../tools/tap-foreign-unwind/runtime.rs)
