# 0503. Widget registry and stored layouts

The dashboard widget registry and runtime, and the stored layouts and setting values that persist dashboard pages.

## Give dashboard widgets a shared runtime and a fixed registry

The dashboard owns campaign loading and the playback clock. Widgets query recording products through their runtime, can seek within a bound track, and request layout changes through that runtime. A widget rendered outside a layout cannot save options. Changes that must agree, such as migrated values and their marker, can be written together. The normal header can receive separate live-summary and country-selection content. Widget diagnostics report named, counted causes when a value cannot be shown.

Keep widget metadata importable without loading component renderers. A registration of the same kind augments the existing definition. Once registered, the catalogue evaluates preset hooks in stable order. Presets and content-supplied entries create their own cards while saving the original kind with initial values. A native map cannot add a simultaneous live preview. A data availability product holds a gated widget disabled until availability is proven. Capture mode eligibility defaults to Full.

Metadata declares the recorded inputs a widget supports and the controls it can expose. Follow-only widgets show Live as plain text in the time chip rather than a control. Country configuration identifies defaults and any ranking, aggregation, fixed choice and whole-world support. Open controls can request content-derived choices without constructing all widget bodies. A mounted resource can survive React's immediate effect cleanup/setup replay when its owner remains the same. Disposal waits until that replay can be distinguished from a real unmount.

[Dashboard widget contract](../../ui/src/dashboard/definitions.ts) · [Widget catalogue](../../ui/src/dashboard/WidgetPicker.tsx) · [Effect lifetime](../../ui/src/dashboard/effectLifetime.ts)

## Persist portable dashboard layouts and rebase immediate settings

Store allowlisted layout and option values independently of runtime paths, source IDs and query data. Slot and picker sequence state belong to the live session. Restore Overview through its layout library key without reading or deleting legacy single-layout keys. When stored data is unreadable, show the default and report the restoration problem. Reset can clear it. Compare sanitized layouts canonically so object key order does not signal a change. Each page has its own stored layout and retains drafts only while that page exists.

Load older widget versions under the current definition, ignore undeclared options, fall back to defaults for invalid values, and save them back at the current version on the next layout save. Retain newer unsupported widget versions and undeclared option values without overwriting them. A generic parse preserves legal stored scalars even for an uninstalled widget. A control applies the current field's validator and falls back to its default when necessary. Saving a value equal to the default removes its override. Preserve content choices across campaigns that do not offer them. Escape non-token characters in stored content-set keys and keep mod country tags opaque. A rejected tag drops by itself and produces a restoration warning.

Apply immediate settings as changes from the drawn widget to the current widget, merging options per key so two actions based on one render can both land. Save only the view preferences being changed, leaving other layout drafts intact. A campaign change carries its country and time choices with it once the saved layout holds the referenced tracks. Before that it is a draft. A pin takes its time from the playback position and its dates from its own loaded branch. A selected branch can follow a join recorded by its source, and a missing selection falls back to the template. Only the clock changes playback time.

Widget option content is loaded in a separate component keyed by widget kind, so changing the widget cannot change the surrounding panel's hook sequence. The panel keeps a saved unavailable choice visible, and dates labels and faction choices at the widget's hour. A legal typed number saves immediately without losing in-progress text such as a minus sign or negative zero. The control recognizes its own saved echo even after JSON writes `-0` as `0`. On leaving, empty text means automatic in a field that supports it, and other invalid text returns to the saved value. A title edit commits on blur or Enter. A picker that closes its own settings row restores focus to the settings button.

Maintain the saved breakpoint layouts as complete widget sets. Narrow layouts stack the initial arrangement in reading order. Duplicating a widget below another first makes room in each existing breakpoint so grid compaction cannot take the reserved slot.

[Layout model](../../ui/src/dashboard/model.ts) · [Storage validation](../../ui/src/dashboard/storage.ts) · [Option validation and token storage](../../ui/src/dashboard/options.ts) · [Widget settings](../../ui/src/dashboard/settings/WidgetSettings.tsx) · [Number editing](../../ui/src/dashboard/settings/numberDraft.ts)
