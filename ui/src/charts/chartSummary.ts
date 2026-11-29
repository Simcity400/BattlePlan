import type { Run } from './series.ts';

export interface ChartBucket {
  firstHour: number;
  lastHour: number;
  firstValue: number;
  lastValue: number;
  lastValueHour: number;
  minHour: number;
  minValue: number;
  maxHour: number;
  maxValue: number;
  firstBreak: boolean;
  hasBreak: boolean;
}

export interface ChartSummary {
  from: number;
  to: number;
  width: number;
  buckets: readonly (ChartBucket | null)[];
  runs?: readonly Run[];
  approximate?: readonly { firstHour: number; lastHour: number }[];
  tiles?: TiledSummary;
}

export interface TiledSummary {
  binHours: number;
  valueAt(hour: number): number | null;
}

export function bucketSamples(
  bucket: ChartBucket,
  until: number,
): readonly { readonly hour: number; readonly value: number }[] {
  const samples = [
    { hour: bucket.firstHour, value: bucket.firstValue },
    { hour: bucket.minHour, value: bucket.minValue },
    { hour: bucket.maxHour, value: bucket.maxValue },
    { hour: bucket.lastValueHour, value: bucket.lastValue },
  ];
  samples.sort((a, b) => a.hour - b.hour);
  return samples.filter(({ hour, value }, index) => hour <= until && (bucket.hasBreak
    ? !samples.some((next, j) => j > index && next.hour === hour && next.value === value)
    : index === 0 || samples[index - 1]!.hour !== hour || samples[index - 1]!.value !== value));
}
