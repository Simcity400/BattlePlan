# Comparing `draw.card` with the Rust renderer

The Rust renderer writes down what it is told and what it drew, a tape. Our side plays the tape: it builds each sheet through `Out`, draws through `draw.card`, reads the picture back and compares every pixel. No input comes from Blood.

`rust/tape.patch` puts the tape into `scene-render` and into the frame of `app-kit`; while a tape is written (`BATTLEPLAN_REFERENCE_CARD` names it), what egui, the map and the game's windows draw is left out. `rust/` is a program that drives the same renderer through made-up sessions. Neither is a member of the Cargo workspace of the port, because both go away with the Rust app.

From a fresh checkout, in its root, with OUTSIDE a folder of your own outside it:

    git worktree add --detach ../blood-D2-reference blood/D2-reference      the reference app with both already in it, or:
    git worktree add --detach ../blood-D2-reference 71e97dd60d              its commit, a commit of the branch blood-reference
    git -C ../blood-D2-reference apply blood/apps/parity/D2/rust/tape.patch  (copy the patch there first)
    cp -r blood/apps/parity/D2/rust ../blood-D2-reference/crates/card-reference
    cd ../blood-D2-reference
    python tools/boat.py build --release -p card-reference --bin card-reference --out OUTSIDE/rust
    python tools/boat.py build --release -p app-shell --bin battleplan --out OUTSIDE/app
    cd -
    python tools/blood.py build parity_d2.main -o OUTSIDE/blood/parity_d2.exe      and pkg/wgpu/lib/wgpu_native.dll beside it
    python tools/blood.py ticket card -- PYTHON blood/apps/parity/D2/compare.py --program OUTSIDE/blood/parity_d2.exe --reference OUTSIDE/rust/card-reference.exe --app OUTSIDE/app/battleplan.exe --recording RECORDING --game GAME --user USER --out OUTSIDE/new --tapes OUTSIDE/tapes

RECORDING, GAME and USER are copies: `long8` and the stack `campaign` of the reference folder. The tickets want whole paths, PYTHON's too. Without `--app` only the made-up sessions run. Tapes in `--tapes` are kept and played again next time, until the Rust side changes.

## What the tapes hold

| Tape | What it does |
|---|---|
| `card-reference FIRST COUNT FRAMES`, sessions below 1000 | up to nine sheets and more on five layers, every kind of mark, glass of both kinds with four blurs, letters of six alphabets, clips, rides, waves, nudges, fades, moves, raises, pictures that come, go, grow the pages or have no pixels, ramps, five patterns, ground images, other sizes, solid glass |
| sessions from 1000 on | the same with one change at a time, so that little is drawn again |
| sessions from 2000 on | large letters fill all pages, so that the others are drawn as outlines until the large ones go; widgets start anew under their numbers; five blurs above one line; half of the sessions drawn as an export is |
| each sixth of the other sessions | drawn as an export is, whole; the others as the window is, with a box of somebody else's in the middle |
| the app | its eleven built-in pages, shown, scrolled, hovered and stepped by a day; one played for a second; two widgets expanded with their menu open; a jump over two years |
| `card-reference vectors` | 20,000 lists of glass boxes with the regions that are copied for them, 20,000 blurs with their weights |

- `parity_d2 --alone SEEDS` needs a card and no Rust: random pictures of sheets, lines and somebody else's fields, each against one drawn from nothing; sheets and pictures that are refused, in Rust's words; marks that come back; another sheet under a known number; letters that wait for room; sixty grounds that a second window shows, blurred for it where the first window has no glass; five blurs above one line; a frame in two sends; frames that take no memory; two windows over one store; a card that is gone.
- `parity_d2 --lived SEEDS` needs a card and no Rust either: one store and two windows live through 220 turns of random changes, and after each turn the same sheets are told to a store that was opened just then. It finds what the old store keeps too long, which `--check` cannot see because it draws from that same store.
- `--check` draws every picture a second time from nothing and compares it with the kept one. That needs no Rust.
- `--agree` reads back what the card holds of every sheet, each 23rd picture.
- Where the page of a picture has no glass of its own and the ground was never blurred, the Rust renderer shows black in the glass of its other layers. Ours blurs the ground then. The lead has agreed to that (24 December, 17:48). Such pictures are still counted apart and fail, because the rest of the picture would go unseen; there were none on these tapes. A picture without one to compare, and a tape without pictures, fail as well.
- The sessions with full pages have no sliding text. It is read between two texels, and which colour step that rounds to depends on where on its page a mask lies: 640 lines drawn twice, with their masks in two places, differed in 1,726 pixels by one step. While no page is full both programs put every mask in the same place. The lead has agreed to that step as well.
- A picture is compared on one card and driver: the tape has to be written on the computer that plays it.
