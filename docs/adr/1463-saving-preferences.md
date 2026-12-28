# 1463. Keep the last readable settings when a save races another writer

The app can open while a profile is locked or only partly written. A later save of defaults could destroy the page layouts or preferences that were there when the app started.

## Decision

Keep the last complete version read or saved for each document. Check the file again under the writer's lock. When another writer has changed it, preserve the exact bytes beside it before replacing it. A readable copy has a name ending in `.previous-HASH.json` and a damaged one in `.damaged-HASH.json`. Only reuse an existing copy when its contents match. Leave a file in an unsupported version in place.

A temporary refusal keeps the edit pending. Retry it when the file becomes available. Keep the recordings and Paradox user folder choices in `folders.json`, which the desktop and recorder share. A partial save remembers which files reached disk so that undoing an edit can save the earlier value again.

Use `--data DIR` to put development settings, pages and caches in a separate folder.

[Save and recovery](../../pkg/settings/files/files.blood) | [Shared folders](../../pkg/settings/files/shared.blood) | [Retry](../../pkg/settings/app/route.blood)
