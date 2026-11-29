import assert from 'node:assert/strict';
import test from 'node:test';
import { capturePlaybackWindow, playbackPasses, playingWindow, scoreBoundaries, scoreTiming, windowBinding } from './playbackScore.mjs';

test('split pairing rejects stale, duplicate, same-session and mismatched runs and requires every planned speed', () => {
  const binding = { page: 'Heaviest', startHour: 100, placementIds: [['w', 'table']], fixture: 'sha256:example', branch: [0, 0, 2000], viewport: [3840, 2160, 1], scroll: 0, speed: 24, motion: 'full' };
  const score = { runId: 'run-b', playbackGroup: 'quick', area: 'playback', playbackPass: 'score', session: 'score', page: 'Heaviest', speed: 24, scroll: 0, binding };
  const verdict = { ...score, area: 'playback-verdict', playbackPass: 'verdict', session: 'verdict' };
  const sessions = ['score', 'verdict'].map(name => ({ name, playbackPass: name, playbackGroup: 'quick', appExit: 0, sweepExit: 0 }));
  const run = { runId: 'run-b', sessions, fixture: { sha256: 'sha256:example' }, playbackPlan: [{ group: 'quick', page: 'Heaviest', speeds: [24, 1440], fixedScroll: 0 }] };
  const failures = (rows, config = run) => playbackPasses(rows, config).missing.map(row => row.reason);
  assert.match(failures([score, verdict]).join(), /missing playback score and verdict passes/);
  const slow = { ...run, playbackPlan: [{ ...run.playbackPlan[0], speeds: [24] }] };
  assert.deepEqual(failures([score, verdict], slow), []);
  assert.deepEqual(failures([score, verdict], { ...slow, playbackPlan: undefined }), []);
  assert.match(failures([score, { ...verdict, session: 'score' }], slow).join(), /distinct sessions/);
  assert.match(failures([score, score, verdict], slow).join(), /duplicate playback score/);
  assert.match(failures([score, { ...verdict, runId: 'run-a' }], slow).join(), /missing playback verdict pass/);
  for (const binding of [{ ...verdict.binding, startHour: 101 }, { ...verdict.binding, page: 'Overview' }])
    assert.match(failures([score, { ...verdict, binding }], slow).join(), /different (startHour|page)/);
});

const widget = { id: 'w', title: 'Fuel', visible: true, outcome: 'content', placements: [{ id: '1', surface: 'table', visible: true }] };
const snapshot = (widgets = [widget], placeholders = []) => ({ widgets, placeholders });

test('visible refusal, empty and not-recorded notices satisfy a boundary and only a changed notice counts', () => {
  const notice = text => ({ ...widget, outcome: 'refusal', notice: text,
    placements: [{ id: '1', surface: 'table', identity: 'primary', visible: false }] });
  const before = snapshot([notice('Not supported')]);
  for (const outcome of ['refusal', 'content', 'not-recorded']) {
    assert.deepEqual(scoreBoundaries(before, snapshot([{ ...notice('Still missing'), outcome }]), ['w'], { requirePlacements: true }), []);
  }
  const run = after => scoreTiming(events, ticks, window, { ...opts, before, after });
  assert.equal(run(before).noticeChanges, 0);
  assert.equal(run(snapshot([notice('Missing from this recording')])).noticeChanges, 1);
  assert.match(scoreBoundaries(before, snapshot([{ ...notice(null), outcome: 'error', detail: 'blank widget body' }]), ['w']).join(), /blank widget body/);
});

test('placement binding uses stable identities and resolves adoptions by generation and ID', () => {
  const make = (left, right) => ({ surface: { branch: [0, 10, 200] }, ...snapshot([{ ...widget, placements: [
    { id: left, surface: 'table', identity: 'left', visible: true },
    { id: right, surface: 'table', identity: 'right', visible: true },
  ] }]) });
  const before = make('1', '2');
  const other = make('7', '8');
  other.widgets[0].placements.reverse();
  assert.deepEqual(windowBinding(before, 'fixture', 1).placementIds, windowBinding(other, 'fixture', 1).placementIds);
  other.widgets[0].placements[0].identity = 'replacement';
  assert.notDeepEqual(windowBinding(before, 'fixture', 1).placementIds, windowBinding(other, 'fixture', 1).placementIds);
  const result = scoreTiming(events, [...ticks, picture(80, 1, 'old', 1, 'unrelated'),
    picture(80, 1, 'a', 2), picture(250, 1, 'b', 2), picture(300, 1, 'b', 2), picture(250, 2, 'a', 2),
    picture(260, 2, 'b', 2), { t: 'barPlayback', at: 300, lane: 0, repainted: 5 }], window, { ...opts, before, after: before });
  assert.deepEqual(result.content.map(row => [row.identity, row.generation, row.changes]), [['left', 2, 1], ['right', 2, 1]]);
  assert.deepEqual([result.visibleChanges, result.versions.map(row => row.recorded)], [null, [false, false]]);
});

test('rejects the wrong total pace even when every composed-clock step matches the speed', () => {
  const slow = ticks.map((tick, i) => ({ ...tick, hour: 5 * i, composedAt: 100 + 1000 * 5 * i / 24 }));
  const { reasons } = playingWindow(slow, window);
  assert.deepEqual(reasons.length, 1);
  assert.match(reasons[0], /total playback pace/);
});

test('combined playback uses the original inventory and skips the split snapshot', async () => {
  const inventory = [widget];
  const calls = [];
  const result = await capturePlaybackWindow('combined', {
    app: { evaluate: async expr => { calls.push(expr); return inventory; } },
    snapshot: 'split snapshot', inventory: 'original inventory',
    play: async () => calls.push('play'), wait: async () => inventory, pause: async () => calls.push('pause'),
  });
  assert.deepEqual(result.initial, inventory);
  assert.deepEqual(result.after.widgets, inventory);
  assert.deepEqual(calls, ['play', 'original inventory', '__e2e.endWidgetOutcomes?.() ?? {}', 'pause']);
});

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
  const pair = { ...widget, placements: [...widget.placements, { ...remounted.placements[0], identity: 'secondary' },
    { id: '2', surface: 'table', visible: false }, { id: '2', surface: 'page', visible: true }] };
  assert.deepEqual(scoreBoundaries(snapshot([pair]), snapshot(), ['w']), ['after playback: Fuel has no visible secondary placement']);
  const remountedPair = { ...pair, placements: pair.placements.map(p => ({ ...p, id: 'new-' + p.id })) };
  assert.deepEqual(scoreBoundaries(snapshot([pair]), snapshot([remountedPair]), ['w']), []);
  const unlabelled = { ...widget, id: 'without-placement', title: 'Other widget', placements: [] };
  const missing = snapshot([widget, unlabelled]);
  assert.match(scoreBoundaries(missing, missing, ['w', unlabelled.id], { requirePlacements: true }).join(), /Other widget has no visible placement/);
});

test('split rows without a run plan still need a distinct verdict and split provenance', () => {
  const score = { area: 'playback', playbackPass: 'score', session: 'quick-playback-score', playbackGroup: 'quick', page: 'Heaviest', speed: 1440, scroll: 0 };
  const verdict = { ...score, area: 'playback-verdict', playbackPass: 'verdict', session: 'quick-playback-verdict', pass: false };
  const combined = { area: 'playback', page: 'Overview', playbackPass: 'combined' };
  const noPlan = playbackPasses([verdict, score]);
  assert.deepEqual(noPlan.scores, [score]);
  assert.deepEqual(noPlan.disturbed, [verdict]);
  assert.ok(noPlan.missing.some(issue => issue.unverified));
  assert.match(playbackPasses([score]).missing[0].reason, /missing playback verdict/);
  assert.match(playbackPasses([verdict]).missing[0].reason, /missing playback score/);
  assert.deepEqual(playbackPasses([combined]), { scores: [], disturbed: [combined], missing: [] });
});

const observation = (at, hour, extra = {}) => ({ t: 'tick', at, hour, playing: true, seek: 1, speed: 24, ...extra });
const ticks = [observation(100, 0), observation(350, 6), observation(600, 12), observation(850, 18), observation(1100, 24)];
const window = { anchor: 0, end: 1100, seconds: 1, speed: 24, lastHour: 100, playingAtEnd: true };
const events = [{ name: 'score-clock', ts: 0, pid: 1, tid: 2 }, { name: 'score-draw-0', ts: 0, pid: 1, tid: 3 },
  { name: 'Display::FrameDisplayed', ts: 90_000 },
  ...Array.from({ length: 61 }, (_, i) => ({ name: 'Display::FrameDisplayed', ts: 100_000 + Math.round(1e6 / 60 * i) }))];
const visible = snapshot([widget, { ...widget, id: 'w2', placements: [{ id: '2', surface: 'table', visible: true }] }]);
const opts = { traceLost: false, lanes: 1, throttle: 4, before: visible, after: visible,
  samples: [{ at: 100, capacity: 100, idle: 50, job: 10, threads: { '1:2': 5000, '1:3': 0 } },
    { at: 1100, capacity: 200, idle: 90, job: 50, threads: { '1:2': 245000, '1:3': 960000 } }] };
const picture = (at, placement, face, generation, widget = 'w') => ({ t: 'picture', at, shownAt: at,
  placement, generation, widget, surface: 'table', renderer: 'page', mode: 'picture', face });
const content = [picture(1, 1, 'initial', 1), picture(1, 2, 'held', 1, 'w2'),
  picture(201, 1, 'new', 1), picture(202, 1, 'new', 1)];

test('counts sampled page adoptions and normalizes Windows thread CPU by hours and adoptions', () => {
  const result = scoreTiming(events, [...ticks, ...content], window, opts);
  assert.deepEqual(result.reasons, []);
  assert.equal(result.gameHours, 24);
  assert.deepEqual(result.content.map(p => p.changes), [1, 0]);
  assert.equal(result.pageAdoptions, 1);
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

test('a reused placement number across pipeline generations fails instead of joining their samples', () => {
  const result = scoreTiming(events, [...ticks, picture(1, 1, 'a', 1), picture(200, 1, 'b', 2)], window, opts);
  assert.equal(result.pageAdoptions, 0);
  assert.match(result.reasons.join(), /changed pipeline generation/);
});

test('counts visible version changes per placement from the version shown when the window opened, by route', () => {
  const version = (at, placement, value, route = 'page', extra = {}) => ({ t: 'version', at, widget: placement === 1 ? 'w' : 'w2', placement, generation: 1, route, version: value, ...extra });
  const records = [...ticks, ...content, version(50, 1, 'A'), version(200, 1, 'B', 'worker'), version(300, 1, 'B', 'worker'),
    version(400, 1, 'A'), version(1200, 1, 'C'), { ...version(10, 2, 'X'), widget: 'w' }];
  const unrecorded = scoreTiming(events, records, window, opts);
  assert.deepEqual(unrecorded.versions.map(({ identity, recorded, changes, routes }) => [identity, recorded, changes, routes]),
    [['table', true, 2, { worker: 1, page: 1 }], ['table', false, null, null]], 'another widget record under the same number is not this placement');
  assert.equal(unrecorded.visibleChanges, null, 'a placement without version records is missing, never zero');
  const late = scoreTiming(events, [...records, version(500, 2, 'Y')], window, opts);
  assert.deepEqual(late.versions.map(row => row.recorded), [true, false], 'a first version inside the window has no baseline');
  const result = scoreTiming(events, [...records, version(10, 2, 'X')], window, opts);
  assert.deepEqual(result.versions.map(row => row.changes), [2, 0]);
  assert.equal(result.visibleChanges, 2);
  const lost = scoreTiming(events, [...records, version(10, 2, 'X'), version(600, 2, null, undefined, { lost: true })], window, opts);
  assert.deepEqual([lost.versions[1].recorded, lost.visibleChanges], [false, null]);
  const restarted = scoreTiming(events, [...records, version(10, 2, 'X'), version(600, 2, 'X', 'page', { generation: 2 })], window, opts);
  assert.match(restarted.reasons.join(), /changed pipeline generation/);
  const sparse = events.filter(event => event.name !== 'Display::FrameDisplayed' || [100_000, 250_000].includes(event.ts));
  const between = scoreTiming(sparse, [...ticks, ...content, version(50, 1, 'A'), version(160, 1, 'B'), version(200, 1, 'A'), version(10, 2, 'X')], window, opts);
  assert.deepEqual(between.versions.map(row => row.changes), [0, 0], 'a version shown only between presentations is not a visible change');
});

test('a notice that turns into content counts as a notice change, and the arriving placement has no baseline', () => {
  const refusal = { ...widget, outcome: 'refusal', notice: 'Not supported', placements: [] };
  const table = { ...widget, placements: [{ id: '9', surface: 'table', identity: 'table', visible: true }] };
  const result = scoreTiming(events, [...ticks, { t: 'version', at: 500, widget: 'w', placement: 9, generation: 1, route: 'page', version: 'T' }],
    window, { ...opts, before: snapshot([refusal]), after: snapshot([table]) });
  assert.equal(result.noticeChanges, 1);
  assert.deepEqual(result.versions.map(({ identity, recorded, arrived }) => [identity, recorded, arrived ?? false]), [['notice', false, false], ['table', false, true]]);
  assert.equal(result.visibleChanges, null);
});
