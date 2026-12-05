# 1190. Camera motion candidate reuse

Reusing candidate sets, counter offers and plans while the camera or free eye moves, with each frame still admitted against its own camera.

## Gather against a held camera and admit against the frame camera

A retained candidate set can use a held camera without using that camera to decide a frame's drawing. A stationary view gathers its exact candidates. A travelling view gathers with eight world units of slack and a turning free eye can also reserve 0.05 of directional chord, about 2.9 degrees. Reuse requires the same viewport, map, height, pose family, lens and view defines. Movement must stay within both allowances. Each frame still tests its actual camera against the gathered candidates. The province schedule also keys the set to the current box generation.

`Camera::turned_from` measures ground travel separately from view rotation. Twice the sine of half the rotation is the maximum change in the direction of a unit vector. Squared differences of the three axes add to twice the squared chord, avoiding the loss of small turns in a trace near three. For a plane through the held eye, the slack at a point is the translation allowance plus the turn allowance times distance. Use the furthest corner of a province's box to bound that distance, and the corner nearest each plane's interior to test exclusion. Both the box tests and the choice of seam views are conservative. An overinclusive gathered set cannot create a drawn province.

`Camera::held_ground` clips a widened volume to the object-height band and includes the held eye, since a covered view looking above the entire band can use its eye for its ground bounds. In `turned_corners`, a bound on the rotation's direction difference gives a worst-case deviation of each side plane and a lower bound on the forward component. If the corner ray's forward cosine is `c` and the allowable chord is `turn`, lean each side normal out by `turn / (c - turn)` times the original forward vector. Use `(c - turn) * near` for the near depth and `(1 + turn * secant) * far` for the far bound. A turn that reaches the corner ray's forward cosine has no such conservative volume, so the hold uses travel alone. Clipping a volume retains the corners in the band and the intersections of the box edges with its boundaries.

[Camera hold](../../crates/viewer-gpu/src/camera.rs) · [Frustum proof and band clipping](../../crates/viewer-gpu/src/camera/frustum.rs) · [Admission](../../crates/viewer-gpu/src/province_admission.rs) · [Province schedule](../../crates/viewer-gpu/src/province_schedule.rs)

## Reuse counter offers and plans while the free eye moves

Keep a base layout as semantic offers. Clear its camera-specific projected placements after creating or repairing it, then project those offers against every drawn frame's own camera. A free eye admits all candidate base icon kinds for preparation, and each drawn icon takes distance and fade from its own projected anchor. The reusable layout cannot hide a new visible anchor based on the previous camera.

Admit land stacks once by province and use that same set for route preparation and source grouping. A free-eye column can reuse its semantic program when the ordered source members and evaluated rules match. It evaluates the rule outcomes using each group's anchor distance. The program has no remaining camera dependency after those outcomes are keyed, so camera movement alone cannot make it stale. Independent test counters establish that base layouts and nonempty land plans can be retained while a free eye travels and turns.

[Base layout](../../crates/viewer-counters-naval/src/bases.rs) · [Offer projection](../../crates/viewer-counters-naval/src/base_windows.rs) · [Counter preparation](../../crates/viewer-counters/src/counters/preparation.rs) · [Land stack planning](../../crates/viewer-counters-land/src/land.rs)
