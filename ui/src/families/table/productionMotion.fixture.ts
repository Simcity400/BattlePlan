import { datedPanel, message } from '../../dashboard/follow/messages.fixture.ts';
import { CELL } from '../../dashboard/follow/message.ts';
import type { ProductionLinesAtReply } from '../../generated/dashboard.ts';
import { PRODUCTION_LINES_BASE, PRODUCTION_LINES_COLUMNS } from '../../widgets/production-lines/definition.ts';
import { tableDefaults } from './settings.ts';

export const productionMotionSettings = () => {
  const settings = tableDefaults(PRODUCTION_LINES_COLUMNS, PRODUCTION_LINES_BASE);
  settings.sort = { column: 'efficiency', direction: 'descending' };
  return settings;
};

export function productionMotionPanel(id: number, hour: number, seek: number, route: number, handles = ['1', '2'], changed = false) {
  return datedPanel(id, hour, {
    branchId: '1', tag: 'GER', decimals: 5, missing: null, outputMissing: null, warnings: [],
    variants: [], organisations: [], icons: [],
    lines: handles.map((handle, index) => ({
      handle, kind: 'military', variant: String(index + 1), mio: '0', priority: changed ? 1 : 0, maxFactories: 5, output: null,
    })),
    live: {
      groups: [{ table: 1, columns: [0], keys: [...new Set(handles)], follow: 0x8000_0010 }],
      kinds: [{ id: 'efficiency', op: 'value', scale: 1 }],
      rows: [...new Set(handles)],
      cells: [...new Set(handles)].flatMap((_, index) => [index, 0, 1, 0, index, 0]),
    },
  } satisfies ProductionLinesAtReply & { live: unknown }, seek, route);
}

export function productionMotionReading(hour: number, seek: number, route: number, efficiencies: readonly (number | null)[], reset = false) {
  return message(hour, [{
    id: 0x8000_0010,
    answer: {
      keys: efficiencies.map((_, index) => BigInt(index + 1)),
      columns: 1,
      values: efficiencies.map(efficiency => BigInt(efficiency ?? 0) * 32768n),
      states: efficiencies.map(efficiency => efficiency === null ? CELL.unrecorded : CELL.value),
      changed: !reset,
    },
  }], reset, route, seek);
}
