# 1420. One controls kit draws every control

Each kind of control has one definition, in `chrome-controls`. It owns the control's held state and reason, its value (a switch is On, Off or Unknown, and Unknown never reads as Off), its sizes resolved from the design tokens, the focus ring rule, its accessible role, value and actions, and its paint. Surfaces reach it through three adapters: the retained menu builder's controls in `app-ui/src/menu/controls.rs`, the scene painter that detail windows share in `app-details/src/details/controls.rs`, and the egui functions the tray app calls. A surface describes what to show; it never paints a control's face, sizes one, or speaks for one.

The focus ring shows only once a control is reached by keys. A pointer press hides it and the next key shows it again; a control a menu focuses as it opens is focused quietly, so opening the map gear with Enter no longer rings Fog Of War. Detail windows keep the same rule with a keys flag the shell clears on a pointer press.

A held control keeps showing and reporting its saved value, dimmed, takes no click or focus, and carries its reason on its accessible node and in the hover: a part under an off layer, the map scale while Match The Game is on, the editor's Clear backdrop. Sliders publish their range and Increment and Decrement, and own a readout slot measured for their widest value.

Densities follow the signed specs and nothing else: Regular (Settings and dialogs: 52 px and 38 px rows with a 13 px strong label, 28 px fields, a 24 px segment face in a 28 px track) and Menu (gears, popovers and pickers: 28 px rows with a 12 px label, 24 px controls). The export dialog's 44 px rows with a second line are the one named exception. A row owns its label type and inset, so two switches in one surface always read alike. An icon button resolves its hit and glyph as a pair, by density or from a named slot such as the catalogue's close.

`tools/check-widget-literals.py` refuses a control drawn outside the kit: an egui checkbox, radio, slider or combo box, a control look or mark, or a read of a control's own size token, in the app's UI crates. `tools/controls-ratchet.json` lists files still allowed one and only falls.

[Kit](../../crates/chrome-controls/src/lib.rs) · [Retained adapter](../../crates/app-ui/src/menu/controls.rs) · [Detail windows](../../crates/app-details/src/details/controls.rs) · [Check](../../tools/check-widget-literals.py)
