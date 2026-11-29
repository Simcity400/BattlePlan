import { datedPanel } from '../../dashboard/follow/messages.fixture.ts';
import type { GameScoreRow, KeyedLiveSection, ScoreboardColumn, ScoreboardReply } from '../../generated/dashboard.ts';
import { SCORE_PARTS, type GameScoreReply } from '../../widgets/game-score/gameScoreData.ts';
import { TABLE_BASE } from '../../widgets/scoreboard/definition.ts';
import { scoreboardColumnsSpec } from '../../widgets/scoreboard/scoreboardProjection.ts';
import { tableDefaults } from './settings.ts';

const tags = ['GER', 'ENG'];
const known = { missing: null };
const absent = { missing: 'Value not recorded' };
export const scoreStart = [40, 100];
export const scoreEnd = [200, 110];

const shown: readonly ScoreboardColumn[] = [{
  key: 'factories', label: 'Factories', unit: 'factories', decimals: 0, available: true, reason: null,
  family: { kind: 'industry', measure: 'factories' }, partial: null, noneAtZero: false,
}];

export const scoreboardMotionOptions = (playBars = true) => ({ shown, candidates: tags, top: 2, rankMarkers: false, playBars });
export const scoreboardMotionSettings = () => tableDefaults(scoreboardColumnsSpec(shown, 2), TABLE_BASE);
export const gameScoreMotionOptions = {
  all: true, membership: null, top: null, by: 'total' as const, factions: false, factionRuns: null, rankMarkers: false, playBars: true,
};

export function scoreboardMotionPanel(id: number, hour: number, seek: number, route: number, values: readonly (number | null)[], partial = false) {
  return datedPanel(id, hour, {
    branchId: '1', hour, missing: null, warnings: [],
    rows: values.map((value, index) => ({
      country: tags[index]!, tag: tags[index]!,
      cells: [{ valueRaw: value === null ? null : String(value), missing: value === null ? absent.missing : null, partial: partial && index === 0 }],
    })),
  } satisfies ScoreboardReply, seek, route);
}

export function gameScoreMotionPanel(id: number, hour: number, values: readonly (number | null)[], countryChanged = false) {
  const keys = tags.slice(0, values.length);
  const live: KeyedLiveSection = {
    groups: [{ ref: 'score', table: 1, columns: [0], keys, follow: 0x8000_0010, seedHour: hour, values: values.map(value => value ?? 0) }],
    kinds: [{ ref: 'kind', id: 'total', op: 'value', scale: 1 }],
    cellsByRow: Object.fromEntries(keys.map(tag => [tag, { total: ['kind', [['score', tag, 0]]] }])),
  };
  return datedPanel(id, hour, {
    missing: null, warnings: [], hints: {}, multipliers: [],
    rows: keys.map((tag, index): GameScoreRow => ({
      ...Object.fromEntries(SCORE_PARTS.map(part => [part, absent])) as Pick<GameScoreRow, typeof SCORE_PARTS[number]>,
      tag, countryId: countryChanged && index === 0 ? 99 : index + 1, total: values[index] === null ? absent : known,
    })),
    live,
  } satisfies GameScoreReply & { live: KeyedLiveSection });
}
