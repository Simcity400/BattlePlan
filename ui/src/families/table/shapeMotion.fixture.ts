import { registerFamilyProjection } from '../registry.ts';
import { knownValue, notRecorded } from '../value.ts';
import type { TableCell, TableColumnSpec, TableProjection, TableRow } from './model.ts';
import { tableDefaults } from './settings.ts';

export const TABLE_SHAPES = ['signed', 'net', 'split', 'rate', 'share', 'tint'] as const;
export type TableShapeCase = (typeof TABLE_SHAPES)[number];

const widths = { minWidth: 126, as: 'plain', offered: ['plain'], priority: 0, numeric: true, barEligible: false } as const;
const columns: readonly TableColumnSpec[] = [
  { key: 'name', label: 'Name', as: 'plain', offered: ['plain'], priority: 0, text: true, pinned: true, minWidth: 106 },
  { ...widths, key: 'signed', label: 'Balance', cellKind: 'stockpileNet' },
  { ...widths, key: 'net', label: 'Transfers', cellKind: 'twoWay' },
  { ...widths, key: 'split', label: 'Losses', headerGroup: { kind: 'pair', labels: ['Attacker', 'Defender'] } },
  { ...widths, key: 'rate', label: 'Win rate', cellKind: 'winRate' },
  { ...widths, key: 'share', label: 'Share', cellKind: 'share' },
  { ...widths, key: 'tint', label: 'Trade', cellKind: 'shaded' },
];

export interface ShapeReading {
  readonly end?: true;
  readonly missing?: true;
  readonly oppositeTint?: true;
  readonly narrowNet?: true;
  readonly singleRateSide?: boolean;
}

export const shapeMotionProjection = registerFamilyProjection<TableProjection<{ shape?: TableShapeCase; cold?: boolean }>>({
  kind: 'fixture-table-shape-motion', family: 'table',
  playback: options => !options.cold,
  project(view, options) {
    const reading = view.panel<ShapeReading>('main');
    const end = (key: TableShapeCase) => reading?.end && (!options.shape || options.shape === key);
    const missing = (key: TableShapeCase) => reading?.missing && (!options.shape || options.shape === key);
    const rows: TableRow[] = ['First', 'Second'].map((name, index) => {
      const value = (key: TableShapeCase, a: number, b: number) =>
        index === 0 && missing(key) ? notRecorded('Unread at this hour') : knownValue(end(key) ? b : a);
      const share = index === 0 ? value('share', .25, .75) : value('share', .75, .25);
      const split = end('split') ? .75 : .25;
      const signed = end('signed') ? .5 : -.5;
      const cells: Record<string, TableCell> = {
        name: { value: knownValue(name) },
        signed: { value: value('signed', -.5, .5),
          stockpile: { produced: '1', need: '2', balance: end('signed') ? '+1' : '−1', short: signed < 0,
            share: index === 0 && missing('signed') ? null : index === 0 ? signed : 0 } },
        net: { value: index === 0 ? reading?.narrowNet ? value('net', 10, 100) : value('net', -50, 100)
          : value('net', 100, reading?.narrowNet ? 100 : 200), format: { decimals: 0, signed: true } },
        split: { value: value('split', 44, 44), pair: [value('split', 11, 33), value('split', 33, 11)],
          splitBar: [{ fraction: index === 0 ? split : .5, fill: '#5b56de' }, { fraction: index === 0 ? 1 - split : .5, fill: '#ea4c36' }] },
        rate: { value: index === 0 ? reading?.singleRateSide ? knownValue(4) : value('rate', 1, 3) : knownValue(2),
          secondaryValue: index === 0 ? reading?.singleRateSide ? knownValue(0) : value('rate', 3, 1) : knownValue(2) },
        share: { value: share, bar: { fraction: share }, format: 'share' },
        tint: { value: index === 0 ? value('tint', 20, reading?.oppositeTint ? -60 : 60) : knownValue(100) },
      };
      return { key: name, name, cells };
    });
    const shown = options.shape ? columns.filter(column => column.key === 'name' || column.key === options.shape) : columns;
    return { columns: shown, rows, hour: view.hour, unsorted: true,
      ...(!options.cold ? { fillPlayback: { structure: { fields: [] }, columns: [], shapeColumns: options.shape ? [options.shape] : TABLE_SHAPES } } : {}) };
  },
});

export function shapeMotionSettings() {
  return tableDefaults(columns, { density: 'normal', sort: { column: 'share', direction: 'descending' }, showRank: false, barsBehind: 'off' });
}
