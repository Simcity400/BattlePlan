import { fitLabelWidth } from '../../charts/labels.ts';
import { measureCanvasText } from '../../charts/textWidth.ts';
import { mixRgb, parseColorAlpha, rgbaRgb } from '../../shell/appearance/color.ts';
import { sameFieldValue } from '../laneRuntime.ts';
import type { LaneBinding, LaneFamily, LaneFrame } from '../laneRuntime.ts';
import { hitHeatMatrix, layoutHeatMatrix, matrixWindow, type HeatMatrixLayout } from './matrixLayout.ts';
import {
  deriveMatrixAudit,
  deriveMatrixMirror,
  deriveMatrixTooltip,
  matrixCellKey,
  parseMatrixCellKey,
  matrixCellAt,
  type HeatMatrixModel,
  type MatrixAxisEntity,
  type MatrixCell,
} from './matrixModel.ts';
import { collectVisibleMatrixArt, drawHeatMatrix, matrixValuePaint, type MatrixValuePaint } from './matrixPainter.ts';

export interface FamilyHeatMatrixBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'heat-matrix';
  readonly width: number;
  readonly height: number;
  readonly scrollLeft: number;
  readonly reducedMotion?: boolean;
  readonly pauseFlush?: number;
}

type HeatMatrixFrame = LaneFrame<FamilyHeatMatrixBinding, HeatMatrixModel, HeatMatrixLayout> & {
  readonly playbackPaint?: ReadonlyMap<number, MatrixValuePaint>;
};

function sameEntity(first: MatrixAxisEntity, second: MatrixAxisEntity): boolean {
  return first.id === second.id
    && first.holder !== null
    && first.holder === second.holder
    && first.label === second.label
    && first.shortLabel === second.shortLabel
    && first.nameMissing === second.nameMissing
    && first.tag === second.tag
    && first.color === second.color
    && sameFieldValue(first.flag, second.flag)
    && sameFieldValue(first.group ?? null, second.group ?? null);
}

function sameCellShape(first: MatrixCell, second: MatrixCell): boolean {
  if (first.kind !== second.kind) return false;
  if (first.kind === 'value' && second.kind === 'value') {
    return (first.mark ?? 'fill') === (second.mark ?? 'fill') && first.scale === second.scale
      && (first.color === undefined) === (second.color === undefined);
  }
  if (first.kind === 'empty' && second.kind === 'empty') return first.mark === second.mark && first.label === second.label;
  if (first.kind === 'diagonal' && second.kind === 'diagonal') return Boolean(first.outlined) === Boolean(second.outlined);
  return false;
}

const compatibleRows = new WeakMap<HeatMatrixModel, WeakMap<HeatMatrixModel, Map<number, boolean> | null>>();

function rowChecks(current: HeatMatrixModel, next: HeatMatrixModel): Map<number, boolean> | null {
  let pairs = compatibleRows.get(current);
  if (!pairs) compatibleRows.set(current, pairs = new WeakMap());
  const held = pairs.get(next);
  if (held !== undefined) return held;
  const compatible = !current.partial && !next.partial && current.shape === next.shape && current.ramp === next.ramp
    && sameFieldValue(current.scale, next.scale) && sameFieldValue(current.legend, next.legend)
    && current.margin?.header === next.margin?.header
    && current.rows.length === next.rows.length && current.columns.length === next.columns.length
    && current.rows.every((row, i) => row.id === next.rows[i]!.id)
    && current.columns.every((column, i) => sameEntity(column, next.columns[i]!));
  const checks = compatible ? new Map<number, boolean>() : null;
  pairs.set(next, checks);
  return checks;
}

function compatibleRow(current: HeatMatrixModel, next: HeatMatrixModel, row: number): boolean {
  const first = current.rows[row]!;
  const second = next.rows[row]!;
  if (first.partial || second.partial || !sameEntity(first, second)) return false;
  if (current.margin?.cell(row).kind !== next.margin?.cell(row).kind) return false;
  for (let column = 0; column < current.columns.length; column++) {
    if (!sameCellShape(matrixCellAt(current, row, column), matrixCellAt(next, row, column))) return false;
  }
  return true;
}

function blendPaint(from: MatrixValuePaint, to: MatrixValuePaint, fraction: number): MatrixValuePaint | undefined {
  let color = from.color;
  if (from.color !== to.color) {
    const start = parseColorAlpha(from.color);
    const end = parseColorAlpha(to.color);
    if (start && end) {
      const alpha = start.alpha * (1 - fraction) + end.alpha * fraction;
      color = rgbaRgb(mixRgb(start.rgb, end.rgb, alpha ? end.alpha * fraction / alpha : fraction), alpha);
    }
  }
  const ring = from.fraction !== undefined && to.fraction !== undefined && Number.isFinite(from.fraction) && Number.isFinite(to.fraction)
    ? from.fraction + (to.fraction - from.fraction) * fraction : from.fraction;
  if (color !== from.color || ring !== from.fraction) return { color, fraction: ring };
}

function matrixMotion(
  frame: HeatMatrixFrame,
  next: HeatMatrixModel,
  fraction: number,
  nextLayout: () => HeatMatrixLayout,
): HeatMatrixFrame | false | null {
  const current = frame.model;
  if (current === next) return false;
  const checks = rowChecks(current, next);
  if (!checks || !sameFieldValue(frame.layout, nextLayout())) return null;
  const { firstRow, endRow, firstCol, endCol } = shown(frame);
  const playbackPaint = new Map<number, MatrixValuePaint>();
  let incompatible = false;
  for (let row = firstRow; row < endRow; row++) {
    let compatible = checks.get(row);
    if (compatible === undefined) checks.set(row, compatible = compatibleRow(current, next, row));
    if (!compatible) {
      incompatible = true;
      continue;
    }
    for (let column = firstCol; column < endCol; column++) {
      const from = matrixCellAt(current, row, column);
      const to = matrixCellAt(next, row, column);
      if (from.kind !== 'value' || to.kind !== 'value') continue;
      const paint = blendPaint(matrixValuePaint(frame.theme, current.ramp, from), matrixValuePaint(frame.theme, next.ramp, to), fraction);
      if (paint) playbackPaint.set(row * current.columns.length + column, paint);
    }
  }
  return playbackPaint.size ? { ...frame, playbackPaint } : incompatible ? null : false;
}

export function widestNames(
  ctx: { font: string; measureText(text: string): { width: number } },
  font: string,
  rows: readonly { readonly label: string; readonly trailing?: string }[],
): { readonly name: number; readonly trailing: number } {
  const sample = rows.slice(0, 60);
  const measure = (text: string) => measureCanvasText(ctx as Parameters<typeof measureCanvasText>[0], text, font);
  const name = fitLabelWidth(sample, row => measure(row.label), 0, Number.MAX_SAFE_INTEGER);
  const trailing = fitLabelWidth(sample, row => (row.trailing ? measure(row.trailing) : 0), 0, Number.MAX_SAFE_INTEGER);
  return { name, trailing };
}

const widths = new WeakMap<HeatMatrixModel, { readonly font: string; readonly name: number; readonly trailing: number }>();

function widestOf(model: HeatMatrixModel, font: string, measure: OffscreenCanvasRenderingContext2D): { readonly name: number; readonly trailing: number } {
  const held = widths.get(model);
  if (held && held.font === font) return held;
  const widest = { font, ...widestNames(measure, font, model.rows) };
  widths.set(model, widest);
  return widest;
}

const hoveredCellOf = (inspect: string | null) => parseMatrixCellKey(inspect?.startsWith('cell:') ? inspect.slice(5) : null);

const windows = new WeakMap<HeatMatrixLayout, { readonly scrollLeft: number; readonly scrollTop: number; readonly layout: HeatMatrixLayout }>();

function shown(frame: { readonly model: HeatMatrixModel; readonly layout: HeatMatrixLayout; readonly binding: { readonly scrollLeft: number; readonly scrollTop: number } }): HeatMatrixLayout {
  const { scrollLeft, scrollTop } = frame.binding;
  const held = windows.get(frame.layout);
  if (held && held.scrollLeft === scrollLeft && held.scrollTop === scrollTop) return held.layout;
  const layout = { ...frame.layout, ...matrixWindow(frame.layout, scrollLeft, scrollTop, frame.model.rows.length, frame.model.columns.length) };
  windows.set(frame.layout, { scrollLeft, scrollTop, layout });
  return layout;
}

export const heatMatrixLane: LaneFamily<FamilyHeatMatrixBinding, HeatMatrixModel, HeatMatrixLayout> = {
  family: 'heat-matrix',
  boundary: () => Infinity,
  redraw: () => Infinity,
  playback: {
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: (_model, form) => form === true,
    unavailable: model => model.emptyKind === 'unavailable' || model.refused !== undefined,
    frame: matrixMotion,
  },
  status: model => (model.refused !== undefined ? { refused: model.refused } : model.emptyKind === 'unavailable' ? 'picture' : 'scene'),
  view: [],
  layout(model, _binding, surface, theme, measure) {
    const widest = widestOf(model, `500 ${theme.fontSize.small}px ${theme.font}`, measure);
    return layoutHeatMatrix({
      width: surface.width,
      height: surface.height,
      scrollLeft: 0,
      scrollTop: 0,
      rows: model.rows,
      columns: model.columns,
      legend: model.legend,
      widestRowName: widest.name > 0 ? widest.name : undefined,
      widestTrailing: widest.trailing > 0 ? widest.trailing : undefined,
      shape: model.shape,
      margin: model.margin !== undefined,
    });
  },
  paint(ctx, frame: HeatMatrixFrame) {
    drawHeatMatrix(ctx, {
      model: frame.model,
      layout: shown(frame),
      theme: frame.theme,
      scrollLeft: frame.binding.scrollLeft,
      scrollTop: frame.binding.scrollTop,
      hoveredCell: hoveredCellOf(frame.inspect),
      focusedCell: parseMatrixCellKey(frame.binding.focusedKey ?? null),
      ...(frame.playbackPaint ? { playbackPaint: frame.playbackPaint } : {}),
      artCache: frame.art,
    });
    return false;
  },
  hit(frame, point) {
    const columns = frame.model.columns.length;
    const hit = hitHeatMatrix(point[0], point[1], frame.binding.scrollLeft, frame.binding.scrollTop, frame.layout, frame.model.rows.length, columns);
    if (!hit) return null;
    if (hit.kind === 'cell') return `cell:${hit.row}:${hit.column}`;
    if (hit.kind === 'margin') return `cell:${hit.row}:${columns}`;
    return null;
  },
  tooltip(frame, key, focus) {
    const cell = focus ? parseMatrixCellKey(key) : hoveredCellOf(key);
    if (!cell) return null;
    const payload = deriveMatrixTooltip(frame.model, cell.row, cell.column);
    if (!payload) return null;
    const isMargin = cell.column === frame.model.columns.length;
    const fixedHour = isMargin
      ? (payload.hour !== undefined && payload.hour !== frame.model.hour ? payload.hour : undefined)
      : (frame.model.dataHour ?? (payload.hour !== undefined && payload.hour !== frame.model.hour ? payload.hour : undefined));
    return { rowKey: matrixCellKey(cell.row, cell.column), payload, ...(fixedHour !== undefined ? { hour: fixedHour } : {}) };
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
      },
      extent: {
        totalWidth: layout.totalWidth,
        totalHeight: layout.totalHeight,
        cellSize: layout.cellSize,
        cellWidth: layout.cellWidth,
        gridLeft: layout.gridLeft,
        gridTop: layout.gridTop,
        marginWidth: layout.marginWidth,
        margin: model.margin ? model.margin.header : null,
        rows: model.rows,
        columns: model.columns,
      },
    };
  },
  mirror: frame => {
    const window = shown(frame);
    return deriveMatrixMirror(frame.model, window.firstRow, window.endRow, window.firstCol, window.endCol);
  },
  audit: frame => {
    const window = shown(frame);
    return deriveMatrixAudit(frame.model, { firstRow: window.firstRow, endRow: window.endRow, firstCol: window.firstCol, endCol: window.endCol });
  },
  visibleArt: frame => collectVisibleMatrixArt(frame.model, shown(frame)),
};
