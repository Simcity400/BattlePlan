import { playbackRowWindow, type PaintedPlaybackRow } from '../playbackRows.ts';
import { visibleBarsRange, type BarsLayout } from './layout.ts';

export type PaintedBarsRow = PaintedPlaybackRow;

export function barsPlaybackWindow(layout: BarsLayout, next: BarsLayout, indices: readonly number[], scrollTop: number) {
  const { first, last } = visibleBarsRange(layout, scrollTop, 0);
  return playbackRowWindow(indices.length, index => ({
    from: layout.rowTops[index]!,
    to: next.rowTops[indices[index]!]!,
    height: layout.rowHeights[index]!,
  }), scrollTop, layout.bodyHeight, last - first);
}
