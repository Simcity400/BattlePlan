import type { Run } from '../../charts/series.ts';
import { createBoundedSlice, emptySlice } from '../boundedView.ts';
import type { BoundedSeries } from '../plan.ts';
import type { TimeChartModel, TimeChartSeriesModel } from './model.ts';
import { lineHeadProof } from './seriesHelpers.ts';
import { playbackLineFrame as sampleLinePlayback, prepareLinePlayback } from './playback.ts';

export function playbackLineFrame(...args: Parameters<typeof sampleLinePlayback>): ReturnType<typeof sampleLinePlayback> {
  const [first, next, base, , zoom, dpr] = args;
  prepareLinePlayback(first, next, base, zoom, dpr);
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
