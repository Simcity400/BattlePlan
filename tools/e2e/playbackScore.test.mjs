import assert from 'node:assert/strict';
import test from 'node:test';
import { playbackPasses, scoreBoundaries, scoreTiming } from './playbackScore.mjs';

test('split pairing rejects stale, duplicate, same-session and mismatched runs and requires every planned speed', () => {
  const binding = { page: 'Heaviest', startHour: 100, placements: [['w', '1', 'table']], placementIds: [['w', 'table', 0]], fixture: 'sha256:example', branch: '0', viewport: [3840, 2160, 1], scroll: 0, speed: 24, motion: 'full' };
  const score = { runId: 'run-b', playbackGroup: 'quick', area: 'playback', playbackPass: 'score', session: 'score', page: 'Heaviest', speed: 24, scroll: 0, binding };
  const verdict = { ...score, area: 'playback-verdict', playbackPass: 'verdict', session: 'verdict' };
  const run = { runId: 'run-b', fixture: { sha256: 'sha256:example' }, playbackPlan: [{ group: 'quick', page: 'Heaviest', speeds: [24, 1440], fixedScroll: 0 }] };
  const failures = (rows, config = run) => playbackPasses(rows, config).missing.map(row => row.reason);
  assert.match(failures([score, verdict]).join(), /missing playback score and verdict passes/);
  const slow = { ...run, playbackPlan: [{ ...run.playbackPlan[0], speeds: [24] }] };
  assert.deepEqual(failures([score, verdict], slow), []);
  assert.deepEqual(failures([score, { ...verdict, binding: { ...binding, placements: [['w', '84', 'table']] } }], slow), []);
  assert.match(failures([score, { ...verdict, session: 'score' }], slow).join(), /distinct sessions/);
  assert.match(failures([score, score, verdict], slow).join(), /duplicate playback score/);
  assert.match(failures([score, { ...verdict, runId: 'run-a' }], slow).join(), /missing playback verdict pass/);
  for (const binding of [{ ...verdict.binding, startHour: 101 }, { ...verdict.binding, page: 'Overview' }])
    assert.match(failures([score, { ...verdict, binding }], slow).join(), /different (startHour|page)/);
});

const widget = { id: 'w', title: 'Fuel', visible: true, outcome: 'content', placements: [{ id: '1', surface: 'table', visible: true }] };
const snapshot = (widgets = [widget], placeholders = []) => ({ widgets, placeholders });

test('a widget still loading at the score boundary fails the score', () => {
  const loading = { ...widget, outcome: 'loading' };
  assert.deepEqual(scoreBoundaries(snapshot(), snapshot([loading]), ['w']), ['after playback: Fuel: still loading']);
});

test('a visible placeholder at either score boundary fails the score', () => {
  assert.deepEqual(scoreBoundaries(snapshot([widget], ['spinner']), snapshot(), ['w']),
    ['before playback: visible loading placeholder (spinner)']);
});

test('a hidden required placement at a score boundary fails the score', () => {
  const hidden = { ...widget, placements: [{ id: '1', surface: 'table', visible: false }] };
  assert.deepEqual(scoreBoundaries(snapshot([hidden]), snapshot([hidden]), ['w']),
    ['before playback: Fuel has no visible table placement', 'after playback: Fuel has no visible table placement']);
  assert.deepEqual(scoreBoundaries(snapshot(), snapshot([]), ['w']), ['after playback: Fuel is missing or hidden']);
  const remounted = { ...widget, placements: [{ id: '2', surface: 'table', visible: true }] };
  assert.deepEqual(scoreBoundaries(snapshot(), snapshot([remounted]), ['w']), []);
  const pair = { ...widget, placements: [...widget.placements, ...remounted.placements,
    { id: '2', surface: 'table', visible: false }, { id: '2', surface: 'page', visible: true }] };
  assert.deepEqual(scoreBoundaries(snapshot([pair]), snapshot(), ['w']), ['after playback: Fuel has 1 of 2 visible table placements']);
  const remountedPair = { ...pair, placements: pair.placements.map(p => ({ ...p, id: 'new-' + p.id })) };
  assert.deepEqual(scoreBoundaries(snapshot([pair]), snapshot([remountedPair]), ['w']), []);
  const unlabelled = { ...widget, id: 'without-placement', title: 'Other widget', placements: [] };
  const missing = snapshot([widget, unlabelled]);
  assert.match(scoreBoundaries(missing, missing, ['w', unlabelled.id], { requirePlacements: true }).join(), /Other widget has no visible placement/);
});

test('split playback selects only the score for timing and requires the matching disturbed verdict', () => {
  const score = { area: 'playback', playbackPass: 'score', session: 'quick-playback-score', playbackGroup: 'quick', page: 'Heaviest', speed: 1440, scroll: 0 };
  const verdict = { ...score, area: 'playback-verdict', playbackPass: 'verdict', session: 'quick-playback-verdict', pass: false };
  const combined = { area: 'playback', page: 'Overview', playbackPass: 'combined' };
  assert.deepEqual(playbackPasses([verdict, score]), { scores: [score], disturbed: [verdict], missing: [] });
  assert.equal(playbackPasses([score]).missing.length, 1);
  assert.equal(playbackPasses([verdict]).missing.length, 1);
  assert.deepEqual(playbackPasses([combined]), { scores: [], disturbed: [combined], missing: [] });
});

const observation = (at, hour, extra = {}) => ({ t: 'tick', at, hour, playing: true, seek: 1, speed: 24, ...extra });
const ticks = [observation(100, 0), observation(350, 6), observation(600, 12), observation(850, 18), observation(1100, 24)];
const window = { anchor: 0, end: 1100, seconds: 1, speed: 24, lastHour: 100, playingAtEnd: true };
const events = [{ name: 'score-clock', ts: 0, pid: 1, tid: 2 }, { name: 'score-draw-0', ts: 0, pid: 1, tid: 3 },
  { name: 'Display::FrameDisplayed', ts: 90_000 },
  ...Array.from({ length: 61 }, (_, i) => ({ name: 'Display::FrameDisplayed', ts: 100_000 + Math.round(1e6 / 60 * i) }))];
const opts = { traceLost: false, lanes: 1, throttle: 4, placements: [['w', '1', 'table'], ['w2', '2', 'bars']],
  samples: [{ at: 100, capacity: 100, idle: 50, job: 10, threads: { '1:2': 5000, '1:3': 0 } },
    { at: 1100, capacity: 200, idle: 90, job: 50, threads: { '1:2': 245000, '1:3': 960000 } }] };
const change = (at, placement, version) => ({ t: 'content-change', at, placement, version });
const content = [change(1, 1, 'initial'), change(1, 2, 'initial'), change(201, 1, 'superseded'), change(202, 1, 'new')];

test('scores the version reaching the display and normalizes measured Windows threads by work', () => {
  const result = scoreTiming(events, [...ticks, ...content], window, opts);
  assert.deepEqual(result.reasons, []);
  assert.equal(result.gameHours, 24);
  assert.deepEqual(result.content.map(p => p.changes), [1, 0]);
  assert.deepEqual(result.association, { matched: 2, records: 2 });
  assert.deepEqual(result.work.map(t => [t.msPerGameHour, t.msPerPicture]), [[1, 24], [4, 96]]);
  assert.equal(result.outsideCpu, 20);
  const gaps = scoreTiming(events.filter(e => e.ts < 400_000 || e.ts >= 800_000), [...ticks, ...content], window, opts);
  assert.equal(gaps.presentation.covers, false);
  assert.deepEqual(gaps.reasons, []);
});

test('rejects mid-window stalls, early pauses, branch end and trace loss', () => {
  const examine = (records, overrides = {}, options = opts) => scoreTiming(events, [...records, ...content], { ...window, ...overrides }, options).reasons.join();
  assert.match(examine([ticks[0], ticks[1], { ...ticks[2], hour: 6 }, ticks[3], ticks[4]]), /stalled/);
  const frozen = [ticks[0], ticks[1], { ...ticks[2], composedAt: ticks[1].at, hour: ticks[1].hour }, ticks[3], ticks[4]];
  assert.match(examine(frozen), /stalled/);
  assert.match(examine([ticks[0], ticks[4]]), /stalled/);
  assert.match(examine(ticks.slice(0, -1), { playingAtEnd: false }), /uninterrupted/);
  assert.match(examine([...ticks, observation(530, 10, { playing: false })]), /uninterrupted/);
  assert.match(examine(ticks, { lastHour: 24 }), /end of the branch/);
  assert.match(examine(ticks, {}, { ...opts, traceLost: true }), /trace lost/);
  assert.match(examine([...ticks, { t: 'lost', from: 500, to: 600, count: 1, source: 'map:1' }]), /lost 1 playback records/);
});

test('a commit between the last baseline frame and the first scored frame counts, and a clear stays missing until restoration', () => {
  const result = scoreTiming(events, [...ticks, change(1, 1, 'a'), change(1, 2, 'held'), change(99, 1, 'b'),
    change(200, 1, null), change(250, 1, 'b')], window, opts);
  assert.equal(result.pictures, 2);
  assert.equal(result.content[0].missingFrames, 3);
  assert.equal(result.content[1].missingFrames, 0);
});
