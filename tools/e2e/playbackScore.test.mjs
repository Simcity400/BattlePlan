import assert from 'node:assert/strict';
import test from 'node:test';
import { playbackPasses, scoreBoundaries, scoreTiming } from './playbackScore.mjs';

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

test('score uses native presents and renderer CPU within the uninterrupted requested playing interval', () => {
  const records = [{ t: 'tick', at: 100, hour: 0, playing: true, speed: 24 },
    { t: 'tick', at: 1100, hour: 24, playing: true, speed: 24 }];
  const events = [{ name: 'score-clock', ts: 0, pid: 1, tid: 2 },
    { name: 'RunTask', ph: 'X', pid: 1, tid: 2, ts: 90_000, dur: 20_000, tts: 40_000, tdur: 10_000 },
    { name: 'RunTask', ph: 'X', pid: 1, tid: 2, ts: 1_100_000, dur: 1000, tts: 50_000, tdur: 500 },
    { name: 'RunTask', ph: 'X', pid: 1, tid: 3, ts: 200_000, dur: 10_000, tdur: 10_000 },
    ...Array.from({ length: 61 }, (_, i) => ({ name: 'Display::FrameDisplayed', ts: 100_000 + Math.round(1e6 / 60 * i) }))];
  const window = { anchor: 0, end: 1100, seconds: 1, speed: 24, playingAtEnd: true };
  const result = scoreTiming(events, records, window);
  assert.equal(result.from, 100);
  assert.equal(result.to, 1100);
  assert.equal(result.presentation.p95, 16.667);
  assert.equal(result.presentation.count, 61);
  assert.equal(result.rendererCpuMsPerSecond, 5);
  assert.deepEqual(result.reasons, []);
  assert.ok(scoreTiming(events, [records[0], { ...records[1], at: 400, playing: false }, records[1]], window).reasons.length);
  assert.ok(scoreTiming(events, records, { ...window, end: 1000 }).reasons.length);
  assert.match(scoreTiming(events.slice(0, 6), records, window).reasons.join(), /native presentations did not cover/);
  assert.equal(scoreTiming([...events, { ...events[1], ts: 500_000, tts: 50_000, tdur: undefined }], records, window).rendererCpuMsPerSecond, 5);
  assert.equal(scoreTiming(events.filter(event => event !== events[2]), records, window).rendererCpuMsPerSecond, null);
  assert.match(scoreTiming(events, [...records, { t: 'lost', from: 500, to: 600, count: 1, source: 'map:1' }], window).reasons.join(), /lost 1 score records \(map:1\)/);
  const freeze = events.filter(e => e.name !== 'Display::FrameDisplayed' || e.ts <= 266_667 || e.ts >= 933_333);
  const frozen = scoreTiming(freeze, records, window);
  assert.equal(frozen.presentation.p95, 16.667);
  assert.match(frozen.reasons.join(), /below 60 fps/);
  const fastBursts = Array.from({ length: 121 }, (_, i) => ({ name: 'Display::FrameDisplayed', ts: 100_000 + Math.round(1e6 / 120 * i) }))
    .filter(e => e.ts <= 400_000 || e.ts >= 800_000);
  const gap = scoreTiming([...events.slice(0, 4), ...fastBursts], records, window);
  assert.equal(gap.presentation.count, 74);
  assert.equal(gap.presentation.p95, 8.334);
  assert.match(gap.reasons.join(), /native presentations did not cover/);

  const tail = Array.from({ length: 24 }, (_, i) => ({ name: 'Display::FrameDisplayed', ts: 1_100_000 + Math.round(1e6 / 60 * (i + 1)) }));
  const extended = scoreTiming([...events, ...tail, { ...events[2], ts: 1_500_000, tts: 54_000 }],
    [...records, { ...records[1], at: 1500, hour: 34 }, { ...records[1], at: 1510, hour: 190, playing: false }],
    { ...window, end: 1500 });
  assert.deepEqual([extended.from, extended.to, extended.seconds, extended.presentation.count], [100, 1500, 1.4, 85]);
  assert.deepEqual(extended.reasons, []);
  const stalled = scoreTiming([...events, ...tail, { ...events[2], ts: 1_500_000, tts: 54_000 }], records, { ...window, end: 1500 });
  assert.deepEqual(stalled.reasons, ['the playback clock did not reach the trailing score boundary']);
  const delayed = [records[0], { ...records[1], at: 1499, composedAt: 1100 }];
  assert.deepEqual(scoreTiming([...events, ...tail, { ...events[2], ts: 1_500_000, tts: 54_000 }], delayed, { ...window, end: 1500 }).reasons,
    stalled.reasons);
});
