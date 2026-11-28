import { collectArtUrls, type ArtUrlInput } from '../art/provider.ts';
import type { ArtResult } from '../contract.ts';
import type { LaneBinding, LaneFamily, LaneFrame } from '../laneRuntime.ts';
import type { MotionSampleDiagnostic } from '../motion.ts';
import {
  deriveMeterAudit,
  deriveMeterMirror,
  deriveMeterNav,
  findMeterTooltip,
  nextMeterChange,
  type MeterFlag,
  type MeterModel,
  type MeterRow,
} from './model.ts';
import { drawMeterModel, hitMeterModel, layoutMeterModel, meterBarBox, meterBarGeometry, type MeterBarGeometry, type MeterLayout, type PlacedRowItem } from './painter.ts';

export interface FamilyMeterBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'meters';
  readonly width: number;
  readonly height: number;
  readonly pauseFlush?: number;
  readonly reducedMotion?: boolean;
}

const inspectedRow = (inspect: string | null): string | null => (inspect?.startsWith('row:') ? inspect.slice(4) : null);

type MeterFrame = LaneFrame<FamilyMeterBinding, MeterModel, MeterLayout> & {
  readonly playbackGeometry?: ReadonlyMap<string, MeterBarGeometry>;
};

function sameArt(first: ArtResult | undefined, next: ArtResult | undefined): boolean {
  return first?.status === next?.status && (first?.status !== 'ready' || (next?.status === 'ready'
    && first.assetId === next.assetId && first.frame.frameIndex === next.frame.frameIndex));
}

function sameFlag(first: MeterFlag | undefined, next: MeterFlag | undefined): boolean {
  return first?.tag === next?.tag && sameArt(first?.result, next?.result);
}

function sameLabel(first: MeterRow, next: MeterRow): boolean {
  return first.readingKey !== null && first.readingKey === next.readingKey
    && first.name === next.name && first.subtitle === next.subtitle
    && first.art?.idle === next.art?.idle && first.art?.radius === next.art?.radius
    && sameArt(first.art?.result, next.art?.result) && sameFlag(first.flag, next.flag)
    && first.pair?.ownerName === next.pair?.ownerName && first.pair?.targetName === next.pair?.targetName
    && sameFlag(first.pair?.ownerFlag, next.pair?.ownerFlag) && sameFlag(first.pair?.targetFlag, next.pair?.targetFlag);
}

function compatibleBars(first: MeterRow, next: MeterRow): boolean {
  const a = first.bar;
  const b = next.bar;
  if (a.kind === 'none' || b.kind === 'none' || a.kind !== b.kind || a.fraction === null || b.fraction === null
    || !Number.isFinite(a.fraction) || !Number.isFinite(b.fraction)
    || (first.readingNegative ?? a.fraction < 0) !== (next.readingNegative ?? b.fraction < 0)
    || first.figureMissing || next.figureMissing || first.muted !== next.muted
    || (first.figure !== undefined) !== (next.figure !== undefined) || a.color !== b.color || a.height !== b.height) return false;
  if (a.kind !== 'threshold' || b.kind !== 'threshold') return true;
  return a.ends === b.ends && a.ticks.length === b.ticks.length && a.ticks.every((tick, index) => {
    const end = b.ticks[index]!;
    return Number.isFinite(tick.at) && Number.isFinite(end.at) && tick.reached === end.reached
      && (tick.key === undefined ? end.key === undefined && tick.at === end.at : tick.key === end.key);
  });
}

function meterMotion(frame: MeterFrame, next: MeterModel, fraction: number, nextLayout: () => MeterLayout, diagnostic?: MotionSampleDiagnostic): MeterFrame | false | null {
  const { layout, binding, surface } = frame;
  if (layout.mode !== next.layout) return null;
  const end = nextLayout();
  const endRows = new Map<string, { block: PlacedRowItem; index: number }>();
  for (const [index, block] of end.blocks.entries()) {
    if (block.kind === 'row') endRows.set(block.row.key, { block, index });
  }
  const matches = layout.blocks.flatMap(block => {
    if (block.kind !== 'row') return [];
    const target = endRows.get(block.row.key);
    return [{ block, target: target?.block.section === block.section ? target : undefined }];
  });
  const reordered = new Set<PlacedRowItem>();
  let highest = -1;
  let lowest = Infinity;
  for (let i = 0; i < matches.length; i++) {
    const first = matches[i]!;
    const last = matches[matches.length - i - 1]!;
    if (first.target) {
      if (first.target.index < highest) reordered.add(first.block);
      highest = Math.max(highest, first.target.index);
    }
    if (last.target) {
      if (last.target.index > lowest) reordered.add(last.block);
      lowest = Math.min(lowest, last.target.index);
    }
  }
  const playbackGeometry = new Map<string, MeterBarGeometry>();
  const lerp = (a: number, b: number) => a + (b - a) * fraction;
  let cut = false;
  for (const { block, target } of matches) {
    if (block.y + block.height <= binding.scrollTop || block.y >= binding.scrollTop + surface.height) continue;
    const row = block.row;
    if (row.bar.kind === 'none' || (layout.mode === 'ciphers' && row.bar.kind !== 'track')) continue;
    const other = target?.block;
    if (!other || reordered.has(block) || !sameLabel(row, other.row)) {
      if (diagnostic) diagnostic.rowChange = !other ? 'membership' : reordered.has(block) ? 'reorder' : 'label';
      cut = true;
      continue;
    }
    if (!compatibleBars(row, other.row)) {
      cut = true;
      continue;
    }
    const box = meterBarBox(block, layout.mode);
    const nextBox = meterBarBox(other, end.mode);
    const start = meterBarGeometry(box, row.bar);
    const finish = meterBarGeometry(nextBox, other.row.bar);
    if (!start || !finish || box.x !== nextBox.x || block.height !== other.height
      || finish.fillWidth > box.width || finish.tickXs.some((x, i) => (x === null) !== (start.tickXs[i] === null)
        || (x !== null && x > box.x + box.width + .5))) {
      cut = true;
      continue;
    }
    if (start.fillWidth === finish.fillWidth && start.tickXs.every((x, i) => x === finish.tickXs[i])) continue;
    playbackGeometry.set(row.key, {
      fillWidth: lerp(start.fillWidth, finish.fillWidth),
      tickXs: start.tickXs.map((x, i) => x === null ? null : lerp(x, finish.tickXs[i]!)),
    });
  }
  if (playbackGeometry.size) return { ...frame, playbackGeometry };
  return cut ? null : false;
}

export const meterLane: LaneFamily<FamilyMeterBinding, MeterModel, MeterLayout> = {
  family: 'meters',
  boundary: nextMeterChange,
  redraw: () => Infinity,
  status: model => (model.refused !== undefined ? { refused: model.refused } : 'scene'),
  view: [],
  playback: {
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: (_model, form) => form === true,
    unavailable: model => model.refused !== undefined || model.emptyKind === 'unavailable',
    frame: (frame, next, fraction, nextLayout, _form, diagnostic) => meterMotion(frame, next, fraction, nextLayout, diagnostic),
  },
  layout: (model, _binding, surface, theme, measure) => layoutMeterModel(measure, model, surface.width, theme),
  paint(ctx, frame: MeterFrame) {
    drawMeterModel(ctx, {
      layout: frame.layout,
      width: frame.surface.width,
      height: frame.surface.height,
      scrollLeft: 0,
      scrollTop: frame.binding.scrollTop,
      theme: frame.theme,
      inspectedKey: inspectedRow(frame.inspect),
      selectedKey: frame.binding.selectedKey ?? null,
      focusedKey: frame.binding.focusedKey ?? null,
      artCache: frame.art,
      playbackGeometry: frame.playbackGeometry,
    });
    return false;
  },
  hit: (frame, point) => hitMeterModel(frame.layout, point[0], point[1], 0, frame.binding.scrollTop),
  tooltip(frame, key, focus) {
    const rowKey = focus ? key : inspectedRow(key);
    const payload = rowKey ? findMeterTooltip(frame.model, rowKey) : null;
    return payload && rowKey ? { rowKey, payload } : null;
  },
  structure({ model, layout, exactPlayback }) {
    return {
      meta: {
        empty: model.empty ?? null,
        emptyDetail: model.emptyDetail ?? null,
        emptyKind: model.emptyKind ?? 'empty',
        ...(exactPlayback && model.emptyKind === 'unavailable' ? { playbackUnavailable: true } : {}),
        summaryText: model.summaryText ?? null,
        notes: model.notes ?? [],
        warnings: model.warnings ?? [],
        layout: model.layout,
      },
      nav: deriveMeterNav(model, layout.itemBands),
      extent: { width: layout.contentWidth, height: layout.contentHeight },
    };
  },
  mirror: frame => deriveMeterMirror(frame.model),
  audit: frame => deriveMeterAudit(frame.model),
  visibleArt({ layout, binding, surface }) {
    const visTop = binding.scrollTop - 40;
    const visBottom = binding.scrollTop + surface.height + 40;
    const items: ArtUrlInput[] = [];
    for (const block of layout.blocks) {
      if (block.kind === 'rule' || block.kind === 'header') continue;
      if (block.y + block.height < visTop || block.y > visBottom) continue;
      if (block.kind === 'chip-line') {
        if (block.y + 22 >= visTop && block.y <= visBottom) items.push(block.ownerFlag.result);
        for (const placed of block.chips) {
          if (placed.y + placed.height >= visTop && placed.y <= visBottom) items.push(placed.chip.targetFlag.result);
        }
      } else if (layout.mode === 'ciphers') {
        if (block.row.pair) items.push(block.row.pair.ownerFlag.result, block.row.pair.targetFlag.result);
      } else if (layout.mode !== 'columns') {
        if (block.row.art) {
          if (!block.row.art.idle) items.push(block.row.art.result);
        } else if (block.row.flag) {
          items.push(block.row.flag.result);
        }
      }
    }
    return collectArtUrls(items);
  },
};
