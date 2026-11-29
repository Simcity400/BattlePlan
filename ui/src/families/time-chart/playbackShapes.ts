import { sameFieldValue } from '../laneRuntime.ts';
import { firstIndex } from './history.ts';
import type { TimeChartLayout } from './layout.ts';
import type { ChartGap, ChartStackBand, ChartStackLineWitness, ChartRowModel, ChartStackModel, TimeChartModel } from './model.ts';

export function sameChartIdentities(
  first: Pick<ChartStackBand, 'identities'>, next: Pick<ChartStackBand, 'identities'>, hour: number,
): boolean {
  const a = first.identities;
  const b = next.identities;
  if (a === b) return true;
  return !!a && !!b && a.length === b.length && a.every((run, i) => {
    const after = b[i]!;
    return sameFieldValue(run, after) || (i === a.length - 1 && run.lastHour === hour && after.lastHour === hour + 1
      && sameFieldValue(run, { ...after, lastHour: hour }));
  });
}

function through(stack: ChartStackModel, hour: number): number {
  return firstIndex(stack.hours.length, i => stack.hours[i]! <= hour);
}

type StackValues = Pick<ChartStackBand, 'values' | 'missingReason' | 'exact' | 'outside'>;

function stackValueMatches(recorded: number | null | undefined, sample: number | null | undefined, witness?: ChartStackLineWitness): boolean {
  return recorded === sample || (!!witness && recorded === witness.recorded && sample === witness.series.headValue);
}

function sameStackValues(first: StackValues, next: StackValues, length: number, a: number, b: number, witness?: ChartStackLineWitness, absent = false): boolean {
  for (let i = 0; i < length; i++) {
    if (!stackValueMatches(first.values[i], next.values[i], i === a ? witness : undefined)
      || first.missingReason?.[i] !== next.missingReason?.[i]
      || !!first.outside?.[i] !== !!next.outside?.[i] || !sameFieldValue(first.exact?.[i], next.exact?.[i])) return false;
  }
  if (absent) return first.values[a] == null && next.values[b] == null && (first.missingReason?.[a] ?? null) === (next.missingReason?.[b] ?? null);
  return !first.missingReason?.[a] && !next.missingReason?.[b]
    && !!first.outside?.[a] === !!next.outside?.[b]
    && Number.isFinite(first.values[a]) && Number.isFinite(next.values[b]);
}

export interface StackTail {
  readonly bands: readonly number[];
  readonly total?: number;
  readonly stepGaps?: readonly (number | undefined)[];
}

export function stepStackGapAfter(gaps: readonly ChartGap[] | undefined, from: number, before: number): number | undefined {
  return gaps?.find(gap => gap.firstHour > from && gap.firstHour < before)?.firstHour;
}

export function prepareStack(first: TimeChartModel, next: TimeChartModel): StackTail | null {
  const a = first.stack;
  const b = next.stack;
  if (!a?.playbackHead || !b?.playbackHead || a.playbackHead.hour !== first.hour || b.playbackHead.hour !== next.hour
    || b.playbackHead.breakBefore || a.playbackHead.holder !== b.playbackHead.holder || a.step !== b.step
    || a.reduced || b.reduced || a.bucketed || b.bucketed
    || !a.bands.length || a.bands.length !== b.bands.length || a.total?.color !== b.total?.color
    || !!a.total !== !!b.total) return null;
  const length = through(a, first.hour);
  const end = through(b, next.hour) - 1;
  const head = length - 1;
  const nextPrefix = through(b, first.hour);
  const witnesses = new Map(a.playbackHead.lines?.map(witness => [witness.series.id, witness]));
  const extended = !a.step && end === head && nextPrefix === head && head > 0
    && a.bands.every((band, i) => band.values[head] === b.bands[i]!.values[end]
      && stackValueMatches(band.values[head], band.values[head - 1], witnesses.get(band.id)))
    && a.total?.values[head] === b.total?.values[end] && a.total?.values[head] === a.total?.values[head - 1];
  const prefix = length - Number(extended);
  if (head < 0 || end < head || end > length || nextPrefix !== prefix
    || (!a.step && (a.hours[head] !== first.hour || b.hours[end] !== next.hour))) return null;
  for (let i = 0; i < prefix; i++) if (a.hours[i] !== b.hours[i]) return null;
  if (!a.bands.every((band, i) => {
    const later = b.bands[i]!;
    return band.id === later.id && band.key === later.key && band.name === later.name
      && band.color === later.color && band.opacity === later.opacity && sameFieldValue(band.flag, later.flag)
      && sameChartIdentities(band, later, first.hour)
      && sameStackValues(band, later, prefix, head, end, witnesses.get(band.id), !!a.step && !!a.playbackHead!.absent?.includes(band.id) && !!b.playbackHead!.absent?.includes(band.id));
  })) return null;
  if (a.total && b.total && !sameStackValues(a.total, b.total, prefix, head, end)) return null;
  return {
    bands: (a.step ? a : b).bands.map(band => band.values[a.step ? head : end]!),
    ...(a.total && b.total ? { total: a.step ? a.total.values[head]! : b.total.values[end]! } : {}),
    stepGaps: a.step && first.gaps?.length
      ? Array.from({ length }, (_, i) => stepStackGapAfter(first.gaps, a.hours[i]!, i + 1 < length ? a.hours[i + 1]! : Math.floor(first.hour) + 1))
      : undefined,
  };
}

export interface ColumnTail {
  readonly index: number;
  readonly heights: readonly number[];
}

export function prepareColumns(first: TimeChartModel, next: TimeChartModel, layout: TimeChartLayout,
  nextLayout: (() => TimeChartLayout | null) | undefined,
): ColumnTail | null {
  const before = first.columns;
  const after = next.columns;
  if (!first.playbackHolder || !before || !after || before.months.length !== after.months.length || !before.months.length
    || before.foldUnrecorded !== after.foldUnrecorded || before.foldThreshold !== after.foldThreshold) return null;
  const a = before.months.at(-1)!;
  const b = after.months.at(-1)!;
  const col = layout.columns.at(-1);
  if (col?.month !== a || a.playbackHour !== first.hour || b.playbackHour !== next.hour
    || a.firstHour !== b.firstHour || a.lastHour !== b.lastHour || a.partial !== b.partial
    || a.missingParts?.length || b.missingParts?.length || a.totalMissingReason || b.totalMissingReason
    || a.segments.length !== b.segments.length || a.status !== 'recorded' || b.status !== 'recorded') return null;
  for (let i = 0; i < before.months.length - 1; i++) {
    if (!sameFieldValue(before.months[i], after.months[i])) return null;
  }
  if (!a.segments.every((seg, i) => {
    const later = b.segments[i]!;
    return seg.id === later.id && seg.label === later.label && seg.color === later.color
      && Number.isFinite(seg.value) && Number.isFinite(later.value) && (seg.value < 0) === (later.value < 0);
  })) return null;
  const complete = (view: TimeChartLayout, open: typeof a, fixed: boolean) => view.columns.every(({ month, foldMonths }) => {
    if (month === open) return open.status === 'recorded' && open.scaleComplete === true;
    if (foldMonths) return foldMonths.every(slot => slot.status === 'no-rows');
    if (month?.status === 'no-rows') return true;
    return month?.status === 'recorded' && (fixed || (month.scaleComplete === true && !month.partial));
  });
  if (!complete(layout, a, fixedValueAxis(first))) return null;
  const heights = b.segments.map(seg => columnHeight(layout, seg.value));
  if (!heights.some((height, i) => height !== columnHeight(layout, a.segments[i]!.value))) return null;
  const successor = nextLayout?.();
  if (!successor || !complete(successor, b, fixedValueAxis(next)) || successor.logShown !== layout.logShown
    || !sameFieldValue(successor.yDomain, layout.yDomain) || successor.plotHeight !== layout.plotHeight
    || successor.columns.length !== layout.columns.length
    || !successor.columns.every((item, i) => item.month?.firstHour === layout.columns[i]?.month?.firstHour)) return null;
  return { index: col.index, heights };
}

function fixedValueAxis(model: TimeChartModel): boolean {
  return !!(model.view?.y || model.yAxis.fixed);
}

export function columnHeight(layout: TimeChartLayout, value: number): number {
  return Math.abs(layout.toY(0) - layout.toY(value));
}

export interface RowTail {
  readonly value: number;
  readonly scale: number;
  readonly lastHour: number;
}

export function prepareRows(first: TimeChartModel, next: TimeChartModel): readonly (RowTail | null)[] | null {
  const a = first.rows;
  const b = next.rows;
  if (!first.playbackHolder || !a?.length || !b || a.length !== b.length) return null;
  const tails: (RowTail | null)[] = [];
  for (let i = 0; i < a.length; i++) {
    const row = a[i]!;
    const later = b[i]!;
    if (row.id !== later.id || row.name !== later.name || row.color !== later.color
      || !sameFieldValue(row.icon, later.icon) || row.months.length !== later.months.length) return null;
    if (row.months.some((month, j) => month.firstHour !== later.months[j]!.firstHour
      || (j < row.months.length - 1 && month.lastHour !== later.months[j]!.lastHour))) return null;
    tails.push(rowTail(row, later, first.hour, next.hour));
  }
  return tails.some(tail => tail !== null) ? tails : null;
}

function rowTail(row: ChartRowModel, later: ChartRowModel, firstHour: number, nextHour: number): RowTail | null {
  const x = row.months.at(-1);
  const y = later.months.at(-1);
  if (!x || !y || x.playbackHour !== firstHour || y.playbackHour !== nextHour
    || x.lastHour > firstHour || y.lastHour > nextHour || y.lastHour < x.lastHour
    || x.partial || y.partial || x.reason || y.reason
    || x.value === null || y.value === null || !Number.isFinite(x.value) || !Number.isFinite(y.value)
    || (x.value < 0) !== (y.value < 0)) return null;
  for (let j = 0; j < row.months.length - 1; j++) {
    const month = row.months[j]!;
    if (month.partial || month.reason || !Number.isFinite(month.value) || !sameFieldValue(month, later.months[j])) return null;
  }
  const scale = later.months.reduce((max, month) => Math.max(max, Math.abs(month.value ?? 0)), 0);
  return { value: y.value, scale, lastHour: y.lastHour };
}
