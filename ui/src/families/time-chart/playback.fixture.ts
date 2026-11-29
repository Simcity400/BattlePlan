import type { Run } from '../../charts/series.ts';
import { createBoundedSlice, emptySlice } from '../boundedView.ts';
import type { BoundedSeries } from '../plan.ts';
import { layoutTimeChart } from './layout.ts';
import type { ChartMonthSlot, TimeChartModel, TimeChartSeriesModel } from './model.ts';
import { lineHeadProof } from './seriesHelpers.ts';
import { playbackLineFrame as sampleLinePlayback, prepareLinePlayback } from './playback.ts';

export function playbackLineFrame(...args: Parameters<typeof sampleLinePlayback>): ReturnType<typeof sampleLinePlayback> {
  const [first, next, base, , zoom, dpr] = args;
  const nextModel = zoom ? { ...next, view: { ...next.view, x: zoom } } : next;
  prepareLinePlayback(first, next, base, zoom, dpr, () =>
    layoutTimeChart(nextModel, base.width, base.height, 'sans-serif', text => text.length * 6));
  return sampleLinePlayback(...args);
}

export function motionLine(runs: readonly Run[], closed = runs.length, step = false, tag = 'A'): TimeChartSeriesModel {
  const bounded: BoundedSeries = {
    tag, decimals: 0, binHours: 1, from: 0, runs: createBoundedSlice(runs, closed),
    buckets: emptySlice(), missing: emptySlice(), straddling: 'none', validInterval: [0, Infinity],
  };
  const head = runs[closed - 1];
  return {
    id: tag, key: tag, name: tag, color: '#14b878', role: 'primary', step, bounded,
    headValue: head?.value, headHour: head?.lastHour, headProof: head && lineHeadProof(head.lastHour, head.value),
    endLabel: head ? { name: tag, value: String(head.value) } : null,
  };
}

export function motionChart(hour: number, series: readonly TimeChartSeriesModel[], window?: number): TimeChartModel {
  return {
    kind: 'bounded-line-motion', mode: 'lines', measureTitle: 'Recorded lines', hour, extent: [0, hour + 10],
    yAxis: { format: 'number', fixed: [0, 100] }, series,
    ...(window === undefined ? {} : { view: { x: [Math.max(0, hour - window), hour] } }),
  };
}

export const chartMotionForms = ['area', 'inline', 'stack', 'step-stack', 'columns', 'rows'] as const;

export function shapeMotionChart(form: typeof chartMotionForms[number], hour: number, proven = true): TimeChartModel {
  const value = hour === 100 ? 30 : 80;
  const base = { ...motionChart(hour, []), playbackHolder: 'recorded-holder' };
  if (form === 'area') {
    const runs = [{ firstHour: 98, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 80 }];
    const line = motionLine(runs, hour - 99);
    return { ...base, series: [{ ...line, area: true, headProof: proven ? line.headProof : undefined }] };
  }
  if (form === 'inline') {
    const line = motionLine([{ firstHour: hour, lastHour: hour, value }], 1, true);
    const points = [{ hour: 98, value: 30 }, { hour: 100, value: 30 }, { hour: 101, value: 80 }].slice(0, hour - 98);
    return { ...base, series: [{ ...line, bounded: undefined, points, headHolder: 'recorded-holder', headProof: proven ? line.headProof : undefined }] };
  }
  if (form === 'stack' || form === 'step-stack') {
    const hours = [98, 100, 101].slice(0, hour - 98);
    const bands = [
      { id: 'A', key: 'A', name: 'A', color: '#14b878', values: [20, 30, 80], endLabel: { value: String(value) } },
      { id: 'B', key: 'B', name: 'B', color: '#cc5533', values: [20, 30, 10] },
    ].map(band => ({ ...band, values: band.values.slice(0, hours.length) }));
    const lines = form === 'stack' ? bands.map(band => ({
      series: { ...motionLine(hours.map((at, i) => ({ firstHour: at, lastHour: at, value: band.values[i]! })), hours.length, false, band.id),
        headHolder: 'recorded-holder' },
      recorded: band.values.at(-1)!,
    })) : undefined;
    return {
      ...base, mode: 'stack', stack: {
        hours, bands, step: form === 'step-stack',
        total: { values: [40, 60, 90].slice(0, hours.length) },
        playbackHead: proven ? { hour, holder: 'recorded-holder', lines } : undefined,
      },
    };
  }
  if (form === 'columns') {
    const month = (firstHour: number, lastHour: number, amount: number): ChartMonthSlot => ({
      year: 1936, month: firstHour === 0 ? 1 : 2, firstHour, lastHour, status: 'recorded',
      segments: [{ id: 'one', label: 'One', color: '#14b878', value: amount, exactText: String(amount) }],
      totalValue: amount, totalText: String(amount),
      scaleComplete: true,
    });
    const open = { ...month(24, 743, value), partial: true, partialToHour: hour, playbackHour: proven ? hour : undefined };
    return { ...base, mode: 'columns', columns: { foldUnrecorded: false, months: [month(0, 23, 40), open] } };
  }
  return {
    ...base, mode: 'rows', rows: [{
      id: 'one', name: 'One', color: '#14b878', valueText: String(value),
      months: [{ firstHour: 0, lastHour: 23, value: 60, valueText: '60' },
        { firstHour: 24, lastHour: hour, value, valueText: String(value), playbackHour: proven ? hour : undefined }],
    }],
  };
}
