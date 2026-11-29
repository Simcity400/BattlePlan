import { sameFieldValue, type LaneBinding, type LaneFamily, type LaneFrame } from '../laneRuntime.ts';
import type { MotionSampleDiagnostic } from '../motion.ts';
import type { Value } from '../value.ts';
import { layoutCards, type CardLayout } from './layout.ts';
import { assertCardModelValid, cardRowHours, cardRowName, deriveCardAudit, deriveCardMirror, deriveCardTooltip, type CardMedia, type CardModel, type CardRow } from './model.ts';
import { drawCards, hitCards, visibleCardIcons, type CardMeterPlayback } from './painter.ts';

export interface FamilyCardBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'card';
  readonly width: number;
  readonly height: number;
  readonly pauseFlush?: number;
  readonly reducedMotion?: boolean;
}

type CardFrame = LaneFrame<FamilyCardBinding, CardModel, CardLayout> & {
  readonly playbackMeters?: CardMeterPlayback;
};

const cardPairs = new WeakMap<CardLayout, { readonly next: CardLayout; readonly meters: CardMeterPlayback['meters'] | null }>();

function meterValue(row: CardRow): Value<number> | undefined {
  if (row.kind === 'item' || row.kind === 'hero') return row.meter?.fraction;
  return row.kind === 'meter' && row.bar.kind === 'meter' ? row.bar.fraction : undefined;
}

function provenFraction(value: Value<number> | undefined): number | null {
  if (value?.kind === 'zero') return 0;
  return value?.kind === 'known' && Number.isFinite(value.value) ? value.value : null;
}

function sameMedia(first: CardMedia | undefined, next: CardMedia | undefined): boolean {
  if (!first || !next) return first === next;
  return first.kind === next.kind && first.tag === next.tag && first.name === next.name && first.art.status === next.art.status
    && (first.art.status !== 'ready' || (next.art.status === 'ready'
      && first.art.assetId === next.art.assetId && first.art.frame.frameIndex === next.art.frame.frameIndex));
}

function sameTitle(first: Value<string>, next: Value<string>): boolean {
  return first.kind === next.kind && ('value' in first ? first.value : first.reason) === ('value' in next ? next.value : next.reason);
}

function sameCardRow(first: CardRow, next: CardRow): boolean {
  if (first.key !== next.key) return false;
  switch (first.kind) {
    case 'section':
      return next.kind === 'section' && first.label === next.label && first.count === next.count;
    case 'list':
      return next.kind === 'list';
    case 'meter':
      return next.kind === 'meter' && first.label === next.label && first.name === next.name && first.bar.kind === next.bar.kind
        && (first.bar.kind !== 'meter' || next.bar.kind !== 'meter' || sameFieldValue(first.bar.ticks ?? [], next.bar.ticks ?? []))
        && !first.figure === !next.figure && first.figure?.figure === next.figure?.figure;
    case 'hero':
      return next.kind === 'hero' && first.subject === next.subject && sameTitle(first.title, next.title) && sameMedia(first.art, next.art)
        && first.state.mark === next.state.mark && first.state.label === next.state.label
        && !first.figure === !next.figure && first.figure?.caption === next.figure?.caption && !first.meter === !next.meter;
    case 'item':
      return next.kind === 'item' && first.subject === next.subject && sameTitle(first.title, next.title)
        && first.subtitle === next.subtitle && first.place === next.place && first.muted === next.muted
        && sameMedia(first.flag, next.flag) && sameMedia(first.art, next.art) && sameMedia(first.subtitleFlag, next.subtitleFlag)
        && first.state?.mark === next.state?.mark && first.state?.label === next.state?.label
        && !first.figure === !next.figure && first.figure?.figure === next.figure?.figure && first.figure?.muted === next.figure?.muted
        && !first.date === !next.date && !first.meter === !next.meter && !first.meter?.text === !next.meter?.text
        && (first.readingKey === undefined) === (next.readingKey === undefined)
        && (first.readingKey == null || next.readingKey == null || first.readingKey === next.readingKey);
  }
}

function cardMotion(frame: CardFrame, next: CardModel, fraction: number, nextLayout: () => CardLayout, diagnostic?: MotionSampleDiagnostic): CardFrame | false | null {
  const end = nextLayout();
  let held = cardPairs.get(frame.layout);
  if (held?.next !== end) {
    held = { next: end, meters: cardMeters(frame.model, frame.layout, next, end, diagnostic) };
    cardPairs.set(frame.layout, held);
  }
  if (!held.meters) return null;
  return held.meters.size ? { ...frame, playbackMeters: { meters: held.meters, fraction } } : false;
}

function cardMeters(model: CardModel, layout: CardLayout, next: CardModel, end: CardLayout, diagnostic?: MotionSampleDiagnostic): CardMeterPlayback['meters'] | null {
  if (model.rows.length !== next.rows.length || model.rowHeight !== next.rowHeight || !sameFieldValue(model.columns, next.columns)) {
    if (diagnostic) diagnostic.rowChange = 'membership';
    return null;
  }
  for (let index = 0; index < model.rows.length; index++) {
    const key = model.rows[index]!.key;
    if (key === next.rows[index]!.key) continue;
    if (diagnostic) diagnostic.rowChange = next.rows.some(row => row.key === key) ? 'reorder' : 'membership';
    return null;
  }
  if (end.width !== layout.width || end.rowWidth !== layout.rowWidth || end.compact !== layout.compact
    || end.meterX !== layout.meterX || end.meterWidth !== layout.meterWidth
    || end.figureX !== layout.figureX || end.figureWidth !== layout.figureWidth) return null;
  const meters = new Map<string, readonly [number, number]>();
  for (let index = 0; index < model.rows.length; index++) {
    const row = model.rows[index]!;
    const other = next.rows[index]!;
    if (!sameCardRow(row, other)) {
      if (diagnostic) diagnostic.rowChange = 'label';
      return null;
    }
    if (layout.rowTops[index] !== end.rowTops[index] || layout.rowHeights[index] !== end.rowHeights[index]
      || layout.rowLefts[index] !== end.rowLefts[index]) return null;
    if (row.kind === 'item' && other.kind === 'item' && (row.readingKey === null || other.readingKey === null)) continue;
    const from = provenFraction(meterValue(row));
    const to = provenFraction(meterValue(other));
    if (from === null || to === null || from === to) continue;
    meters.set(row.key, [from, to]);
  }
  return meters;
}

function navName(row: Exclude<CardRow, { readonly kind: 'section' }>): string {
  if (row.kind === 'hero') return row.key;
  if (row.kind === 'item') return row.title.kind === 'known' ? String(row.title.value) : row.key;
  return cardRowName(row);
}

const inspectedRow = (inspect: string | null): string | null => (inspect?.startsWith('row:') ? inspect.slice(4) : null);

export const cardLane: LaneFamily<FamilyCardBinding, CardModel, CardLayout> = {
  family: 'card',
  boundary(model, hour) {
    assertCardModelValid(model, hour);
    return model.nextChangeAt ?? Infinity;
  },
  redraw: () => Infinity,
  status: model => (model.rows.length > 0 || model.empty !== undefined ? 'picture' : 'scene'),
  view: [],
  playback: {
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: (_model, form) => form === true,
    unavailable: model => model.emptyKind === 'unavailable',
    frame: (frame, next, fraction, nextLayout, _form, diagnostic) => cardMotion(frame, next, fraction, nextLayout, diagnostic),
  },
  layout: (model, _binding, surface) => layoutCards(model, surface.width, surface.height),
  paint(ctx, frame: CardFrame) {
    drawCards(ctx, {
      model: frame.model,
      layout: frame.layout,
      theme: frame.theme,
      scrollTop: frame.binding.scrollTop,
      artCache: frame.art,
      inspectedKey: inspectedRow(frame.inspect),
      selectedKey: frame.binding.selectedKey,
      focusedKey: frame.binding.focusedKey,
      playbackMeters: frame.playbackMeters,
    });
    return false;
  },
  hit(frame, point) {
    const key = hitCards(frame.layout, frame.model, { x: point[0], y: point[1] }, frame.binding.scrollTop);
    return key ? `row:${key}` : null;
  },
  tooltip(frame, key, focus) {
    const rowKey = focus ? key : inspectedRow(key);
    const payload = rowKey ? deriveCardTooltip(frame.model, rowKey) : null;
    return payload && rowKey ? { rowKey, payload } : null;
  },
  structure({ model, layout }) {
    return {
      meta: {
        count: model.rows.length,
        totalHeight: layout.totalHeight,
        bodyHeight: layout.height,
        summaryText: model.summaryText ?? null,
        empty: model.empty ?? null,
        emptyDetail: null,
        emptyKind: model.emptyKind ?? 'empty',
        notes: model.notes ?? [],
        warnings: model.warnings ?? [],
      },
      rowHours: cardRowHours(model),
      nav: model.rows.flatMap((row, index) => (row.kind === 'section' ? [] : [[row.key, navName(row), index, -1, '', row.kind === 'item' || row.kind === 'hero' ? row.subject ?? null : null, layout.rowTops[index]!, layout.rowHeights[index]!] as const])),
    };
  },
  mirror: frame => deriveCardMirror(frame.model),
  audit: frame => deriveCardAudit(frame.model),
  visibleArt: frame => visibleCardIcons(frame.model, frame.layout, frame.binding.scrollTop),
};
