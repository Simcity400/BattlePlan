# 1104. Counter type icons and portraits

Sprite and portrait selection for unit counters, from the authored sprite registry, recorded identities and the content's character files.

## Resolve counter icons through the authored sprite registry

The GUI's type child supplies placement, and the counter selects the sprite independently. Use the recorded priority sub-unit name verbatim rather than the model sprite field. Ordinary sprites provide pictorial and NATO frames, with a one-frame strip supporting both through its only frame. Hidden counters choose the no-intel sprite. Custom division icon indices follow the game's signed sixteen-bit narrowing and the applicable NATO option rule. A negative narrowed index gives no custom icon. The generated sprite name is canonical decimal and zero-based. The small counter-sized icon has a separate variant from the designer version.

A declaration's presence controls custom selection, even when the corresponding resource was refused. An undeclared icon falls back to the sub-unit frame. A declared but refused icon is withheld with its reason, since replacing it would show a different selection. Read the latest declarations from the mod stack to include newly authored names without maintaining a built-in icon list.

Pack the selected icon families onto one atlas page to avoid texture switches between counters. Decode block-compressed files before packing and use loaded, block-rounded extents and the authored frame direction for the grid. Hit geometry uses the original texture size and frame grid independently of integer frame extents. A missing or broken visual replacement can be drawn from the recording with a named fallback.

[Template icon selection and atlas](../../crates/viewer-foundation/src/templates.rs)

## Resolve counter portraits through recorded identities and content

Army categories zero and one select the authored large army portrait. An available recorded holder identity takes precedence, including a non-character portrait string. Older formats retained only the character's authored token. A recorded `GFX_` identity keeps its original spelling and can resolve a sprite no character uses. A texture path is separator-normalized and ASCII-case-folded, then resolved through authored tokens in order. A valid texture is a complete horizontal frame strip. Invalid candidates fall through once their asynchronous decode completes. A pending candidate keeps the result pending.

Read effective character files once per content set. Parse on a bounded pool and merge in loader order so declarations have the same agreement and coverage as a serial load. Conditional alternatives and duplicate definitions must agree before an authored token can name a portrait. A recorded sprite identity can still resolve directly through an ambiguous token set. A truncated file marks the tokens it could have supplied as unknown and names the file and cause. Declared assets resolve through the effective content layers, with a broken visual replacement retried using the recorded art. The texture cache decodes lazily, retaining native extents and mipmaps and keeping visible art resident. The standalone unknown portrait uses the client texture policy and goes through the same strip validation.

[Portrait index and loader](../../crates/viewer-counter-kit/src/counter_portraits.rs)
