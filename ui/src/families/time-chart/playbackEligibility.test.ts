import assert from 'node:assert/strict';
import test from 'node:test';
import { TIME_CHART_VIEWS } from '../../widgets/manifest/time-chart.ts';
import { normalizeView } from '../manifest.ts';

test('time-chart playback eligibility names only the completed line forms', async () => {
  const entries = (await Promise.all(TIME_CHART_VIEWS.map(entry => entry.loadSpec())))
    .filter(entry => entry.projection.playback);
  assert.deepEqual(entries.map(entry => `${entry.kind}/${normalizeView(entry.view)}`).sort(), [
    'air-force-size/lines', 'army-size/lines', 'experience/default', 'factories/lines',
    'game-score/lines', 'navy-size/lines', 'nuclear-arsenal/lines', 'occupation-trend/lines', 'territory/lines',
  ]);
  for (const { kind, projection } of entries) {
    if (kind === 'experience') {
      assert.equal(projection.playback!({ tag: 'GER' }), true);
      continue;
    }
    for (const top of [null, 3, 'all']) {
      const options = kind === 'territory' ? { mode: 'countries', countries: { top } } : { top };
      assert.equal(projection.playback!(options), top === null, kind);
    }
    if (kind === 'territory') assert.equal(projection.playback!({ mode: 'factions' }), false);
  }
});
