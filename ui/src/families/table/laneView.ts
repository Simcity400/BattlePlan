import { canvasMeasureText, measureCanvasText } from '../../charts/textWidth.ts';
import { sectionOf } from '../../dashboard/follow/liveCells.ts';
import { behindBarWidth, BEHIND_BAR_HEIGHT, BEHIND_BAR_MAX_WIDTH, BEHIND_BAR_OFFSET, contextWidgetKey } from '../../draw/kit.ts';
import { collectArtUrls, type ArtUrlInput } from '../art/provider.ts';
import type { LaneArtCache } from '../art/laneCache.ts';
import type { FamilyAuditRow } from '../auditRow.ts';
import type { Surface } from '../../draw/lane.ts';
import type { FamilyTheme } from '../contract.ts';
import type { LaneBinding, LaneFamily, LaneFrame, LaneStep } from '../laneRuntime.ts';
import { sameFieldValue } from '../laneRuntime.ts';
import type { MotionSampleDiagnostic } from '../motion.ts';
import { playbackRowWindow, type PaintedPlaybackRow } from '../playbackRows.ts';
import { compareValues, valueNumber, type Value } from '../value.ts';
import { formatScalar, formatValueState, valueStateProps } from '../valueFormat.ts';
import { behindEndpoint, cellShapePair, drawsBehindBar, drawsPlainTrack, trackEndpoint, treeLevelsOf, type TablePlaybackFills } from './cellPainters.ts';
import { buildColumnLayouts, computeRowLayout, END_NOTE_HEIGHT, extentTop, layoutFamilyTable, measureFixedColumnWidths, rowExtents, tableRowWindow, treeColumnOf, type FamilyColumnLayout, type FamilyTableLayout, type RowExtents, type RowLayoutGeometry } from './layout.ts';
import {
  cellBarFraction,
  computeColumnMaxima,
  deriveTableAudit,
  deriveTableMirror,
  deriveTableTooltip,
  hasCompleteBarMaximum,
  keepsProductOrder,
  nextTableChange,
  resolveCellPaintModel,
  resolveTableRows,
  resolveTableRowsIncremental,
  sortValueOf,
  tableRank,
  updateColumnMaximaIncremental,
  type FlatTableRow,
  type TableCell,
  type TableCellFlag,
  type TableColumnSpec,
  type TableFillPlayback,
  type TableModel,
  type TableRow,
} from './model.ts';
import { barPixels, barPixelSpan, collectVisibleGlidingArt, collectVisibleTableArt, createTablePicture, drawFamilyTable, drawPaneFrame, glideDurationForSpeed, hasGlideCrossing, hitFamilyTable, hitPanes, NO_GLIDE, rankHoldForSpeed, tableGlide, type FamilyTablePicture, type TableGlide } from './painter.ts';
import { combinedPaneGeometry, combinedPaneRows, paneGeometry, panesHeight, paneScroll, paneTitleText, resolvePanes, visiblePaneRange, type ResolvedPane } from './panes.ts';
import { CELL_INSET, glideOffset, MEDIA_ROW_HEIGHT, ROW_HEIGHT, rankMarkers, showsIcon, type GlideOffset, type RankMarker, type TableSettings } from './settings.ts';

export interface FamilyTableBinding<TOptions = unknown> extends LaneBinding<TOptions> {
  readonly family: 'table';
  readonly settings: TableSettings;
  readonly width: number;
  readonly height: number;
  readonly scrollLeft: number;
  readonly expanded?: Readonly<Record<string, boolean>>;
  readonly reducedMotion?: boolean;
  readonly pauseFlush?: number;
}

const TEXT_SAMPLE_ROWS = 40;

interface TableShape {
  readonly model: TableModel;
  readonly options: unknown;
  readonly settings: TableSettings;
  readonly expanded: unknown;
  readonly width: number;
  readonly height: number;
  readonly dpr: number;
  readonly theme: FamilyTheme;
  readonly measureText: (text: string, font: string) => number;
  readonly flatRows: readonly FlatTableRow[];
  readonly rowIndex: Map<string, number>;
  readonly hasGroups: boolean;
  readonly incremental: boolean;
  readonly hasTree: boolean;
  readonly treeLevels: number | readonly number[];
  readonly panes: readonly ResolvedPane[] | null;
  readonly paneGeom: ReturnType<typeof paneGeometry> | null;
  readonly paneSpans: ReturnType<typeof combinedPaneGeometry> | null;
  readonly paneStarts: readonly number[];
  readonly rankShown: boolean;
  readonly rankMarkersOn: boolean;
  readonly rankWidth: number;
  readonly widthKey: string;
  readonly samples: Record<string, string[]>;
  readonly measuredWidths: Record<string, number>;
  readonly fixedWidths: Record<string, number>;
  readonly heldWidths: boolean;
  readonly allLayouts: FamilyColumnLayout[];
  readonly columns: FamilyTableLayout;
  readonly rowHeightMode: 'standard' | 'media';
  readonly rowHeight: number;
  readonly rowGeom: RowLayoutGeometry | null;
  readonly variableHeightCount: number;
  readonly windowOffset: number;
  readonly totalCount: number;
  readonly totalHeight: number;
  readonly extents: RowExtents | null;
  readonly maxima: Map<string, number>;
  readonly maximaCols: string;
  readonly rowAuditCache: WeakMap<TableRow, { readonly sig: string; readonly rows: readonly FamilyAuditRow[] }>;
  readonly sortSig: string;
  readonly orderKeys: readonly string[];
}

interface TableMotion {
  readonly markers: ReadonlyMap<string, RankMarker>;
  readonly expiries: readonly number[];
  readonly glide: TableGlide;
  readonly glideEnd: number;
}

interface TableLayout {
  readonly shape: TableShape;
  readonly localScrollTop: number;
  readonly scrollLeft: number;
  readonly rowWindow: { readonly first: number; readonly count: number };
  readonly shownWindows: readonly { readonly first: number; readonly count: number }[];
  readonly tops: (index: number) => number;
  readonly heights: (index: number) => number;
  readonly focusedIndex: number;
  readonly height: number;
  readonly visibleRows: readonly { readonly first: number; readonly count: number }[];
  readonly visibleColumns: readonly FamilyColumnLayout[] | null;
  readonly visibleColumnStarts: readonly number[] | null;
}

type TableFrame = LaneFrame<FamilyTableBinding, TableModel, TableLayout> & {
  readonly playbackFills?: TablePlaybackFills;
  readonly playbackRows?: readonly (readonly PaintedPlaybackRow[])[];
};

interface PaintedTable {
  readonly width: number;
  readonly height: number;
  art: number;
  artStates?: readonly (readonly [string, unknown])[];
  readonly list: FamilyTablePicture[];
  still?: TableLayout;
  inspect?: string | null;
  selected?: string | null;
  focused?: string | null;
  dpr?: number;
}

const pictures = new WeakMap<object, PaintedTable>();

function picturesFor(ctx: OffscreenCanvasRenderingContext2D, surface: Surface, art: number): PaintedTable {
  const width = surface.width * surface.dpr;
  const height = surface.height * surface.dpr;
  const key = contextWidgetKey(ctx);
  let held = pictures.get(key);
  if (!held || held.width !== width || held.height !== height) pictures.set(key, held = { width, height, art, list: [] });
  else held.art = art;
  return held;
}

function widthConfigOf(columns: readonly TableColumnSpec[], settings: TableSettings, theme: FamilyTheme, hideHeader: boolean): string {
  return JSON.stringify([
    hideHeader,
    settings.sort.column,
    theme.font,
    theme.fontSize.small,
    theme.fontSize.body,
    settings.order,
    columns.map(c => {
      const own = settings.columns[c.key];
      return [c.key, c.label, c.as, own?.show ?? true, own?.as ?? '', own?.width ?? null, c.numeric ? 1 : 0, c.cellKind ?? ''];
    }),
  ]);
}

function textSamples(columns: readonly { readonly key: string; readonly numeric?: boolean; readonly widest?: readonly string[] }[], rows: readonly FlatTableRow[]): Record<string, string[]> {
  const samples: Record<string, string[]> = {};
  const limit = Math.min(rows.length, TEXT_SAMPLE_ROWS);
  for (const column of columns) {
    if (column.numeric || column.widest?.length) continue;
    const list: string[] = [];
    for (let i = 0; i < limit; i++) {
      const item = rows[i]!;
      if (item.kind !== 'data') continue;
      const cell = item.row.cells[column.key];
      if (!cell) continue;
      const val = cell.value.kind === 'known' ? String(cell.value.value) : '';
      if (val) list.push(val);
    }
    samples[column.key] = list;
  }
  return samples;
}

function flagCounts(columns: readonly { readonly key: string; readonly display?: string }[], rows: readonly FlatTableRow[]): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const column of columns) {
    if (column.display !== 'flagName' && column.display !== 'flag') continue;
    let most = 0;
    for (let i = 0; i < rows.length; i++) {
      const item = rows[i]!;
      if (item.kind === 'data') most = Math.max(most, item.row.cells[column.key]?.flags?.length ?? 0);
    }
    if (most > 1) counts[column.key] = most;
  }
  return counts;
}

interface MeasuredRow {
  readonly key: string;
  readonly height: number;
}

interface HeightBasis {
  readonly options: unknown;
  readonly settings: TableSettings;
  readonly expanded: unknown;
  readonly width: number;
  readonly theme: FamilyTheme;
  readonly rowHeight: number;
  readonly totalCount: number;
}

const heightMemories = new WeakMap<object, { readonly basis: HeightBasis; readonly rows: ReadonlyMap<number, MeasuredRow> }>();

function heldHeights(owner: object, basis: HeightBasis, rows: readonly FlatTableRow[], windowOffset: number): ReadonlyMap<number, MeasuredRow> | null {
  const held = heightMemories.get(owner);
  if (!held || !(Object.keys(basis) as (keyof HeightBasis)[]).every(key => held.basis[key] === basis[key])) return null;
  const end = windowOffset + rows.length;
  for (const [ordinal, row] of held.rows) {
    if (ordinal < windowOffset || ordinal >= end) continue;
    const at = rows[ordinal - windowOffset]!;
    if (at.kind !== 'loading' && at.key !== row.key) return null;
  }
  return held.rows;
}

function rememberHeights(
  owner: object,
  basis: HeightBasis,
  held: ReadonlyMap<number, MeasuredRow> | null,
  rows: readonly FlatTableRow[],
  rowGeom: RowLayoutGeometry | null,
  windowOffset: number,
): Map<number, MeasuredRow> {
  const memory = new Map<number, MeasuredRow>();
  const end = windowOffset + rows.length;
  if (held) for (const [ordinal, row] of held) if (ordinal < windowOffset || ordinal >= end) memory.set(ordinal, row);
  for (let i = 0; i < rows.length; i++) {
    const kept = rows[i]!.kind === 'loading' ? held?.get(windowOffset + i) : undefined;
    const height = rowGeom ? rowGeom.heights[i]! : basis.rowHeight;
    if (kept) memory.set(windowOffset + i, kept);
    else if (height !== basis.rowHeight) memory.set(windowOffset + i, { key: rows[i]!.key, height });
  }
  heightMemories.set(owner, { basis, rows: memory });
  return memory;
}

function holdColumnWidths(measured: Record<string, number>, previous: Record<string, number>): Record<string, number> {
  let held = previous;
  for (const key of Object.keys(measured)) {
    const width = measured[key]!;
    if (width <= previous[key]!) continue;
    if (held === previous) held = { ...previous };
    held[key] = width;
  }
  return held;
}

function artAppearance(art: TableCell['art']) {
  return art?.status === 'ready' ? [art.url, art.frame] : art?.status;
}

function flagAppearance(flag: TableCellFlag) {
  return [flag.tag, flag.artName, flag.artKey, artAppearance(flag.art), flag.dimmed, flag.separator, flag.label, flag.note, flag.muted];
}

const READOUT_KINDS: ReadonlySet<string | undefined> = new Set([
  undefined, 'standard', 'item', 'country', 'numeric', 'outOf', 'track', 'date', 'skill', 'stockpileNet', 'stockpileSum', 'stockpileBalance',
]);
const CELL_FIELDS_OUTSIDE_LABELS: ReadonlySet<string> = new Set<keyof TableCell>([
  'value', 'secondaryValue', 'bar', 'maximum', 'barScaleUnproven', 'sortValue', 'tooltipRows', 'tooltipLabel',
  'art', 'unitArt', 'flags', 'heading', 'icons',
]);

function barCellStructure(cell: TableCell, column: FamilyColumnLayout, shape: boolean) {
  const kind = column.cellKind;
  const readout = cell.statusKind === undefined && ((column.numeric === true && READOUT_KINDS.has(kind))
    || column.headerGroup?.kind === 'pair'
    || shape && (kind === 'twoWay' || kind === 'shaded' || kind === 'share' || kind === 'winRate' || kind === 'stockpileNet'));
  const labels: Record<string, unknown> = {};
  for (const key in cell) {
    if (CELL_FIELDS_OUTSIDE_LABELS.has(key) || (key === 'subtext' && cell.subtextIsReadout)
      || (key === 'stockpile' && (kind === 'stockpileNet' || kind === 'stockpileSum' || kind === 'stockpileBalance'))
      || (key === 'pair' && column.headerGroup?.kind === 'pair')
      || (shape && (key === 'splitBar'
        || key === 'blank' && kind === 'shaded' || key === 'format' && (kind === 'share' || kind === 'shaded')))) continue;
    labels[key] = cell[key as keyof TableCell];
  }
  const heading = cell.heading && [cell.heading.text, cell.heading.note, flagAppearance(cell.heading.flag)];
  const icons = cell.icons?.map(icon => [icon.name, icon.count, artAppearance(icon.art)]);
  return [
    readout ? undefined : [cell.value, cell.secondaryValue, cell.bar?.fraction], cell.bar?.alert, labels,
    artAppearance(cell.art), artAppearance(cell.unitArt), cell.flags?.map(flagAppearance), heading, icons,
  ];
}

function buildBarRowStructure(shape: TableShape): FillStructure | null {
  const { flatRows, panes, paneStarts } = shape;
  const heights = (shape.paneSpans ?? shape.rowGeom)?.heights;
  const columns = shape.columns.columns;
  const shaped = new Set(shape.model.fillPlayback?.shapeColumns);
  const groups: FlatTableRow[] = [];
  const byKey: Record<string, unknown> = Object.create(null);
  let paneIndex = -1;
  for (let index = 0; index < flatRows.length; index++) {
    const item = flatRows[index]!;
    if (item.kind === 'group-header') {
      if (index === paneStarts[paneIndex + 1]) paneIndex++;
      groups.push(item);
    } else if (item.kind === 'data') {
      const { row } = item;
      const labels = columns.map(column => {
        const cell = row.cells[column.key];
        return cell && barCellStructure(cell, column, shaped.has(column.key));
      });
      byKey[item.key] = [item.name, item.level, item.parent, item.isTreeGroup, item.isOpen, item.childCount, row.group,
        heights?.[index], row.pageGroup, row.pageParent, row.detailColumn, row.detailEnd, row.muted,
        item.showDate, item.isDayEnd, item.isLiveEnd, item.isTotal, panes?.[paneIndex]?.key, labels];
    } else {
      return null;
    }
  }
  return { fields: [groups, byKey, panes?.map(pane => [pane.key, pane.title])] };
}

const barRowStructures = new WeakMap<TableShape, FillStructure | null>();

function barRowStructure(shape: TableShape): FillStructure | null {
  const kept = barRowStructures.get(shape);
  if (kept !== undefined) return kept;
  const structure = buildBarRowStructure(shape);
  barRowStructures.set(shape, structure);
  return structure;
}

const provenBarMaxima = new WeakMap<TableShape, Map<string, boolean>>();

function provesBarMaximum(shape: TableShape, column: FamilyColumnLayout): boolean {
  let columns = provenBarMaxima.get(shape);
  if (!columns) provenBarMaxima.set(shape, columns = new Map());
  let complete = columns.get(column.key);
  if (complete === undefined) {
    complete = hasCompleteBarMaximum(shape.flatRows, column.key, column.cellKind === 'shaded');
    columns.set(column.key, complete);
  }
  return complete;
}

function shapeOf(model: TableModel, binding: FamilyTableBinding, theme: FamilyTheme, surface: Surface, measure: OffscreenCanvasRenderingContext2D, step: LaneStep<TableModel, TableLayout>): TableShape {
  const prev = step.previousLayout?.shape ?? null;
  const { width, height, dpr } = surface;
  const playing = step.speed > 0;
  const settings = binding.settings;
  const expanded = binding.expanded;
  const sameSurface = prev !== null && prev.width === width && prev.height === height && prev.dpr === dpr && (prev.theme === theme || sameFieldValue(prev.theme, theme));
  if (prev && prev.model === model && prev.options === binding.options && prev.settings === settings && prev.expanded === expanded && sameSurface && (playing || !prev.heldWidths)) return prev;
  const sortSig = `${settings.sort.column}\u0000${settings.sort.direction}`;
  const sameSettings = prev !== null && (prev.settings === settings || sameFieldValue(prev.settings, settings));
  const sameExpanded = prev !== null && (prev.expanded === expanded || sameFieldValue(prev.expanded, expanded));
  const sameView = sameSettings && sameExpanded && (prev.options === binding.options || sameFieldValue(prev.options, binding.options));
  const inc = sameView && step.previous?.layout.shape === prev && prev.model !== model && model.changedKeys !== undefined && !prev.hasGroups && !prev.panes && model.panes === undefined
    ? resolveTableRowsIncremental(prev.model, prev.flatRows, prev.rowIndex, model, settings)
    : null;
  const rowHeightMode = model.rowHeightMode ?? 'standard';
  let flatRows: readonly FlatTableRow[];
  let rowIndex: Map<string, number>;
  let hasGroups = false;
  let variableHeightCount = 0;
  let panes: readonly ResolvedPane[] | null = null;
  const isVariableRow = (item: FlatTableRow): boolean =>
    item.kind !== 'data' || item.level > 1 || item.isLiveEnd === true || item.row.detailColumn !== undefined;
  if (inc) {
    flatRows = inc.flatRows;
    rowIndex = inc.rowIndex;
    variableHeightCount = prev!.variableHeightCount;
    if (model.changedKeys) {
      for (const key of model.changedKeys) {
        const oldAt = prev!.rowIndex.get(key);
        const newAt = rowIndex.get(key);
        const oldVar = oldAt !== undefined && isVariableRow(prev!.flatRows[oldAt]!);
        const newVar = newAt !== undefined && isVariableRow(flatRows[newAt]!);
        if (oldVar && !newVar) variableHeightCount--;
        else if (!oldVar && newVar) variableHeightCount++;
      }
    }
  } else {
    panes = model.panes ? resolvePanes(model, settings, expanded, rowHeightMode) : null;
    flatRows = panes ? combinedPaneRows(panes) : resolveTableRows(model, settings, expanded);
    rowIndex = new Map();
    for (let i = 0; i < flatRows.length; i++) {
      const item = flatRows[i]!;
      if (item.kind === 'group-header') {
        hasGroups = true;
        variableHeightCount++;
      } else if (item.kind !== 'data') {
        variableHeightCount++;
        if (item.kind === 'gap' || item.kind === 'refused') rowIndex.set(item.key, i);
      } else {
        if (item.level > 1 || item.isLiveEnd === true || item.row.detailColumn !== undefined) variableHeightCount++;
        rowIndex.set(item.key, i);
      }
    }
  }
  const hasVariableHeights = variableHeightCount > 0;
  const { shown: rankShown, markers: rankMarkersOn, width: rankWidth } = tableRank(model, settings);
  const paneGeom = panes ? paneGeometry(width, panes.length) : null;
  const paneStarts: number[] = [];
  if (panes) for (let p = 0, at = 0; p < panes.length; at += panes[p]!.rows.length + 1, p++) paneStarts.push(at);
  const layoutWidth = paneGeom ? paneGeom.width : width;
  const baseCols = buildColumnLayouts(model.columns, settings);
  const samples = textSamples(baseCols, flatRows);
  const flags = flagCounts(baseCols, flatRows);
  const widthKey = `${widthConfigOf(model.columns, settings, theme, model.hideHeader === true)}${JSON.stringify(flags)}`;
  const measureText = canvasMeasureText(measure);
  const sameColumns = prev !== null && sameFieldValue(prev.model.columns, model.columns);
  const measuredWidths = prev && sameColumns && prev.widthKey === widthKey && sameFieldValue(prev.samples, samples)
    ? prev.measuredWidths
    : measureFixedColumnWidths(baseCols, settings, theme, measureText, samples, { hideHeader: model.hideHeader === true, flags });
  const fixedWidths = prev && playing && sameView && sameSurface && sameColumns && prev.model.hideHeader === model.hideHeader
      && (prev.paneGeom?.width ?? prev.width) === layoutWidth
    ? holdColumnWidths(measuredWidths, prev.fixedWidths) : measuredWidths;
  const heldWidths = fixedWidths !== measuredWidths && Object.keys(fixedWidths).some(key => fixedWidths[key] !== measuredWidths[key]);
  const allLayouts = prev && sameSettings && prev.fixedWidths === fixedWidths && sameColumns
    ? prev.allLayouts : buildColumnLayouts(model.columns, settings, fixedWidths);
  const columns = prev && prev.allLayouts === allLayouts && (prev.paneGeom?.width ?? prev.width) === layoutWidth &&
    prev.rankShown === rankShown && prev.rankWidth === rankWidth && prev.model.rhythm === model.rhythm
    ? prev.columns : layoutFamilyTable(allLayouts, Math.max(1, layoutWidth), { rankShown, rankWidth, rhythm: model.rhythm });
  const rowHeight = rowHeightMode === 'media' ? MEDIA_ROW_HEIGHT[settings.density] : ROW_HEIGHT[settings.density];
  const windowOffset = panes ? 0 : (model.windowOffset ?? 0);
  const totalCount = panes ? flatRows.length : Math.max(windowOffset + flatRows.length, model.totalRows ?? flatRows.length);
  const basis: HeightBasis = { options: binding.options, settings, expanded, width, theme, rowHeight, totalCount };
  const heldRows = panes ? null : heldHeights(measure, basis, flatRows, windowOffset);
  const rowGeom = hasVariableHeights ? computeRowLayout(flatRows, settings.density, rowHeightMode,
    { width, columns: columns.columns, theme, measure: measureText }, heldRows ? index => heldRows.get(windowOffset + index)?.height : undefined) : null;
  const localTotal = panes ? panesHeight(panes) : rowGeom ? rowGeom.totalHeight : flatRows.length * rowHeight;
  const heightMemory = panes ? new Map<number, MeasuredRow>() : rememberHeights(measure, basis, heldRows, flatRows, rowGeom, windowOffset);
  const extents = rowExtents(rowHeight, [...heightMemory].map(([ordinal, row]) => [ordinal, row.height] as const));
  const totalHeight = panes ? localTotal : extentTop(extents, rowHeight, totalCount) + (model.endNote ? END_NOTE_HEIGHT : 0);
  let maximaCols = '';
  for (const col of columns.columns) if (col.numeric) maximaCols += `${col.key}:${col.display}|`;
  const maxima = inc && prev && prev.maximaCols === maximaCols && model.changedKeys
    ? (model.changedKeys.size === 0
      ? prev.maxima
      : updateColumnMaximaIncremental(prev.maxima, prev.flatRows, prev.rowIndex, flatRows, rowIndex, columns.columns, model.changedKeys))
    : computeColumnMaxima(flatRows, columns.columns);
  const dataKeys = flatRows.filter(item => item.kind === 'data').map(item => item.key);
  const treeLevels = inc && prev ? prev.treeLevels : panes ? panes.map(pane => treeLevelsOf(pane.rows)) : treeLevelsOf(flatRows);
  const paneSpans = panes ? combinedPaneGeometry(panes) : null;
  const shape: TableShape = {
    model, options: binding.options, settings, expanded, width, height, dpr, theme, measureText,
    flatRows, rowIndex, hasGroups, incremental: inc !== null,
    treeLevels, hasTree: inc === null && (typeof treeLevels === 'number' ? treeLevels !== 0 : treeLevels.some(levels => levels !== 0)),
    panes, paneGeom, paneSpans, paneStarts, rankShown, rankMarkersOn, rankWidth,
    widthKey, samples, measuredWidths, fixedWidths, heldWidths, allLayouts, columns, rowHeightMode, rowHeight, rowGeom, variableHeightCount,
    windowOffset, totalCount, totalHeight, extents, maxima, maximaCols,
    rowAuditCache: inc && prev ? prev.rowAuditCache : new WeakMap(),
    sortSig, orderKeys: dataKeys,
  };
  return shape;
}

function layoutTable(model: TableModel, binding: FamilyTableBinding, surface: Surface, theme: FamilyTheme, measure: OffscreenCanvasRenderingContext2D, _hour: number, step: LaneStep<TableModel, TableLayout>): TableLayout {
  const shape = shapeOf(model, binding, theme, surface, measure, step);
  const { panes, rowGeom, rowHeight, flatRows } = shape;
  const windowTop = panes ? 0 : extentTop(shape.extents, rowHeight, shape.windowOffset);
  const localScrollTop = Math.max(0, binding.scrollTop - windowTop);
  const focused = binding.focusedKey;
  const focusedIndex = focused ? (shape.rowIndex.get(focused) ?? -1) : -1;
  const previous = step.previousLayout;
  const columnWidth = shape.paneGeom?.width ?? surface.width;
  const left = Math.max(0, Math.min(binding.scrollLeft, shape.columns.totalWidth - columnWidth));
  if (previous?.shape === shape && previous.localScrollTop === localScrollTop && previous.scrollLeft === left && previous.focusedIndex === focusedIndex) return previous;
  const spans = shape.paneSpans;
  const rowWindow = spans ? { first: 0, count: flatRows.length } : tableRowWindow(flatRows.length, rowGeom, rowHeight, localScrollTop, surface.height);
  const shownWindows = panes
    ? panes.flatMap((pane, p) => {
      const [first, last] = visiblePaneRange(pane.geom, pane.rows.length, localScrollTop, surface.height);
      return [{ first: shape.paneStarts[p]!, count: 1 }, { first: shape.paneStarts[p]! + 1 + first, count: last - first }];
    })
    : [rowWindow];
  const tops = (index: number) => (spans ? spans.tops[index]! : (rowGeom ? rowGeom.tops[index]! : index * rowHeight) + windowTop);
  const heights = (index: number) => (spans ? spans.heights[index]! : rowGeom ? rowGeom.heights[index]! : rowHeight);
  const reuseVisibleCols = previous
    && previous.shape.columns === shape.columns
    && previous.shape.settings.barsBehind === shape.settings.barsBehind
    && previous.shape.settings.sort.column === shape.settings.sort.column
    && previous.scrollLeft === left
    && !!previous.shape.panes === !!panes;
  const shownCols = reuseVisibleCols ? null : columnsOnScreen(shape, columnWidth, left);
  const visibleColumns = reuseVisibleCols ? previous.visibleColumns : shownCols?.columns ?? null;
  const visibleColumnStarts = reuseVisibleCols ? previous.visibleColumnStarts : shownCols?.starts ?? null;
  const visibleRows = panes ? shownWindows : [visibleRange(shape, localScrollTop, surface.height)];
  return { shape, localScrollTop, rowWindow, shownWindows, tops, heights, focusedIndex, height: surface.height, visibleRows, visibleColumns, visibleColumnStarts, scrollLeft: left };
}

function isPlaybackBehindColumn(col: FamilyColumnLayout, settings: TableSettings): boolean {
  return !!col.numeric && !drawsPlainTrack(col)
    && (col.cellKind === undefined || col.cellKind === 'numeric' || col.cellKind === 'outOf')
    && drawsBehindBar(col, settings.barsBehind ?? 'all', settings.sort.column);
}

function canSpillLeft(col: FamilyColumnLayout, x: number, width: number, settings: TableSettings): boolean {
  if (col.headerGroup || col.display === 'track' || col.display === 'meterBefore' || col.display === 'meterAfter') return true;
  switch (col.cellKind) {
    case undefined: case 'standard': case 'item': case 'country': case 'numeric': case 'status':
      return !!col.numeric && drawsBehindBar(col, settings.barsBehind ?? 'all', settings.sort.column) && x + col.width - (col.trailInset ?? 0) - CELL_INSET + BEHIND_BAR_OFFSET - BEHIND_BAR_MAX_WIDTH < width;
    default:
      return true;
  }
}

function columnsOnScreen(shape: TableShape, width: number, left: number): { readonly columns: FamilyColumnLayout[]; readonly starts: number[] } | null {
  const layout = shape.columns;
  const shown: FamilyColumnLayout[] = [];
  const starts: number[] = [];
  let inView = 0;
  let x = shape.rankShown && !shape.panes ? shape.rankWidth : 0;
  const pinnedCover = layout.scrollable ? layout.pinnedWidth : 0;
  for (let i = 0; i < layout.columns.length; i++) {
    const col = layout.columns[i]!;
    const pinned = i < layout.pinnedCount;
    const start = pinned ? x : x - left;
    const minLeft = pinned ? 0 : pinnedCover;
    if (col.width > 0 && start + col.width > minLeft) {
      if (start < width) inView++;
      if (start < width || canSpillLeft(col, start, width, shape.settings)) {
        shown.push(col);
        starts.push(start);
      }
    }
    x += col.width;
  }
  return shown.length - inView <= inView ? { columns: shown, starts } : null;
}

interface ModelMotion {
  readonly continuity: number;
  readonly sortSig: string;
  readonly markers: ReadonlyMap<string, RankMarker>;
  readonly expiries: readonly number[];
  readonly glideOverride?: number;
  offsets: ReadonlyMap<string, GlideOffset>;
  glideEnd: number;
}

const EMPTY_OFFSETS: ReadonlyMap<string, GlideOffset> = new Map();
const STILL_MOTION: TableMotion = { markers: new Map(), expiries: [], glide: NO_GLIDE, glideEnd: -Infinity };
const modelMotions = new WeakMap<TableModel, ModelMotion>();
const shapeMotions = new WeakMap<TableShape, { readonly model: ModelMotion; readonly offsets: ReadonlyMap<string, GlideOffset>; readonly motion: TableMotion }>();
const paintedGlides = new WeakMap<TableFrame, { readonly duration: number; readonly glide: TableGlide }>();

function motionOf(frame: TableFrame): TableMotion {
  const shape = frame.layout.shape;
  if (frame.exactPlayback && (!shape.rankMarkersOn || !frame.before)) return STILL_MOTION;
  let mm = modelMotions.get(shape.model);
  if (!mm || mm.continuity !== frame.continuity) {
    mm = frame.exactPlayback && frame.before ? recordedTransition(shape, frame, frame.before) : transition(shape, frame);
    modelMotions.set(shape.model, mm);
  } else if (mm.sortSig !== shape.sortSig) {
    mm = { continuity: frame.continuity, sortSig: shape.sortSig, markers: new Map(), expiries: [], offsets: EMPTY_OFFSETS, glideEnd: -Infinity };
    modelMotions.set(shape.model, mm);
  }
  if (glideDurationForSpeed(frame.speed, frame.binding.reducedMotion === true, frame.binding.motion?.glideDurationMs) <= 0 && mm.offsets.size > 0) {
    mm.offsets = EMPTY_OFFSETS;
    mm.glideEnd = -Infinity;
  }
  const held = shapeMotions.get(shape);
  if (held && held.model === mm && held.offsets === mm.offsets) return held.motion;
  const glide = mm.offsets.size > 0
    ? tableGlide(mm.offsets, shape.flatRows, shape.rowIndex, shape.rowGeom, shape.rowHeight)
    : NO_GLIDE;
  const motion: TableMotion = { markers: mm.markers, expiries: mm.expiries, glide, glideEnd: mm.glideEnd };
  shapeMotions.set(shape, { model: mm, offsets: mm.offsets, motion });
  return motion;
}

const recordedTransitions = new WeakMap<object, { readonly hour: number; readonly sortSig: string; readonly order: readonly string[]; readonly motion: ModelMotion }>();

function recordedTransition(shape: TableShape, frame: TableFrame, before: object): ModelMotion {
  const held = recordedTransitions.get(before);
  if (!held || held.hour !== shape.model.hour || held.motion.continuity !== frame.continuity) {
    const motion = transition(shape, frame);
    recordedTransitions.set(before, { hour: shape.model.hour, sortSig: shape.sortSig, order: shape.orderKeys, motion });
    return motion;
  }
  if (held.sortSig === shape.sortSig && sameFieldValue(held.order, shape.orderKeys)) return held.motion;
  const motion: ModelMotion = { continuity: frame.continuity, sortSig: shape.sortSig, markers: new Map(), expiries: [], offsets: EMPTY_OFFSETS, glideEnd: -Infinity };
  recordedTransitions.set(before, { hour: held.hour, sortSig: shape.sortSig, order: shape.orderKeys, motion });
  return motion;
}

function transition(shape: TableShape, frame: TableFrame): ModelMotion {
  const prevLayout = frame.before?.layout;
  const prev = prevLayout?.shape;
  if (!prev || !prevLayout || prev.sortSig !== shape.sortSig || shape.model.hour <= prev.model.hour) {
    return { continuity: frame.continuity, sortSig: shape.sortSig, markers: new Map(), expiries: [], offsets: EMPTY_OFFSETS, glideEnd: -Infinity };
  }
  const prior = modelMotions.get(prev.model);
  const priorMarkers = prior && prior.sortSig === prev.sortSig ? prior.markers : new Map<string, RankMarker>();
  const priorOffsets = prior && prior.sortSig === prev.sortSig ? prior.offsets : EMPTY_OFFSETS;
  const started = frame.changedAt;
  const markers = shape.rankMarkersOn
    ? rankMarkers(prev.orderKeys, shape.orderKeys, started, priorMarkers, rankHoldForSpeed(frame.speed))
    : new Map<string, RankMarker>();
  const glideMs = frame.exactPlayback ? 0 : glideDurationForSpeed(frame.speed, frame.binding.reducedMotion === true, frame.binding.motion?.glideDurationMs);
  const glide = new Map<string, GlideOffset>();
  if (glideMs > 0 && !shape.panes && !prev.panes) {
    const currLayout = frame.layout;
    const oldIndex = new Map<string, number>();
    prev.flatRows.forEach((item, index) => { if (item.kind === 'data') oldIndex.set(item.key, index); });
    shape.flatRows.forEach((item, index) => {
      if (item.kind !== 'data') return;
      const before = oldIndex.get(item.key);
      if (before === undefined) return;
      const prevTop = prevLayout.tops(before);
      const nextTop = currLayout.tops(index);
      const existing = priorOffsets.get(item.key);
      if (prevTop === nextTop) {
        if (existing && started < existing.started + (existing.duration ?? glideMs)) glide.set(item.key, existing);
        return;
      }
      const paintedBefore = prevTop + glideOffset(existing, started, glideMs);
      const delta = paintedBefore - nextTop;
      if (delta !== 0) glide.set(item.key, { from: delta, to: 0, started, duration: glideMs });
    });
  }
  const expiries = [...new Set([...markers.values()].map(marker => marker.until))].sort((a, b) => a - b);
  let glideEnd = -Infinity;
  for (const offset of glide.values()) {
    const end = offset.started + (offset.duration ?? glideMs);
    if (end > glideEnd) glideEnd = end;
  }
  return { continuity: frame.continuity, sortSig: shape.sortSig, markers, expiries, glideOverride: frame.binding.motion?.glideDurationMs, offsets: glide, glideEnd };
}

function liveGlide(frame: TableFrame): { readonly duration: number; readonly glide: TableGlide } {
  if (frame.exactPlayback) return { duration: 0, glide: NO_GLIDE };
  const duration = glideDurationForSpeed(frame.speed, frame.binding.reducedMotion === true, frame.binding.motion?.glideDurationMs);
  const motion = motionOf(frame);
  return { duration, glide: duration > 0 && frame.now < motion.glideEnd ? motion.glide : NO_GLIDE };
}

function nextExpiry(motion: TableMotion, now: number): number {
  for (const until of motion.expiries) if (until > now) return until;
  return Infinity;
}

function visibleRange(shape: TableShape, localScrollTop: number, height: number): { first: number; count: number } {
  const { rowGeom, rowHeight, flatRows } = shape;
  if (rowGeom) {
    let lo = 0;
    let hi = flatRows.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (rowGeom.tops[mid]! + rowGeom.heights[mid]! <= localScrollTop) lo = mid + 1;
      else hi = mid;
    }
    let end = lo;
    while (end < flatRows.length && rowGeom.tops[end]! < localScrollTop + height) end++;
    return { first: lo, count: end - lo };
  }
  const first = Math.max(0, Math.floor(localScrollTop / rowHeight));
  return { first, count: Math.max(0, Math.min(flatRows.length, Math.ceil((localScrollTop + height) / rowHeight)) - first) };
}

function sameOtherCellFields(a: TableCell, b: TableCell): boolean {
  for (const key in a) {
    if (key !== 'value' && !sameFieldValue(a[key as keyof TableCell], b[key as keyof TableCell])) return false;
  }
  for (const key in b) if (!Object.hasOwn(a, key) && b[key as keyof TableCell] !== undefined) return false;
  return true;
}

function sameRoundedFigure(a: TableCell, b: TableCell, col: FamilyColumnLayout): boolean {
  if (!col.numeric || (col.cellKind && col.cellKind !== 'numeric' && col.cellKind !== 'standard') ||
      a.value.kind !== 'known' || b.value.kind !== 'known') return false;
  const left = a.value.value, right = b.value.value;
  const format = b.format ?? col.valueFormat;
  if (typeof left !== 'number' || typeof right !== 'number' || Math.sign(left) !== Math.sign(right) ||
      Math.trunc(left) !== Math.trunc(right) ||
      (format && format !== 'integer' && !(typeof format === 'object' && (format.decimals > 0 || !format.maxDecimals)))) return false;
  return sameOtherCellFields(a, b);
}

function sameRightClippedFigure(
  ctx: OffscreenCanvasRenderingContext2D,
  a: TableCell,
  b: TableCell,
  col: FamilyColumnLayout,
  colStart: number,
  vpW: number,
  theme: FamilyTheme,
  hideHeader: boolean,
): boolean {
  if (hideHeader || !col.numeric || col.headerGroup || col.display === 'track' || col.display === 'meterAfter' || col.display === 'meterBefore') return false;
  if (col.cellKind && col.cellKind !== 'numeric' && col.cellKind !== 'standard') return false;
  if (a.value.kind !== 'known' || b.value.kind !== 'known') return false;
  if (a.unitSuffix || b.unitSuffix || a.unitArt || b.unitArt || a.splitBar?.length || b.splitBar?.length || a.blank || b.blank) return false;
  const right = colStart + col.width - CELL_INSET - (col.trailInset ?? 0);
  if (right <= vpW) return false;
  if (!sameOtherCellFields(a, b)) return false;
  const format = b.format ?? col.valueFormat;
  const textA = formatScalar(a.value.value, format);
  const textB = formatScalar(b.value.value, format);
  if (textA === textB) return true;
  const font = `500 13px ${theme.font}`;
  const left = colStart + CELL_INSET + (col.leadInset ?? 0);
  const avail = Math.max(0, right - left);
  const wA = measureCanvasText(ctx, textA, font);
  const wB = measureCanvasText(ctx, textB, font);
  if (wA !== wB || wA > avail) return false;
  let prefix = 0;
  const limit = Math.min(textA.length, textB.length);
  while (prefix < limit && textA.charCodeAt(prefix) === textB.charCodeAt(prefix)) prefix++;
  const prefixW = prefix > 0 ? measureCanvasText(ctx, textA.slice(0, prefix), font) : 0;
  return right - wA + prefixW >= vpW + 2;
}

function sameBarPixels(
  a: TableCell,
  b: TableCell,
  col: FamilyColumnLayout,
  oldMax: number | undefined,
  newMax: number | undefined,
  dpr: number,
  settings: TableSettings,
): boolean {
  const kind = col.cellKind;
  if (kind === 'twoWay' || kind === 'shaded' || kind === 'share' || kind === 'track' || col.display === 'track' || col.display === 'meterAfter' || col.display === 'meterBefore') {
    const magnitude = kind === 'twoWay' || kind === 'shaded';
    const span = barPixelSpan(col, dpr);
    return barPixels(cellBarFraction(a, a.value, a.maximum ?? oldMax, magnitude), span) ===
      barPixels(cellBarFraction(b, b.value, b.maximum ?? newMax, magnitude), span);
  }
  if (!drawsBehindBar(col, settings.barsBehind ?? 'all', settings.sort.column)) return true;
  const span = barPixelSpan(col, dpr);
  const behindWidth = (cell: TableCell, max: number | undefined): number => {
    if (cell.value.kind === 'zero') return 0;
    const raw = cellBarFraction(cell, cell.value, cell.maximum ?? max, false);
    if (raw === null) return 0;
    return behindBarWidth(barPixels(raw, span) / span);
  };
  return behindWidth(a, oldMax) === behindWidth(b, newMax);
}

function sameVisibleCell(
  ctx: OffscreenCanvasRenderingContext2D,
  a: TableCell | undefined,
  b: TableCell | undefined,
  col: FamilyColumnLayout,
  colStart: number,
  vpW: number,
  oldMax: number | undefined,
  newMax: number | undefined,
  dpr: number,
  settings: TableSettings,
  theme: FamilyTheme,
  hideHeader: boolean,
): boolean {
  if (!a || !b) return a === b;
  const same = sameFieldValue(a, b);
  if (!same && !sameRoundedFigure(a, b, col) && !sameRightClippedFigure(ctx, a, b, col, colStart, vpW, theme, hideHeader)) return false;
  if (same && (oldMax === newMax || a.bar !== undefined || a.maximum !== undefined)) return true;
  return sameBarPixels(a, b, col, oldMax, newMax, dpr, settings);
}

function isPlainSingleLineCell(cell: TableCell | undefined, col: FamilyColumnLayout): boolean {
  if (!cell) return true;
  if (cell.subtext || cell.splitBar?.length || cell.artShape || cell.glyph || cell.quantities?.length) return false;
  if (cell.iconSlot && showsIcon(col.display) && col.display !== 'flag' && col.display !== 'flagName') return false;
  return true;
}

function rowInkBelowCanvas(
  layout: TableLayout,
  columns: readonly FamilyColumnLayout[],
  i: number,
  a: Extract<FlatTableRow, { kind: 'data' }>,
  b: Extract<FlatTableRow, { kind: 'data' }>,
  inspectRow: string | null,
  selectedKey: string | null,
  focusedKey: string | null,
): boolean {
  const shape = layout.shape;
  if (shape.panes || shape.rowHeightMode !== 'standard' || shape.hasTree) return false;
  if (a.level > 1 || b.level > 1 || a.isTreeGroup || b.isTreeGroup || a.isLiveEnd || b.isLiveEnd || a.row.detailColumn || b.row.detailColumn) return false;
  if (a.key === inspectRow || b.key === inspectRow || a.key === selectedKey || b.key === selectedKey || a.key === focusedKey || b.key === focusedKey) return false;
  const localTop = shape.rowGeom ? shape.rowGeom.tops[i]! : i * shape.rowHeight;
  const y = localTop - layout.localScrollTop;
  const rowH = layout.heights(i);
  const inkHalf = Math.max(BEHIND_BAR_HEIGHT[shape.settings.density] / 2, shape.theme.fontSize.small * 0.75, 9.5) + 2;
  if (y + rowH / 2 - inkHalf < layout.height) return false;
  for (let c = 0; c < columns.length; c++) {
    const col = columns[c]!;
    if (col.headerGroup || col.inlineFlags?.length) return false;
    const kind = col.cellKind;
    if (kind !== undefined && kind !== 'standard' && kind !== 'country' && kind !== 'numeric' && kind !== 'item' && kind !== 'outOf' && kind !== 'track') return false;
    if (!isPlainSingleLineCell(a.row.cells[col.key], col) || !isPlainSingleLineCell(b.row.cells[col.key], col)) return false;
  }
  return true;
}

function samePaintedRow(
  ctx: OffscreenCanvasRenderingContext2D,
  previous: TableLayout,
  layout: TableLayout,
  columns: readonly FamilyColumnLayout[],
  starts: readonly number[],
  vpW: number,
  i: number,
  dpr: number,
  scaleChanged: boolean,
  inspectRow: string | null,
  selectedKey: string | null,
  focusedKey: string | null,
): boolean {
  const a = previous.shape.flatRows[i]!;
  const b = layout.shape.flatRows[i]!;
  if (a.kind !== 'data' || b.kind !== 'data') return sameFieldValue(a, b);
  if (rowInkBelowCanvas(layout, columns, i, a, b, inspectRow, selectedKey, focusedKey)) return true;
  if (a.key !== b.key || a.name !== b.name || a.level !== b.level || a.isTreeGroup !== b.isTreeGroup ||
      a.isOpen !== b.isOpen || a.isDayEnd !== b.isDayEnd || a.isLiveEnd !== b.isLiveEnd || a.isTotal !== b.isTotal ||
      a.showDate !== b.showDate || (layout.shape.rankShown && a.rank !== b.rank) ||
      a.row.muted !== b.row.muted || a.row.pageParent !== b.row.pageParent || !!a.row.pageGroup !== !!b.row.pageGroup ||
      a.row.detailColumn !== b.row.detailColumn) return false;
  if (a.level > 1) {
    const afterA = previous.shape.flatRows[i + 1];
    const afterB = layout.shape.flatRows[i + 1];
    if ((afterA?.kind === 'data' && afterA.level > 1) !== (afterB?.kind === 'data' && afterB.level > 1)) return false;
  }
  if (b.row.detailColumn && (!sameFieldValue(previous.shape.rowGeom?.detailRows?.get(i), layout.shape.rowGeom?.detailRows?.get(i)) ||
      !sameFieldValue(a.row.cells[b.row.detailColumn], b.row.cells[b.row.detailColumn]))) return false;
  if (a.row === b.row && !scaleChanged) return true;
  const settings = layout.shape.settings;
  const theme = layout.shape.theme;
  const hideHeader = layout.shape.model.hideHeader === true;
  for (let c = 0; c < columns.length; c++) {
    const col = columns[c]!;
    if (!sameVisibleCell(ctx, a.row.cells[col.key], b.row.cells[col.key], col, starts[c]!, vpW, previous.shape.maxima.get(col.key), layout.shape.maxima.get(col.key), dpr, settings, theme, hideHeader)) return false;
    if (col.inlineFlags) for (let f = 0; f < col.inlineFlags.length; f++) {
      const key = col.inlineFlags[f]!;
      if (!sameFieldValue(a.row.cells[key], b.row.cells[key])) return false;
    }
  }
  return true;
}

function sameViewport(
  ctx: OffscreenCanvasRenderingContext2D,
  before: TableLayout,
  after: TableLayout,
  dpr: number,
  inspectRow: string | null,
  selectedKey: string | null,
  focusedKey: string | null,
): boolean {
  if (before === after) return true;
  const a = before.shape, b = after.shape;
  if ((a.theme !== b.theme && !sameFieldValue(a.theme, b.theme)) ||
      (a.settings !== b.settings && !sameFieldValue(a.settings, b.settings)) ||
      (a.columns !== b.columns && !sameFieldValue(a.columns, b.columns)) ||
      a.width !== b.width ||
      before.height !== after.height || before.localScrollTop !== after.localScrollTop || before.scrollLeft !== after.scrollLeft ||
      a.windowOffset !== b.windowOffset || a.rowHeightMode !== b.rowHeightMode || a.hasTree !== b.hasTree ||
      a.model.dateGrouped !== b.model.dateGrouped || a.model.dayDividersOnly !== b.model.dayDividersOnly ||
      a.model.hideHeader !== b.model.hideHeader || a.model.empty !== b.model.empty || a.model.endNote !== b.model.endNote ||
      (b.model.endNote && (a.totalCount !== b.totalCount || a.totalHeight !== b.totalHeight || a.flatRows.length !== b.flatRows.length)) ||
      !sameFieldValue(a.model.clockSummary, b.model.clockSummary) || !sameFieldValue(a.paneGeom, b.paneGeom)) return false;
  const columns = after.visibleColumns;
  const starts = after.visibleColumnStarts;
  if (!columns || !starts || !sameFieldValue(a.treeLevels, b.treeLevels)) return false;
  const vpW = b.paneGeom?.width ?? b.width;
  let scaleChanged = false;
  for (let c = 0; c < columns.length && !scaleChanged; c++) {
    const key = columns[c]!.key;
    scaleChanged = a.maxima.get(key) !== b.maxima.get(key);
  }
  if (before.visibleRows.length !== after.visibleRows.length) return false;
  for (let w = 0; w < after.visibleRows.length; w++) {
    const win = after.visibleRows[w]!, old = before.visibleRows[w]!;
    if (win.first !== old.first || win.count !== old.count) return false;
    for (let i = win.first; i < win.first + win.count; i++) {
      if (before.tops(i) !== after.tops(i) || before.heights(i) !== after.heights(i) || !samePaintedRow(ctx, before, after, columns, starts, vpW, i, dpr, scaleChanged, inspectRow, selectedKey, focusedKey)) return false;
    }
  }
  return true;
}

const shapeFieldCache = new WeakMap<TableShape, { readonly width: number; readonly fields: Readonly<Record<string, unknown>> }>();

function shapeFields(shape: TableShape, layout: TableLayout, width: number): Readonly<Record<string, unknown>> {
  const held = shapeFieldCache.get(shape);
  if (held && held.width === width) return held.fields;
  const { model, columns, allLayouts, paneGeom, panes, flatRows } = shape;
  const fields: Record<string, unknown> = {
    widths: {
      widths: Object.fromEntries([...allLayouts.filter(col => col.shown), ...columns.columns].map(col => [col.key, col.width])),
      visible: columns.columns.map(col => col.key),
      totals: columns.columns.filter(col => col.narrow === 'total' && !col.headerGroup).map(col => col.key),
      narrowed: columns.narrowed,
      totalWidth: paneGeom ? width + Math.max(0, columns.totalWidth - paneGeom.width) : columns.totalWidth,
      scrollable: columns.scrollable,
      pinnedCount: columns.pinnedCount,
    },
    meta: {
      empty: model.empty ?? null,
      emptyDetail: model.emptyDetail ?? null,
      emptyKind: model.emptyKind ?? 'empty',
      summaryText: model.titleSummary ?? null,
      summaryPartial: model.titleSummaryPartial ?? null,
      hideHeader: model.hideHeader === true,
      rhythm: model.rhythm,
      kindFilter: model.kindFilter,
      searchable: model.searchable === true,
      search: model.search,
      subjectSummary: model.subjectSummary,
      rowHeightMode: shape.rowHeightMode,
      notes: [],
      warnings: model.warnings ?? [],
      hasTree: shape.hasTree,
      unsorted: keepsProductOrder(model),
      rankShown: shape.rankShown,
      rankWidth: shape.rankWidth,
      columns: model.columns,
    },
    nav: flatRows.flatMap((item, i) => (item.kind === 'data'
      ? [[item.key, item.name, shape.windowOffset + i, item.isTreeGroup ? (item.isOpen ? 1 : 0) : -1, item.parent ?? '', item.row.meta ?? null, layout.tops(i), layout.heights(i)] as const]
      : [])),
  };
  const description = [model.titleSummary, model.titleSummaryPartial].filter((part): part is string => Boolean(part)).join('. ');
  if (description) fields.accessibleDescription = description;
  if (panes && paneGeom) {
    fields.panes = {
      width: paneGeom.width,
      gutter: paneGeom.gutter,
      xs: paneGeom.xs,
      tableWidth: columns.totalWidth,
      titles: panes.map(pane => ({ key: pane.key, name: paneTitleText(pane.title), nameState: valueStateProps(pane.title.name), missing: pane.title.name.kind === 'notRecorded', flag: pane.title.flag ?? null, flagPending: pane.title.flagPending === true, country: pane.title.country ?? null })),
    };
  }
  shapeFieldCache.set(shape, { width, fields });
  return fields;
}

const inspectedRow = (inspect: string | null): string | null => (inspect?.startsWith('row:') ? inspect.slice(4) : null);

function snapshotVisibleArt(
  layout: TableLayout,
  binding: FamilyTableBinding,
  artCache: LaneArtCache,
  inspectRow: string | null,
): readonly (readonly [string, unknown])[] {
  const shape = layout.shape;
  const cols = layout.visibleColumns ?? shape.columns.columns;
  let urls: string[];
  if (shape.panes) {
    urls = collectArtUrls(shape.panes.flatMap(pane => {
      const [first, last] = visiblePaneRange(pane.geom, pane.rows.length, binding.scrollTop, layout.height);
      return visibleCellArtItems(pane.rows, cols, first, last);
    }));
  } else {
    const { first, count } = layout.visibleRows[0]!;
    const selected = binding.selectedKey ?? null;
    const focused = binding.focusedKey ?? null;
    let end = first + count;
    while (end > first) {
      const row = shape.flatRows[end - 1];
      if (!row || row.kind !== 'data' || !rowInkBelowCanvas(layout, cols, end - 1, row, row, inspectRow, selected, focused)) break;
      end--;
    }
    urls = collectArtUrls(visibleCellArtItems(shape.flatRows, cols, first, end));
  }
  const states = new Array<readonly [string, unknown]>(urls.length);
  for (let i = 0; i < urls.length; i++) {
    const url = urls[i]!;
    states[i] = [url, artCache.bitmapOf(url) ?? artCache.failureOf(url) ?? null];
  }
  return states;
}

function sameVisibleArtStates(
  states: readonly (readonly [string, unknown])[] | undefined,
  artCache: LaneArtCache,
): boolean {
  if (!states) return false;
  for (let i = 0; i < states.length; i++) {
    const [url, expected] = states[i]!;
    if ((artCache.bitmapOf(url) ?? artCache.failureOf(url) ?? null) !== expected) return false;
  }
  return true;
}

function endpointTrack(shape: TableShape, column: FamilyColumnLayout, row: TableRow, dpr: number) {
  const cell = row.cells[column.key];
  if (!cell || cell.blank || cell.glyph || cell.statusKind) return null;
  const model = resolveCellPaintModel(cell, column, shape.maxima);
  const shown = formatValueState(model.value, model.format);
  if ((shown.kind !== 'known' && shown.kind !== 'zero') || model.bar.fraction === null) return null;
  const raw = model.bar.rawFraction ?? model.value;
  const scale = model.bar.rawFraction ? undefined : cell.maximum;
  if ((raw.kind !== 'known' && raw.kind !== 'zero') || !Number.isFinite(valueNumber(raw))
    || (!model.bar.rawFraction && (scale === undefined || !Number.isFinite(scale) || scale <= 0))) return null;
  const span = barPixelSpan(column, dpr);
  const fraction = barPixels(model.bar.fraction, span) / span;
  const track = trackEndpoint(column, cell, shown.text, fraction, shape.theme, shape.measureText, shape.model.hideHeader === true);
  return track && { ...track, alert: model.bar.alert, scale };
}

function endpointBehind(shape: TableShape, column: FamilyColumnLayout, row: TableRow, dpr: number, height: number) {
  const cell = row.cells[column.key];
  if (!cell || cell.glyph || cell.statusKind) return null;
  const model = resolveCellPaintModel(cell, column, shape.maxima);
  const shown = formatValueState(model.value, model.format);
  const value = valueNumber(model.value);
  if ((shown.kind !== 'known' && shown.kind !== 'zero') || value === undefined || value < 0) return null;
  const span = barPixelSpan(column, dpr);
  const fraction = model.bar.fraction === null ? 0 : barPixels(model.bar.fraction, span) / span;
  return behindEndpoint(column, cell, model, shown.text, fraction, shape.theme, shape.measureText,
    shape.model.hideHeader === true, height, shape.settings.density);
}

function behindWidths(layout: TableLayout, end: TableLayout, column: FamilyColumnLayout, fromRow: TableRow, toRow: TableRow,
  dpr: number, index: number, nextIndex: number): readonly [number, number] | null {
  const from = endpointBehind(layout.shape, column, fromRow, dpr, layout.heights(index));
  const to = endpointBehind(end.shape, column, toRow, dpr, end.heights(nextIndex));
  if (!from || !to || from.right !== to.right || from.fill === to.fill || from.color !== to.color) return null;
  const leftmost = from.right - Math.max(from.fill, to.fill);
  const rightmost = from.right - Math.min(from.fill, to.fill);
  const snap = 1 / dpr;
  return rightmost <= from.figureLeft - snap || leftmost >= from.figureRight + snap ? [from.fill, to.fill] : null;
}

type FillStructure = NonNullable<TableFillPlayback['structure']>;
const comparedStructures = new WeakMap<FillStructure, { next: FillStructure; same: boolean }>();

function sameLiveStructure(from: object | undefined, to: object | undefined): boolean {
  const a = sectionOf(from), b = sectionOf(to);
  if (a === b) return true;
  return a !== null && b !== null
    && sameFieldValue(a.rows, b.rows) && sameFieldValue(a.kinds, b.kinds) && sameFieldValue(a.cells, b.cells)
    && a.groups.length === b.groups.length && a.groups.every((group, at) => {
      const other = b.groups[at]!;
      return group.table === other.table && sameFieldValue(group.columns, other.columns) && sameFieldValue(group.keys, other.keys);
    });
}

function sameFillStructure(from: FillStructure | null, to: FillStructure | null): boolean {
  if (!from || !to) return false;
  if (from === to) return true;
  const held = comparedStructures.get(from);
  if (held?.next === to) return held.same;
  const same = sameFieldValue(from.fields, to.fields) && sameLiveStructure(from.panel, to.panel);
  comparedStructures.set(from, { next: to, same });
  return same;
}

type EndpointFills = Omit<TablePlaybackFills, 'fraction'>;
interface TablePlaybackPair {
  readonly fills: EndpointFills;
  readonly addRow: (index: number) => void;
  readonly rowWindows?: readonly NonNullable<ReturnType<typeof playbackRowWindow>>[];
}

const playbackPairs = new WeakMap<TableLayout, { next: TableLayout; pair: TablePlaybackPair | null; held?: { readonly change: MotionSampleDiagnostic['rowChange'] } }>();

function heldPairChange(layout: TableLayout, end: TableLayout, proof: TableFillPlayback, after: TableFillPlayback): MotionSampleDiagnostic['rowChange'] {
  const shape = layout.shape, target = end.shape;
  if (shape.totalCount !== target.totalCount || shape.orderKeys.length !== target.orderKeys.length
    || shape.orderKeys.some(key => !target.rowIndex.has(key))) return 'membership';
  const behind = (fill: TableFillPlayback) => fill.behindStructure === undefined ? fill.structure : fill.behindStructure;
  if (!sameFillStructure(proof.structure, after.structure) && !sameFillStructure(behind(proof), behind(after))) return 'reading';
  const rowOf = (endpoint: TableShape, key: string) => {
    const item = endpoint.flatRows[endpoint.rowIndex.get(key)!];
    return item?.kind === 'data' ? item : undefined;
  };
  if (shape.orderKeys.some(key => rowOf(shape, key)?.parent !== rowOf(target, key)?.parent || rowOf(shape, key)?.level !== rowOf(target, key)?.level)) return 'membership';
  const labels = barRowStructure(shape)?.fields[1] as Record<string, readonly unknown[]> | undefined;
  const nextLabels = barRowStructure(target)?.fields[1] as Record<string, readonly unknown[]> | undefined;
  if (labels && nextLabels && shape.orderKeys.some(key => {
    const a = labels[key], b = nextLabels[key];
    return !a || !b || a[0] !== b[0] || !sameFieldValue(a.at(-1), b.at(-1));
  })) return 'label';
  return undefined;
}

function isProvenOrderValue(value: Value | undefined): boolean {
  return value?.kind === 'known' || value?.kind === 'zero' || value?.kind === 'notApplicable';
}

function childStructure(row: TableRow): unknown {
  return row.children ? Object.fromEntries(row.children.map(child => [child.key, childStructure(child)])) : null;
}

function orderBetween(layout: TableLayout, end: TableLayout): readonly number[] | null {
  const { shape } = layout;
  const target = end.shape;
  const indices: number[] = [];
  const sections: number[] = [];
  const barriers = (item: FlatTableRow) => item.kind === 'group-header'
    || item.kind === 'data' && (item.isTotal || item.isOpen && item.childCount > 0);
  let section = 0;
  for (const [i, before] of shape.flatRows.entries()) {
    const after = target.flatRows[i]!;
    if (barriers(before) || barriers(after)) {
      if (before.key !== after.key) return null;
      section++;
    }
    sections.push(section);
  }
  for (const [index, before] of shape.flatRows.entries()) {
    if (before.kind === 'group-header') {
      indices.push(index);
      continue;
    }
    const to = target.rowIndex.get(before.key);
    const after = to === undefined ? undefined : target.flatRows[to];
    if (before.kind !== 'data' || to === undefined || after?.kind !== 'data'
      || layout.heights(index) !== end.heights(to)
      || !sameFieldValue(childStructure(before.row), childStructure(after.row))) return null;
    indices.push(to);
    if (sections[index] !== sections[to]) return null;
  }
  return indices;
}

const orderReadings = new WeakMap<TableShape, { target: TableShape; unproven: ReadonlySet<string> }>();

function unprovenOrderRows(shape: TableShape, target: TableShape, columns: readonly FamilyColumnLayout[], sort: string | undefined) {
  const cached = orderReadings.get(shape);
  if (cached?.target === target) return cached.unproven;
  const proven = (row: TableRow) => {
    if (sort !== undefined && (row.cells[sort]?.barScaleUnproven || !isProvenOrderValue(sortValueOf(row, sort)))) return false;
    return columns.every(column => {
      const reading = row.cells[column.key];
      return reading !== undefined && !reading.barScaleUnproven && isProvenOrderValue(reading.value)
        && (column.cellKind !== 'winRate' || isProvenOrderValue(reading.secondaryValue))
        && (reading.pair?.every(isProvenOrderValue) ?? true)
        && (reading.bar ? isProvenOrderValue(reading.bar.fraction) : true);
    });
  };
  const unproven = new Set<string>();
  for (const before of shape.flatRows) {
    if (before.kind !== 'data' || before.isTotal) continue;
    const index = target.rowIndex.get(before.key);
    const after = index === undefined ? undefined : target.flatRows[index];
    if (after?.kind !== 'data' || !proven(before.row) || !proven(after.row)) unproven.add(before.key);
  }
  orderReadings.set(shape, { target, unproven });
  return unproven;
}

function hasUnprovenTieReversal(shape: TableShape, target: TableShape, sort: string, proof: TableFillPlayback): boolean {
  const productTieBreak = keepsProductOrder(shape.model) || shape.model.productTieBreak || shape.model.slots !== undefined;
  const rows = shape.flatRows.flatMap(item => item.kind === 'data' && !item.isTotal ? [{
    value: sortValueOf(item.row, sort),
    targetIndex: target.rowIndex.get(item.key)!,
    proven: productTieBreak ? proof.tieBreakRows?.has(item.key) : item.row.nameRecorded === true,
  }] : []);
  if (rows.every(row => row.proven)) return false;
  rows.sort((a, b) => compareValues(a.value, b.value, 'ascending'));
  let value: Value | undefined;
  let furthest = -1;
  let furthestUnproven = -1;
  for (const row of rows) {
    if (value === undefined || compareValues(row.value, value, 'ascending') !== 0) {
      value = row.value;
      furthest = furthestUnproven = -1;
    }
    if ((row.proven ? furthestUnproven : furthest) > row.targetIndex) return true;
    furthest = Math.max(furthest, row.targetIndex);
    if (!row.proven) furthestUnproven = Math.max(furthestUnproven, row.targetIndex);
  }
  return false;
}

function tablePlaybackWindows(layout: TableLayout, end: TableLayout, indices: readonly number[]) {
  const { shape, localScrollTop, height } = layout;
  const windowTop = extentTop(shape.extents, shape.rowHeight, shape.windowOffset);
  const nextTop = extentTop(end.shape.extents, end.shape.rowHeight, end.shape.windowOffset);
  if (windowTop !== nextTop || localScrollTop !== end.localScrollTop || height !== end.height) return null;
  const ranges = shape.panes
    ? shape.panes.map((pane, index) => ({
      start: shape.paneStarts[index]! + 1, count: pane.rows.length, still: layout.visibleRows[2 * index + 1]!.count,
    }))
    : [{ start: 0, count: shape.flatRows.length, still: layout.visibleRows[0]!.count }];
  const windows = [];
  for (const { start, count, still } of ranges) {
    const window = playbackRowWindow(count, index => {
      const from = start + index;
      return { from: layout.tops(from) - windowTop, to: end.tops(indices[from]!) - nextTop, height: layout.heights(from) };
    }, localScrollTop, height, still);
    if (!window) return null;
    windows.push(window);
  }
  return windows;
}

function slideTableRows(layout: TableLayout, end: TableLayout, sort: string, proof: TableFillPlayback, after: TableFillPlayback) {
  const { shape } = layout;
  const target = end.shape;
  if (!sameFillStructure(barRowStructure(shape), barRowStructure(target))
    || shape.model.populationPartial !== undefined || target.model.populationPartial !== undefined
    || keepsProductOrder(shape.model) !== keepsProductOrder(target.model)
    || !!shape.model.productTieBreak !== !!target.model.productTieBreak || !!shape.model.slots !== !!target.model.slots
    || shape.rowHeightMode !== target.rowHeightMode || shape.model.rhythm !== target.model.rhythm
    || shape.model.dateGrouped !== target.model.dateGrouped || shape.model.dayDividersOnly !== target.model.dayDividersOnly
    || shape.model.endNote !== target.model.endNote || proof.orderColumn !== after.orderColumn) return undefined;
  const indices = orderBetween(layout, end);
  if (!indices || hasUnprovenTieReversal(shape, target, sort, proof)
    || hasUnprovenTieReversal(target, shape, sort, after)) return undefined;
  return tablePlaybackWindows(layout, end, indices) ?? undefined;
}

function fillsBetween(
  layout: TableLayout, end: TableLayout, proof: TableFillPlayback, after: TableFillPlayback, stable: boolean,
): TablePlaybackPair | null {
  const shape = layout.shape;
  const target = end.shape;
  if (!!shape.panes !== !!target.panes || shape.windowOffset !== target.windowOffset || shape.totalCount !== target.totalCount
    || shape.flatRows.length !== target.flatRows.length
    || shape.orderKeys.length !== target.orderKeys.length
    || shape.rowIndex.size !== shape.orderKeys.length || target.rowIndex.size !== target.orderKeys.length
    || shape.rankWidth !== target.rankWidth || shape.rankShown !== target.rankShown || shape.sortSig !== target.sortSig
    || shape.rowHeight !== target.rowHeight || !sameFieldValue(shape.treeLevels, target.treeLevels)
    || shape.model.hideHeader !== target.model.hideHeader || !sameFieldValue(shape.columns, target.columns)) return null;

  const whole = !shape.panes && shape.windowOffset === 0 && shape.flatRows.length === shape.totalCount;
  const sameWindow = !shape.panes && shape.flatRows.every((item, index) => item.kind === target.flatRows[index]!.kind && item.key === target.flatRows[index]!.key);
  const tracks = stable && (whole && shape.orderKeys.length === shape.flatRows.length || sameWindow)
    && proof.columns.length && sameFieldValue(proof.columns, after.columns)
    && sameFillStructure(proof.structure, after.structure) ? proof.columns : [];
  const behind = whole && stable && !!proof.behindColumns?.length && !!after.behindColumns?.length
    && sameFillStructure(
      proof.behindStructure === undefined ? proof.structure : proof.behindStructure,
      after.behindStructure === undefined ? after.structure : after.behindStructure,
    );
  const shapes = proof.shapeColumns?.length && sameFieldValue(proof.shapeColumns, after.shapeColumns)
    && sameFillStructure(proof.structure, after.structure) ? proof.shapeColumns : [];
  const matchingRows = (behind || shapes.length > 0) && sameFieldValue(shape.model.columns, target.model.columns)
    && sameFillStructure(barRowStructure(shape), barRowStructure(target));
  const behindRows = behind && matchingRows;
  const shapeRows = shapes.length > 0 && matchingRows;
  if (!shapeRows && !behindRows && !tracks.length) return null;
  const columns = layout.visibleColumns ?? shape.columns.columns;
  const treeColumn = shape.hasTree ? shape.columns.columns[treeColumnOf(shape.columns.columns)] : undefined;
  const dpr = shape.dpr > 0 ? shape.dpr : 1;
  const changedOrder = shape.orderKeys.some((key, index) => key !== target.orderKeys[index]);
  const productOrder = keepsProductOrder(shape.model);
  const sort = productOrder ? proof.orderColumn : shape.settings.sort.column;
  const columnPlans = shape.columns.columns.flatMap(column => {
    if (column.notRecordedReason || column.width === 0 || column === treeColumn) return [];
    const behind = behindRows && proof.behindColumns?.includes(column.key) && after.behindColumns?.includes(column.key)
      && isPlaybackBehindColumn(column, shape.settings);
    const shaped = shapeRows && shapes.includes(column.key)
      && (column.cellKind !== 'share' || shape.settings.sort.column === column.key);
    const shared = column.cellKind === 'twoWay' || column.cellKind === 'shaded';
    const track = tracks.includes(column.key) && drawsPlainTrack(column)
      && (column.cellKind === undefined || column.cellKind === 'numeric' || column.cellKind === 'track');
    return behind || shaped || track ? [{ column, shared, behind, shaped, track }] : [];
  });
  const changingScale = whole && columnPlans.some(({ column, shared, behind, shaped }) =>
    (behind || shaped && shared) && shape.maxima.get(column.key) !== target.maxima.get(column.key));
  const unproven = changedOrder || changingScale
    ? unprovenOrderRows(shape, target, columnPlans.map(plan => plan.column), sort) : undefined;
  const rowWindows = changedOrder && sort !== undefined && !unproven?.size
    ? slideTableRows(layout, end, sort, proof, after) : undefined;
  const fills = new Map<string, ReadonlyMap<string, readonly [number, number]>>();
  const shapeFills = new Map<string, ReadonlyMap<string, NonNullable<ReturnType<typeof cellShapePair>>>>();
  const movers = columnPlans.flatMap(({ column, shared, behind, shaped, track }) => {
    if (!columns.includes(column)) return [];
    const provenScale = (behind || (shaped && shared && whole)) && provesBarMaximum(shape, column) && provesBarMaximum(target, column);
    const maxFrom = shape.maxima.get(column.key);
    const maxTo = target.maxima.get(column.key);
    const setsMaximum = (endpoint: TableShape, key: string, max: number | undefined) => {
      const index = endpoint.rowIndex.get(key);
      const row = index === undefined ? undefined : endpoint.flatRows[index];
      const cell = row?.kind === 'data' ? row.row.cells[column.key] : undefined;
      return cell && cell.bar === undefined && cell.maximum === undefined && cellBarFraction(cell, cell.value, max, shared) === 1;
    };
    const holdScale = maxFrom !== maxTo && unproven && [...unproven].some(key =>
      setsMaximum(shape, key, maxFrom) || setsMaximum(target, key, maxTo));
    const moveBehind = behind && provenScale && !holdScale;
    const moveShape = shaped && (!shared || provenScale && !holdScale);
    if (!moveBehind && !track && !moveShape) return [];
    const widths = new Map<string, readonly [number, number]>();
    const geometry = new Map<string, NonNullable<ReturnType<typeof cellShapePair>>>();
    return [(oldRow: Extract<FlatTableRow, { kind: 'data' }>, newRow: typeof oldRow, index: number, nextIndex: number) => {
      if (moveShape && layout.heights(index) === end.heights(nextIndex)) {
        const a = oldRow.row.cells[column.key], b = newRow.row.cells[column.key];
        if (a && b) {
          const from = resolveCellPaintModel(a, column, shape.maxima);
          const to = resolveCellPaintModel(b, column, target.maxima);
          const span = barPixelSpan(column, dpr);
          const quantize = (value: number | null) => value === null ? null : barPixels(value, span) / span;
          const pair = cellShapePair(column, a, from, quantize(from.bar.fraction), b, to, quantize(to.bar.fraction),
            shape.settings.sort.column, oldRow.isTotal === true, shape.theme, shape.measureText);
          if (pair) {
            geometry.set(oldRow.key, pair);
            shapeFills.set(column.key, geometry);
          }
        }
      }
      if (moveBehind) {
        const pair = behindWidths(layout, end, column, oldRow.row, newRow.row, dpr, index, nextIndex);
        if (pair) {
          widths.set(oldRow.key, pair);
          fills.set(column.key, widths);
        }
        return;
      }
      if (!track) return;
      const from = endpointTrack(shape, column, oldRow.row, dpr);
      const to = endpointTrack(target, column, newRow.row, dpr);
      if (!from || !to || from.trackW !== to.trackW || from.offset !== to.offset
        || from.alert !== to.alert || from.scale !== to.scale || from.fill === to.fill) return;
      widths.set(oldRow.key, [from.fill, to.fill]);
      fills.set(column.key, widths);
    }];
  });
  const seen = new Set<number>();
  const addRow = (index: number) => {
    if (seen.has(index)) return;
    seen.add(index);
    const oldRow = shape.flatRows[index]!;
    const nextIndex = target.rowIndex.get(oldRow.key);
    const newRow = nextIndex === undefined ? undefined : target.flatRows[nextIndex];
    if (oldRow.kind !== 'data' || nextIndex === undefined || newRow?.kind !== 'data' || oldRow.name !== newRow.name
      || oldRow.level !== newRow.level || oldRow.row.detailColumn || newRow.row.detailColumn
      || oldRow.row.muted !== newRow.row.muted) return;
    for (const move of movers) move(oldRow, newRow, index, nextIndex);
  };
  if (!rowWindows) for (const { first, count } of layout.visibleRows) {
    for (let index = first; index < first + count; index++) addRow(index);
  }
  return { fills: { columns: fills, ...(shapes.length ? { shapes: shapeFills } : {}) }, addRow, rowWindows };
}

function tableFillFrame(frame: TableFrame, next: TableModel, fraction: number, nextLayout: () => TableLayout,
  _form: unknown, diagnostic?: MotionSampleDiagnostic): TableFrame | false | null {
  const { model, layout } = frame;
  if (model === next) return false;
  const proof = model.fillPlayback;
  const after = next.fillPlayback;
  if (!proof || !after || (proof.until ?? Infinity) <= next.hour) {
    if (diagnostic) diagnostic.rowChange = 'reading';
    return null;
  }
  const stable = (model.nextChangeAt ?? Infinity) > next.hour || proof.withinReading === true && model.nextChangeAt === next.hour;
  const haveShapes = proof.shapeColumns?.length && after.shapeColumns?.length;
  const haveWidths = stable && (proof.columns.length && after.columns.length || proof.behindColumns?.length && after.behindColumns?.length);
  if (!haveShapes && !haveWidths) return null;
  const end = nextLayout();
  let held = playbackPairs.get(layout);
  if (held?.next !== end) {
    held = { next: end, pair: fillsBetween(layout, end, proof, after, stable) };
    playbackPairs.set(layout, held);
  }
  if (!held.pair) {
    if (diagnostic) {
      held.held ??= { change: heldPairChange(layout, end, proof, after) };
      if (held.held.change) diagnostic.rowChange = held.held.change;
    }
    return null;
  }
  const { fills, addRow, rowWindows } = held.pair;
  const playbackRows = rowWindows?.map((window, pane) => {
    const rows = window(fraction);
    const start = layout.shape.panes ? layout.shape.paneStarts[pane]! + 1 : 0;
    for (const row of rows) addRow(start + row.index);
    return rows;
  });
  return playbackRows || fills.columns.size || fills.shapes?.size
    ? { ...frame, playbackFills: { fraction, ...fills }, playbackRows, hitFollowsPaint: playbackRows ? true : undefined } : false;
}

export const tableLane: LaneFamily<FamilyTableBinding, TableModel, TableLayout> = {
  family: 'table',
  playback: {
    retainsGeometryOnBitmapLoad: true,
    enabled: binding => !binding.reducedMotion && !binding.motion,
    supports: (_model, form) => form === true,
    unavailable: model => model.refused !== undefined || model.emptyKind === 'unavailable',
    stepsWithinReading: model => model.fillPlayback?.withinReading === true,
    frame: tableFillFrame,
  },
  boundary: nextTableChange,
  redraw: () => Infinity,
  status(model) {
    if (model.refused !== undefined) return { refused: model.refused };
    const handled = model.rows.length > 0 || model.panes !== undefined || (model.slots?.length ?? 0) > 0 || model.empty !== undefined || model.clockSummary !== undefined;
    return handled ? 'picture' : 'scene';
  },
  view: ['settings', 'expanded', 'scrollTop', 'scrollLeft', 'focusedKey', 'reducedMotion'],
  layoutTracksPlayback: true,
  layoutHeld: ({ shape }) => shape.heldWidths,
  layout: layoutTable,
  onSpeed(layout, speed, continuity) {
    const mm = modelMotions.get(layout.shape.model);
    if (!mm || mm.continuity !== continuity) return;
    if (glideDurationForSpeed(speed, false, mm.glideOverride) > 0) return;
    mm.offsets = EMPTY_OFFSETS;
    mm.glideEnd = -Infinity;
  },
  keepsCanvas(ctx, frame) {
    const last = pictures.get(contextWidgetKey(ctx));
    if (!last?.still || last.dpr !== frame.surface.dpr ||
        last.inspect !== frame.inspect || last.selected !== frame.binding.selectedKey || last.focused !== frame.binding.focusedKey ||
        (last.art !== frame.art.version && !sameVisibleArtStates(last.artStates, frame.art)) ||
        !sameViewport(ctx, last.still, frame.layout, frame.surface.dpr, inspectedRow(frame.inspect), frame.binding.selectedKey ?? null, frame.binding.focusedKey ?? null)) return false;
    const motion = motionOf(frame);
    if ((motion.expiries.at(-1) ?? -Infinity) > frame.now) return false;
    const glide = motion.glide;
    const top = frame.layout.localScrollTop, bottom = top + frame.layout.height;
    const ok = !glide.offsets.size || glideDurationForSpeed(frame.speed, frame.binding.reducedMotion === true, frame.binding.motion?.glideDurationMs) <= 0 || frame.now >= motion.glideEnd ||
      !hasGlideCrossing(glide, top, bottom);
    if (ok) paintedGlides.set(frame, { duration: 0, glide: NO_GLIDE });
    return ok;
  },
  paint(ctx, frame: TableFrame) {
    const { layout, binding, model, theme } = frame;
    const shape = layout.shape;
    const live = liveGlide(frame);
    const gliding = live.glide.offsets.size > 0 && hasGlideCrossing(live.glide, layout.localScrollTop, layout.localScrollTop + layout.height);
    const { duration, glide } = gliding ? live : { duration: live.duration, glide: NO_GLIDE };
    paintedGlides.set(frame, { duration, glide });
    const motion = motionOf(frame);
    const picture = picturesFor(ctx, frame.surface, frame.art.version);
    const list = picture.list;
    picture.still = undefined;
    const common = {
      layout: shape.columns,
      settings: binding.settings,
      hour: model.hour,
      height: layout.height,
      theme,
      now: frame.now,
      inspectedKey: inspectedRow(frame.inspect),
      selectedKey: binding.selectedKey ?? null,
      focusedKey: binding.focusedKey ?? null,
      iconVersion: frame.art.version,
      artCache: frame.art,
      dpr: frame.surface.dpr > 0 ? frame.surface.dpr : 1,
      precomputedMaxima: shape.maxima,
      playbackFills: frame.playbackFills,
      staticRowLooks: model.rowTimeBoundaries === false,
      rowHeightMode: shape.rowHeightMode,
      rhythm: model.rhythm,
      hideHeader: model.hideHeader === true,
    };
    let drew = false;
    if (shape.panes && shape.paneGeom) {
      const scroll = paneScroll(shape.columns, shape.paneGeom, binding.scrollLeft);
      for (let p = 0; p < shape.panes.length; p++) {
        const pane = shape.panes[p]!;
        const picture = list[p] ?? (list[p] = createTablePicture());
        if (frame.fullRepaint) picture.frame = null;
        ctx.save();
        ctx.translate(shape.paneGeom.xs[p]!, 0);
        ctx.beginPath();
        ctx.rect(0, 0, shape.paneGeom.width, layout.height);
        ctx.clip();
        const result = drawFamilyTable(ctx, {
          ...common,
          rows: pane.rows,
          width: shape.paneGeom.width,
          scrollLeft: scroll.left,
          scrollTop: binding.scrollTop,
          rankShown: false,
          rankWidth: 0,
          glideDuration: 0,
          glide: NO_GLIDE,
          hasGroupHeaders: true,
          rowGeom: pane.geom,
          playbackRows: frame.playbackRows?.[p],
          precomputedTreeLevels: typeof shape.treeLevels === 'number' ? shape.treeLevels : shape.treeLevels[p],
        }, picture);
        ctx.restore();
        drew = drew || result.drew;
      }
      if (drew) drawPaneFrame(ctx, shape.paneGeom, shape.columns, scroll, layout.height, theme);
    } else {
      const picture = list[0] ?? (list[0] = createTablePicture());
      if (frame.fullRepaint || frame.exactPlayback) picture.frame = null;
      drew = drawFamilyTable(ctx, {
        ...common,
        rows: shape.flatRows,
        width: frame.surface.width,
        scrollLeft: binding.scrollLeft,
        scrollTop: layout.localScrollTop,
        rankShown: shape.rankShown,
        rankWidth: shape.rankWidth,
        glideDuration: duration,
        glide,
        markers: motion.markers,
        empty: model.empty,
        hasGroupHeaders: shape.hasGroups,
        dateGrouped: model.dateGrouped === true,
        dayDividersOnly: model.dayDividersOnly,
        ...(model.endNote && shape.windowOffset + shape.flatRows.length >= shape.totalCount ? { endNote: model.endNote } : {}),
        rowGeom: shape.rowGeom,
        playbackRows: frame.playbackRows?.[0],
        precomputedTreeLevels: typeof shape.treeLevels === 'number' ? shape.treeLevels : undefined,
        clockSummary: model.clockSummary,
      }, picture).drew;
    }
    if (gliding) return { drew, next: true };
    const until = nextExpiry(motion, frame.now);
    if (frame.playbackFills) return { drew, next: Number.isFinite(until) ? until : false };
    if (!Number.isFinite(until)) {
      picture.still = layout;
      picture.artStates = snapshotVisibleArt(layout, binding, frame.art, inspectedRow(frame.inspect));
      picture.dpr = frame.surface.dpr;
      picture.inspect = frame.inspect;
      picture.selected = binding.selectedKey;
      picture.focused = binding.focusedKey;
    }
    return { drew, next: Number.isFinite(until) ? until : false };
  },
  hit(frame: TableFrame, point) {
    const { model, layout, binding } = frame;
    const shape = layout.shape;
    if (model.clockSummary) return null;
    if (shape.panes && shape.paneGeom) {
      return hitPanes(shape.columns, shape.panes, shape.paneGeom, { x: point[0], y: point[1] }, shape.rowHeight,
        paneScroll(shape.columns, shape.paneGeom, binding.scrollLeft), binding.scrollTop, frame.playbackRows,
        typeof shape.treeLevels === 'number' ? undefined : shape.treeLevels);
    }
    const { duration, glide } = paintedGlides.get(frame) ?? liveGlide(frame);
    const at = hitFamilyTable(shape.columns, shape.flatRows, { x: point[0], y: point[1] }, shape.rowHeight,
      binding.scrollLeft, layout.localScrollTop, shape.rankShown, shape.rankWidth, glide, frame.now, duration, shape.rowGeom,
      frame.playbackRows?.[0], typeof shape.treeLevels === 'number' ? shape.treeLevels : undefined);
    if (at.kind !== 'row' || !at.rowKey) return null;
    return at.toggle ? `toggle:${at.rowKey}` : `row:${at.rowKey}`;
  },
  tooltip(frame, key, focus) {
    const rowKey = focus ? key : inspectedRow(key);
    if (!rowKey) return null;
    const content = deriveTableTooltip(frame.layout.shape.flatRows, rowKey, frame.model.columns, frame.layout.shape.rowIndex);
    return content ? { rowKey, content, ...(frame.model.tooltipHour !== undefined ? { hour: frame.model.tooltipHour } : {}) } : null;
  },
  structure({ layout, binding }) {
    const shape = layout.shape;
    const fields: Record<string, unknown> = {
      ...shapeFields(shape, layout, binding.width),
      table: {
        count: shape.totalCount,
        totalHeight: shape.totalHeight,
        ...(shape.extents ? { extents: shape.extents } : {}),
        focusedIndex: layout.focusedIndex,
        ...(shape.model.gapBefore?.length ? { gapBefore: shape.model.gapBefore } : {}),
      },
      range: layout.rowWindow,
    };
    return fields;
  },
  mirror({ model, layout, binding }) {
    const shape = layout.shape;
    const visibleSpecs = shape.columns.columns.map(col => model.columns.find(spec => spec.key === col.key)!).filter(Boolean);
    const base = deriveTableMirror(shape.flatRows, visibleSpecs, shape.rankShown, layout.shownWindows, binding.focusedKey ?? null, layout.focusedIndex, { offset: shape.windowOffset, total: shape.totalCount });
    return {
      ...base,
      columns: [...(shape.rankShown ? ['Rank'] : []), ...visibleSpecs.map(col => col.label)],
    };
  },
  audit({ model, layout }) {
    const shape = layout.shape;
    return deriveTableAudit({
      model,
      flatRows: shape.flatRows,
      visibleColumns: shape.columns.columns,
      rankShown: shape.rankShown,
      maxima: shape.maxima,
      window: layout.rowWindow,
      rowAuditCache: shape.rowAuditCache,
    });
  },
  visibleArt(frame: TableFrame) {
    const { layout, binding } = frame;
    const shape = layout.shape;
    const items: ArtUrlInput[] = [];
    const pinnedActive = shape.columns.scrollable && shape.columns.pinnedWidth > 0;
    const viewport = {
      width: shape.paneGeom?.width ?? frame.surface.width,
      scrollLeft: layout.scrollLeft,
      startX: shape.rankShown && !shape.panes ? shape.rankWidth : 0,
      pinnedCount: pinnedActive ? shape.columns.pinnedCount : 0,
      pinnedWidth: pinnedActive ? shape.columns.pinnedWidth : 0,
      artCache: frame.art,
      treeLevels: typeof shape.treeLevels === 'number' ? shape.treeLevels : 0,
      hideHeader: shape.model.hideHeader === true,
      fontSize: shape.theme.fontSize,
    };
    if (frame.playbackRows) {
      for (const [p, rows] of frame.playbackRows.entries()) {
        const pane = shape.panes?.[p];
        const tops = new Map(rows.map(row => [row.index, row.top - layout.localScrollTop]));
        collectVisibleTableArt(
          pane?.rows ?? shape.flatRows, [...tops.keys()], index => tops.get(index)!, layout.height,
          pane?.geom ?? shape.rowGeom, shape.rowHeight, shape.columns.columns, binding.settings.density,
          { ...viewport, treeLevels: typeof shape.treeLevels === 'number' ? shape.treeLevels : shape.treeLevels[p] },
          shape.theme.font, shape.measureText, true, items,
        );
      }
      return collectArtUrls(items);
    }
    if (shape.panes) {
      for (let p = 0; p < shape.panes.length; p++) {
        const pane = shape.panes[p]!;
        const paneLevels = Array.isArray(shape.treeLevels) ? (shape.treeLevels[p] ?? 0) : viewport.treeLevels;
        const [first, last] = visiblePaneRange(pane.geom, pane.rows.length, binding.scrollTop, layout.height);
        const indices: number[] = [];
        for (let i = Math.max(0, first); i < Math.min(pane.rows.length, last); i++) indices.push(i);
        collectVisibleTableArt(
          pane.rows,
          indices,
          i => (pane.geom ? pane.geom.tops[i]! : i * shape.rowHeight) - binding.scrollTop,
          layout.height,
          pane.geom,
          shape.rowHeight,
          shape.columns.columns,
          binding.settings.density,
          { ...viewport, treeLevels: paneLevels },
          shape.theme.font,
          shape.measureText,
          false,
          items,
        );
      }
      return collectArtUrls(items);
    }
    const { first, count } = layout.visibleRows[0]!;
    const last = first + count;
    const live = liveGlide(frame);
    if (live.glide.offsets.size > 0) {
      collectVisibleGlidingArt(
        shape.flatRows,
        live.glide,
        first,
        last,
        layout.localScrollTop,
        layout.height,
        frame.now,
        live.duration,
        shape.rowGeom,
        shape.rowHeight,
        shape.columns.columns,
        binding.settings.density,
        viewport,
        shape.theme.font,
        shape.measureText,
        items,
      );
      return collectArtUrls(items);
    }
    const start = Math.max(0, first);
    const end = Math.min(shape.flatRows.length, last);
    const indices: number[] = [];
    for (let i = start; i < end; i++) indices.push(i);
    collectVisibleTableArt(
      shape.flatRows,
      indices,
      i => (shape.rowGeom ? shape.rowGeom.tops[i]! : i * shape.rowHeight) - layout.localScrollTop,
      layout.height,
      shape.rowGeom,
      shape.rowHeight,
      shape.columns.columns,
      binding.settings.density,
      viewport,
      shape.theme.font,
      shape.measureText,
      false,
      items,
    );
    return collectArtUrls(items);
  },
};

function pushCellArt(items: ArtUrlInput[], cell: TableCell | undefined): void {
  if (!cell) return;
  if (cell.heading) items.push(cell.heading.flag.art);
  if (cell.flags) for (const fl of cell.flags) items.push(fl.art);
  if (cell.icons) for (const ic of cell.icons) items.push(ic.art);
  items.push(cell.art, cell.unitArt);
}

function visibleCellArtItems(
  rows: readonly FlatTableRow[],
  columns: readonly Pick<FamilyColumnLayout, 'key' | 'display' | 'skillIcon' | 'inlineFlags'>[],
  first: number,
  last: number,
): ArtUrlInput[] {
  const items: ArtUrlInput[] = [];
  const start = Math.max(0, first);
  const end = Math.min(rows.length, last);
  for (let c = 0; c < columns.length; c++) {
    const col = columns[c]!;
    if (col.skillIcon) items.push(col.skillIcon);
  }
  for (let i = start; i < end; i++) {
    const item = rows[i]!;
    if (item.kind !== 'data') continue;
    for (let c = 0; c < columns.length; c++) {
      const col = columns[c]!;
      pushCellArt(items, item.row.cells[col.key]);
      if (col.inlineFlags) {
        for (let f = 0; f < col.inlineFlags.length; f++) {
          pushCellArt(items, item.row.cells[col.inlineFlags[f]!]);
        }
      }
    }
    if (item.row.detailColumn !== undefined) {
      pushCellArt(items, item.row.cells[item.row.detailColumn]);
    }
  }
  return items;
}
