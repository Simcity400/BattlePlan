import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { WidgetView } from './page.ts';
import { MAX_PENDING_FRAMES, MAX_UNADOPTED_ENTRIES, ShownVersions, type VersionRecord } from './shownVersions.ts';

const picture = (id: number, dim = false): WidgetView => ({ mode: 'picture', id, target: 0, dim, tooltip: null });
const notice = (mode: WidgetView['mode'], reason?: string): WidgetView => ({ mode, ...reason ? { reason } : {}, target: 0, dim: false, tooltip: null });

function harness() {
  const records: VersionRecord[] = [];
  const versions = new ShownVersions(7, record => records.push(record));
  const views = new Map<number, WidgetView>();
  const pinned = new Map<number, string>();
  const placements = [{ id: 1, widget: 'fuel' }];
  const capture = (at: number) => versions.capture(at, placements.filter(({ id }) => views.has(id)), id => views.get(id) ?? null, id => pinned.get(id));
  const shown = () => records.map(({ at, route, version }) => [at, route, version]);
  return { records, versions, views, pinned, capture, shown };
}

test('S20: a frame captured before its entry version arrives is named by that frame once it does, and a placement still showing it records nothing new', () => {
  const h = harness();
  h.views.set(1, picture(5));
  h.capture(16);
  h.views.set(1, picture(6));
  h.capture(32);
  assert.deepEqual(h.records, [], 'nothing is named before its version is known');
  h.versions.take({ entries: [[1, 5, 'A'], [1, 6, 'B']], direct: [] }, () => true);
  assert.deepEqual(h.shown(), [[16, 'page', 'A'], [32, 'page', 'B']]);
  h.capture(48);
  assert.equal(h.records.length, 2);
  assert.deepEqual(h.records[0], { at: 16, widget: 'fuel', placement: 1, generation: 7, route: 'page', version: 'A' });
});

test('S23: a visible page notice outranks a direct picture the worker drew before the lane failed, and a gone placement records null', () => {
  const h = harness();
  h.versions.take({ entries: [], direct: [[1, 'D']] }, () => true);
  h.views.set(1, picture(5, true));
  h.capture(16);
  h.views.set(1, notice('failed', 'lane failed'));
  h.capture(32);
  h.views.delete(1);
  h.capture(48);
  assert.deepEqual(h.shown(), [[16, 'worker', 'D|dim'], [32, 'page', 'failed:lane failed'], [48, undefined, null]]);
  assert.deepEqual([h.records[2]!.widget, h.records[2]!.generation], ['fuel', 7]);
  h.pinned.set(1, 'loading');
  h.views.set(1, notice('reading'));
  h.capture(64);
  assert.deepEqual(h.shown().at(-1), [64, 'pinned', 'loading']);
});

test('entry versions are retired on every route and late reports for unmounted placements are not kept', () => {
  const h = harness();
  h.versions.take({ entries: [], direct: [[1, 'D']] }, () => true);
  for (let entry = 1; entry <= 1000; entry++) {
    h.versions.take({ entries: [[1, entry, `v${entry}`]], direct: [] }, () => true);
    h.views.set(1, picture(entry));
    h.capture(entry);
  }
  const held = (h.versions as unknown as { entries: Map<number, Map<number, string>> }).entries;
  assert.deepEqual([...held.get(1)!.keys()], [1000]);
  h.versions.take({ entries: [[2, 1, 'late']], direct: [[2, 'late']] }, id => id === 1);
  assert.equal(held.has(2), false);
});

test('a frame whose version never arrives is recorded as lost, never as a guess', () => {
  const h = harness();
  for (let at = 0; at <= MAX_PENDING_FRAMES; at++) {
    h.views.set(1, picture(at + 1));
    h.capture(at);
  }
  assert.deepEqual(h.records.map(({ at, version, lost }) => [at, version, lost]), [[0, null, true]]);
});

test('a new recording gets its own baseline for a frame still waiting on its version, and finishing records what never arrived as lost', () => {
  const h = harness();
  h.views.set(1, picture(5));
  h.capture(16);
  h.versions.restart();
  h.capture(32);
  h.versions.take({ entries: [[1, 5, 'A']], direct: [] }, () => true);
  assert.deepEqual(h.shown(), [[16, 'page', 'A'], [32, 'page', 'A']]);
  h.views.set(1, picture(6));
  h.capture(48);
  h.versions.finish();
  assert.deepEqual(h.records.map(({ at, version, lost }) => [at, version, lost]).at(-1), [48, null, true]);
});

test('offers the page never adopts are retired while the installed entry keeps its version', () => {
  const h = harness();
  h.versions.take({ entries: [[1, 1, 'A']], direct: [] }, () => true);
  h.views.set(1, picture(1));
  h.capture(16);
  for (let entry = 2; entry <= 10_000; entry++) h.versions.take({ entries: [[1, entry, `v${entry}`]], direct: [] }, () => true);
  const held = (h.versions as unknown as { entries: Map<number, Map<number, string>> }).entries.get(1)!;
  assert.ok(held.size <= MAX_UNADOPTED_ENTRIES && held.get(1) === 'A', String(held.size));
  h.capture(32);
  assert.deepEqual(h.shown(), [[16, 'page', 'A']]);
});
