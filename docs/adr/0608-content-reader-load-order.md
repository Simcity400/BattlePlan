# 0608. Content reader load order and crate split

How the `content-reader-*` crates resolve files through the recorded mod stack, which declaration wins inside a file set, and which crate owns which layer. Recording and playback use the same resolved stack.

## File visibility follows the resolved stack
A file at the same path replaces the earlier one, even when the replacement is empty. A folder replacement hides the files directly in the base folder, not those in its subfolders ([ADR 0601](0601-content-mount-and-lookup.md#hide-only-the-files-directly-in-a-replaced-folder)). Native database readers that take direct files ignore nested ones. After the stack decides which files are visible, database readers may sort surviving paths by filename regardless of layer, so a base file that sorts later can beat a mod's earlier file. Readers that follow the native GUI traversal load files before descending into subfolders and give the load-screen file its initial position.

## Duplicate declarations follow each definition type's native rule
Categories and resources append, groups replace, and ideology, trait and modifier lookup can keep the first matching declaration. Character projections use the same resolved definition, so different views cannot resurrect an earlier portrait. Resource and modifier scalar readers keep native token consumption even on malformed values: a malformed resource declaration can consume a later-looking declaration, while another readable file still loads. Unknown variables and unsupported colour forms are refused by name.

## Sprites and GUI keep the native prefix and withdraw unreadable overrides
Sprite and GUI readers keep the prefix accepted before a stray closing brace stops the file. A GUI object that reaches EOF without all its closing braces can still register. A replacement the viewer cannot read withdraws the earlier artwork for that name; a later readable declaration can restore it, while unrelated declarations leave the refusal in place. A missing override never silently becomes base art.

GUI windows follow the registry's insertion order within each block and across blocks and files, including unnamed templates. Within a window, button names match without case. Lookup uses direct buttons after the shared element-name tree decides the accepted entries; nested controls, non-window elements and same-name children of another window cannot satisfy it.

[Key-name readers](../../crates/content-reader-key-names/src/mod_layers_tests.rs) · [GUI windows](../../crates/content-reader-gui/src/mod_layers_tests.rs) · [Sprites](../../crates/content-reader-gfx/src/mod_layers_tests.rs) · [Duplicate declarations](../../crates/content-reader-military/src/mod_layers_tests.rs) · [Ideas and faction templates](../../crates/content-reader-politics/src/mod_layers_tests.rs) · [Name readers](../../crates/content-reader-raids/src/mod_layers_tests.rs)

## Crates split by dependency
The balanced parser owns lexical tokens and values so save readers can depend on it alone. Layers resolve and memoize content; the script crate owns the native grammar and its symbol table; the defines crate owns Lua evaluation. The key-names crate builds the recorded name product in original registration order. `KeyNames` carries names and the metadata that governs their recognition at each read stage, and leaves the building and equipment databases in the product that built them. The product keeps the shared memo keys and reads the same effective layers. GUI, mesh, map, military and politics readers consume these lower contracts, and the facts writer receives the equipment section from its caller.

[Name product](../../crates/content-reader-key-names/src/key_name_products.rs) · [Name stages](../../crates/content-reader-script/src/key_names.rs)
