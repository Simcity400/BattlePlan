# 1454. Recordings are tightened after play

## Context

A recording is compressed while the game runs, so its compression has to be cheap. Two costs of that were never recovered:

- The background compaction recompressed settled sections at zstd level 19 when it saw spare time, but only those up to 256 KiB, and only until the recorder's next commit. On the 65,107-hour Spain campaign the larger sections hold 159.5 MB of 264 MB, and none of them was ever recompressed.
- Every branch opens with a full snapshot of nearly the state its parent had. The Spain campaign has eight, and stores the same names, characters and keys once for each.

A 10x smaller file was the goal. It is out of reach without recording less: the format already spends 3.6 bits per recorded change, xz over the raw sections saves 20%, and a context-mixing model that predicts every value from the rest of the recording reaches 1.9x while needing minutes to unpack.

## Decision

**The live recording does no level 19 work.** The background compaction keeps its cheap levels, and the game keeps the processor time.

**A finished recording is rewritten once, after the game closes** (`replay::campaign::tighten`). The recorder app starts one pass when no game has run for a minute, on one thread below normal priority. The writer's parallel compression is off, since its workers run at normal priority. The pass asks whether to go on before every 128 KiB block and while it waits for a lock, and gives up when a game starts or the app quits. A pass covers every saved recording, newest first, so recordings made earlier shrink too.

**The recording a session has just written gets its analytics first.** Before it packs anything, the recorder starts `battleplan.exe work-ahead` for the recordings saved since the game was opened, newest first and one after another. Somebody who saves several large campaigns in one session waits longer for them to be packed. It does what opening the campaign would do, `recorder_forms::recorded::refresh`, into the same form cache, so opening it a few minutes later finds them ready. Packing keeps the recording's identity and so the cache's.

- **Out of the way.** One dataset at a time at idle priority, in Windows' efficiency mode, and the threads that work out datasets in background mode for the disk. Opening four or more finished files happens on Rayon's one thread, which is not. Background mode for the whole process is not used: Windows then keeps only 31 MB of it in memory (tried on Windows 11, build 26300), and every page is fetched again and again.
- **It ends at once** when a game starts, the PC goes on battery, somebody opens that campaign, or the recorder ends, also by a crash: a job object holds it and ends with the recorder. Only a crash in the moment between starting it and putting it into that object would leave it running to its end, at idle priority. A part it was writing keeps its temporary name, is never read, and is deleted at the start of the next opening, which has that part to make. It holds the lock that such an opening waits for, so the thread that looks for a waiting opening runs before everything else; it sleeps between two looks. Finished parts stay, and what was half-written is never read.
- **It does nothing** for an app of another version, for one that has never opened a campaign on this PC, or for older recordings. An app from before this word existed would take it for a file name; setup always replaces the recorder and the app together. Older recordings are left alone: those are worked out when they are opened, so an update never costs a night of work.
- The recorder does not contain the datasets, which is why another program does it.

**A section may build on the one that held the same thing when an earlier branch opened** (`Codec::ZstdOn`, format 8). Its stored bytes name the base section, then hold a zstd frame that uses the base as its prefix. A base always stands alone, lies earlier in the file and is at most 4 MiB, so reading such a section costs one more read. It is only used where it saves a quarter. A base must never move, so only tightening writes these sections, and whatever copies or moves one writes it out whole.

**The original is replaced only when the new file is proved the same.** Each section is decompressed and compared before it is kept. The finished file is then opened and compared with the original: every run's directory, year pages and sections, the facts, the session records and the state a later session continues from. The working file is locked by the pass that writes it, and a later pass takes over one that was left behind. The swap is a rename under the recorder's writer lock and the analytics refresh lock, after checking that the path still names the file that was read. Any failure leaves the original.

**A tightened recording keeps its identity.** It records the revision it was made from. The analytics cache, an open campaign's reader and the desktop app's search for the file it has open all compare that, so a campaign that is being watched stays open and nothing is derived again. The mark names the revision it was written in: recording more into the file makes it an ordinary recording, to be tightened again. It is also marked settled, so a later session does not lay it out again during play.

## Consequences

- Formats 6 and 7 still open. An older BattlePlan refuses a tightened recording by name as a newer format.
- Tightening needs free space for a second copy of the recording while it runs.
