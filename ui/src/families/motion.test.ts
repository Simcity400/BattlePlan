import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { Lane, type Bitmapped, type LaneHost, type LaneView, type Presented } from '../draw/lane.ts';
import { contextWidgetKey, resolveKitTokens } from '../draw/kit.ts';
import { engineHour } from '../dashboard/calendar.ts';
import { datedPanel, datedRecord, message } from '../dashboard/follow/messages.fixture.ts';
import { Page, SAME, type Ack, type Refusal } from '../dashboard/follow/page.ts';
import { PayloadSender } from '../dashboard/follow/payloads.ts';
import type { ScriptPageRow, WarContributionsReply, WarMeasureSide, WarsReply } from '../generated/dashboard.ts';
import { decisionsProjection } from '../widgets/decisions/decisionsProjection.ts';
import { espionageLogProjection } from '../widgets/espionage-log/espionageLogProjection.ts';
import { buildRowSourceFromHead } from './table/rowSource.ts';
import { MEASURE_VIEW, warContributionMeasureProjection, type MeasureOptions } from '../widgets/war-contribution/measureProjection.ts';
import { warContributionSidesProjection } from '../widgets/war-contribution/sidesProjection.ts';
import { airLossCausesProjection } from '../widgets/air-kills-losses/airKillsLossesProjection.ts';
import { airStatisticsProjection } from '../widgets/air-statistics/airStatisticsProjection.ts';
import { casualtiesButterflyProjection, casualtiesRaceProjection } from '../widgets/casualties/casualtiesProjection.ts';
import { factionPooledManpowerProjection, factionPooledResourcesProjection } from '../widgets/faction-pooled-strength/factionPooledStrengthProjection.ts';
import { territoryRaceProjection } from '../widgets/territory/territoryRaceProjection.ts';
import { operativePairsProjection } from '../widgets/who-spies-on-whom/whoSpiesProjection.ts';
import type { MilitaryAirAtOptions } from '../widgets/bombing-damage/militaryAirAt.ts';
import { resourceBalanceProjection } from '../widgets/resource-balance/resourceBalanceProjection.ts';
import { resourceTimeProjection } from '../widgets/resource-balance/resourceTimeProjection.ts';
import type { AirStatisticsReply, FactionPoolsReply, MilitaryAirAtReply, OperativeMatrixReply, ResourceBalanceReply, SeriesRankReply } from '../generated/dashboard.ts';
import { colour, readableColour } from '../charts/palette.ts';
import { countryKey } from '../dashboard/countryKey.ts';
import type { BarsPlaybackForm, FamilyTheme } from './contract.ts';
import { createLaneView, type LaneRuntimeOptions } from './laneRuntime.ts';
import { type MotionClock, type MotionSampleDiagnostic } from './motion.ts';
import { createBoundedReadView, createBoundedSlice } from './boundedView.ts';
import { normalizeView } from './manifest.ts';
import { registerFamilyProjection } from './registry.ts';
import { barsLane, type FamilyBarsBinding } from './bars/laneView.ts';
import type { BarsModel } from './bars/model.ts';
import { drawFamilyBars, orderedBarGeometry, type BarsEasedRow } from './bars/painter.ts';
import { barsPlaybackWindow, type PaintedBarsRow } from './bars/playbackRows.ts';
import { RecordedPath2D } from './time-chart/path2d.fixture.ts';
import type { TimeChartBinding } from './time-chart/declaration.ts';
import { timeChartLane } from './time-chart/laneView.ts';
import { layoutTimeChart } from './time-chart/layout.ts';
import { deriveTimeChartTooltip, hitTestTimeChart, sampleSeriesValueAt } from './time-chart/hitTest.ts';
import { paintedHitsOf } from './time-chart/paintedHits.ts';
import { commandPowerProjection } from '../widgets/command-power/commandPowerProjection.ts';
import { drawTimeChart } from './time-chart/painter.ts';
import { DEFAULT_POWER_SETTINGS } from './time-chart/settings.ts';
import type { ChartMonthSlot, TimeChartModel, TimeChartSeriesModel } from './time-chart/model.ts';
import type { Run } from '../charts/series.ts';
import { lineHeadProof } from './time-chart/seriesHelpers.ts';
import { chartMotionForms, motionChart, motionLine, playbackLineFrame, shapeMotionChart } from './time-chart/playback.fixture.ts';
import { appendedLineValue, playbackLineFrame as sampleLinePlayback, prepareLinePlayback } from './time-chart/playback.ts';
import { knownValue, notRecorded } from './value.ts';
import { defaultArtFrame, readyArt } from './art/types.ts';
import { layoutHeatMatrix } from './heat/matrixLayout.ts';
import { heatMatrixLane } from './heat/matrixLaneView.ts';
import type { HeatMatrixModel, MatrixCell } from './heat/matrixModel.ts';
import { matrixValuePaint, type MatrixValuePaint } from './heat/matrixPainter.ts';
import { IdentityIndex } from './identity/index.ts';
import { createSnapshotIdentityProvider } from './identity/provider.ts';
import { HEAT_MATRIX_VIEWS } from '../widgets/manifest/heat-matrix.ts';
import { HEAT_LANES_VIEWS } from '../widgets/manifest/heat-lanes.ts';
import { TIME_CHART_VIEWS } from '../widgets/manifest/time-chart.ts';
import { supplyHealthProjection } from '../widgets/supply-health/supplyHealthProjection.ts';
import { fuelAccountingTableProjection, fuelHistoryChartProjection, fuelSeriesChartProjection } from '../widgets/fuel/fuelDetailProjection.ts';
import { stabilityPartsChartProjection } from '../widgets/stability/stabilityDetailProjection.ts';
import { heatLanesLane, type FamilyHeatLanesBinding } from './heat/lanesLaneView.ts';
import { heatLanesHourX, laneSpans, type MovingHeatLanes } from './heat/lanesLayout.ts';
import type { HeatLaneCell, HeatLanesModel, HeatLanesProjection } from './heat/lanesModel.ts';
import { projectConvoyHealth } from '../widgets/convoy-health/convoyHealthProjection.ts';
import { projectSupremacyTimeline } from '../widgets/naval-supremacy/navalSupremacyProjection.ts';
import type { AirTimelineReply, ConvoyHealthReply, NavalSupremacyReply, RegionalWeatherReply } from '../generated/dashboard.ts';
import { liveKey } from '../charts/live.ts';
import { valuesOf } from '../test-support/liveValues.ts';
import { projectCasualtyMatrix } from '../widgets/casualties-between/casualtiesBetweenProjection.ts';
import { meterLane, type FamilyMeterBinding } from './meter/laneView.ts';
import type { MeterModel, MeterRow } from './meter/model.ts';
import { METER_VIEWS } from '../widgets/manifest/meters.ts';
import type { ResearchData } from '../widgets/research/types.ts';
import type { AutonomyLevelsReply, DecryptionReply, DoctrineMasteryReply } from '../generated/dashboard';
import { TIMELINE_VIEWS } from '../widgets/manifest/timeline.ts';
import { timelineLane, type FamilyTimelineBinding } from './timeline/laneView.ts';
import { productionLinesProjection } from '../widgets/production-lines/productionLinesProjection.ts';
import { gameScoreColumns, gameScoreProjection } from '../widgets/game-score/gameScoreProjection.ts';
import { scoreboardProjection } from '../widgets/scoreboard/scoreboardProjection.ts';
import { generalsProjection } from '../widgets/generals/generalsProjection.ts';
import { dockyardsProjection } from '../widgets/dockyards-and-repairs/dockyardsProjection.ts';
import { EXILE_COLUMNS, exilesProjection } from '../widgets/governments-in-exile/exilesProjection.ts';
import { TABLE_BASE as EXILE_BASE } from '../widgets/governments-in-exile/definition.ts';
import { OCCUPIED_COLUMNS, occupiedStatesProjection } from '../widgets/occupied-states/occupiedProjection.ts';
import { TABLE_BASE as OCCUPIED_BASE } from '../widgets/occupied-states/definition.ts';
import { refitsProjection } from '../widgets/refits/refitsProjection.ts';
import { ELECTION_COLUMNS, electionsProjection } from '../widgets/next-elections/electionsProjection.ts';
import { TABLE_BASE as ELECTIONS_BASE } from '../widgets/next-elections/definition.ts';
import { rosterProjection } from '../widgets/operatives-roster/rosterProjection.ts';
import { factionGoalsProjection } from '../widgets/faction-goals/factionGoalsProjection.ts';
import { trainingQueueProjection } from '../widgets/training-queue/trainingQueueProjection.ts';
import { tableLane, type FamilyTableBinding } from './table/laneView.ts';
import type { TablePlaybackFills } from './table/cellPainters.ts';
import { productionMotionPanel, productionMotionReading, productionMotionSettings } from './table/productionMotion.fixture.ts';
import { gameScoreMotionOptions, gameScoreMotionPanel, scoreEnd, scoreStart, scoreboardMotionOptions, scoreboardMotionPanel, scoreboardMotionSettings } from './table/scoreMotion.fixture.ts';
import { shapeMotionProjection, shapeMotionSettings, TABLE_SHAPES, type ShapeReading } from './table/shapeMotion.fixture.ts';
import { CELL_INSET, tableDefaults } from './table/settings.ts';
import type { TableModel } from './table/model.ts';
import type { KeyedLiveSection, NavalRepairsReply, NavalRefitsReply, YardShip } from '../generated/dashboard.ts';
import type { TimelineModel } from './timeline/model.ts';

import type { CountryFlowReply, CountryGroupReply, IdeaHistoryReply, LeaderCareerReply, LeaderRole, ResearchHistoryReply, ResearchSlotsReply, SpecialProjectsReply, UnitLeadersReply, WarTimelineReply } from '../generated/dashboard.ts';
import { datedIdentity } from './identity/dated.fixture.ts';
import { FLOW_VIEWS } from '../widgets/manifest/flow.ts';
import { flowLane, type FamilyFlowBinding } from './flow/laneView.ts';
import { flowIdentitySnapshot, flowReply } from './flow/motion.fixture.ts';
import { drawFlow, hitFlow, layoutFlow, type FlowLayout, type FlowNodeBox } from './flow/painter.ts';
import { findFlowTooltip, type FlowModel } from './flow/model.ts';
import { tradeFlowProjection, tradeTableProjection } from '../widgets/trade-flows/tradeFlowsProjection.ts';
import { stockpileProjection } from '../widgets/equipment-stockpile/stockpileProjection.ts';
import { equipmentTypeProjection } from '../widgets/division-equipment/divisionEquipmentProjection.ts';
import type { DivisionEquipmentReply } from '../generated/dashboard.ts';
import { BREAKDOWN_FAMILY_VIEWS } from '../widgets/manifest/breakdown.ts';
import { breakdownLane, type FamilyBreakdownBinding } from './breakdown/laneView.ts';
import { PATH, type BreakdownModel, type BreakdownPart } from './breakdown/model.ts';
import type { BreakdownViewMode } from './breakdown/options.ts';
import type { Breakdown as WireBreakdown, BreakdownPart as WireBreakdownPart } from '../generated/dashboard.ts';

const TEST_THEME: FamilyTheme = {
  surface: '#11161d',
  raised: '#1a222d',
  dark: true,
  text: '#eef2f6',
  muted: '#8d9bb0',
  line: '#2a3444',
  lineSoft: '#202836',
  accent: '#4f86f7',
  blue: '#4f86f7',
  red: '#e5534b',
  shortage: '#ff6b6f',
  amber: '#d29922',
  green: '#3fb950',
  grey: '#8d9bb0',
  hatch: '#6e7681',
  hatchEdge: '#484f58',
  font: 'Inter',
  fontSize: { small: 11, body: 12 },
  lineWidth: 1,
  hatchSpacing: 6,
};

const baseClock = (overrides: Partial<MotionClock> = {}): MotionClock => ({
  playing: true,
  anchorPosition: 100,
  anchorTimeMs: 1000,
  speed: 1,
  seek: 1,
  exactHour: 100,
  ...overrides,
});

interface CanvasOp {
  readonly op: string;
  readonly args: readonly unknown[];
  readonly fillStyle: unknown;
  readonly strokeStyle: unknown;
  readonly lineWidth: number;
  readonly font: string;
  readonly globalAlpha: number;
  readonly textAlign: string;
  readonly textBaseline: string;
  readonly tx: number;
  readonly ty: number;
}

function makeRecordingCanvas(width = 960, height = 300) {
  const opsByWidget = new Map<object, CanvasOp[]>();
  const ownOps: CanvasOp[] = [];
  const currentKey = () => {
    const key = contextWidgetKey(ctx as unknown as CanvasRenderingContext2D);
    return key === ctx ? undefined : key;
  };
  const record = (op: string, args: readonly unknown[]) => {
    const entry: CanvasOp = {
      op,
      args,
      fillStyle: ctx.fillStyle,
      strokeStyle: ctx.strokeStyle,
      lineWidth: ctx.lineWidth,
      font: ctx.font,
      globalAlpha: ctx.globalAlpha,
      textAlign: ctx.textAlign,
      textBaseline: ctx.textBaseline,
      tx: transform.e,
      ty: transform.f,
    };
    const key = clipped ? currentKey() : undefined;
    if (!key) {
      ownOps.push(entry);
      return;
    }
    let list = opsByWidget.get(key);
    if (!list) opsByWidget.set(key, list = []);
    list.push(entry);
  };
  let clipped = false;
  let transform = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
  const stack: {
    fillStyle: unknown;
    strokeStyle: unknown;
    font: string;
    globalAlpha: number;
    lineWidth: number;
    textAlign: CanvasTextAlign;
    textBaseline: CanvasTextBaseline;
    transform: typeof transform;
    clipped: boolean;
  }[] = [];
  const gradient = () => ({ addColorStop() {} });
  const ctx = {
    font: '400 12px Inter',
    fillStyle: '' as unknown,
    strokeStyle: '' as unknown,
    lineWidth: 1,
    lineJoin: 'miter' as CanvasLineJoin,
    lineCap: 'butt' as CanvasLineCap,
    globalAlpha: 1,
    textAlign: 'left' as CanvasTextAlign,
    textBaseline: 'alphabetic' as CanvasTextBaseline,
    save() {
      stack.push({
        fillStyle: this.fillStyle,
        strokeStyle: this.strokeStyle,
        font: this.font,
        globalAlpha: this.globalAlpha,
        lineWidth: this.lineWidth,
        textAlign: this.textAlign,
        textBaseline: this.textBaseline,
        transform: { ...transform },
        clipped,
      });
    },
    restore() {
      const prev = stack.pop();
      if (prev) {
        this.fillStyle = prev.fillStyle;
        this.strokeStyle = prev.strokeStyle;
        this.font = prev.font;
        this.globalAlpha = prev.globalAlpha;
        this.lineWidth = prev.lineWidth;
        this.textAlign = prev.textAlign;
        this.textBaseline = prev.textBaseline;
        transform = prev.transform;
        clipped = prev.clipped;
      }
    },
    setTransform(a: number, b: number, c: number, d: number, e: number, f: number) {
      transform = { a, b, c, d, e, f };
    },
    resetTransform() {
      transform = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
    },
    getTransform: () => ({ ...transform }),
    translate(x: number, y: number) {
      transform = { ...transform, e: transform.e + x * transform.a, f: transform.f + y * transform.d };
    },
    scale(x: number, y: number) {
      transform = { ...transform, a: transform.a * x, d: transform.d * y };
    },
    clearRect(x: number, y: number, w: number, h: number) { record('clearRect', [x, y, w, h]); },
    fillRect(x: number, y: number, w: number, h: number) { record('fillRect', [x, y, w, h]); },
    strokeRect(x: number, y: number, w: number, h: number) { record('strokeRect', [x, y, w, h]); },
    beginPath() { record('beginPath', []); },
    closePath() { record('closePath', []); },
    rect(x: number, y: number, w: number, h: number) { record('rect', [x, y, w, h]); },
    roundRect(...args: unknown[]) { record('roundRect', args); },
    clip() { clipped = true; },
    moveTo(x: number, y: number) { record('moveTo', [x, y]); },
    lineTo(x: number, y: number) { record('lineTo', [x, y]); },
    quadraticCurveTo(...args: number[]) { record('quadraticCurveTo', args); },
    arc(...args: number[]) { record('arc', args); },
    arcTo(...args: number[]) { record('arcTo', args); },
    fill(path?: unknown) { record('fill', path instanceof RecordedPath2D ? [path.ops] : []); },
    stroke(path?: unknown) { record('stroke', path instanceof RecordedPath2D ? [path.ops] : []); },
    setLineDash(dash: number[]) { record('setLineDash', [dash]); },
    drawImage(...args: unknown[]) {
      const src = args[0] as { __bpOps?: readonly CanvasOp[] } | undefined;
      record('drawImage', src?.__bpOps ? [src.__bpOps.slice(), ...args.slice(1)] : args.slice(1));
    },
    fillText(text: string, x: number, y: number) { record('fillText', [text, x, y]); },
    strokeText(text: string, x: number, y: number) { record('strokeText', [text, x, y]); },
    createLinearGradient: gradient,
    createRadialGradient: gradient,
    createPattern: () => ({}),
    measureText(text: string) {
      const px = Number.parseFloat(/\b(\d+(?:\.\d+)?)px/.exec(this.font)?.[1] ?? '12') || 12;
      return { width: text.length * px * 0.55 };
    },
  };
  const canvas = {
    width,
    height,
    __bpOps: ownOps,
    getContext: () => ctx as unknown as OffscreenCanvasRenderingContext2D,
  };
  return {
    canvas: canvas as unknown as OffscreenCanvas,
    clearOps() { opsByWidget.clear(); ownOps.length = 0; },
    snapshotOps(): CanvasOp[][] {
      return [...opsByWidget.values()].map(list => list.slice());
    },
    directOps: () => ownOps.slice(),
    stagedCopies() {
      return [...ownOps, ...[...opsByWidget.values()].flat()].filter(op => op.op === 'drawImage' && Array.isArray(op.args[0]));
    },
  };
}


const KIND = 'worker-motion-test';
const TARGET_KIND = `${KIND}-target`;
const SEGMENT_KIND = `${KIND}-segments`;
const SHARE_KIND = `${KIND}-share`;
const TWO_SIDED_KIND = `${KIND}-two-sided`;
const BLUE = '#4f86f7';
const ORANGE = '#e97732';
type Sample = { value: number | null; key?: string; form?: BarsModel['form']; target?: number | true; zeroTarget?: boolean; segments?: boolean; parts?: readonly (readonly [string, number])[]; shareRows?: readonly { key: string; value: number; parts: readonly (readonly [string, number, string?])[] }[]; segmentsIncomplete?: boolean; scale?: number; whole?: boolean; art?: boolean; renames?: readonly number[]; france?: number; sectionAt?: number; showSectionCount?: boolean; left?: number | null; right?: number | null; splitSides?: boolean; stackedPair?: boolean; pickList?: boolean; color?: string; sideMagnitude?: 'absolute' | 'positive'; extraRows?: number };

const testProjection = registerFamilyProjection({
  family: 'bars',
  kind: KIND,
  singleValueBars: () => true,
  project(view, options): BarsModel {
    const panel = view.panel('s') as Sample | { rows: readonly unknown[]; refused: string | null } | undefined;
    const refused = view.refused('s') ?? (panel && 'rows' in panel && !panel.rows.length ? panel.refused : null);
    if (refused) return { form: 'ordered', hour: view.hour, rows: [], empty: refused, emptyKind: 'unavailable' };
    const sample = panel as Sample | undefined;
    const nextRename = sample?.renames?.find(at => view.hour < at);
    const name = sample?.renames?.filter(at => view.hour >= at).length;
    const numeric = sample?.value == null ? null : sample.value * Number(options ?? 1);
    const value = numeric === null ? notRecorded('Missing') : knownValue(sample?.whole && numeric !== 0 ? BigInt(numeric) : numeric);
    const target = sample?.target === true ? 400 : sample?.target;
    const shortfall = target !== undefined && numeric !== null && target > numeric ? target - numeric : null;
    const side = (recorded: number | null) => ({
      value: { value: recorded === null ? notRecorded('Missing') : knownValue(sample?.whole ? BigInt(recorded) : recorded) },
      numeric: recorded === null ? null : sample?.sideMagnitude === 'absolute'
        ? Math.abs(recorded) : sample?.sideMagnitude === 'positive' ? Math.max(0, recorded) : recorded,
    });
    const rows: BarsModel['rows'][number][] = [{
      kind: 'data',
      key: sample?.key ?? 'GER',
      label: knownValue(name ? `Renamed ${name}` : 'Germany'),
      value: { value },
      numeric,
      color: sample?.color ?? BLUE,
      ...(sample?.art ? { media: { kind: 'flag', tag: 'GER',
        art: readyArt('art://motion-fixture', { frame: defaultArtFrame(20, 13) }) } } : {}),
      ...(target === undefined ? {} : {
        target: { numeric: target, value: knownValue(target), ...(shortfall === null ? {} : { shortfall: knownValue(shortfall) }) },
      }),
      ...(sample?.form === 'share' ? { readout: { primary: `${numeric} units` } } : target !== undefined || sample?.zeroTarget ? {
        readout: { primary: String(numeric), secondary: `/ ${target ?? 0} a day`, ...(shortfall === null ? {} : { shortfall: `\u2212${shortfall}` }) },
      } : {}),
      ...(sample?.segments ? { segments: [{ key: 'part', label: 'Part', share: 1, color: BLUE, value }] } : {}),
      ...(sample?.parts ? { segments: sample.parts.map(([key, share], i) => ({ key, label: key, share, color: i ? ORANGE : BLUE, value })) } : {}),
      ...(sample?.segmentsIncomplete ? { segmentsIncomplete: true } : {}),
      ...(sample?.form === 'two-sided' && !sample.splitSides ? {
        value: undefined,
        ...(sample.left !== undefined ? { left: { ...side(sample.left), color: ORANGE } } : {}),
        ...(sample.right !== undefined ? { right: { ...side(sample.right), color: BLUE } } : {}),
      } : {}),
      ...(sample?.form === 'two-sided' && sample.splitSides ? {
        ...(sample.left === undefined ? { value: undefined, numeric: undefined, label: undefined, color: undefined } : side(sample.left)),
        ...(sample.right !== undefined ? { rightSide: { key: 'right', label: knownValue('Right'), ...side(sample.right), color: BLUE } } : {}),
      } : {}),
    }];
    if (sample?.shareRows) {
      rows.splice(0, rows.length, ...sample.shareRows.map((shareRow, rowIndex) => ({
        kind: 'data' as const,
        key: shareRow.key,
        label: knownValue(shareRow.key),
        readout: { primary: `${shareRow.value} units` },
        segments: shareRow.parts.map(([key, share, text], index) => ({
          key, label: key, share, color: index % 2 ? ORANGE : BLUE, value: knownValue(shareRow.value),
          inlineLabel: text ?? `${key} ${Math.round(share * 100)}%`,
        })),
        meta: { rowIndex },
      })));
    }
    if (sample?.france !== undefined) {
      const france = sample.france;
      rows.push({ kind: 'data', key: 'FRA', label: knownValue('France'), value: { value: knownValue(france) }, numeric: france, color: BLUE });
      if (numeric !== null && france > numeric) rows.reverse();
    }
    for (let i = 0; i < (sample?.extraRows ?? 0); i++) {
      rows.push({ kind: 'data', key: `extra:${i}`, label: knownValue(`Extra ${i}`), value: { value: knownValue(1) }, numeric: 1 });
    }
    if (sample?.sectionAt !== undefined) {
      rows.splice(sample.sectionAt, 0, { kind: 'section', key: 'section', label: 'Countries',
        ...(sample.showSectionCount === false ? {} : { count: rows.length - sample.sectionAt }),
      });
    }
    return {
      form: sample?.form ?? 'ordered',
      hour: view.hour,
      showAxis: sample?.form !== 'share',
      ...(sample?.form === 'two-sided' && sample.splitSides ? { twoSidedLayout: 'split-sides' as const } : sample?.form === 'two-sided' && sample.stackedPair ? { twoSidedLayout: 'stacked-pair' as const } : {}),
      ...(sample?.pickList ? { pickList: { rows: [], selectedKey: null } } : {}),
      scaleMax: sample?.scale ?? 400,
      ...(nextRename !== undefined ? { nextChangeAt: nextRename } : {}),
      rows,
    };
  },
}, 'main');
registerFamilyProjection({ ...testProjection, kind: `${KIND}-mixed`, singleValueBars: () => false }, 'main');
registerFamilyProjection({ ...testProjection, kind: TARGET_KIND, singleValueBars: () => 'target-markers' }, 'main');
registerFamilyProjection({ ...testProjection, kind: SEGMENT_KIND, singleValueBars: () => 'ordered-segments' }, 'main');
registerFamilyProjection({ ...testProjection, kind: SHARE_KIND, singleValueBars: () => 'share' }, 'main');
registerFamilyProjection({ ...testProjection, kind: TWO_SIDED_KIND, singleValueBars: () => 'two-sided' }, 'main');

type TestBitmap = Bitmapped & { close(): void };

async function withLane(run: (value: ReturnType<typeof fixture>) => Promise<void>, budget = Infinity, table = false, chart: ChartLane = timeCharts) {
  const prior = Object.getOwnPropertyDescriptor(globalThis, 'OffscreenCanvas');
  Object.defineProperty(globalThis, 'OffscreenCanvas', {
    value: class {
      width: number;
      height: number;
      readonly getContext: () => OffscreenCanvasRenderingContext2D | null;
      readonly transferToImageBitmap: () => ImageBitmap;
      constructor(w: number, h: number) {
        this.width = w;
        this.height = h;
        const { canvas, snapshotOps, clearOps } = makeRecordingCanvas(w, h);
        this.getContext = () => canvas.getContext('2d');
        this.transferToImageBitmap = () => {
          const bitmap = { width: this.width, height: this.height, __bpOps: snapshotOps().flat(), close() {} };
          clearOps();
          return bitmap as ImageBitmap;
        };
      }
    },
    configurable: true,
  });
  try { await run(fixture(budget, table, chart)); }
  finally {
    if (prior) Object.defineProperty(globalThis, 'OffscreenCanvas', prior);
    else Reflect.deleteProperty(globalThis, 'OffscreenCanvas');
  }
}

type ChartLane = (wake: (widget: number) => void, options: LaneRuntimeOptions) => LaneView;
const timeCharts: ChartLane = (wake, options) => createLaneView(timeChartLane, wake, options);

function fixture(budget: number, table: boolean, chart: ChartLane = timeCharts) {
  const later: (() => void)[] = [];
  const presented: Presented<TestBitmap>[] = [];
  const served: Parameters<NonNullable<LaneHost<TestBitmap>['served']>>[0][] = [];
  const hits: (string | null)[] = [];
  const hoverUpdates: number[] = [];
  const released: number[] = [];
  const sampled: number[] = [];
  const painted: number[] = [];
  let selectionCost = 0;
  let selections = 0;
  let ready = true;
  let paintCost = 0;
  let siblingCost = 0;
  let now = 1000;
  let settleArtwork!: (bitmap: ImageBitmap) => void;
  const artwork = new Promise<ImageBitmap>(resolve => { settleArtwork = resolve; });
  let offscreenGeometryReads = 0;
  const instrumentedBars: typeof barsLane = {
    ...barsLane,
    layout(...args) {
      const layout = barsLane.layout(...args);
      return { ...layout, rowTops: new Proxy(layout.rowTops, {
        get(rows, key, receiver) {
          if (key === '20') offscreenGeometryReads++;
          return Reflect.get(rows, key, receiver);
        },
      }) };
    },
  };
  const instrumentedTable: typeof tableLane = {
    ...tableLane,
    layout(...args) {
      const layout = tableLane.layout(...args);
      if (args[1].kind !== 'table-art-rank') return layout;
      return { ...layout, tops(index) {
        if (index === 20) offscreenGeometryReads++;
        return layout.tops(index);
      } };
    },
  };
  const view = table ? createLaneView(instrumentedTable, widget => lane.touch(widget), { fetchBitmap: () => artwork })
    : createLaneView(instrumentedBars, widget => lane.touch(widget), { fetchBitmap: () => artwork });
  const meters = createLaneView(meterLane, widget => lane.touch(widget));
  const charts = chart(widget => lane.touch(widget), { fetchBitmap: () => artwork });
  const workerView = {
    ...view,
    paint(...args: Parameters<typeof view.paint>) {
      if (!ready) return { surfaces: [], fields: {}, motion: false, waiting: true as const };
      painted.push(args[0].widget);
      const result = view.paint(...args);
      const playback = result.playback;
      return playback ? { ...result, playback: {
        ...playback,
        paint(...visual: Parameters<typeof playback.paint>) {
          now += paintCost;
          sampled.push(args[0].widget);
          return playback.paint(...visual);
        },
      } } : result;
    },
  };
  const lane = new Lane<TestBitmap>({
    lane: 0, lanes: 1,
    views: kind => kind === 'bars' || kind === 'table' ? workerView : kind === 'meters' ? meters : kind === 'time-chart' ? charts : { paint: input => {
      now += siblingCost;
      painted.push(input.widget);
      return { surfaces: [], fields: {}, motion: false };
    } },
     crop: async () => [], release: bytes => released.push(bytes),
    present: reply => presented.push(reply), served: reply => served.push(reply),
    hit: (_id, key) => hits.push(key), playbackHover: id => hoverUpdates.push(id), fail: assert.fail, later: fn => later.push(fn),
    clock: () => now, budget,
  });
  const window = lane.facts.window.bind(lane.facts);
  lane.facts.window = (...args) => {
    now += selectionCost;
    selections++;
    return window(...args);
  };
  const canvas = makeRecordingCanvas(480, 240);
  lane.setLaneSurface(canvas.canvas, true);
  lane.follow(1, 'panel', 'p');
  lane.bindRoute(1, 1, 9, 1, 0);
  const tablePayloads = new PayloadSender(message => lane.payloads(message));
  const bindTable = (kind = productionLinesProjection.kind, settings = productionMotionSettings(),
    options: unknown = { country: 'GER', playEfficiency: true }, generation = 1, id = 1, reducedMotion = false, pin: number | null = null, scrollLeft = 190, view?: string,
    identitySnapshot = kind === scoreboardProjection.kind ? flowIdentitySnapshot('track') : undefined) => {
    const { wire } = tablePayloads.acquire({
      family: 'table', kind, view, options, sources: { main: 1 },
      ...(identitySnapshot ? { identitySnapshot } : {}),
      settings, width: 480, height: 240, scrollLeft, scrollTop: 0, theme: TEST_THEME, audit: true, reducedMotion,
    } satisfies FamilyTableBinding);
    lane.bind(id, { generation, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin }, wire);
  };
  const bind = (measure = 1, id = 1, reducedMotion = false, mixed: boolean | 'target' | 'segments' | 'share' | 'two-sided' = false, pin: number | null = null) => {
    if (table) {
      bindTable(undefined, undefined, undefined, measure, id, reducedMotion, pin);
      return;
    }
    lane.payloads({ type: 'payloads', put: [[1, { s: 1 }], [10 + measure, measure]] });
    lane.bind(id, {
      generation: measure, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin,
    }, {
      family: 'bars', kind: mixed === 'target' ? TARGET_KIND : mixed === 'segments' ? SEGMENT_KIND : mixed === 'share' ? SHARE_KIND : mixed === 'two-sided' ? TWO_SIDED_KIND : mixed ? `${KIND}-mixed` : KIND, view: 'main', options: measure, sources: { s: 1 }, scrollTop: 0,
      width: 480, height: 240, theme: TEST_THEME, audit: true, reducedMotion,
      revisions: { options: 10 + measure, sources: 1 },
    } satisfies FamilyBarsBinding);
  };
  const mount = (count: number, sibling = false) => {
    const slots = Array.from({ length: count }, (_, i) => {
      const widget = i + 1;
      lane.mount(widget, [1], sibling && widget === count ? 'other' : table ? 'table' : 'bars', {});
      bind(1, widget);
      return { widget, x: 480 * i, y: 0, w: 480, h: 240, visible: true };
    });
    lane.setLaneSlots({
      width: 480 * count, height: 240, dpr: 1, scrollTop: 0, scrollLeft: 0, surfaceColor: TEST_THEME.surface,
      cornerRadius: 8, clipPathFallback: false, slots,
    });
  };
  mount(1);
  const mountMeter = (kind: string, view: string, options: unknown, focusedKey?: string) => {
    lane.mount(1, [1], 'meters', {
      family: 'meters', kind, view, options, sources: { main: 1 }, scrollTop: 0, width: 480, height: 240, theme: TEST_THEME,
      focusedKey, audit: focusedKey !== undefined,
    } satisfies FamilyMeterBinding);
    lane.bind(1, { generation: 2, owner: 'meters', offset: 0, pin: null, surfaces: [{ width: 480, height: 240, dpr: 1 }] });
  };
  const bindLine = (kind: string, generation: number, dpr = 2) => {
    lane.bind(1, { generation, owner: 'track', offset: 0, pin: null, surfaces: [{ width: 480, height: 240, dpr }] }, {
      family: 'time-chart', kind, view: 'main', options: {}, sources: { s: 1 }, extent: [0, 30_000],
      scrollTop: 0, width: 480, height: 240, theme: TEST_THEME, revisions: { options: 1, sources: 1 },
    } satisfies TimeChartBinding);
  };
  const mountLine = (kind: string, dpr = 2) => {
    lane.mount(1, [1], 'time-chart', {});
    bindLine(kind, 2, dpr);
  };
  const record = (hour: number, value?: Sample, seek = 1) => lane.receive('panels', datedPanel(1, hour, value, seek, 9));
  let serial = 0;
  const drain = async () => { for (let i = 0; i < 16; i++) await Promise.resolve(); };
  const request = async (hour: number, speed = 0, seek = 1, acknowledge: boolean | Ack[] = false, exact = speed === 0, target = hour, refused: Refusal[] = [], inspect = 'row:GER') => {
    const installed = Array.isArray(acknowledge) ? acknowledge
      : acknowledge ? (presented.at(-1)?.entries ?? []).map(({ widget, binding, id }) => ({ widget, binding, id })) : [];
    lane.frame({ type: 'frame', serial: ++serial, seek, now: hour, target, exact, speed, installed, refused, inspect: [[1, inspect]] });
    await drain();
  };
  const clock = (anchorPosition: number, speed: number, seek = 1, diagnostics = false, lastHour?: number, startPosition?: number) => lane.setClock(baseClock({
    anchorPosition, exactHour: Math.floor(anchorPosition), anchorTimeMs: performance.timeOrigin + now,
    speed, playing: speed > 0, seek, lastHour,
    ...(diagnostics ? { diagnostics: true } : {}),
    ...(startPosition !== undefined ? { startPosition } : {}),
  }));
  const tick = (elapsed: number) => { now += elapsed; later.splice(0).forEach(run => run()); };
  const spendOnFactSelection = (cost: number) => {
    const select = lane.facts.select.bind(lane.facts);
    lane.facts.select = (...args) => {
      now += cost;
      return select(...args);
    };
  };
  const operations = () => canvas.snapshotOps().flat();
  const bar = () => {
    const paint = operations().reverse().find(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE);
    assert.ok(paint, 'expected a painted bar');
    return paint;
  };
  const barWidth = () => Number(bar().args[2]);
  return {
    lane, canvas, record, request, clock, tick, operations, bar, barWidth, presented, served, hits, hoverUpdates, released, bind, bindTable, mount, mountMeter, mountLine, bindLine, sampled, painted, drain, spendOnFactSelection,
    selectionCost: (value: number) => { selectionCost = value; selections = 0; },
    selections: () => selections,
    finishArtwork: () => settleArtwork({ width: 20, height: 13, close() {} } as ImageBitmap),
    offscreenGeometryReads: () => offscreenGeometryReads,
    ready: (value: boolean) => { ready = value; },
    paintCost: (value: number) => { paintCost = value; },
    siblingCost: (value: number) => { siblingCost = value; },
  };
}

describe('Production lines playback', () => {
  const withTable = (run: (value: ReturnType<typeof fixture>) => Promise<void>) => withLane(run, Infinity, true);
  const fills = (f: ReturnType<typeof fixture>) => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 6 && op.fillStyle === TEST_THEME.accent);
  const labels = (f: ReturnType<typeof fixture>) => f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
  const panel = (f: ReturnType<typeof fixture>, hour = 100, handles?: string[], changed = false) =>
    f.lane.receive('panels', productionMotionPanel(1, hour, 1, 9, handles, changed));
  const reading = (f: ReturnType<typeof fixture>, hour: number, efficiencies: readonly (number | null)[]) =>
    f.lane.receive('follow', productionMotionReading(hour, 1, 9, efficiencies, hour === 100), 1);

  it('moves Production lines and their Efficiency fills together without revealing the next reading', async () => withTable(async f => {
    panel(f);
    reading(f, 100, [20, 60]);
    f.lane.receive('panels', datedPanel(1, 101));
    reading(f, 101, [80, 10]);
    await f.request(100);
    const first = f.presented.at(-1)!.entries[0]!;
    const start = fills(f).slice(-2);
    assert.equal(start.length, 2, JSON.stringify([labels(f), first.mode, first.reason]));
    f.clock(100.5, 1, 1, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    const middle = fills(f);
    assert.equal(middle.length, 2);
    assert.deepEqual(middle.map(op => op.args[1]), Array(2).fill((Number(start[0]!.args[1]) + Number(start[1]!.args[1])) / 2));
    assert.ok(Number(middle[0]!.args[2]) < Number(start[0]!.args[2]));
    assert.ok(Number(middle[1]!.args[2]) > Number(start[1]!.args[2]));
    assert.deepEqual(labels(f).filter(label => typeof label === 'string' && label.endsWith('%')), ['60%', '20%']);
    f.lane.pointer(1, 0, [32, 20], first.id, true);
    assert.equal(f.hits.at(-1), null);
    f.lane.pointer(1, 0, [32, 45], first.id, true);
    assert.equal(f.hits.at(-1), 'row:1', 'the later recorded row paints and hits on top of the overlap');
    f.canvas.clearOps();
    f.clock(101, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
    assert.deepEqual(labels(f).filter(label => typeof label === 'string' && label.endsWith('%')), ['80%', '10%']);
    await f.request(101, 1, 1, true);
    const second = f.presented.at(-1)!.entries[0]!;
    f.lane.pointer(1, 0, [32, 20], second.id, true);
    assert.equal(f.hits.at(-1), 'row:1');
    const last = fills(f);
    for (let i = 0; i < 2; i++) {
      assert.ok(Math.abs(Number(middle[i]!.args[2]) - (Number(start[i]!.args[2]) + Number(last[1 - i]!.args[2])) / 2) < .001);
    }
  }));

  it('holds an unproven fill and cuts on structure changes, duplicate handles, gaps and refusals', async () => {
    for (const reason of ['structure', 'duplicate', 'missing', 'gap', 'refused'] as const) await withTable(async f => {
      panel(f, 100, reason === 'duplicate' ? ['1', '1'] : undefined);
      reading(f, 100, [20, 20]);
      if (reason === 'structure') panel(f, 101, undefined, true);
      if (reason === 'refused') f.lane.receive('panels', datedRecord(1, 101, 0, 'Production lines were refused'));
      if (reason === 'duplicate' || reason === 'missing') f.lane.receive('panels', datedPanel(1, 101));
      if (reason !== 'gap') reading(f, 101, [reason === 'missing' ? null : 80, reason === 'missing' ? 20 : 80]);
      await f.request(100);
      const recorded = fills(f).map(op => op.args);
      assert.equal(recorded.length, 2, reason);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, reason);
      assert.deepEqual(fills(f).map(op => op.args), recorded, reason);
    });
  });

  const electionIdentity = (replaceAt?: number) => flowIdentitySnapshot('track', { bounds: [0, 200], replace: replaceAt !== undefined, replaceAt, replaced: 1 });

  it('finds the Next elections day late in a long unchanged reading without projecting every earlier day', async t => withTable(async f => {
    const elections = { branchId: '1', recorded: true, unknown: 0, refused: null, warnings: [], rows: [{ key: 'GER', tag: 'GER', interval: 48, last: 24 * 295, next: 24 * 305 }] };
    const late = 24 * 300;
    f.bindTable(electionsProjection.kind, tableDefaults(ELECTION_COLUMNS, ELECTIONS_BASE), {}, 1, 1, false, null, 190, undefined,
      flowIdentitySnapshot('track', { bounds: [0, 24 * 400] }));
    f.lane.receive('panels', datedPanel(1, 0, elections));
    f.lane.receive('panels', datedPanel(1, 24 * 400));
    await f.request(late);
    const projected = t.mock.method(electionsProjection, 'project');
    f.clock(late + 12, 1, 1, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1, 'the term moves toward the next day');
    assert.ok(projected.mock.callCount() <= 24, `a cold playback cache projected ${projected.mock.callCount()} times`);
  }));

  it('holds the Next elections term across a replaced country holder, and after a seek until the stream proves the reading', async () => {
    for (const reason of ['holder', 'seek'] as const) await withTable(async f => {
      const elections = { branchId: '1', recorded: true, unknown: 0, refused: null, warnings: [], rows: [{ key: 'GER', tag: 'GER', interval: 48, last: 0, next: 240 }] };
      const term = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 6 && !String(op.fillStyle).startsWith('rgba')).map(op => Number(op.args[2]));
      f.bindTable(electionsProjection.kind, tableDefaults(ELECTION_COLUMNS, ELECTIONS_BASE), {}, 1, 1, false, null, 190, undefined, electionIdentity(reason === 'holder' ? 120 : undefined));
      f.lane.receive('panels', datedPanel(1, 96, elections));
      f.lane.receive('panels', datedPanel(1, 140));
      if (reason === 'seek') {
        f.lane.stream(1, 2, 105);
        await f.request(105, 0, 2);
      } else await f.request(96);
      const recorded = term().at(-1);
      f.clock(110.5, 1, reason === 'seek' ? 2 : 1, true);
      f.canvas.clearOps();
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, reason);
      assert.equal(term().at(-1), recorded, reason);
    });
  });

  it('moves the Next elections term toward the next day inside one proven reading, and a rescheduled election cuts', async () => withTable(async f => {
    const elections = (next: number) => ({ branchId: '1', recorded: true, unknown: 0, refused: null, warnings: [],
      rows: [{ key: 'GER', tag: 'GER', interval: 48, last: 0, next }] });
    const term = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 6 && !String(op.fillStyle).startsWith('rgba')).map(op => Number(op.args[2]));
    f.bindTable(electionsProjection.kind, tableDefaults(ELECTION_COLUMNS, ELECTIONS_BASE), {}, 1, 1, false, null, 190, undefined, electionIdentity());
    f.lane.receive('panels', datedPanel(1, 96, elections(240)));
    f.lane.receive('panels', datedPanel(1, 124));
    f.lane.receive('panels', datedPanel(1, 125, elections(480)));
    f.lane.receive('panels', datedPanel(1, 140));
    await f.request(96);
    const dayFour = term().at(-1)!;
    await f.request(120);
    const dayFive = term().at(-1)!;
    assert.ok(dayFour < dayFive, JSON.stringify([dayFour, dayFive]));
    await f.request(96);
    f.clock(108, 1, 1, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1, 'the term moves between the recorded days of one proven reading');
    assert.ok(Math.abs(term().at(-1)! - (dayFour + dayFive) / 2) < .001);
    const texts = f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
    assert.ok(texts.includes('40%') && !texts.includes('50%'), 'the figure stays at the recorded day');
    f.clock(121, 1, 1, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0, 'a rescheduled election cuts instead of gliding');
    assert.equal(term().at(-1), dayFive);
  }));

  it('holds a Production lines Efficiency track that extends into the preceding cell', async () => withTable(async f => {
    const settings = productionMotionSettings();
    settings.columns.efficiency!.width = 40;
    f.bindTable(productionLinesProjection.kind, settings);
    panel(f);
    reading(f, 100, [20, 60]);
    f.lane.receive('panels', datedPanel(1, 101));
    reading(f, 101, [10, 80]);
    await f.request(100);
    const recorded = fills(f).map(op => op.args);
    assert.equal(recorded.length, 2);
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
    assert.deepEqual(fills(f).map(op => op.args), recorded);
  }));
});

it('Occupied states carries the painted wider fit while the page is behind and refits on pause', async () => withLane(async f => {
  const kind = occupiedStatesProjection.kind;
  const settings = tableDefaults(OCCUPIED_COLUMNS, { ...OCCUPIED_BASE, sort: { column: 'resistance', direction: 'descending' } });
  settings.order = ['state', 'law', 'resistance', ...settings.order.filter(key => key !== 'state' && key !== 'law' && key !== 'resistance')];
  for (const key of settings.order.slice(3)) settings.columns[key]!.show = false;
  settings.columns.state!.width = 140;
  f.bindTable(kind, settings, {
    filter: { passing: null, unrecorded: [], bounds: [] }, role: 'occupier', lawAs: 'text', filterAll: true, playFills: true,
  }, 1, 1, false, null, 0);
  const keys = Array.from({ length: 42 }, (_, i) => BigInt(i + 1));
  f.lane.receive('panels', datedPanel(1, 100, {
    complete: true, missing: null, strengthMissing: 'Unavailable', garrisonRedRaw: null, warnings: [],
    laws: [
      { token: 'long', name: 'A long occupation law title', icon: null, missing: null },
      { token: 'wider', name: 'A wider recorded occupation law name', icon: null, missing: null },
      { token: 'short', name: 'Law', icon: null, missing: null },
    ],
    states: keys.map((key, i) => ({
      state: Number(key), name: `State ${key}`, nameMissing: null, owner: null, occupied: null, occupier: null, garrisonRequiredSign: null,
      garrisonAlert: false, assignedKnown: false, garrisonMissing: null,
      law: i === 0 ? 'long' : i === keys.length - 1 ? 'wider' : 'short', lawMissing: null,
    })),
    live: {
      groups: [{ table: 1, columns: [0], keys: keys.map(String), follow: 0x8000_0010 }],
      kinds: [{ id: 'resistance', op: 'value', scale: 1 }],
      rows: keys.map(String),
      cells: keys.flatMap((_, i) => [i, 0, 1, 0, i, 0]),
    },
  }));
  const reading = (hour: number, long: bigint, short: bigint, wider: bigint) => {
    const first = hour === 100;
    if (!first) f.lane.receive('panels', datedPanel(1, hour));
    f.lane.receive('follow', message(hour, [{ id: 0x8000_0010, answer: {
      keys, columns: 1, values: keys.map((_, i) => i === 0 ? long : i === keys.length - 1 ? wider : short), changed: !first,
    } }], first, 9, 1));
  };
  reading(100, 9_000_000n, 2_000_000n, 500_000n);
  reading(101, 1_000_000n, 6_000_000n, 500_000n);
  reading(102, 1_000_000n, 5_000_000n, 9_000_000n);
  reading(103, 1_000_000n, 6_000_000n, 500_000n);
  const widths = () => {
    const field = f.presented.flatMap(reply => reply.entries).reverse().find(entry => typeof entry.fields.widths === 'object')?.fields.widths;
    return (field as { widths: Record<string, number> }).widths;
  };
  const trackX = () => f.operations().find(op => op.op === 'roundRect' && op.args[3] === 6)?.args[0];
  await f.request(100);
  const initial = widths();
  const initialX = trackX();
  assert.notEqual(initialX, undefined);
  f.canvas.clearOps();
  f.clock(100.5, 1, 1, true);
  f.tick(0);
  assert.equal(f.served.at(-1)?.changed, 1, 'the narrower next sample uses the installed fit');
  assert.equal(trackX(), initialX);
  f.canvas.clearOps();
  f.clock(101, 1, 1, true);
  f.tick(0);
  assert.equal(trackX(), initialX, 'the recorded canvas keeps the same fit as the header');
  await f.request(101, 1, 1, true);
  assert.equal(f.presented.at(-1)?.entries[0]?.lo, 101);
  assert.deepEqual(widths(), initial, 'the header keeps the installed fit at the recorded cut');
  f.canvas.clearOps();
  f.clock(101.5, 1, 1, true);
  f.tick(0);
  assert.equal(f.served.at(-1)?.changed, 0, 'the wider fit at 102 is a recorded cut');
  assert.equal(trackX(), initialX, 'the wider successor does not shift the current track early');
  const before = f.presented.length;
  f.canvas.clearOps();
  f.clock(102, 1, 1, true);
  f.tick(0);
  const wideX = trackX();
  assert.notEqual(wideX, undefined);
  assert.notEqual(wideX, initialX, 'the fit grows when the wider law reaches the sample');
  f.canvas.clearOps();
  f.clock(103, 1, 1, true);
  f.tick(0);
  assert.equal(f.presented.length, before, 'the page is still at the narrow reading');
  assert.equal(trackX(), wideX, 'the next narrow reading keeps the last painted fit');
  await f.request(103, 1, 1, true);
  assert.ok(widths().law! > initial.law!, 'the header catches up with the fit already painted by the worker');
  f.clock(103, 0);
  await f.request(103, 0, 1, true);
  assert.ok(widths().law! < initial.law!, 'the paused table refits to the short laws in its sample');
}, Infinity, true));

describe('table cell shape playback', () => {
  for (const shape of TABLE_SHAPES) {
    it(`moves the ${shape} geometry and retains the recorded readout`, async () => withLane(async f => {
      f.bindTable(shapeMotionProjection.kind, shapeMotionSettings(), { shape }, 1, 1, false, null, 0);
      f.lane.receive('panels', datedPanel(1, 100, {}));
      f.lane.receive('panels', datedPanel(1, 101, { end: true }));
      await f.request(100);
      const tokens = resolveKitTokens(TEST_THEME);
      const ink = (op: CanvasOp) => {
        const h = op.args[3];
        if (shape === 'split') return op.op === 'fillRect' && h === 3;
        if (op.op !== 'roundRect') return false;
        if (shape === 'net') return h === 12 && op.fillStyle === tokens.twoWayNeutral;
        if (shape === 'signed') return h === 12 && (op.fillStyle === tokens.shortFill || op.fillStyle === tokens.netBar);
        if (shape === 'rate') return h === 4 && (op.fillStyle === tokens.goodFill || op.fillStyle === tokens.shortFill);
        if (shape === 'share') return h === 4 && op.fillStyle === TEST_THEME.grey;
        return h === 18 && op.fillStyle === TEST_THEME.accent;
      };
      const widths = () => f.operations().filter(ink).map(op => shape === 'tint' ? op.globalAlpha : Number(op.args[2]));
      const figures = () => f.operations().filter(op => op.op === 'fillText').map(op => [op.args[0], op.fillStyle]);
      const paintAt = (hour: number) => {
        f.canvas.clearOps();
        f.clock(hour, 1, 1, true);
        f.tick(0);
      };
      const first = widths();
      const recorded = figures();
      assert.ok(first.length, shape);
      paintAt(100.5);
      assert.equal(f.served.at(-1)?.changed, 1);
      const halfway = widths();
      assert.deepEqual(figures(), recorded);
      if (shape === 'signed' || shape === 'net') {
        assert.deepEqual(halfway, shape === 'signed' ? [] : first.slice(1), 'the moving bar meets its zero axis');
        paintAt(100.25);
        assert.equal(widths()[0], first[0]! / 2);
        paintAt(100.75);
        assert.equal(widths()[0], first[0]! / 2);
        if (shape === 'signed') assert.equal(f.operations().find(ink)?.fillStyle, tokens.netBar);
        assert.deepEqual(figures(), recorded);
      }
      paintAt(101);
      const last = widths();
      if (shape !== 'signed' && shape !== 'net') {
        assert.equal(halfway.length, first.length);
        halfway.forEach((width, at) => assert.ok(Math.abs(width - (first[at]! + last[at]!) / 2) < 1e-9, shape));
      }
    }, Infinity, true));
  }

  it('holds each incomplete shape and keeps the recorded sign of Trade tints', async () => {
    const cases: readonly (readonly [typeof TABLE_SHAPES[number], ShapeReading])[] = [
      ...TABLE_SHAPES.map(shape => [shape, { missing: true }] as const),
      ['tint', { end: true, oppositeTint: true }],
    ];
    for (const [shape, next] of cases) await withLane(async f => {
      f.bindTable(shapeMotionProjection.kind, shapeMotionSettings(), { shape }, 1, 1, false, null, 0);
      f.lane.receive('panels', datedPanel(1, 100, {}));
      f.lane.receive('panels', datedPanel(1, 101, next));
      await f.request(100);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, shape);
    }, Infinity, true);
  });

  it('moves table tints across the entire proven stretch', async () => withLane(async f => {
    f.bindTable(shapeMotionProjection.kind, shapeMotionSettings(), { shape: 'tint' }, 1, 1, false, null, 0);
    f.lane.receive('panels', datedPanel(1, 100, {}));
    f.lane.receive('panels', datedPanel(1, 102));
    f.lane.receive('panels', datedPanel(1, 103, { end: true }));
    await f.request(100);
    const alpha = () => f.operations().find(op => op.op === 'roundRect' && op.args[3] === 18 && op.fillStyle === TEST_THEME.accent)?.globalAlpha;
    const start = alpha()!;
    for (const hour of [100.5, 101.5, 102.5]) {
      f.canvas.clearOps();
      f.clock(hour, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, String(hour));
      assert.ok(Math.abs(alpha()! - (start + .2 * (hour - 100) / 3)) < 1e-9, String(hour));
    }
  }, Infinity, true));

  it('opens and closes the win-rate gutter as a recorded side reaches zero', async () => {
    for (const zeroAt of [100, 101]) await withLane(async f => {
      f.bindTable(shapeMotionProjection.kind, shapeMotionSettings(), { shape: 'rate' }, 1, 1, false, null, 0);
      f.lane.receive('panels', datedPanel(1, 100, { singleRateSide: zeroAt === 100 }));
      f.lane.receive('panels', datedPanel(1, 101, { singleRateSide: zeroAt === 101, end: true }));
      await f.request(100);
      const tokens = resolveKitTokens(TEST_THEME);
      const segments = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 4
        && (op.fillStyle === tokens.goodFill || op.fillStyle === tokens.shortFill)).slice(0, 2);
      const start = segments();
      assert.equal(start[0]!.args[2], zeroAt === 100 ? 40 : 10);
      const x = Number(start[0]!.args[0]);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      const middle = segments();
      const winWidth = zeroAt === 100 ? 34.5 : 25;
      assert.deepEqual(middle.map(op => [Number(op.args[0]) - x, op.args[2]]),
        [[0, winWidth], [winWidth + .5, zeroAt === 100 ? 5 : 14.5]]);
      f.canvas.clearOps();
      f.clock(101, 1, 1, true);
      f.tick(0);
      assert.equal(segments()[0]!.args[2], zeroAt === 101 ? 40 : 29);
    }, Infinity, true);
  });

  it('holds a two-sided bar whose moving edge would enter the recorded figure', async () => withLane(async f => {
    const settings = shapeMotionSettings();
    settings.columns.net!.width = 80 + 2 * CELL_INSET;
    f.bindTable(shapeMotionProjection.kind, settings, { shape: 'net' }, 1, 1, false, null, 0);
    f.lane.receive('panels', datedPanel(1, 100, { narrowNet: true }));
    f.lane.receive('panels', datedPanel(1, 101, { narrowNet: true, end: true }));
    await f.request(100);
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
  }, Infinity, true));
});

describe('table bars behind recorded figures', () => {
  const gameScoreSettings = tableDefaults(gameScoreColumns(), { density: 'normal', sort: { column: 'total', direction: 'descending' } });
  const arrows = (f: ReturnType<typeof fixture>) => f.operations().filter(op => op.op === 'fillText' && /^[▲▼]/.test(String(op.args[0])));
  const bindRankedScoreboard = (f: ReturnType<typeof fixture>, playBars = true) => {
    const settings = { ...scoreboardMotionSettings(), showRank: true };
    f.bindTable(scoreboardProjection.kind, settings, { ...scoreboardMotionOptions(playBars), rankMarkers: true }, 1, 1, false, null, 0);
  };
  it('slides Scoreboard ranks across a proven stretch and restarts from cold after a seek or resume', async () => withLane(async f => {
    const settings = { ...scoreboardMotionSettings(), showRank: true };
    for (const [key, column] of Object.entries(settings.columns)) column.show = key === 'factories' || key === 'country';
    const populate = (seek: number) => {
      f.bindTable(scoreboardProjection.kind, settings, scoreboardMotionOptions(), seek, 1, false, null, 0);
      f.lane.receive('panels', scoreboardMotionPanel(1, 100, seek, 9, scoreStart));
      f.lane.receive('panels', datedPanel(1, 102, undefined, seek, 9));
      f.lane.receive('panels', scoreboardMotionPanel(1, 103, seek, 9, scoreEnd));
    };
    const yOf = (text: string) => Number(f.operations().find(op => op.op === 'fillText' && op.args[0] === text)?.args[2]);
    const paint = (position: number, seek: number, start?: number) => {
      f.canvas.clearOps();
      f.clock(position, 1, seek, true, undefined, start);
      f.tick(0);
    };
    populate(1);
    await f.request(100);
    const top = yOf('100'), bottom = yOf('40');
    assert.ok(top < bottom);
    assert.equal(yOf('1'), top);
    assert.equal(yOf('2'), bottom);
    paint(101.5, 1);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.deepEqual(f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 22).map(op => op.args[2]), [49.5, 45]);
    assert.deepEqual([yOf('1'), yOf('100'), yOf('2'), yOf('40')], Array(4).fill((top + bottom) / 2));

    f.lane.bindRoute(1, 1, 9, 2, 0);
    populate(2);
    f.clock(101, 0, 2);
    f.canvas.clearOps();
    await f.request(101, 0, 2);
    assert.deepEqual([yOf('100'), yOf('40')], [top, bottom]);
    paint(101.01, 2, 101);
    assert.ok(Math.abs(yOf('100') - top) < 1);
    paint(102, 2, 101);
    assert.deepEqual([yOf('100'), yOf('40')], Array(2).fill((top + bottom) / 2));
    f.clock(102, 0, 2);
    f.canvas.clearOps();
    await f.request(102, 0, 2, true);
    assert.deepEqual([yOf('100'), yOf('40')], [top, bottom]);
    paint(102.01, 2, 102);
    assert.ok(Math.abs(yOf('100') - top) < 1);
    paint(102.5, 2, 102);
    assert.deepEqual([yOf('100'), yOf('40')], Array(2).fill((top + bottom) / 2));
    paint(103, 2, 102);
    assert.deepEqual([yOf('200'), yOf('110')], [top, bottom]);
  }, Infinity, true));
  for (const sample of [
    { kind: scoreboardProjection.kind, settings: scoreboardMotionSettings(), options: scoreboardMotionOptions(), column: 'factories',
      send: (hour: number, values: readonly (number | null)[], changed = false) => scoreboardMotionPanel(1, hour, 1, 9, values, changed) },
    { kind: gameScoreProjection.kind, view: 'table', settings: gameScoreSettings, options: gameScoreMotionOptions, column: 'total',
      send: (hour: number, values: readonly (number | null)[], changed = false) => gameScoreMotionPanel(1, hour, values, changed) },
  ]) {
    it(`moves ${sample.kind} between cold maxima while keeping the recorded figures`, async () => withLane(async f => {
      for (const [key, col] of Object.entries(sample.settings.columns)) col.show = key === sample.column || key === 'country';
      f.bindTable(sample.kind, sample.settings, sample.options, 1, 1, false, null, 0, sample.view);
      f.lane.receive('panels', sample.send(100, scoreStart));
      f.lane.receive('panels', sample.send(101, scoreEnd));
      await f.request(100);
      const widths = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 22).map(op => Number(op.args[2]));
      const figures = () => f.operations().filter(op => op.op === 'fillText' && /^\d+$/.test(String(op.args[0]))).map(op => op.args[0]);
      assert.deepEqual(widths().slice(-2), [64, 26]);
      f.clock(100.5, 1, 1, true);
      f.canvas.clearOps();
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1);
      assert.deepEqual(widths(), [49.5, 45]);
      assert.deepEqual(figures().filter(text => text !== '1' && text !== '2'), ['100', '40']);
      f.clock(101, 1, 1, true);
      f.canvas.clearOps();
      f.tick(0);
      assert.deepEqual(widths(), [64, 35]);
      assert.deepEqual(figures().filter(text => text !== '1' && text !== '2'), ['200', '110']);
    }, Infinity, true));

    it(`holds ${sample.kind}'s whole column for missing or partial maxima and cuts changed membership or identity`, async () => {
      for (const end of [
        sample.send(101, [200, null]), sample.send(101, [200, 110], true), sample.send(101, [200]),
      ]) {
        await withLane(async f => {
          f.bindTable(sample.kind, sample.settings, sample.options, 1, 1, false, null, 0, sample.view);
          f.lane.receive('panels', sample.send(100, scoreStart));
          f.lane.receive('panels', end);
          await f.request(100);
          f.clock(100.5, 1, 1, true);
          f.tick(0);
          assert.equal(f.served.at(-1)?.changed, 0);
        }, Infinity, true);
      }
    });
  }

  it('holds a bar whose edge would cross the recorded figure and holds bars switched off', async () => {
    for (const [settings, start, end] of [
      [scoreboardMotionSettings(), [3, 100], [60, 150]],
      [{ ...scoreboardMotionSettings(), barsBehind: 'off' as const }, scoreStart, [110, 200]],
    ] as const) {
      await withLane(async f => {
        f.bindTable(scoreboardProjection.kind, settings, scoreboardMotionOptions(), 1, 1, false, null, 0);
        f.lane.receive('panels', scoreboardMotionPanel(1, 100, 1, 9, start));
        f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, end));
        await f.request(100);
        f.clock(100.5, 1, 1, true);
        f.tick(0);
        assert.equal(f.served.at(-1)?.changed, 0);
      }, Infinity, true);
    }
  });

  it('repaints finished table artwork without rebuilding the row crossing window', async () => withLane(async f => {
    const kind = 'table-art-rank';
    const columns: TableModel['columns'] = [
      { key: 'country', label: 'Country', as: 'flagName', offered: ['flagName'], text: true, priority: 0, pinned: true },
      { key: 'score', label: 'Score', as: 'faint', offered: ['faint'], numeric: true, priority: 1, widest: ['150'] },
    ];
    const flag = readyArt('art://table-art-rank', { frame: defaultArtFrame(20, 13) });
    registerFamilyProjection({
      family: 'table', kind, playback: () => true,
      project(view): TableModel {
        const reading = view.panel<Sample>('main')!;
        return { hour: view.hour, columns, fillPlayback: { structure: { fields: [] }, columns: [], behindColumns: ['score'] },
          rows: Array.from({ length: 24 }, (_, i) => ({
            key: String(i), name: `Country ${i}`, cells: {
              country: { value: knownValue(`Country ${i}`), ...(i === 0 ? { art: flag, iconSlot: true } : {}) },
              score: { value: knownValue(i === 0 ? reading.value! : 101 - i) },
            },
          })),
        };
      },
    });
    f.bindTable(kind, tableDefaults(columns, { density: 'normal', sort: { column: 'score', direction: 'descending' } }), {}, 1, 1, false, null, 0);
    f.record(100, { value: 150 });
    f.record(101, { value: 99 });
    await f.request(100);
    const before = f.offscreenGeometryReads();
    f.clock(100.25, 1, 1, true);
    f.tick(0);
    const reads = f.offscreenGeometryReads();
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.equal(reads - before, 2);
    f.canvas.clearOps();
    f.finishArtwork();
    await f.drain();
    f.clock(100.75, 1);
    f.tick(0);
    assert.ok(f.operations().some(op => op.op === 'drawImage'));
    assert.equal(f.offscreenGeometryReads(), reads);
  }, Infinity, true));

  it('paints the normal rank-change arrows at the recorded reorder during behind-bar playback', async () => {
    const paint = async (playBars: boolean) => {
      const result: string[] = [];
      await withLane(async f => {
        bindRankedScoreboard(f, playBars);
        f.lane.receive('panels', scoreboardMotionPanel(1, 100, 1, 9, scoreStart));
        f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, scoreEnd));
        await f.request(100, 1);
        f.clock(100.5, 1, 1, true);
        f.tick(0);
        assert.deepEqual(arrows(f), []);
        f.canvas.clearOps();
        if (playBars) {
          f.clock(101, 1, 1, true, 101);
          f.tick(0);
        } else {
          await f.request(101, 1, 1, true);
        }
        result.push(...arrows(f).map(op => String(op.args[0])));
        if (playBars) {
          const readingArrows = arrows(f).map(op => op.args);
          f.canvas.clearOps();
          f.tick(500);
          assert.deepEqual(arrows(f).map(op => op.args), readingArrows, 'the recorded ranks stay at the same positions');
          f.canvas.clearOps();
          f.tick(2500);
          assert.deepEqual(arrows(f), [], 'rank arrows expire even at the last recorded hour');
          assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'), 'the worker repaints the last reading to clear the arrows');
        }
      }, Infinity, true);
      return result;
    };
    const main = await paint(false);
    assert.deepEqual(main.sort(), ['▲1', '▼1']);
    assert.deepEqual((await paint(true)).sort(), main);
  });

  it('keeps the same rank arrows when the successor arrives one worker tick late', async () => {
    const paint = async (late: boolean) => {
      const seen: unknown[] = [];
      await withLane(async f => {
        bindRankedScoreboard(f);
        f.lane.receive('panels', scoreboardMotionPanel(1, 100, 1, 9, scoreStart));
        const successor = () => f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, scoreEnd));
        if (!late) successor();
        await f.request(100, 1);
        f.clock(100.5, 1, 1, true);
        f.tick(0);
        f.clock(101, 1, 1, true);
        if (late) {
          f.canvas.clearOps();
          f.tick(0);
          assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '100'), 'the worker held hour 100');
          assert.deepEqual(arrows(f), []);
          successor();
        }
        f.canvas.clearOps();
        f.tick(0);
        assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'), 'the worker painted hour 101');
        seen.push(...arrows(f).map(op => op.args));
      }, Infinity, true);
      return seen;
    };
    const onTime = await paint(false);
    assert.equal(onTime.length, 2);
    assert.deepEqual(await paint(true), onTime);
  });

  it('retains rank arrows through held repaints until their original deadline', async () => withLane(async f => {
    bindRankedScoreboard(f);
    f.lane.receive('panels', scoreboardMotionPanel(1, 100, 1, 9, scoreStart));
    f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, scoreEnd));
    await f.request(100, 1);
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    f.canvas.clearOps();
    f.clock(101, 1, 1, true);
    f.tick(0);
    const recorded = arrows(f).map(op => op.args);
    assert.equal(recorded.length, 2);
    f.clock(102, 1, 1, true);
    f.canvas.clearOps();
    f.tick(2499);
    assert.deepEqual(arrows(f).map(op => op.args), recorded);
    f.canvas.clearOps();
    f.tick(1);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'), 'the worker still held hour 101');
    assert.deepEqual(arrows(f), [], 'a held repaint does not restart the expiry timer');
  }, Infinity, true));

  it('keeps the deadline of the recorded reorder when playback slows and the held reading is rebuilt', async () => withLane(async f => {
    bindRankedScoreboard(f);
    f.lane.receive('panels', scoreboardMotionPanel(1, 100, 1, 9, scoreStart));
    f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, scoreEnd));
    await f.request(100, 720);
    f.clock(100.5, 720, 1, true, 101);
    f.tick(0);
    f.canvas.clearOps();
    f.clock(101, 720, 1, true, 101);
    f.tick(0);
    const recorded = arrows(f).map(op => op.args);
    assert.equal(recorded.length, 2);
    f.clock(101, 24, 1, true, 101);
    f.lane.receive('panels', scoreboardMotionPanel(1, 101, 1, 9, scoreEnd));
    f.canvas.clearOps();
    f.tick(1499);
    assert.deepEqual(arrows(f).map(op => op.args), recorded, 'the rebuilt reading keeps the recorded arrows');
    f.canvas.clearOps();
    f.tick(1);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'), 'the worker still held hour 101');
    assert.deepEqual(arrows(f), [], 'the slower speed does not lengthen the hold');
  }, Infinity, true));
});

describe('table fill playback across fresh seeded replies', () => {
  const filter = { passing: null, unrecorded: [], bounds: [] };
  const lines = ['1', '2'].map((handle, index) => ({
    handle, kind: 'military', variant: String(index + 1), mio: '0', priority: 0, maxFactories: 5, output: null,
  }));
  const state = { state: 1, name: 'State', nameMissing: null, owner: 'FRA', occupied: 'FRA', occupier: 'GER',
    garrisonRequiredSign: null, garrisonAlert: false, assignedKnown: false, garrisonMissing: null, law: null, lawMissing: null };
  const cases = [
    {
      kind: productionLinesProjection.kind, settings: productionMotionSettings(), options: { country: 'GER', playEfficiency: true },
      panel: (cut: boolean) => ({ branchId: '1', tag: 'GER', decimals: 5, missing: null, outputMissing: null, warnings: [],
        variants: [], organisations: [], icons: [], lines: cut ? lines.slice(0, 1) : lines }),
      keys: ['1', '2'], column: 'efficiency', scale: 1, factor: 32768, cut: 'membership',
    },
    {
      kind: occupiedStatesProjection.kind, settings: tableDefaults(OCCUPIED_COLUMNS, OCCUPIED_BASE),
      options: { filter, role: 'occupier', lawAs: 'text', filterAll: true, playFills: true },
      panel: (cut: boolean) => ({ complete: true, missing: null, strengthMissing: 'Unavailable', garrisonRedRaw: null, laws: [], warnings: [],
        states: [cut ? { ...state, occupier: 'ITA' } : state] }),
      keys: ['1'], column: 'resistance', scale: 1, factor: 100000, cut: 'identity',
    },
    {
      kind: exilesProjection.kind, settings: tableDefaults(EXILE_COLUMNS, EXILE_BASE), options: { filter, playLegitimacy: true },
      panel: () => ({ branchId: '1', view: 'exiles', exiles: [{ id: '2', tag: 'FRA', host: 'GER' }], exilesMissing: null, unavailable: [], warnings: [] }),
      keys: ['2'], column: 'legitimacy', scale: 0.00001, factor: 100000, cut: 'scale',
    },
  ];
  for (const sample of cases) {
    it(`moves ${sample.kind} across seeded replies and cuts on changed ${sample.cut}`, async () => withLane(async f => {
      for (const [key, column] of Object.entries(sample.settings.columns)) column.show = key === sample.column;
      f.bindTable(sample.kind, sample.settings, sample.options);
      const send = (hour: number, reading: number, cut = false) => {
        const keys = cut && sample.cut === 'membership' ? sample.keys.slice(0, 1) : sample.keys;
        const scale = cut && sample.cut === 'scale' ? sample.scale / 2 : sample.scale;
        const live: KeyedLiveSection = {
          groups: [{ ref: 'group', table: 1, columns: [0], keys, follow: 0x8000_0010, seedHour: hour, values: keys.map(() => reading * sample.factor) }],
          kinds: [{ ref: 'kind', id: sample.column, op: 'value', scale }],
          cellsByRow: Object.fromEntries(keys.map(key => [key, { [sample.column]: ['kind', [['group', key, 0]]] }])),
        };
        f.lane.receive('panels', datedPanel(1, hour, { ...sample.panel(cut), live }));
      };
      send(100, 20);
      send(101, 80);
      send(102, 60, true);
      await f.request(100);
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, 'fresh live values and seed hours are compatible');
      f.clock(101.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, `changed ${sample.cut} cuts`);
    }, Infinity, true));
  }
});

it('moves naval fills across new wire replies and cuts when their structure or denominator changes', () => {
  const ship = (hull: string, maximum = '100'): YardShip => ({
    handle: '90', name: 'Ship', nameRebuilt: null, design: null, class: null, classIcon: null, classIconMissing: null, hull, maximum, taskForce: null, policy: null,
  });
  const repairs = (hull: string, maximum = '100', province = 11): NavalRepairsReply => ({
    censusComplete: true, warnings: [], usedDockyards: 1, repairLimit: 3, queuedShips: 1,
    ports: [{ province, name: 'Port', priority: 2, policy: null, dockyards: 1, queue: [ship(hull, maximum)], queueMissing: null }],
  });
  const refits = (progress: string, hull: string, cost = '100', target = 'Refit'): NavalRefitsReply => ({
    censusComplete: true, warnings: [], missing: null, ships: 1, dockyards: 1, costRead: 100,
    lines: [{ handle: '7', target, progress, cost, dockyards: 1, remaining: String(Number(cost) - Number(progress)), ships: [ship(hull)], shipsMissing: null }],
  });
  const surface = { width: 900, height: 240, dpr: 1 };
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  for (const sample of [
    { projection: dockyardsProjection, parent: '11', columns: ['strength'], first: repairs('20'), next: repairs('80'),
      cuts: [repairs('80', '200'), repairs('80', '100', 12), { ...repairs('80'), censusComplete: false }] },
    { projection: refitsProjection, parent: '7', columns: ['progress', 'strength'], first: refits('20', '30'), next: refits('80', '70'),
      cuts: [refits('80', '70', '200'), refits('80', '70', '100', 'New design')] },
  ]) {
    const modelAt = (hour: number, panel: NavalRepairsReply | NavalRefitsReply) => sample.projection.project(createBoundedReadView({
      hour, panels: new Map([['main', panel]]),
    }), { playFills: true });
    const from = modelAt(100, sample.first), to = modelAt(101, sample.next);
    const binding: FamilyTableBinding = {
      family: 'table', kind: sample.projection.kind, options: {}, sources: {}, ...surface, theme: TEST_THEME,
      scrollLeft: 0, scrollTop: 0, settings: tableDefaults(from.columns, { density: 'normal', sort: { column: 'name', direction: 'ascending' } }),
      expanded: { [sample.parent]: true },
    };
    const layoutOf = (model: TableModel) => tableLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 0 });
    const frame = { model: from, layout: layoutOf(from), binding, surface, theme: TEST_THEME } as Parameters<typeof tableLane.paint>[1];
    const moving = tableLane.playback!.frame(frame, to, .5, () => layoutOf(to), true);
    assert.ok(moving, sample.projection.kind);
    assert.deepEqual([...(moving as typeof frame & { playbackFills: TablePlaybackFills }).playbackFills.columns.keys()], sample.columns);
    for (const cut of sample.cuts) {
      const changed = modelAt(101, cut);
      assert.equal(tableLane.playback!.frame(frame, changed, .5, () => layoutOf(changed), true), null, sample.projection.kind);
    }
  }
});

it('moves refit dockyard bars while a changed progress denominator holds its track', () => {
  const reply = (cost: string, dockyards: readonly number[]): NavalRefitsReply => ({
    censusComplete: true, warnings: [], missing: null, ships: 0, dockyards: dockyards[0]! + dockyards[1]!, costRead: 100,
    lines: dockyards.map((amount, index) => ({
      handle: String(index + 1), target: `Refit ${index + 1}`, progress: index === 0 ? '30' : '40', cost,
      dockyards: amount, remaining: '70', ships: [], shipsMissing: null,
    })),
  });
  const modelAt = (hour: number, data: NavalRefitsReply) => refitsProjection.project(createBoundedReadView({
    hour, panels: new Map([['main', data]]),
  }), { playFills: true, playBars: true });
  const from = modelAt(100, reply('100', [60, 100]));
  const to = modelAt(101, reply('200', [80, 110]));
  const surface = { width: 900, height: 240, dpr: 1 };
  const binding: FamilyTableBinding = {
    family: 'table', kind: refitsProjection.kind, options: {}, sources: {}, ...surface, theme: TEST_THEME, scrollLeft: 0, scrollTop: 0,
    settings: tableDefaults(from.columns, { density: 'normal', sort: { column: 'name', direction: 'ascending' } }),
  };
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  const layoutOf = (model: TableModel) => tableLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 0 });
  const frame = { model: from, layout: layoutOf(from), binding, surface, theme: TEST_THEME } as Parameters<typeof tableLane.paint>[1];
  const moving = tableLane.playback!.frame(frame, to, .5, () => layoutOf(to), true);
  assert.ok(moving);
  assert.deepEqual([...(moving as typeof frame & { playbackFills: TablePlaybackFills }).playbackFills.columns.keys()], ['dockyards']);
});

function topRowPoint(nav: unknown): [number, number] {
  const entry = (nav as readonly [string, string, number, number, string, unknown, number, number][])[0]!;
  return [32, entry[6] + entry[7] / 2];
}

function sideWidth(f: ReturnType<typeof fixture>, color: string): number {
  const op = f.operations().reverse().find(item => item.op === 'roundRect' && item.fillStyle === color);
  assert.ok(op, `expected side ${color}`);
  return Number(op.args[2]);
}

function outlineWidth(f: ReturnType<typeof fixture>): number {
  const op = f.operations().find(item => item.op === 'roundRect' && item.strokeStyle === BLUE);
  return op ? Number(op.args[2]) + op.lineWidth : 0;
}

const filter = { passing: null, bounds: [], unrecorded: [] };
const coverage = [{ firstHour: 100, lastHour: 103 }];
const research: ResearchData = {
  history: { coverage, slots: [{
    index: 0, availability: coverage, states: [], progress: [],
    entries: [{
      token: 'radio', databaseIndex: 1, technologyHandle: 1, continuityStartHour: 100, level: 0,
      startedAfterHour: null, firstObservedHour: 100, lastObservedHour: 103, endedByHour: null,
      outcomeObservedHour: null, outcome: 'active',
    }],
  }] },
  definitions: [], folders: [], technologyFolders: [], artwork: [], warnings: [],
};

const liveMeterValue = (row: string, id: string, value: number) => ({
  groups: [{ table: 1, columns: [0], keys: [row], values: [value] }],
  rows: [row], kinds: [{ id, op: 'value', scale: 1 }], cells: [0, 0, 1, 0, 0, 0],
});

const meterCases: Record<string, { options: unknown; read(hour: number, value: number, joined?: boolean): unknown; figure: (value: number) => string; height: number }> = {
  'active-research/default': {
    options: { history: research, countryName: 'Germany' }, height: 6, figure: value => `${value}%`,
    read: (hour, value, joined = true): ResearchSlotsReply => ({
      tag: 'GER', readHour: hour, missing: null, warnings: [], grants: { nextId: null, unavailable: null, grants: [] },
      slots: [{
        index: 0,
        state: {
          firstHour: hour, lastHour: hour, token: 'radio', databaseIndex: 1, entryFirstObservedHour: joined ? 100 : null,
          speedMultiplierRaw: '100000', bankedDaysRaw: '0', appliedDaysRaw: '0', aheadReductionYearsRaw: null, details: null,
        },
        progress: { firstHour: hour, lastHour: hour, entryFirstObservedHour: joined ? 100 : null, progressRaw: String(value * 100_000), baseDaysRaw: '10000000' },
        definition: joined ? null : { token: 'radio', databaseIndex: 1, name: 'Radio', description: null },
      }],
    }),
  },
  'autonomy/meters': {
    options: { filter, filterAll: true, bySubject: false, surface: TEST_THEME.surface }, height: 7, figure: value => `${value}%`,
    read: (_hour, value): AutonomyLevelsReply => ({
      levels: [{ token: 'subject-level', name: 'Subject level', ordered: true }], missing: null, warnings: [],
      subjects: [{
        overlordId: 1, overlord: 'GER', subjectId: 2, subject: 'FRA', level: 'subject-level',
        levelBelow: null, levelAbove: null, levelsUnknown: null, progressMilli: value * 1000, progressUnknown: null,
      }],
    }),
  },
  'decryption/ciphers': {
    options: { filter, filterAll: true, side: 'decryptor' }, height: 8, figure: value => `${value}%`,
    read: (_hour, value, joined = true): DecryptionReply & { live: unknown } => ({
      missing: null, attemptsUnknown: joined ? null : 'Attempt starts not recorded', warnings: [], counts: { broken: 0, decrypting: 1, paused: 0, breakUnknown: 0 },
      pairs: [{
        owner: { id: 1, tag: 'GER' }, target: { id: 2, tag: 'FRA' },
        thresholdRaw: '10000000', thresholdUnknown: null, bonusActive: 0, decrypting: 1, broken: false, status: 'decrypting',
        started: joined ? { hour: 100, upperBound: false } : null, brokenAt: null, weekChangeTenths: 0, weekChangeUnknown: null,
      }],
      live: liveMeterValue('1:2', 'amount', value * 100_000),
    }),
  },
  'doctrine-mastery/default': {
    options: { folders: [], countryName: 'Germany' }, height: 7, figure: value => `${value} / 100`,
    read: (_hour, value): DoctrineMasteryReply & { live: unknown } => ({
      folders: [{
        ordinal: 0, id: 'land', name: 'Land', icon: null, grand: null, completed: [],
        tracks: [{
          ordinal: 0, name: 'Infantry', sub: { id: 'infantry', name: 'Infantry', icon: null }, unlocked: 0, rewardsUnknown: null,
          rewards: [{ id: 'first', name: 'First', threshold: '5000000' }, { id: 'last', name: 'Last', threshold: '5000000' }],
        }],
      }],
      warnings: [], live: liveMeterValue('0|0', 'mastery', value * 100_000),
    }),
  },
};

describe('Meter playback', () => {
  it('interpolates the painted fill in every registered view while keeping recorded text', async t => {
    const views = await Promise.all(METER_VIEWS.map(entry => entry.loadSpec()));
    assert.deepEqual(views.map(entry => `${entry.kind}/${entry.view}`).sort(), Object.keys(meterCases).sort());
    for (const { kind, view, projection } of views) {
      const name = `${kind}/${view}`;
      const { options, read, figure, height } = meterCases[name]!;
      await t.test(name, async () => withLane(async f => {
        assert.equal(projection.playback?.(options), true);
        f.mountMeter(kind, view!, options);
        f.lane.receive('panels', datedPanel(1, 100, read(100, 20)));
        f.lane.receive('panels', datedPanel(1, 101, read(101, 40)));
        const size = () => Number(f.operations().filter(op => op.op === 'roundRect' && op.args[3] === height).at(-1)?.args[2]);
        const labels = () => f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
        await f.request(100);
        assert.ok(labels().includes(figure(20)), JSON.stringify(labels()));
        const from = size();
        f.canvas.clearOps();
        await f.request(101);
        const to = size();
        assert.ok(to > from);
        f.canvas.clearOps();
        f.clock(100.5, 1, 1, true);
        f.tick(0);
        assert.equal(f.served.at(-1)?.changed, 1);
        assert.ok(Math.abs(size() - (from + to) / 2) < .001);
        assert.ok(labels().includes(figure(20)));
        assert.ok(!labels().includes(figure(40)));
        f.canvas.clearOps();
        f.clock(100.5, 0, 1, true);
        await f.request(100);
        assert.equal(size(), from);
        assert.ok(labels().includes(figure(20)));
        const count = f.served.length;
        f.tick(100);
        assert.equal(f.served.length, count);
      }));
    }
  });

  it('holds Doctrine mastery across a sign change below the fill precision', async () => withLane(async f => {
    const { kind, view } = await METER_VIEWS.find(view => view.kind === 'doctrine-mastery')!.loadSpec();
    const { options, read } = meterCases[`${kind}/${view}`]!;
    f.mountMeter(kind, view!, options);
    f.lane.receive('panels', datedPanel(1, 100, read(100, -.00001)));
    f.lane.receive('panels', datedPanel(1, 101, read(101, 40)));
    await f.request(100);
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
    assert.ok(!f.operations().some(op => op.op === 'roundRect' && op.args[3] === 7 && op.fillStyle === BLUE));
  }));

  it('holds Autonomy progress with an unknown level while a known sibling moves', async () => withLane(async f => {
    const { kind, view } = await METER_VIEWS.find(view => view.kind === 'autonomy')!.loadSpec();
    const { options, read } = meterCases[`${kind}/${view}`]!;
    f.mountMeter(kind, view!, options);
    for (const [hour, value] of [[100, 20], [101, 40]] as const) {
      const reply = read(hour, value) as AutonomyLevelsReply;
      const subject = reply.subjects[0]!;
      f.lane.receive('panels', datedPanel(1, hour, {
        ...reply, subjects: [
          { ...subject, level: null, levelsUnknown: 'Level not recorded' },
          { ...subject, subject: 'ITA', subjectId: 3 },
        ],
      }));
    }
    const track = resolveKitTokens(TEST_THEME).barTrack;
    const fills = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 7 && op.fillStyle !== track)
      .map(op => Number(op.args[2]));
    await f.request(100);
    const cold = fills();
    assert.equal(cold.length, 2);
    f.canvas.clearOps();
    await f.request(101);
    const endpoint = fills();
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.deepEqual(fills(), [cold[0], (cold[1]! + endpoint[1]!) / 2]);
  }));

  for (const [name, rowKey, unit, readings] of [
    ['autonomy/meters', 'subject:1:2', 'Within level', [[-1, '\u22121%'], [.5, '0.5%'], [102.345, '102.345%']]],
    ['active-research/default', 'slot:0', 'Progress', [[125, '125%'], [.00001, '0.00001%'], [100.00001, '100.00001%'], [-1, '\u22121%']]],
    ['doctrine-mastery/default', '0|0', 'Mastery', [[.00001, '0.00001 / 100', '0.00001 of 100']]],
  ] as const) {
    it(`preserves recorded readouts in ${name}`, async () => withLane(async f => {
      const { kind, view } = await METER_VIEWS.find(view => `${view.kind}/${view.view}` === name)!.loadSpec();
      const { options, read } = meterCases[name]!;
      f.mountMeter(kind, view!, options, rowKey);
      for (const [offset, [raw, figure, tooltip = figure]] of readings.entries()) {
        const hour = 100 + offset;
        f.lane.receive('panels', datedPanel(1, hour, read(hour, raw)));
        f.canvas.clearOps();
        await f.request(hour);
        const operations = f.operations();
        const labels = operations.filter(op => op.op === 'fillText');
        const readout = labels.find(op => op.args[0] === figure);
        assert.ok(readout, JSON.stringify(labels.map(op => op.args[0])));
        if (kind === 'active-research') {
          const track = operations.find(op => op.op === 'roundRect' && op.args[3] === 6 && op.fillStyle === resolveKitTokens(TEST_THEME).barTrack);
          assert.ok(track);
          const ctx = f.canvas.canvas.getContext('2d')!;
          ctx.font = readout.font;
          const readoutLeft = Number(readout.args[1]) - ctx.measureText(figure).width;
          assert.ok(Number(track.args[0]) + Number(track.args[2]) < readoutLeft, `Track overlaps ${figure}`);
        }
        const entry = f.presented.at(-1)!.entries[0]!;
        assert.ok(JSON.stringify(entry.fields.focusTooltip).includes(JSON.stringify({ label: unit, value: tooltip }).slice(1, -1)));
        assert.ok(JSON.stringify(entry.fields.mirror).includes(figure));
        assert.ok(JSON.stringify(entry.fields.audit).includes(figure));
      }
    }));
  }

  it('moves only matched meter rows and interpolates the cold threshold positions', async () => withLane(async f => {
    const kind = 'threshold-motion-fixture';
    const row = (key: string, fraction: number | null, at: number, color?: string): MeterRow =>
      ({ key, name: key, bar: { kind: 'threshold', fraction, ticks: [{ key: 'tick', at, reached: false }], color }, spoken: key, audit: key });
    registerFamilyProjection({
      family: 'meters', kind, playback: () => true,
      project: read => read.panel<MeterModel>('main')!,
    }, 'main');
    const reading = (hour: number, rows: readonly MeterRow[]): MeterModel =>
      ({ hour, layout: 'columns', sections: [{ key: 'test', title: 'Thresholds', rows }] });
    f.mountMeter(kind, 'main', {});
    f.lane.receive('panels', datedPanel(1, 100, reading(100, [
      row('stable', .2, .3), row('missing', .2, .3), row('restyled', .2, .3),
      row('removed', .2, .3), row('up', .2, .3), row('down', .2, .3), row('signed', -.2, .3),
    ])));
    f.lane.receive('panels', datedPanel(1, 101, reading(101, [
      row('new', .6, .3), row('stable', .6, .6), row('missing', null, .3), row('restyled', .6, .3, ORANGE),
      row('down', .6, .3), row('up', .6, .3), row('signed', .6, .6),
    ])));
    const marks = () => f.operations().filter(op => op.op === 'moveTo' && op.globalAlpha === .55).map(op => Number(op.args[0]));
    const fills = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 7 && op.fillStyle === BLUE).map(op => Number(op.args[2]));
    await f.request(100);
    const cold = { fills: fills(), marks: marks() };
    f.canvas.clearOps();
    await f.request(101);
    const endpoint = { fills: fills(), marks: marks() };
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.deepEqual(fills().slice(1), cold.fills.slice(1));
    assert.deepEqual(marks().slice(1), cold.marks.slice(1));
    assert.ok(Math.abs(fills()[0]! - (cold.fills[0]! + endpoint.fills[1]!) / 2) < .001);
    assert.equal(marks()[0], (cold.marks[0]! + endpoint.marks[1]!) / 2);
  }));

  it('draws the exact meter when its first staged picture is accepted on pause', async () => withLane(async f => {
    const { options, read } = meterCases['autonomy/meters']!;
    await METER_VIEWS.find(view => view.kind === 'autonomy')!.loadSpec();
    f.mountMeter('autonomy', 'meters', options);
    f.lane.receive('panels', datedPanel(1, 124, read(124, 40)));
    f.lane.receive('panels', datedPanel(1, 125, read(125, 60)));
    f.clock(100, 1);
    await f.request(101, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)!.entries[0]!;
    assert.equal(staged.lo, 124);
    f.canvas.clearOps();
    f.clock(124, 0);
    await f.request(124, 0, 1, [staged]);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '40%'));
    f.clock(124.5, 1, 1, true);
    await f.request(124, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
  }));

  it('holds recorded progress when its assignment or attempt is unknown', async t => {
    for (const kind of ['active-research', 'decryption']) await t.test(kind, async () => withLane(async f => {
      const spec = await METER_VIEWS.find(view => view.kind === kind)!.loadSpec();
      const view = spec.view!;
      const { options, read } = meterCases[`${kind}/${view}`]!;
      f.mountMeter(kind, view, options);
      f.lane.receive('panels', datedPanel(1, 100, read(100, 20, false)));
      f.lane.receive('panels', datedPanel(1, 101, read(101, 40, false)));
      await f.request(100);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '20%'));
    }));
  });

  it('holds across a missing successor and cuts to a proven refusal', async t => {
    const { options, read } = meterCases['autonomy/meters']!;
    for (const refused of [false, true]) await t.test(refused ? 'refusal' : 'proof gap', async () => withLane(async f => {
      await METER_VIEWS.find(view => view.kind === 'autonomy')!.loadSpec();
      f.mountMeter('autonomy', 'meters', options);
      f.lane.receive('panels', datedPanel(1, 100, read(100, 20)));
      if (refused) f.lane.receive('panels', datedRecord(1, 101, 0, 'Autonomy not available'));
      f.lane.receive('panels', datedPanel(1, 102, read(102, 40)));
      await f.request(100);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '20%'));
      f.canvas.clearOps();
      f.clock(101.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.equal(f.operations().some(op => op.op === 'fillText' && op.args[0] === '20%'), !refused);
    }));
  });
});

function barsPlaybackFixture(model: BarsModel, scrollTop = 0) {
  const surface = { width: 480, height: 240, dpr: 1 };
  const recorded = makeRecordingCanvas();
  const ctx = recorded.canvas.getContext('2d')!;
  const binding: FamilyBarsBinding = { ...surface, family: 'bars', kind: 'fixture', options: {}, sources: {}, scrollTop, theme: TEST_THEME };
  const layoutOf = (model: BarsModel) => barsLane.layout(model, binding, surface, TEST_THEME, ctx, model.hour, { previous: null, now: 0, speed: 0 });
  const frame = {
    model, binding, surface, theme: TEST_THEME, layout: layoutOf(model), hour: model.hour, exactPlayback: true,
  } as Parameters<typeof barsLane.paint>[1];
  return {
    frame, ctx, layoutOf, operations: () => (recorded.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps,
    at(next: BarsModel, fraction: number, form: BarsPlaybackForm = true, layout = layoutOf(next), diagnostic?: MotionSampleDiagnostic) {
      return barsLane.playback!.frame(frame, next, fraction, () => layout, form, diagnostic) as
        | (typeof frame & { playbackRows?: readonly PaintedBarsRow[]; playbackValues?: ReadonlyMap<string, BarsEasedRow> })
        | false | null;
    },
  };
}

describe('Ordered bar playback', () => {
  it('moves Air statistics between replies that read the links and name the same supplying rows, and holds by name otherwise', () => {
    const panel: AirStatisticsReply = {
      readHour: 100, channels: [{ id: '3', ours: 'Ours', enemy: 'Enemy', divisor: 1 }],
      regions: [{ region: '1', name: 'First', missing: null, supplier: 2, yearSlot: 3, yearWindowWrapped: 0 }, { region: '2', name: 'Second', missing: null, supplier: 2, yearSlot: 3, yearWindowWrapped: 0 }],
      missing: null, theatres: null, theatresMissing: null, linksMissing: null, warnings: [],
    };
    const unread = 'Other link ids are not known at this hour';
    const sample = (hour: number, amount: number, { linksMissing = null as string | null, supplier = 2, yearSlot = 3, identity = flowIdentity() } = {}) => {
      const regions = panel.regions.map(region => region.region === '1' ? { ...region, supplier, yearSlot } : region);
      return airStatisticsProjection.project(createBoundedReadView({
        hour, panels: new Map([['main', { ...panel, readHour: hour, linksMissing, warnings: linksMissing ? [linksMissing] : [], regions: amount > 100 ? regions.reverse() : regions }]]),
        identity,
        live: new Map([['main', valuesOf(new Map([
          [liveKey('1', 'ours'), amount], [liveKey('1', 'enemy'), 100],
          [liveKey('2', 'ours'), 100], [liveKey('2', 'enemy'), 100],
        ]), 'Not recorded')]]),
      }), { country: countryKey(2), channel: '3', ratio: true });
    };
    const first = sample(100, 0);
    const moving = barsPlaybackFixture(first).at(sample(101, 150), .5, 'two-sided');
    assert.ok(moving && moving.playbackRows, 'the same supplying rows under read links slide and grow');
    const row = moving.model.rows[0]!;
    assert.equal(row.kind === 'data' && row.readout, undefined, 'the ratio stays at the recorded hour');
    assert.deepEqual(sample(101, 150, { linksMissing: unread }).warnings, [unread], 'the widget carries the unread-link warning');
    for (const [label, start, next] of [
      ['a changed supplying row', first, sample(101, 150, { supplier: 12 })],
      ['a new annual history slot', first, sample(101, 150, { yearSlot: 4 })],
      ['a new dated holder', sample(100, 0, { identity: flowIdentity({ replace: true }) }), sample(101, 150, { identity: flowIdentity({ replace: true }) })],
      ['links unread at the successor', first, sample(101, 150, { linksMissing: unread })],
      ['links unread at the start', sample(100, 0, { linksMissing: unread }), sample(101, 150)],
      ['links unread at both readings', sample(100, 0, { linksMissing: unread }), sample(101, 150, { linksMissing: unread })],
    ] as const) {
      const diagnostic: MotionSampleDiagnostic = {};
      assert.equal(barsPlaybackFixture(start).at(next, .5, 'two-sided', undefined, diagnostic), null, label);
      assert.equal(diagnostic.rowChange, 'reading', label);
    }
  });

  it('keeps named ordered widths moving when an unnamed slot cannot slide', () => {
    const reading = (hour: number, values: [number, number], reverse = false): BarsModel => {
      const rows = values.map((numeric, index) => ({
        kind: 'data' as const, key: String(index), readingKey: index ? null : 'holder',
        label: index ? notRecorded('Country name unavailable') : knownValue('Known country'),
        value: { value: knownValue(numeric) }, numeric,
      }));
      return { form: 'ordered', hour, scaleMax: hour === 100 ? 200 : 400, rows: reverse ? rows.reverse() : rows };
    };
    const start = reading(100, [80, 60]);
    const scene = barsPlaybackFixture(start);
    const next = reading(101, [220, 300], true);
    const end = scene.layoutOf(next);
    const moving = scene.at(next, .5, true, end);
    assert.ok(moving);
    assert.equal(moving.playbackRows, undefined);
    const layout = scene.frame.layout;
    const before = orderedBarGeometry(layout.plotWidth, 80 / layout.scaleMax).fill;
    const after = orderedBarGeometry(end.plotWidth, 220 / end.scaleMax).fill;
    assert.equal(moving.playbackValues?.get('0')?.orderedGeometry?.fill, before + (after - before) / 2);
    assert.equal(moving.playbackValues?.get('1')?.orderedGeometry?.fill, orderedBarGeometry(layout.plotWidth, 60 / layout.scaleMax).fill);
  });

  it('holds a proven Casualties bar when missing completeness changes its shared scale', () => {
    const reading = (hour: number, taken: number, other = 50) => {
      const reply: SeriesRankReply = {
        branchId: '1', hour, from: hour, until: hour, refused: null,
        measures: ['taken', 'partial'].map(name => ({ name, decimals: 0 })),
        rows: [taken, other].map((amount, index) => {
          const slot = index + 1;
          return {
            country: slot, slot,
            readings: [amount, index ? 0 : null].map(value => ({
              country: slot, hour, drop: null, missing: value === null ? 'Completeness not recorded' : null,
              run: value === null ? null : { valueRaw: String(value), firstHour: hour, lastHour: hour, slot, countryId: slot + 1,
                startsSegment: false, segmentFirstHour: 100, firstExact: true, lastExact: true },
            })),
          };
        }),
      };
      return casualtiesRaceProjection.project(createBoundedReadView({
        hour, panels: new Map([['rank', reply]]), identity: flowIdentity(),
      }), { view: 'race', includeUnknown: false, group: false });
    };
    const scene = barsPlaybackFixture(reading(100, 100));
    const successor = reading(101, 200);
    assert.notEqual(scene.layoutOf(successor).scaleMax, scene.frame.layout.scaleMax);
    assert.ok(!scene.at(successor, .5));
    const stable = barsPlaybackFixture(reading(100, 200));
    const moving = stable.at(reading(101, 200, 80), .5);
    assert.ok(moving && moving.playbackValues?.get(countryKey(2))?.orderedGeometry);
  });

  it('moves the recorded ordered-axis ticks and clips those outside the fractional plot', () => {
    const model = (hour: number, scaleMax: number): BarsModel => ({
      form: 'ordered', hour, scaleMax, showAxis: true,
      rows: [{ kind: 'data', key: 'a', label: knownValue('A'), numeric: 40, value: { value: knownValue(40) } }],
    });
    const scene = barsPlaybackFixture(model(100, 200));
    const ticks = () => scene.operations().filter(op => op.op === 'fillText' && op.font === `500 11px ${TEST_THEME.font}`);
    barsLane.paint(scene.ctx, scene.frame);
    const cold = ticks();
    const moving = scene.at(model(101, 50), .5);
    assert.ok(moving);
    barsLane.paint(scene.ctx, moving);
    const shown = ticks().slice(cold.length);
    const inside = cold.filter(op => Number(op.args[0]) <= moving.layout.scaleMax);
    assert.ok(inside.length > 1 && inside.length < cold.length);
    assert.deepEqual(shown.map(op => op.args[0]), inside.map(op => op.args[0]));
    assert.ok(Number(shown[1]!.args[1]) > Number(cold[1]!.args[1]), 'a recorded tick moves with the transform');
  });

  it('cuts Territory rank playback when a reused slot has a different recorded country ID', () => {
    const reading = (hour: number, germany: number, countryId: number) => {
      const counts = hour === 100 ? [[1, germany], [2, 50]] : [[2, 50], [1, germany]];
      const reply: SeriesRankReply = {
        branchId: '1', hour, from: hour, until: hour, refused: null, measures: [{ name: 'controlledStates', decimals: 0 }],
        rows: counts.map(([slot, amount]) => ({
          country: slot!, slot: slot!, readings: [{
            country: slot!, hour, drop: null, missing: null,
            run: { valueRaw: String(amount), firstHour: hour, lastHour: hour, slot: slot!, countryId: slot === 1 ? countryId : 3,
              startsSegment: false, segmentFirstHour: 100, firstExact: true, lastExact: true },
          }],
        })),
      };
      return territoryRaceProjection.project(createBoundedReadView({
        hour, panels: new Map([['main', reply]]), identity: flowIdentity(),
      }), {
        mode: 'countries', measure: 'states', rule: 'controlled', measureLabel: 'States', scaleUnit: 'States', group: false,
        factions: { kind: 'territory', measure: 'controlledStates', measureLabel: 'States', scaleUnit: 'States',
          aggregated: false, groupLabel: 'Faction', surface: TEST_THEME.surface, top: null },
      });
    };
    const scene = barsPlaybackFixture(reading(100, 80, 2));
    assert.ok((scene.at(reading(101, 30, 2), .5) || undefined)?.playbackRows);
    assert.equal(scene.at(reading(101, 30, 4), .5), null);
  });

  it('moves both Casualties charts across a proven rank change and holds for a changed or partial reading', () => {
    for (const [view, projection, form] of [
      ['race', casualtiesRaceProjection, true], ['butterfly', casualtiesButterflyProjection, 'two-sided'],
    ] as const) {
      const sample = (hour: number, france: number, countryId = 3, partial = 0, segmentFirstHour = 100) => {
        const measures = ['taken', 'dealt', 'unknown', 'partial'];
        const panel: SeriesRankReply = {
          branchId: '1', hour, from: hour, until: hour, refused: null,
          measures: measures.map(name => ({ name, decimals: 0 })),
          rows: (france > 60 ? [2, 1] : [1, 2]).map(slot => ({
            country: slot, slot,
            readings: [slot === 2 ? france : 60, 30, 0, partial].map(value => ({
              country: slot, hour, drop: null, missing: null,
              run: { valueRaw: String(value), firstHour: hour, lastHour: hour, slot, countryId: slot === 2 ? countryId : 2,
                startsSegment: false, segmentFirstHour, firstExact: true, lastExact: true },
            })),
          })),
        };
        return projection.project(createBoundedReadView({
          hour, panels: new Map([['rank', panel]]),
          identity: flowIdentity(),
        }), { view, includeUnknown: true, group: false });
      };
      const first = sample(100, 30);
      const scene = barsPlaybackFixture(first);
      const moving = scene.at(sample(101, 80), .5, form);
      assert.ok(moving && moving.playbackRows, view);
      assert.equal(moving.model, first);
      assert.equal(scene.at(sample(101, 80, 4), .5, form), null, view);
      assert.equal(scene.at(sample(101, 80, 3, 1), .5, form), null, view);
      assert.equal(scene.at(sample(101, 80, 3, 0, 101), .5, form), null, view);
    }
  });

  it('moves pooled Resources and Manpower only within the same faction and recorded row identities', () => {
    for (const [pool, projection] of [
      ['resources', factionPooledResourcesProjection], ['manpower', factionPooledManpowerProjection],
    ] as const) {
      const sample = (hour: number, amount: number, changedRow = false, faction = '7') => {
        const panel: FactionPoolsReply = {
          pool, status: 'ok', reason: null, faction, decimals: 0, warnings: [], research: null, doctrines: [],
          resources: ['Oil', 'Steel'].map((name, ordinal) => ({ ordinal, token: changedRow ? null : name.toLowerCase(), name,
            icon: null, iconReason: 'Icon not available', nameReason: null, missing: null, amount: String(ordinal ? 100 : amount) })),
          manpower: ['GER', 'FRA'].map((tag, ordinal) => ({ ordinal, slot: ordinal + 1, tag, countryReason: null,
            amount: String(ordinal ? amount : 100), missing: null })),
          manpowerTotal: String(amount + 100),
        };
        return projection.project(createBoundedReadView({
          hour, panels: new Map([['main', panel]]),
          identity: flowIdentity({ replace: changedRow }),
        }), { pool, surface: TEST_THEME.surface });
      };
      const first = sample(100, 40);
      const scene = barsPlaybackFixture(first);
      const moving = scene.at(sample(101, 80), .5, 'ordered-readout');
      assert.ok(moving, pool);
      assert.equal(moving.model, first);
      assert.ok(!scene.at(sample(101, 80, true), .5, 'ordered-readout'), pool);
      assert.equal(scene.at(sample(101, 80, false, '8'), .5, 'ordered-readout'), null, pool);
    }
  });

  it('slides Who spies on whom pairs across a recorded rank change and holds a changed or unproved pair', () => {
    const agents = (count: number, from: number) => Array.from({ length: count }, (_, n) => ({ id: String(from + n), name: null, nameMissing: null }));
    const sample = (hour: number, french: number, { replace = false, readHour = hour as number | null } = {}) => {
      const pairs = [
        { spy: 0, target: 1, targetMissing: null, operatives: agents(3, 0) },
        { spy: 1, target: 2, targetMissing: null, operatives: agents(french, 10) },
      ];
      const panel: OperativeMatrixReply = {
        countries: ['ENG', 'GER', 'FRA'].map(tag => ({ tag, factionId: null, factionName: null, factionNameMissing: null })),
        rows: [], columns: [], cells: [], most: 0, largestMaximum: 0,
        pairs: french > 3 ? pairs.reverse() : pairs,
        readHour, missing: null, warnings: [],
      };
      return operativePairsProjection.project(createBoundedReadView({
        hour, panels: new Map([['main', panel]]), identity: flowIdentity({ replace }),
      }), {});
    };
    assert.equal(operativePairsProjection.singleValueBars?.({}), true);
    const first = sample(100, 1);
    const scene = barsPlaybackFixture(first);
    const moving = scene.at(sample(101, 5), .5);
    assert.ok(moving && moving.playbackRows);
    assert.equal(moving.model, first);
    const tops = new Map(moving.playbackRows.map(row => [first.rows[row.index]!.key, row.top]));
    const [startEng, startGer] = [scene.frame.layout.rowTops[0]!, scene.frame.layout.rowTops[1]!];
    assert.ok(tops.get('ENG>GER')! > startEng && tops.get('GER>FRA')! < startGer, 'the pairs slide toward their next ranks');
    assert.equal(scene.at(sample(101, 5, { replace: true }), .5), null, 'a target held by a different country cuts');
    assert.ok(sample(100, 1, { readHour: null }).rows.every(row => row.kind !== 'data' || row.readingKey === null), 'an undated census proves no pair');
    const late = scene.at(sample(101, 5, { readHour: 102 }), .5);
    assert.ok(!late || !late.playbackRows, 'a pair whose holder is unproved at its reading cannot slide');
    const unknownSets = (hour: number, unknown: number) => operativePairsProjection.project(createBoundedReadView({
      hour, identity: flowIdentity(), panels: new Map([['main', {
        countries: ['ENG', 'GER', 'FRA'].map(tag => ({ tag, factionId: null, factionName: null, factionNameMissing: null })),
        rows: [], columns: [], cells: [], most: 0, largestMaximum: 0, readHour: hour, missing: null, warnings: [],
        pairs: [{ spy: 2, target: null, targetMissing: 'Target not recorded', operatives: agents(unknown, 20) }, { spy: 0, target: 1, targetMissing: null, operatives: agents(2, 0) }],
      } satisfies OperativeMatrixReply]]),
    }), {});
    const steady = unknownSets(100, 4);
    assert.equal(barsPlaybackFixture(steady).at(unknownSets(101, 8), .5), null, 'an unproven row that sets a changing maximum holds the steady proven pair');
  });

  it('moves recorded air loss cause bounds while holding unproved or changed stacks', async t => {
    const options: MilitaryAirAtOptions = {
      surface: TEST_THEME.surface, family: 'airLosses', scale: 1, digits: 0, shownDecimals: 0,
      leftHeader: 'Own losses', rightHeader: 'Destroyed', unit: 'Aircraft', ratio: false, group: false,
      none: 'No aircraft lost yet.', filters: { regions: [], causes: [] },
    };
    const panel = (hour: number, combat: number, accidents: number): MilitaryAirAtReply => ({
      family: 'airLosses', hour, validUntil: hour, countedFrom: 90, absent: [], warnings: [],
      missing: null, rankMissing: null, unattributed: ['0', '0'],
      rows: [{
        tag: 'GER', identity: '1:1', segmentFirstHour: 90, dealt: '0', taken: String(combat + accidents),
        complete: true, partial: null, ratioHundredths: null,
        causes: [
          { cause: 1, name: 'Combat', missing: null, taken: String(combat) },
          { cause: 3, name: null, missing: 'Cause name unavailable', taken: String(accidents) },
        ],
      }],
    });
    const first = panel(100, 60, 40);
    const last = panel(101, 80, 40);
    const begin = async (f: ReturnType<typeof fixture>, next: MilitaryAirAtReply | undefined, hour = 101, initial = first) => {
      f.lane.bind(1, { generation: 1, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin: null }, {
        family: 'bars', kind: airLossCausesProjection.kind, view: 'breakdown', options, sources: { main: 1 },
        scrollTop: 0, width: 480, height: 240, theme: TEST_THEME,
      } satisfies FamilyBarsBinding<MilitaryAirAtOptions>);
      f.lane.receive('panels', datedPanel(1, 100, initial));
      if (initial.validUntil > initial.hour) f.lane.receive('panels', datedPanel(1, initial.validUntil));
      if (next) f.lane.receive('panels', datedPanel(1, hour, next));
      await f.request(100);
    };
    const colors = [1, 3].map(id => readableColour(colour(TEST_THEME.surface, id), TEST_THEME.surface));
    const bounds = (f: ReturnType<typeof fixture>) => f.operations().filter(op =>
      op.op === 'fillRect' && colors.some(color => color === op.fillStyle) && op.args[3] === 20).slice(-2)
      .map(op => [Number(op.args[0]), Number(op.args[2]), op.fillStyle] as const);
    await t.test('moves segment widths and positions while text and inspection stay on the recorded hour', () => withLane(async f => {
      await begin(f, last);
      const start = bounds(f);
      assert.equal(start.length, 2);
      f.canvas.clearOps();
      await f.request(101);
      const end = bounds(f);
      assert.notDeepEqual(start, end);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      await f.request(100, 1, 1, false, false, 100, [], 'row:1:1');
      f.tick(0);
      const middle = bounds(f);
      assert.equal(middle.length, 2);
      assert.equal(f.served.at(-1)?.changed, 1);
      for (const [i, [x, width, color]] of middle.entries()) {
        assert.ok(Math.abs(x - (start[i]![0] + end[i]![0]) / 2) < .01);
        assert.ok(Math.abs(width - (start[i]![1] + end[i]![1]) / 2) < .01);
        assert.equal(color, start[i]![2]);
      }
      const text = f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
      assert.ok(text.includes('100 lost') && text.includes('Combat 60%') && text.includes('Cause 3'));
      assert.ok(!text.includes('120 lost') && !text.includes('Combat 66.7%'));
      const tooltip = JSON.stringify(f.presented.flatMap(reply => reply.entries).at(-1)?.fields?.tooltip);
      assert.match(tooltip, /100/);
      assert.match(tooltip, /60 \(60%\)/);
      assert.doesNotMatch(tooltip, /120/);
      f.canvas.clearOps();
      f.clock(101, 1);
      f.tick(0);
      assert.deepEqual(bounds(f), end);
      f.canvas.clearOps();
      f.clock(100, 0);
      await f.request(100);
      assert.deepEqual(bounds(f), start);
    }));
    await t.test('moves aircraft loss extents throughout a proven multi-hour stretch', () => withLane(async f => {
      const next = panel(103, 80, 40);
      await begin(f, next, 103, { ...first, validUntil: 102 });
      let previous = bounds(f)[0]![1];
      for (const position of [101, 101.5, 102]) {
        f.clock(position, 1, 1, true);
        f.tick(0);
        const width = bounds(f)[0]![1];
        assert.ok(width > previous, `at hour ${position}`);
        assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '100 lost'));
        assert.equal(f.served.at(-1)?.changed, 1);
        previous = width;
      }
    }));
    await t.test('holds aircraft losses ranks when a country changes the order of its causes', () => {
      const read = (hour: number, ranks: MilitaryAirAtReply['rows']) => airLossCausesProjection.project(createBoundedReadView({
        hour, panels: new Map([['main', { ...panel(hour, 0, 0), rows: ranks }]]), identity: flowIdentity(),
      }), options);
      const germany = first.rows[0]!;
      const france = { ...germany, tag: 'FRA', identity: '2:3' };
      const opening = read(100, [germany, france]);
      const scene = barsPlaybackFixture(opening);
      const sorted = scene.at(read(101, [{ ...france, taken: '120' }, germany]), .5, 'stacked');
      assert.ok(sorted && sorted.playbackRows);
      const reordered = scene.at(read(101, [{ ...france, taken: '120', causes: france.causes.slice().reverse() }, germany]), .5, 'stacked');
      assert.equal(reordered, false);
    });
    for (const [direction, start, end] of [['shrinking', 62, 57], ['growing', 57, 62]] as const) {
      await t.test(`holds a ${direction} segment when its recorded text does not fit the paint font at the narrower end`, () => withLane(async f => {
        const longLabel = (reply: MilitaryAirAtReply): MilitaryAirAtReply => ({ ...reply, rows: [{
          ...reply.rows[0]!, causes: [{ ...reply.rows[0]!.causes[0]!, name: 'Airbase bombing' }, reply.rows[0]!.causes[1]!],
        }] });
        f.canvas.canvas.getContext('2d')!.font = '400 10px Inter';
        await begin(f, longLabel(panel(101, end, 100 - end)), 101, longLabel(panel(100, start, 100 - start)));
        const cold = bounds(f);
        assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === `Airbase bombing ${start}%`));
        f.clock(100.9, 1, 1, true);
        f.tick(0);
        assert.deepEqual(bounds(f), cold);
      }));
    }
    for (const [reason, next, hour] of [
      ['appearing segment', { ...last, rows: [{ ...last.rows[0]!, causes: [...last.rows[0]!.causes, { cause: 5, name: 'Other', missing: null, taken: '1' }] }] }, 101],
      ['disappearing segment', { ...last, rows: [{ ...last.rows[0]!, causes: last.rows[0]!.causes.slice(0, 1) }] }, 101],
      ['reordered segments', { ...last, rows: [{ ...last.rows[0]!, causes: last.rows[0]!.causes.slice().reverse() }] }, 101],
      ['changed cause identity', { ...last, rows: [{ ...last.rows[0]!, causes: last.rows[0]!.causes.map(cause => ({ ...cause, cause: cause.cause + 1 })) }] }, 101],
      ['partial total', { ...last, rows: [{ ...last.rows[0]!, complete: false, partial: 'Events missing' }] }, 101],
      ['changed holding interval', { ...last, rows: [{ ...last.rows[0]!, segmentFirstHour: 101 }] }, 101],
      ['changed counting interval', { ...last, countedFrom: 99 }, 101],
      ['refused reading', { ...last, rows: [], missing: 'Air losses unavailable' }, 101],
      ['no successor', undefined, 101],
      ['proof gap', panel(102, 80, 40), 102],
    ] satisfies [string, MilitaryAirAtReply | undefined, number][]) await t.test(`holds across ${reason}`, () => withLane(async f => {
      await begin(f, next, hour);
      const start = bounds(f);
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.deepEqual(bounds(f), start);
    }));
  });

  it('moves the signed Resource balance extent through zero and holds an unproved scale', async t => {
    const options = { country: countryKey(2), surface: TEST_THEME.surface };
    const resources: ResourceBalanceReply['resources'] = [
      { id: 1, token: 'oil', ordinal: 1, name: 'Oil', icon: null },
      { id: 2, token: 'steel', ordinal: 1, name: 'Steel', icon: null },
    ];
    const reading = (resource: number, net: number) => ({ resource, net: String(net), supply: String(net + 100), demand: '100', missing: null });
    const panel = (oil: number, steel: number): ResourceBalanceReply => ({
      tag: 'FRA', decimals: 0, resources, pools: [1, 2], poolsMissing: null, deals: [], dealsMissing: 'Trade detail unavailable', warnings: [],
      rows: oil < 0 ? [reading(1, oil), reading(2, steel)] : [reading(2, steel), reading(1, oil)], short: Number(oil < 0), unrecorded: 0,
    });
    const first = panel(-20, 40);
    const last = panel(40, 80);
    const begin = async (f: ReturnType<typeof fixture>, next: ResourceBalanceReply | undefined, holder?: { replace?: boolean; unresolved?: boolean }, nextHour = 101) => {
      const payloads = new PayloadSender(message => f.lane.payloads(message));
      const { wire } = payloads.acquire({
        family: 'bars', kind: resourceBalanceProjection.kind, view: 'bars', options, sources: { main: 1 },
        scrollTop: 0, width: 480, height: 240, theme: TEST_THEME,
        identitySnapshot: flowIdentitySnapshot('track', holder),
      } satisfies FamilyBarsBinding<typeof options>);
      f.lane.bind(1, { generation: 1, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin: null }, wire);
      f.lane.receive('panels', datedPanel(1, 100, first));
      if (nextHour > 101) f.lane.receive('panels', datedPanel(1, nextHour - 1));
      if (next) f.lane.receive('panels', datedPanel(1, nextHour, next));
      await f.request(100);
    };
    const tokens = resolveKitTokens(TEST_THEME);
    const oilColor = readableColour(colour(TEST_THEME.surface, 1), TEST_THEME.surface);
    const extent = (f: ReturnType<typeof fixture>) => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 12
      && (op.fillStyle === tokens.shortFill || op.fillStyle === oilColor)).at(-1);
    const zero = (f: ReturnType<typeof fixture>) => f.operations().find(op => op.op === 'moveTo' && op.strokeStyle === tokens.zeroLine)?.args[0];
    await t.test('moves Resource balance widths and rank throughout a proven multi-hour stretch', () => withLane(async f => {
      await begin(f, last, undefined, 104);
      const cold = extent(f)!;
      f.clock(101, 1, 1, true);
      f.canvas.clearOps();
      f.tick(0);
      const moving = extent(f)!;
      assert.equal(f.served.at(-1)?.changed, 1);
      assert.equal(Number(moving.args[2]), Number(cold.args[2]) / 2);
      assert.ok(Number(moving.args[1]) > Number(cold.args[1]));
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '\u221220'));
    }));
    await t.test('blends cold extents on either side of a stationary zero line and keeps the rest of the reading', () => withLane(async f => {
      await begin(f, last);
      const before = extent(f);
      const x = zero(f);
      assert.ok(before && typeof x === 'number');
      f.canvas.clearOps();
      await f.request(101);
      const after = extent(f);
      assert.ok(after);
      assert.equal(zero(f), x);
      assert.notEqual(before.args[1], after.args[1], 'the endpoints have different orders');
      f.canvas.clearOps();
      f.clock(100.25, 1, 1, true);
      await f.request(100, 1, 1, false, false, 100, [], 'row:1');
      for (const [fraction, sign] of [[.25, -1], [.5, 0], [.75, 1]] as const) {
        f.canvas.clearOps();
        f.clock(100 + fraction, 1, 1, true);
        f.tick(0);
        const op = extent(f);
        assert.equal(zero(f), x);
        if (sign === 0) assert.equal(op, undefined);
        else {
          assert.ok(op);
          assert.equal(op.args[1], Number(before.args[1]) + (Number(after.args[1]) - Number(before.args[1])) * fraction);
          assert.equal(op.fillStyle, sign < 0 ? tokens.shortFill : oilColor);
          assert.ok(Math.abs(Number(op.args[2]) - Number(before.args[2]) / 2) < .01);
          assert.equal(sign < 0 ? Number(op.args[0]) + Number(op.args[2]) : op.args[0], after.args[0]);
        }
        const text = f.operations().filter(item => item.op === 'fillText').map(item => item.args[0]);
        assert.ok(text.includes('−20') && text.includes('Short a day') && text.includes('80'));
        assert.ok(!text.includes('+80') && !text.includes('180'));
      }
      const tooltip = JSON.stringify(f.presented.flatMap(reply => reply.entries).at(-1)?.fields?.tooltip);
      assert.match(tooltip, /−20/);
      assert.doesNotMatch(tooltip, /140/);
      f.canvas.clearOps();
      f.clock(101, 1);
      f.tick(0);
      assert.deepEqual(extent(f), after);
      f.canvas.clearOps();
      f.clock(100, 0);
      await f.request(100);
      assert.deepEqual(extent(f), before);
    }));
    for (const [reason, next] of [
      ['missing max input', { ...last, rows: [{ resource: 2, net: null, supply: null, demand: null, missing: 'Unread' }, last.rows[1]!], unrecorded: 1 }],
      ['refused reading', { ...last, rows: [], poolsMissing: 'Resources unavailable' }],
      ['no successor', undefined],
    ] satisfies [string, ResourceBalanceReply | undefined][]) await t.test(`holds across ${reason}`, () => withLane(async f => {
      await begin(f, next);
      const before = extent(f);
      const x = zero(f);
      assert.ok(before && typeof x === 'number');
      f.clock(100.75, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.deepEqual(extent(f), before);
      assert.equal(zero(f), x);
    }));
    for (const holder of [{ replace: true }, { unresolved: true }]) await t.test(`holds for ${holder.replace ? 'a replaced' : 'an unresolved'} country holder`, () => withLane(async f => {
      await begin(f, last, holder);
      const before = extent(f);
      f.clock(100.75, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.deepEqual(extent(f), before);
    }));
  });

  it('interpolates two-sided bars while keeping their recorded values', async () => withLane(async f => {
    f.bind(1, 1, false, 'two-sided');
    f.record(100, { form: 'two-sided', value: null, left: 20, right: 30, scale: 100 });
    f.record(101, { form: 'two-sided', value: null, left: 60, right: 10, scale: 100 });
    const width = (color: string) => sideWidth(f, color);
    await f.request(100);
    const first = [width(ORANGE), width(BLUE)];
    f.canvas.clearOps();
    await f.request(101);
    const last = [width(ORANGE), width(BLUE)];
    for (const fraction of [.25, .5, .75, .99]) {
      f.canvas.clearOps();
      f.clock(100 + fraction, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1);
      assert.ok(Math.abs(width(ORANGE) - (first[0]! + (last[0]! - first[0]!) * fraction)) < .02);
      assert.ok(Math.abs(width(BLUE) - (first[1]! + (last[1]! - first[1]!) * fraction)) < .02);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '20'));
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '30'));
    }
    f.canvas.clearOps();
    f.clock(100.5, 0);
    await f.request(100);
    assert.deepEqual([width(ORANGE), width(BLUE)], first);
  }));

  it('uses the exact endpoint scales below one millionth', async () => withLane(async f => {
    f.bind(1, 1, false, 'two-sided');
    f.record(100, { form: 'two-sided', value: null, left: 1e-7, right: 5e-8, scale: 1e-7 });
    f.record(101, { form: 'two-sided', value: null, left: 2e-7, right: 5e-8, scale: 2e-7 });
    const widths = () => [sideWidth(f, ORANGE), sideWidth(f, BLUE)];
    await f.request(100);
    const first = widths();
    f.canvas.clearOps();
    await f.request(101);
    const last = widths();
    assert.equal(first[0], last[0], 'the maximum fills the same span at both recorded hours');
    assert.ok(last[1]! < first[1]!);
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.deepEqual(widths(), first.map((width, i) => (width + last[i]!) / 2));
  }));

  it('keeps zero and shrinking stacked-pair outlines within their interpolated widths', async () => {
    const widths: number[] = [];
    for (const left of [0, 0.1]) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      const base = { form: 'two-sided' as const, value: null, scale: 100, stackedPair: true };
      f.record(100, { ...base, left, right: 30 });
      f.record(101, { ...base, left: 0, right: 60 });
      await f.request(100);
      const first = outlineWidth(f);
      assert.equal(first, left === 0 ? 0 : 2);
      f.canvas.clearOps();
      f.clock(100.75, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1);
      widths.push(outlineWidth(f));
    });
    assert.deepEqual(widths, [0, .5]);
  });

  it('cuts when recorded values change sign with nonnegative paint magnitudes', async () => {
    for (const sideMagnitude of ['absolute', 'positive'] as const) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      const base = { form: 'two-sided' as const, value: null, scale: 100, whole: true, sideMagnitude };
      f.record(100, { ...base, left: -2, right: 30 });
      f.record(101, { ...base, left: 5, right: 10 });
      await f.request(100);
      const width = sideWidth(f, BLUE);
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, sideMagnitude);
      assert.equal(sideWidth(f, BLUE), width);
    });
  });

  it('cuts when the country row color changes in a stacked pair', async () => withLane(async f => {
    f.bind(1, 1, false, 'two-sided');
    const base = { form: 'two-sided' as const, value: null, scale: 100, stackedPair: true };
    f.record(100, { ...base, left: 20, right: 30, color: BLUE });
    f.record(101, { ...base, left: 60, right: 10, color: ORANGE });
    await f.request(100);
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
  }));

  it('moves a split-side participant beside a consistently empty half', async () => {
    for (const side of ['left', 'right'] as const) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      const base = { form: 'two-sided' as const, value: null, scale: 100, splitSides: true };
      f.record(100, { ...base, [side]: 20 });
      f.record(101, { ...base, [side]: 60 });
      await f.request(100);
      const first = sideWidth(f, BLUE);
      f.canvas.clearOps();
      await f.request(101);
      const last = sideWidth(f, BLUE);
      assert.ok(last > first, side);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, side);
      assert.ok(Math.abs(sideWidth(f, BLUE) - (first + last) / 2) < .02, side);
    });
  });

  it('cuts split-side motion when a participant appears, disappears or loses proof', async () => {
    const base = { form: 'two-sided' as const, value: null, scale: 100, splitSides: true };
    for (const [right, nextRight] of [[undefined, 10], [30, undefined], [30, null]] as const) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      f.record(100, { ...base, left: 20, right });
      f.record(101, { ...base, left: 60, right: nextRight });
      await f.request(100);
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
    });
  });

  it('cuts War contribution motion when a recorded amount changes sign', async () => {
    const viewpointSide = ['GER', 'ITA'], opposingSide = ['ENG'];
    const measureSide = (tags: string[], amounts: readonly number[]): WarMeasureSide => ({
      total: String(amounts.reduce((sum, amount) => sum + amount, 0)), shareOfWar: 5000, partial: false,
      members: tags.map((tag, i) => {
        const amount = amounts[i]!;
        return { tag, value: String(amount), shareOfSide: Math.abs(amount) * 100, shareOfWar: Math.abs(amount) * 50, partial: false };
      }),
    });
    for (const attackersAreViewpoint of [true, false]) await withLane(async f => {
      const wars: WarsReply = {
        branchId: '1', available: true, viewpoints: [], countryNames: [], unobserved: [], capitulationsUnobserved: [], warnings: [],
        wars: [{ id: '1', firstHour: 100, lastHour: 102, startedBy: false, endedBy: false, participants: [], capitulations: [],
          observations: [{ firstHour: 100, lastHour: 102, viewpointTag: 'GER', viewpointSide, opposingSide,
            attackersAreViewpoint, representative: null, name: { text: 'War', known: true, reason: null, key: null } }],
        }],
      };
      f.lane.bind(1, {
        generation: 1, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin: null,
      }, {
        family: 'bars', kind: warContributionMeasureProjection.kind, view: MEASURE_VIEW,
        options: { wars, saved: '1', measure: 'equipmentDamage' }, sources: { live: 1 }, scrollTop: 0,
        width: 480, height: 240, theme: TEST_THEME,
      } satisfies FamilyBarsBinding<MeasureOptions>);
      for (const [hour, amounts] of [[100, [-80, 20]], [101, [70, 30]], [102, [60, 40]]] as const) {
        const reply: WarContributionsReply = { branchId: '1', hour, available: true, missing: null, warnings: [], contributions: [{
          viewpointSide, opposingSide, participants: [], reason: null,
          measures: [{ key: 'equipmentDamage', viewpoint: measureSide(viewpointSide, amounts), opposing: measureSide(opposingSide, [100]) }],
        }] };
        f.lane.receive('panels', datedPanel(1, hour, reply));
      }
      const widths = () => f.operations().filter(op => op.op === 'roundRect' && op.args[3] === 12).map(op => Number(op.args[2]));
      const column = attackersAreViewpoint ? 0 : 1;
      await f.request(100);
      const before = widths();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0, 'a change in recorded sign cuts even when the shares are positive');
      assert.deepEqual(widths().slice(-before.length), before);

      f.canvas.clearOps();
      await f.request(101);
      const start = widths()[column]!;
      assert.ok(before[column]! > start);
      f.canvas.clearOps();
      await f.request(102);
      const end = widths()[column]!;
      assert.ok(start > end);
      f.canvas.clearOps();
      f.clock(101.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, 'a same-sign change still moves');
      assert.ok(Math.abs(widths()[column]! - (start + end) / 2) < .02);
    });
  });

  it('cuts two-sided motion when a side loses proof or changes sign', async () => {
    for (const next of [
      { form: 'two-sided' as const, value: null, left: null, right: 10, scale: 100 },
      { form: 'two-sided' as const, value: null, left: -20, right: 10, scale: 100 },
    ]) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      f.record(100, { form: 'two-sided', value: null, left: 20, right: 30, scale: 100 });
      f.record(101, next);
      await f.request(100);
      const edge = (color: string) => f.operations().filter(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === color).at(-1)?.args[2];
      const before = [edge(ORANGE), edge(BLUE)];
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.deepEqual([edge(ORANGE), edge(BLUE)], before);
    });
  });

  it('uses the same two-sided motion for split-sides and stacked-pair layouts', async () => {
    for (const variant of ['splitSides', 'stackedPair'] as const) await withLane(async f => {
      f.bind(1, 1, false, 'two-sided');
      f.record(100, { form: 'two-sided', value: null, left: 20, right: 30, scale: 100, [variant]: true });
      f.record(101, { form: 'two-sided', value: null, left: 60, right: 10, scale: 100, [variant]: true });
      const widths = () => variant === 'stackedPair' ? [outlineWidth(f), sideWidth(f, BLUE)] : f.operations()
        .filter(op => op.op === 'roundRect' && op.fillStyle === BLUE).map(op => Number(op.args[2]));
      await f.request(100);
      const first = widths();
      f.canvas.clearOps();
      await f.request(101);
      const last = widths();
      assert.equal(first.length, 2, variant);
      assert.notDeepEqual(first, last, variant);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, variant);
      const middle = widths();
      assert.equal(middle.length, 2, variant);
      for (const [i, width] of middle.entries()) {
        assert.ok(Math.abs(width - (first[i]! + last[i]!) / 2) < .02, variant);
      }
    });
  });

  it('keeps two-sided playback eligible when the projection supplies a pick list', async () => withLane(async f => {
    f.bind(1, 1, false, 'two-sided');
    f.record(100, { form: 'two-sided', value: null, left: 20, right: 30, scale: 100, pickList: true });
    f.record(101, { form: 'two-sided', value: null, left: 60, right: 10, scale: 100, pickList: true });
    await f.request(100);
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
  }));

  it('holds the recorded picture when factory playback outruns the delivered proof', async () => withLane(async f => {
    const base = 60788000;
    f.record(base + 28, { value: 30 });
    f.record(base + 50);
    f.clock(base + 47.008, 1440, 1, true);
    await f.request(base + 47, 1440, 1, false, true);
    const unit = f.barWidth() / 30;
    let recorded = 30;
    for (const sample of [
      { position: 61.984, target: 75, expected: 30 },
      { position: 77.248, target: 93, expected: 30 },
      { position: 92.224, target: 107, delivered: [77, 98, 60], expected: 60 },
      { position: 107.488, target: 122, expected: 60 },
      { position: 122.752, target: 137, expected: 60 },
      { position: 137.872, target: 152, delivered: [115, 122, 60], expected: 60 },
      { position: 152.992, target: 167, delivered: [123, 146, 100], expected: 100 },
    ] as const) {
      if (sample.delivered) {
        const [first, through, value] = sample.delivered;
        f.record(base + first, { value });
        f.record(base + through);
      }
      const hour = base + Math.floor(sample.position);
      f.clock(base + sample.position, 1440, 1, true);
      await f.request(hour, 1440, 1, true, false, base + sample.target);
      await f.request(hour, 1440, 1, true, false, base + sample.target);
      assert.ok(Math.abs(f.barWidth() / unit - recorded) < .01, 'the page leaves playing pixels to the tick');
      f.tick(0);
      assert.ok(Math.abs(f.barWidth() / unit - sample.expected) < .01);
      recorded = sample.expected;
    }
    const trace = f.served.filter(frame => frame.motionDiagnostics);
    assert.equal(trace.length, 7);
    assert.equal(trace.reduce((count, frame) => count + frame.changed, 0), 0);
    assert.equal(trace.reduce((count, frame) => count + (frame.motionDiagnostics?.skipped.unproven ?? 0), 0), 6);
  }));

  it('does not restore pixels after a refusal of a metadata-only entry', async () => withLane(async f => {
    for (const [hour, value] of [[100, 30], [101, 60], [102, 100]] as const) f.record(hour, { value });
    f.clock(100, 1);
    await f.request(100, 1);
    const exact = f.barWidth();
    await f.request(100, 1, 1, true);
    f.clock(101.5, 1);
    f.tick(0);
    await f.request(101, 1);
    const metadata = f.presented.at(-1)!.entries[0]!;
    assert.ok(!metadata.repainted);
    await f.request(101, 1, 1, false, false, 101, [{ widget: 1, id: metadata.id, reason: 'superseded' }]);
    assert.ok(Math.abs(f.barWidth() / exact - 80 / 30) < .01);
  }));

  it('paints exact values at recorded hours, including the last endpoint, without waiting for the page', async () => withLane(async f => {
    for (const [hour, value] of [[100, 30], [101, 60], [102, 100]] as const) f.record(hour, { value });
    f.clock(100, 1);
    await f.request(100, 1);
    const unit = f.barWidth() / 30;
    for (const [elapsed, expected, label] of [[500, 45, '30'], [500, 60, '60'], [500, 80, '60'], [500, 100, '100']] as const) {
      f.canvas.clearOps();
      f.tick(elapsed);
      assert.ok(Math.abs(f.barWidth() / unit - expected) < .01);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === label));
    }
  }));

  it('paints a covered pause after an older eligible stage is acknowledged over a direct picture', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(123);
    f.record(124, { value: 60 });
    f.clock(100, 1);
    await f.request(100, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)!.entries[0]!;
    assert.equal(staged.lo, 124);
    await f.request(100, 1, 1, false, true);
    const exact = f.barWidth();
    f.clock(124, 0);
    await f.request(124, 0, 1, [staged]);
    assert.ok(Math.abs(f.barWidth() / exact - 2) < .01);
  }));

  it('resumes a matching renderer from a picture accepted while paused', async () => withLane(async f => {
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100, 1);
    await f.request(101, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)!.entries[0]!;
    assert.equal(staged.lo, 124);
    f.clock(124, 0);
    await f.request(124, 0, 1, [staged]);
    const unit = f.barWidth() / 60;
    f.clock(136, 1);
    await f.request(136, 1, 1, true);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / unit - 80) < .01);
  }));

  it('rebuilds the exact paused picture and renderer for direct, staged, extended and never-owned slots', async () => {
    let exactWidth: number | undefined;
    for (const history of ['direct', 'staged', 'extended', 'never-owned']) await withLane(async f => {
      f.record(100, { value: 30 });
      f.record(123);
      f.record(124, { value: 60 });
      f.record(147);
      f.record(148, { value: 100 });
      if (history === 'extended') f.lane.supply(1, { dated: { h: 100, c: 148 } });
      f.clock(100, 1);
      if (history === 'direct') await f.request(124, 1);
      else await f.request(100, 1, 1, false, false, 124);
      const ready = f.presented.at(-1)!.entries[0]!;
      assert.equal(ready.lo, 124);
      if (history === 'extended') await f.request(100, 1, 1, false, true);
      if (history === 'extended') f.lane.supply(1, { dated: { h: 100, c: 149 } });
      f.canvas.clearOps();
      f.clock(124, 0);
      await f.request(124, 0, 1, history === 'never-owned' ? [] : [ready]);
      const widths = f.operations()
        .filter(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE)
        .map(op => Number(op.args[2]));
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'), history);
      assert.equal(widths.length, 1, history);
      exactWidth ??= widths[0]!;
      assert.equal(widths[0], exactWidth, history);
      f.clock(136, 1);
      await f.request(136, 1, 1, true);
      f.tick(0);
      assert.ok(Math.abs(f.barWidth() / exactWidth - 80 / 60) < .01, history);
    });
  });

  it('settles to the proven endpoint when the clock skips beyond it before any acknowledgement', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(101, { value: 60 });
    f.clock(100, 1);
    await f.request(100, 1);
    const unit = f.barWidth() / 30;
    await f.request(100, 1, 1, true);
    f.tick(500);
    assert.ok(Math.abs(f.barWidth() / unit - 45) < .01);
    f.tick(1500);
    assert.ok(Math.abs(f.barWidth() / unit - 60) < .01);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
  }));

  it('animates the accepted interval even while a later staged picture awaits acknowledgement', async () => withLane(async f => {
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100, 1);
    await f.request(101, 1, 1, false, false, 124);
    const first = f.presented.at(-1)!.entries[0]!;
    await f.request(102, 1, 1, false, false, 148);
    const later = f.presented.at(-1)!.entries[0]!;
    assert.deepEqual([first.lo, later.lo], [124, 148]);
    f.clock(124, 1);
    await f.request(124, 1, 1, [first], false, 148);
    f.tick(0);
    const unit = f.barWidth() / 60;
    f.clock(136, 1);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / unit - 80) < .01);
    await f.request(148, 1, 1, [later], false, 148);
    assert.ok(Math.abs(f.barWidth() / unit - 80) < .01);
    assert.equal(f.canvas.stagedCopies().length, 0);
  }));

  it('starts the bracket at the last model boundary regardless of which ticks ran', async () => {
    for (const prior of [[], [105.5, 111.5]]) await withLane(async f => {
      f.record(100, { value: 30, renames: [105, 110] });
      f.record(123);
      f.record(124, { value: 100, renames: [105, 110] });
      f.clock(100, 1);
      await f.request(100, 1);
      const unit = f.barWidth() / 30;
      for (const position of [...prior, 117]) {
        f.clock(position, 1);
        f.tick(0);
      }
      assert.ok(Math.abs(f.barWidth() / unit - 65) < .01);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === 'Renamed 2'));
    });
  });

  it('lets a reduced-motion binding resume shared look-ahead on its first request', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(123);
    f.record(124, { value: 60 });
    f.clock(100, 1);
    await f.request(100, 1);
    await f.request(100, 1, 1, true);
    f.tick(500);
    f.bind(2, 1, true);
    await f.request(101, 1, 1, false, false, 124);
    assert.equal(f.presented.at(-1)?.entries[0]?.lo, 124);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
  }));

  it('publishes the visible hour when a supply update restores playback ownership during look-ahead', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(101, { value: 60 });
    f.record(102, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1);
    const unit = f.barWidth() / 30;
    await f.request(100, 1, 1, true);
    f.lane.supply(1, { statics: {} });
    f.clock(101.5, 1);
    await f.request(101, 1, 1, false, false, 102);
    const entry = f.presented.at(-1)?.entries[0];
    assert.equal(entry?.lo, 101);
    assert.equal(entry?.repainted, undefined);
    assert.ok(Math.abs(f.barWidth() / unit - 60) < .01);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / unit - 80) < .01);
  }));

  it('reacquires pixels at the live hour and publishes metadata for the delayed page request', async () => {
    for (const [liveSeek, liveSpeed] of [[1, 1], [1, 0], [0, 1]] as const) await withLane(async f => {
      f.record(100, { value: 30 });
      f.record(101, { value: 60 });
      f.clock(100, 1);
      await f.request(100, 1);
      const unit = f.barWidth() / 30;
      const previous = f.presented.at(-1)!.entries[0]!;
      await f.request(100, 1, 1, true);
      f.clock(101, 1);
      f.tick(0);
      assert.ok(Math.abs(f.barWidth() / unit - 60) < .01);

      f.lane.supply(1, { statics: {} });
      f.clock(101, liveSpeed, liveSeek);
      f.canvas.clearOps();
      await f.request(100, 1);
      const entry = f.presented.at(-1)!.entries[0]!;
      assert.ok(entry.id > previous.id, 'the delayed request publishes a new recorded entry');
      assert.equal(entry.lo, 100);
      assert.match(JSON.stringify(entry.fields.audit === SAME ? previous.fields.audit : entry.fields.audit), /30/);
      const drawn = liveSeek === 1 ? 60 : 30;
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === String(drawn)), `clock seek ${liveSeek}`);
      assert.ok(Math.abs(f.barWidth() / unit - drawn) < .01);
    });
  });

  it('hands a staged slot to playback at the accepted hour', async () => withLane(async f => {
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100.5, 1);
    f.canvas.clearOps();
    await f.request(101, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)!.entries[0]!;
    assert.equal(staged.lo, 124);
    f.tick(0);
    assert.deepEqual(f.sampled, []);
    assert.equal(f.canvas.stagedCopies().length, 0);
    const point = topRowPoint(staged.fields.nav);
    f.lane.pointer(1, 0, point, staged.id);
    assert.deepEqual(f.hits, [null]);
    f.clock(124, 1);
    await f.request(124, 1, 1, [staged], false, 148);
    assert.equal(f.canvas.stagedCopies().length, 0);
    f.lane.pointer(1, 0, point, staged.id);
    assert.deepEqual(f.hits, [null, null], 'the accepted metadata has no visible row until the worker paints it');
    f.tick(0);
    assert.equal(f.sampled.length, 1);
    f.lane.pointer(1, 0, point, staged.id);
    assert.deepEqual(f.hits, [null, null, 'row:GER']);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
    const exact = f.barWidth();
    f.clock(136, 1);
    f.tick(0);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
    assert.ok(Math.abs(f.barWidth() / exact - 80 / 60) < .01);
    f.clock(148, 0);
    await f.request(148);
    assert.ok(Math.abs(f.barWidth() / exact - 100 / 60) < .01);
    assert.equal(f.canvas.stagedCopies().length, 0);
  }));

  it('does not copy a delayed staged acknowledgement over a newer live bar', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(123);
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100.5, 1);
    await f.request(100, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)?.entries[0];
    assert.equal(staged?.lo, 124);
    await f.request(100, 1, 1, false, true);
    f.clock(136, 1);
    f.tick(0);
    const width = f.barWidth();
    await f.request(124, 1, 1, [staged!], false, 148);
    assert.equal(f.canvas.stagedCopies().length, 0);
    assert.equal(f.barWidth(), width);
  }));

  it('draws the accepted first picture on the tick even when the shared slot was dirty', async () => withLane(async f => {
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)?.entries[0];
    assert.equal(staged?.lo, 124);
    f.clock(124, 1);
    await f.request(124, 1, 1, [staged!], false, 148);
    f.tick(0);
    const exact = f.barWidth();
    assert.equal(f.canvas.stagedCopies().length, 0);
    f.tick(12000);
    assert.ok(Math.abs(f.barWidth() / exact - 80 / 60) < .01);
  }));

  it('uses the visible hour for an active bar even when the page requests a different future picture', async () => withLane(async f => {
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.record(103, { value: 400, key: 'ENG' });
    f.clock(100.5, 1);
    await f.request(100, 1, 1, false, true);
    const exact = f.barWidth();
    f.lane.touch(1);
    await f.request(100, 1, 1, true, false, 103);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() - exact * 1.5) < 1);
    assert.equal(f.presented.at(-1)?.entries[0]?.lo, 100);
    f.clock(101.5, 0);
    await f.request(101);
    assert.ok(Math.abs(f.barWidth() - exact * 2) < 1);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'));
  }));

  it('uses a cached confirmed bracket at maximum speed and immediately paints the paused hour', async () => withLane(async f => {
    f.record(100, { value: 100 });
    f.record(108);
    f.record(109, { value: 100 });
    f.record(110, { value: 200 });
    await f.request(100);
    const start = f.barWidth();
    f.clock(100, 1440);
    f.tick(4);
    assert.equal(f.barWidth(), start);
    f.tick(9.5 / 1.44 - 4);
    assert.ok(f.barWidth() > start && f.barWidth() < start * 2);
    f.clock(109.5, 0);
    f.canvas.clearOps();
    await f.request(109);
    assert.equal(f.barWidth(), start);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '100'));
    f.canvas.clearOps();
    f.tick(16);
    assert.equal(f.operations().length, 0);
  }));

  it('repaints every maximum-speed tick between changing confirmed samples across native step intervals', async () => withLane(async f => {
    for (let at = 0; at <= 6; at++) {
      const hour = 100 + 24 * at;
      f.record(hour, { value: 40 + 40 * at });
      f.record(hour + 23);
    }
    f.clock(100, 1440, 1, true);
    await f.request(100, 1440);
    const presents = f.presented.length;
    const unitWidth = f.barWidth() / 40;
    let previous = f.barWidth();
    for (let tick = 0; tick < 8; tick++) {
      f.canvas.clearOps();
      f.tick(1000 / 95);
      const width = f.barWidth();
      const elapsedHours = (tick + 1) * 1440 / 95;
      const expected = 40 + elapsedHours * 40 / 24;
      const recorded = 40 + Math.floor(elapsedHours / 24) * 40;
      assert.ok(width > previous, `tick ${tick + 1} advances the visible bar`);
      assert.ok(Math.abs(width / unitWidth - expected) < .01);
      const rowLabels = f.operations().filter(op => op.op === 'fillText' && Math.abs(Number(op.args[2]) - Number(f.bar().args[1])) < 20);
      assert.ok(rowLabels.some(op => op.args[0] === String(recorded)));
      assert.ok(!rowLabels.some(op => op.args[0] === String(Math.round(expected))));
      previous = width;
    }
    assert.equal(f.served.filter(frame => frame.motionDiagnostics).reduce((count, frame) => count + frame.changed, 0), 8);
    assert.equal(f.presented.length, presents);
    f.clock(244, 1440, 1, true);
    await f.request(244, 1440);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / unitWidth - 280) < .01);
    f.clock(244, 0, 1, true);
    await f.request(244);
    f.tick(1000 / 95);
    assert.equal(f.served.filter(frame => frame.motionDiagnostics).reduce((count, frame) => count + frame.changed, 0), 8);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '280'));
  }));

  it('does not interpolate a long confirmed value toward a reading beyond an unproven hour', async () => withLane(async f => {
    f.record(100, { value: 60 });
    f.record(123);
    f.record(126, { value: 100 });
    f.clock(100, 1440, 1, true);
    await f.request(100, 1440);
    const exact = f.barWidth();
    f.tick(1000 / 95);
    assert.equal(f.barWidth(), exact);
    assert.ok(f.served.some(frame => frame.motionDiagnostics?.skipped.noBracket));
    assert.ok(!f.served.some(frame => frame.motionDiagnostics && frame.changed));
    f.clock(126, 1440);
    await f.request(126, 1440);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / exact - 100 / 60) < .01);
  }));

  it('draws exact missing readings and row boundaries without interpolating across either', async () => withLane(async f => {
    f.record(100, { value: 100 });
    f.record(101, { value: null });
    f.record(102, { value: 200 });
    f.record(103, { value: 400, key: 'ENG' });
    f.clock(100.5, 168, 1, true);
    await f.request(100, 168);
    const start = f.barWidth();
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.barWidth(), start);
    f.clock(101.5, 168, 1, true);
    f.tick(0);
    assert.ok(f.operations().some(op => op.op === 'fillText' && String(op.args[0]).includes('recorded')));
    f.clock(102.5, 168, 1, true);
    f.tick(0);
    assert.equal(f.barWidth(), start * 2);
    assert.deepEqual(f.served.at(-1)?.motionDiagnostics?.rowChanges, { membership: 1 });
    f.canvas.clearOps();
    f.clock(103.5, 168, 1, true);
    f.tick(0);
    assert.equal(f.barWidth(), start * 4);
    assert.ok(!f.served.some(frame => frame.motionDiagnostics && frame.changed));
  }));

  it('slides swapping rows under an unchanged section and keeps their recorded labels and figures', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50, sectionAt: 0 });
    f.record(101, { value: 80, france: 120, sectionAt: 0 });
    f.clock(100, 1, 1, true);
    await f.request(100, 1);
    const unit = f.barWidth() / 50;
    const rowY = () => f.operations().filter(op => op.op === 'fillText' && ['Germany', 'France'].includes(String(op.args[0])))
      .map(op => Number(op.args[2]));
    const [top, bottom] = rowY();
    assert.ok(top! < bottom!);
    await f.request(100, 1, 1, true);
    const bars = () => f.operations().filter(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE)
      .map(op => Number(op.args[2]) / unit);
    for (const [position, widths, values, rowPositions] of [
      [100.5, [90, 85], ['100', '50'], [.5, .5]],
      [100.75, [85, 102.5], ['100', '50'], [.75, .25]],
      [101, [120, 80], ['120', '80'], [0, 1]],
    ] as const) {
      f.canvas.clearOps();
      f.clock(position, 1, 1, true);
      f.tick(0);
      assert.equal(bars().length, 2);
      bars().forEach((width, at) => assert.ok(Math.abs(width - widths[at]!) < .01, `hour ${position}, row ${at}, width ${width}`));
      const labels = f.operations().filter(op => op.op === 'fillText');
      const rowValues = labels.filter(op => op.font === `500 ${TEST_THEME.fontSize.body}px ${TEST_THEME.font}`).map(op => op.args[0]);
      assert.deepEqual(rowValues, values);
      assert.deepEqual(labels.map(op => op.args[0]).filter(label => label === 'Germany' || label === 'France'), position < 101 ? ['Germany', 'France'] : ['France', 'Germany']);
      assert.deepEqual(rowY(), rowPositions.map(fraction => Math.round(top! + (bottom! - top!) * fraction)));
      if (position < 101) assert.deepEqual(f.served.at(-1)?.motionDiagnostics?.rowChanges, { reorder: 1 });
    }
  }));

  it('hits the sliding row over a different recorded slot before the next reading installs', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(101, { value: 80, france: 120 });
    f.clock(100, 1);
    await f.request(100, 1);
    const entry = f.presented.at(-1)!.entries[0]!;
    await f.request(100, 1, 1, true);
    f.tick(0);
    const point = topRowPoint(entry.fields.nav);
    f.lane.pointer(1, 0, point, entry.id);
    f.clock(100.9, 1);
    f.tick(0);
    f.lane.pointer(1, 0, point, entry.id);
    assert.deepEqual(f.hits, ['row:GER', 'row:FRA']);
    await f.request(100, 1, 1, true, false, 100, [], 'row:FRA');
    assert.match(JSON.stringify(f.presented.at(-1)?.entries[0]?.fields.tooltip), /"50"/);
  }));

  it('slides ranked bars across the full proven day between recorded orders', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(123);
    f.record(124, { value: 80, france: 120 });
    f.clock(100, 1);
    await f.request(100, 1);
    const rowY = () => f.operations().flatMap(op => op.op === 'fillText' && ['Germany', 'France'].includes(String(op.args[0])) ? [Number(op.args[2])] : []);
    const [top, bottom] = rowY();
    for (const [position, fraction] of [[106, .25], [112, .5], [118, .75]] as const) {
      f.canvas.clearOps();
      f.clock(position, 1, 1, true);
      f.tick(0);
      assert.deepEqual(rowY(), [
        Math.round(top! + (bottom! - top!) * fraction),
        Math.round(bottom! + (top! - bottom!) * fraction),
      ]);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '100'));
    }
  }));

  it('rotates three rows by recorded key and cuts on simultaneous entry and exit', () => {
    const model = (keys: string[], hour: number): BarsModel => ({
      form: 'ordered', hour, scaleMax: 100, showAxis: false,
      rows: keys.map(key => ({ kind: 'data', key, label: knownValue(key), value: { value: knownValue(50) }, numeric: 50 })),
    });
    const first = model(['A', 'B', 'C'], 100);
    const scene = barsPlaybackFixture(first);
    const to = model(['C', 'A', 'B'], 101);
    const slide = scene.at(to, .5);
    assert.ok(slide);
    const distance = scene.frame.layout.dataRowHeight;
    assert.deepEqual(slide.playbackRows?.map(row => [first.rows[row.index]!.key, row.top]), [
      ['A', distance * .5], ['B', distance * 1.5], ['C', distance],
    ]);
    assert.equal(scene.at(model(['C', 'A', 'D'], 101), .5), null, 'entry and exit cut the entire reordered picture');
    assert.equal(scene.at({ ...to, rowHeight: distance + 10 }, .5), null, 'changed row metrics cut the slide');
  });

  it('samples only the visible rows when a 1,500-row reversal crosses the viewport', () => {
    const rows: BarsModel['rows'] = Array.from({ length: 1500 }, (_, index) => ({
      kind: 'data', key: String(index), value: { value: knownValue(index) }, numeric: index,
    }));
    let rowReads = 0;
    const countReads = (rows: BarsModel['rows']): BarsModel['rows'] => new Proxy(rows, {
      get(target, key, receiver) {
        if (typeof key === 'string' && /^\d+$/.test(key)) rowReads++;
        return Reflect.get(target, key, receiver);
      },
    });
    const first: BarsModel = { form: 'ordered', hour: 100, rowHeight: 30, scaleMax: 1500, rows: countReads(rows) };
    const next = { ...first, hour: 101, rows: countReads(rows.slice().reverse()) };
    const scene = barsPlaybackFixture(first, 6750);
    const last = scene.layoutOf(next);
    scene.at(next, .1, true, last);
    rowReads = 0;
    for (const fraction of [.2, .25, .7, .8]) {
      const slide = scene.at(next, fraction, true, last);
      assert.ok(slide && slide.playbackRows);
      const expected = rows.flatMap((_row, index) => {
        const from = scene.frame.layout.rowTops[index]!;
        const top = from + fraction * (last.rowTops[rows.length - 1 - index]! - from);
        const scroll = scene.frame.binding.scrollTop;
        return top < scroll + scene.frame.layout.bodyHeight && top + scene.frame.layout.rowHeights[index]! > scroll ? [{ index, top }] : [];
      });
      assert.deepEqual(slide.playbackRows, expected);
      const stats = drawFamilyBars(scene.ctx, {
        model: slide.model, layout: slide.layout, theme: slide.theme, scrollTop: slide.binding.scrollTop,
        now: 0, glideDuration: 0, playbackRows: slide.playbackRows,
      });
      assert.equal(stats.paintedRows, expected.length);
    }
    assert.ok(rowReads < 200, `${rowReads} row reads across four paints`);
    const crossing = (last.rowTops[0]! + last.rowTops.at(-1)!) / 2;
    for (const scroll of [crossing - last.bodyHeight / 2, crossing - last.bodyHeight]) {
      const dense = barsPlaybackFixture(first, scroll);
      const endpoint = dense.layoutOf(next);
      assert.equal(dense.at(next, .25, true, endpoint), null);
      rowReads = 0;
      assert.equal(dense.at(next, .5, true, endpoint), null);
      assert.equal(dense.at(next, .75, true, endpoint), null);
      assert.equal(rowReads, 0, 'the crowded crossing cuts once for this pair and viewport');
    }
  });

  it('excludes edge-only crossings before reading any painted row height', () => {
    const model: BarsModel = { form: 'ordered', hour: 100, rows: [] };
    const layout = barsPlaybackFixture(model).frame.layout;
    let reads = 0;
    const heights = new Proxy([20, 20], {
      get(rows, key, receiver) {
        if (key === '0' || key === '1') reads++;
        return Reflect.get(rows, key, receiver);
      },
    });
    const start = { ...layout, bodyHeight: 120, rowTops: [100, 140], rowHeights: heights };
    const window = barsPlaybackWindow(start, start, [1, 0], 0);
    assert.ok(window);
    assert.deepEqual(window(.25), [{ index: 0, top: 110 }]);
    reads = 0;
    assert.deepEqual(window(.5), []);
    assert.equal(reads, 0);
    assert.deepEqual(window(.75), [{ index: 1, top: 110 }]);
  });

  it('repaints a finished flag during a slide without rebuilding the crossing window', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50, art: true, extraRows: 24 });
    f.record(101, { value: 80, france: 120, art: true, extraRows: 24 });
    await f.request(100);
    const before = f.offscreenGeometryReads();
    f.clock(100.25, 1, 1, true);
    f.tick(0);
    const warm = f.offscreenGeometryReads();
    assert.equal(f.served.at(-1)?.changed, 1, JSON.stringify(f.served.at(-1)?.motionDiagnostics));
    assert.equal(warm - before, 2, 'one window build reads the offscreen row at both endpoints');
    f.canvas.clearOps();
    f.finishArtwork();
    await f.drain();
    f.clock(100.75, 1);
    f.tick(0);
    assert.ok(f.operations().some(op => op.op === 'drawImage'), 'the ready flag is painted during the slide');
    assert.equal(f.offscreenGeometryReads(), warm);
  }));

  it('fits distinct recorded names when both rows slide in from outside the cold viewport', () => {
    const keys = Array.from({ length: 32 }, (_, index) => String(index));
    keys[28] = 'Battalion of the western mountains';
    keys[29] = 'Battalion of the eastern mountains';
    const first: BarsModel = {
      form: 'ordered', hour: 100, rowHeight: 23,
      rows: keys.map(key => ({ kind: 'data', key, label: knownValue(key), numeric: 1, value: { value: knownValue(1) } })),
    };
    const scene = barsPlaybackFixture(first);
    const stats = drawFamilyBars(scene.ctx, {
      model: first, layout: { ...scene.frame.layout, nameWidth: 88 }, theme: TEST_THEME, scrollTop: 0,
      now: 0, glideDuration: 0, playbackRows: [{ index: 28, top: 0 }, { index: 29, top: 23 }],
    });
    assert.deepEqual(stats.truncatedKeys, [keys[28], keys[29]]);
    const text = scene.operations().filter(op => op.op === 'fillText' && op.font === `400 ${TEST_THEME.fontSize.body}px ${TEST_THEME.font}`);
    assert.equal(text.length, 2);
    assert.notEqual(text[0]!.args[0], text[1]!.args[0]);
  });

  it('cuts when rows cross a section boundary or a key is replaced by a duplicate', async () => {
    for (const [first, second, rowChanges] of [
      [{ value: 100, france: 50, sectionAt: 1 }, { value: 80, france: 120, sectionAt: 1 }, undefined],
      [{ value: 100, france: 50, sectionAt: 0 }, { value: 80, france: 120, sectionAt: 1 }, undefined],
      [{ value: 100, france: 50 }, { value: 80, france: 120, key: 'FRA' }, { membership: 1 }],
      [{ value: 50, france: 100, sectionAt: 1 }, { value: 80, france: 120, sectionAt: 1, key: 'FRA' }, { membership: 1 }],
    ] as const) await withLane(async f => {
      f.record(100, first);
      f.record(101, second);
      f.clock(100.75, 1, 1, true);
      await f.request(100, 1);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.deepEqual(f.served.at(-1)?.motionDiagnostics?.rowChanges, rowChanges);
    });
  });

  it('allows a section to gain a count during same-order motion', async () => {
    for (const [france, painted] of [[60, 55], [120, 50]] as const) await withLane(async f => {
      f.record(100, { value: 100, france: 50, sectionAt: 0, showSectionCount: false });
      f.record(101, { value: 80, france, sectionAt: 0 });
      f.clock(100, 1);
      await f.request(100, 1);
      const unit = f.barWidth() / 50;
      f.clock(100.5, 1);
      f.tick(0);
      assert.ok(Math.abs(f.barWidth() / unit - painted) < .01);
    });
  });

  it('records a label change separately and cuts even when the same keys reorder', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(101, { value: 80, france: 120, renames: [101] });
    f.clock(100.75, 1, 1, true);
    await f.request(100, 1);
    const start = f.barWidth();
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.barWidth(), start);
    assert.deepEqual(f.served.at(-1)?.motionDiagnostics?.rowChanges, { label: 1 });
    assert.equal(f.served.at(-1)?.changed, 0);
  }));

  it('withholds the installed row hit while the canvas shows a newly proven order', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(101, { value: 100, france: 200 });
    f.clock(100, 1);
    await f.request(100, 1);
    const first = f.presented.at(-1)!.entries[0]!;
    await f.request(100, 1, 1, true);
    f.tick(0);
    const point = topRowPoint(first.fields.nav);
    f.lane.pointer(1, 0, point, first.id);
    assert.deepEqual(f.hits, ['row:GER']);

    f.clock(101, 1);
    f.canvas.clearOps();
    f.tick(0);
    const labels = f.operations().filter(op => op.op === 'fillText' && ['Germany', 'France'].includes(String(op.args[0])));
    assert.deepEqual(labels.map(op => op.args[0]), ['France', 'Germany']);
    f.lane.pointer(1, 0, point, first.id);
    assert.deepEqual(f.hits, ['row:GER', null]);

    await f.request(101, 1);
    const second = f.presented.at(-1)!.entries[0]!;
    await f.request(101, 1, 1, true);
    f.lane.pointer(1, 0, point, second.id);
    assert.deepEqual(f.hits, ['row:GER', null, 'row:FRA']);
  }));

  it('refreshes stationary hover when the exact pause picture installs', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(101, { value: 100, france: 200 });
    f.clock(100, 1);
    await f.request(100, 1);
    const first = f.presented.at(-1)!.entries[0]!;
    await f.request(100, 1, 1, true);
    f.tick(0);
    const point = topRowPoint(first.fields.nav);
    f.lane.pointer(1, 0, point, first.id, true);
    assert.deepEqual(f.hits, ['row:GER']);
    f.clock(101.5, 1);
    f.tick(0);
    assert.deepEqual(f.hoverUpdates, [1], 'the changed row invalidates the old tooltip');
    f.lane.pointer(1, 0, point, first.id, true);
    assert.deepEqual(f.hits, ['row:GER', null]);

    f.clock(101, 0);
    await f.request(101);
    const paused = f.presented.at(-1)!.entries[0]!;
    assert.equal(paused.lo, 101);
    assert.deepEqual(f.hoverUpdates, [1]);
    await f.request(101, 0, 1, [paused]);
    assert.deepEqual(f.hoverUpdates, [1, 1], 'the paused installation rechecks the same point');
    f.lane.pointer(1, 0, point, paused.id, true);
    assert.equal(f.hits.at(-1), 'row:FRA');
  }));

  it('does not invalidate a stationary hover against an older acknowledgement', async () => withLane(async f => {
    f.record(100, { value: 100, france: 50 });
    f.record(101, { value: 100, france: 200 });
    f.clock(100, 1);
    await f.request(100, 1);
    await f.request(100, 1, 1, true);
    f.clock(101, 1);
    f.tick(0);
    await f.request(101, 1);
    const newer = f.presented.at(-1)!.entries[0]!;
    assert.equal(newer.lo, 101);
    const point = topRowPoint(newer.fields.nav);
    f.lane.pointer(1, 0, point, newer.id, true);
    assert.equal(f.hits.at(-1), 'row:FRA');
    for (let i = 0; i < 4; i++) f.tick(10);
    assert.deepEqual(f.hoverUpdates, [], 'the page-named installation stays authoritative while its acknowledgement is deferred');
    await f.request(101, 1, 1, [newer]);
    assert.deepEqual(f.hoverUpdates, []);

    f.lane.mount(1, [1], 'bars');
    assert.deepEqual(f.hoverUpdates, [1], 'remounting invalidates the tracked hover before the new binding paints');
    f.bind();
    await f.request(101, 1);
    assert.deepEqual(f.hoverUpdates, [1, 1], 'the tracked point survives the remount and can match the new paint');
  }));

  it('does not paint or publish newly segmented rows between page requests', async () => withLane(async f => {
    f.bind(1, 1, false, true);
    f.record(100, { value: 100 });
    f.record(101, { value: 200, segments: true });
    f.record(102, { value: 300, segments: true });
    f.clock(100.5, 1);
    await f.request(100, 1);
    const before = f.presented.length;
    f.canvas.clearOps();
    f.clock(101.5, 1);
    f.tick(0);
    await f.drain();
    assert.equal(f.operations().length, 0);
    assert.equal(f.presented.length, before);
    await f.request(101, 1);
    assert.equal(f.presented.at(-1)?.entries[0]?.lo, 101);
  }));

  it('keeps a mixed-form binding on the page path regardless of intervening ticks', async () => {
    for (const visitSegments of [false, true]) await withLane(async f => {
      f.bind(1, 1, false, true);
      f.record(100, { value: 100 });
      f.record(101, { value: 200, segments: true });
      f.record(102, { value: 300 });
      f.record(103, { value: 400 });
      f.clock(100, 1);
      await f.request(100, 1);
      const width = f.barWidth();
      if (visitSegments) {
        f.clock(101.5, 1);
        f.tick(0);
      }
      f.clock(102.5, 1);
      f.tick(0);
      assert.equal(f.barWidth(), width);
      assert.deepEqual(f.sampled, []);
      await f.request(101, 1, 1, true);
      assert.equal(f.presented.at(-1)?.entries[0]?.lo, 101);
    });
  });

  it('reports an invalid single-value declaration and keeps that binding on the ordinary path', async t => withLane(async f => {
    const errors = t.mock.method(console, 'error', () => {});
    f.record(100, { value: 100, target: true });
    f.record(101, { value: 200 });
    f.record(102, { value: 300 });
    f.clock(100, 1);
    await f.request(100, 1);
    assert.equal(errors.mock.callCount(), 1);
    assert.match(String(errors.mock.calls[0]?.arguments[0]), /single-value guarantee/);
    f.clock(101.5, 1);
    await f.request(101, 1, 1, true);
    const width = f.barWidth();
    f.tick(0);
    assert.equal(f.barWidth(), width);
    assert.deepEqual(f.sampled, []);
  }));

  it('releases a binding once an adjacent endpoint contradicts its single-value guarantee', async t => withLane(async f => {
    const errors = t.mock.method(console, 'error', () => {});
    f.record(100, { value: 100 });
    f.record(101, { value: 200, segments: true });
    f.record(102, { value: 300 });
    f.record(103, { value: 400 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    f.tick(0);
    assert.equal(errors.mock.callCount(), 1);
    assert.match(String(errors.mock.calls[0]?.arguments[0]), /single-value guarantee/);

    f.clock(102.5, 1);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.operations().length, 0);
    await f.request(102, 1, 1, true);
    assert.equal(f.presented.at(-1)?.entries[0]?.repainted, true);
    f.tick(0);
    assert.deepEqual(f.sampled, [1]);
    assert.equal(errors.mock.callCount(), 1);
  }));

  it('releases target-marker playback when a projected endpoint has segments', async t => withLane(async f => {
    const errors = t.mock.method(console, 'error', () => {});
    f.bind(1, 1, false, 'target');
    f.record(100, { value: 40, target: 100 });
    f.record(101, { value: 60, target: 120, segments: true });
    f.record(102, { value: 80, target: 140 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    f.tick(0);
    assert.equal(errors.mock.callCount(), 1);
    assert.match(String(errors.mock.calls[0]?.arguments[0]), /target-marker guarantee/);
    f.clock(102, 1);
    await f.request(102, 1);
    assert.ok(f.presented.at(-1)?.entries[0]?.repainted);
    f.tick(0);
    assert.deepEqual(f.sampled, [1]);
  }));

  it('retains ordinary pause priority for a target-marked bar', async () => withLane(async f => {
    f.mount(2, true);
    f.bind(1, 1, false, true);
    f.record(100, { value: 100, target: true });
    f.record(101, { value: 200, target: true });
    f.clock(100, 1);
    await f.request(100, 1);
    f.painted.length = 0;
    f.clock(101, 0);
    await f.request(101, 0, 1, true);
    assert.equal(f.painted[0], 1);
  }));

  it('builds a renderer when an uncovered pause restores an accepted stage', async () => withLane(async f => {
    f.lane.supply(1, { dated: { h: 124, c: 124 } });
    f.record(124, { value: 60 });
    f.record(147);
    f.record(148, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)?.entries[0];
    assert.equal(staged?.lo, 124);
    f.clock(125, 0);
    await f.request(125, 0, 1, [staged!]);
    const exact = f.barWidth();
    f.lane.supply(1, { dated: { h: 124, c: 148 } });
    f.clock(136, 1);
    await f.request(136, 1, 1, true);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / exact - 80 / 60) < .01);
  }));

  it('keeps an uncovered pause pending until the accepted picture can actually draw', async () => withLane(async f => {
    f.record(124, { value: 60 });
    f.clock(100, 1);
    await f.request(100, 1, 1, false, false, 124);
    const staged = f.presented.at(-1)?.entries[0];
    assert.equal(staged?.lo, 124);
    f.canvas.clearOps();
    f.ready(false);
    f.clock(125, 0);
    await f.request(125, 0, 1, [staged!]);
    assert.ok(!f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
    f.ready(true);
    await f.request(125);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '60'));
    f.canvas.clearOps();
    await f.request(125);
    assert.equal(f.operations().length, 0);
  }));

  it('keeps the recorded labels, tooltip, mirror and audit through ordinary presentation', async () => withLane(async f => {
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100.5, 1, 1, true);
    await f.request(100, 1);
    const first = f.presented.flatMap(reply => reply.entries).at(-1);
    assert.ok(first?.repainted, 'the ordinary page request paints the direct slot');
    assert.ok(first?.fields);
    const { mirror, tooltip, audit } = first.fields;
    const exact = JSON.stringify({ mirror, tooltip, audit });
    assert.match(exact, /100/);
    assert.match(exact, /mirror/);
    assert.match(exact, /tooltip/);
    assert.match(exact, /audit/);
    assert.doesNotMatch(exact, /150/);
    const credit = [...f.released];
    f.tick(0);
    assert.deepEqual(f.released, credit);
    assert.ok(f.served.some(frame => frame.motionDiagnostics && frame.changed === 1));
    const latest = f.presented.flatMap(reply => reply.entries).at(-1);
    assert.equal(latest, first);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '100'));
  }));

  it('leaves target bars without a playback guarantee on the exact page path', async () => withLane(async f => {
    f.bind(1, 1, false, true);
    f.record(100, { value: 100, target: true });
    f.record(101, { value: 200, target: true });
    f.clock(100.5, 1);
    await f.request(100, 1);
    assert.ok(f.presented.flatMap(reply => reply.entries).at(-1)?.repainted);
    const width = f.barWidth();
    f.tick(0);
    assert.equal(f.barWidth(), width);
  }));

  it('moves delivered and target positions while keeping the recorded fuel readout', async () => {
    for (const nextValue of [40, 60]) await withLane(async f => {
      f.bind(1, 1, false, 'target');
      f.record(100, { value: 40, target: 100 });
      f.record(101, { value: nextValue, target: 180 });
      await f.request(100);
      const targetWidth = () => {
        const gap = f.operations().find(op => op.op === 'roundRect' && op.globalAlpha === 0.16);
        assert.ok(gap, 'expected a painted target gap');
        return Number(gap.args[0]) + Number(gap.args[2]) - Number(f.bar().args[0]);
      };
      const check = (width: number, target: number, value: number, readout: number) => {
        const tick = f.operations().find(op => op.op === 'fillText' && (op.args[0] === '100' || op.args[0] === '200'));
        assert.ok(tick);
        const axisWidth = Number(tick.args[1]) - Number(f.bar().args[0]);
        const axisValue = Number(tick.args[0]);
        assert.ok(Math.abs(f.barWidth() / axisWidth - width / axisValue) < .02);
        assert.ok(Math.abs(targetWidth() / axisWidth - target / axisValue) < .02);
        const text = f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
        assert.ok(text.includes(String(value)));
        assert.ok(text.includes(`/ ${readout} a day`));
        assert.ok(text.includes(`\u2212${readout - value}`));
      };
      const first = f.presented.at(-1)?.entries[0];
      assert.match(JSON.stringify(first?.fields.audit), /target.*100/);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      check((40 + nextValue) / 2, 140, 40, 100);
      assert.equal(f.served.at(-1)?.changed, 1);
      assert.equal(f.presented.at(-1)?.entries[0], first);

      f.canvas.clearOps();
      f.clock(101, 1);
      f.tick(0);
      check(nextValue, 180, nextValue, 180);
      f.canvas.clearOps();
      f.clock(100.5, 0);
      await f.request(100);
      check(40, 100, 40, 100);
    });
  });

  it('tweens target and delivered edges through plot changes and subpixel fills', async () => {
    const small = { value: 50, target: 100, scale: 100 };
    const large = { value: 505, target: 1000, scale: 1000 };
    const tiny = { value: .1, target: 100, scale: 100 };
    const zero = { value: 0, target: 100, scale: 100 };
    const fulfilled = { ...tiny, target: .1 };
    const unmet = { ...zero, target: .1 };
    for (const [first, next] of [[small, large], [tiny, zero], [zero, tiny], [fulfilled, unmet], [unmet, fulfilled]] as const) await withLane(async f => {
      f.bind(1, 1, false, 'target');
      f.record(100, first);
      f.record(101, next);
      await f.request(100);
      const edges = () => {
        const gap = f.operations().find(op => op.op === 'roundRect' && op.globalAlpha === 0.16);
        const fill = f.operations().find(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE);
        assert.ok(fill || gap);
        const delivered = fill ? Number(fill.args[0]) + Number(fill.args[2]) : Number(gap!.args[0]);
        const requested = gap ? Number(gap.args[0]) + Number(gap.args[2]) : delivered;
        return [delivered, requested];
      };
      const start = edges();
      f.canvas.clearOps();
      await f.request(101);
      const cold = edges();
      if (first.target !== next.target) assert.ok(Math.abs(start[1]! - cold[1]!) > 4, 'the readout shifts the plot edge');
      const end = [cold[0]!, Math.min(start[1]!, cold[1]!)];
      for (const fraction of [.5, .75, .99]) {
        f.canvas.clearOps();
        f.clock(100 + fraction, 1);
        f.tick(0);
        for (const [i, edge] of edges().entries()) {
          const expected = start[i]! + (end[i]! - start[i]!) * fraction;
          assert.ok(Math.abs(edge - expected) < .02, `edge ${i} at ${fraction}, got ${edge}, expected ${expected}`);
        }
        const labels = f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
        assert.ok(labels.includes(String(first.value)));
        assert.ok(labels.includes(`/ ${first.target} a day`));
      }
    });
  });

  it('tweens an unmarked ordered fill from its cold minimum width to zero', async () => withLane(async f => {
    f.record(100, { value: .1, scale: 100 });
    f.record(101, { value: 0, scale: 100 });
    await f.request(100);
    assert.equal(f.barWidth(), 2);
    f.canvas.clearOps();
    f.clock(100.5, 1);
    f.tick(0);
    assert.equal(f.barWidth(), 1);
  }));

  it('tweens ordered segment edges from the cold shapes and keeps the total recorded', async () => withLane(async f => {
    f.bind(1, 1, false, 'segments');
    const first = { value: 1, scale: 400, parts: [['Army', .75], ['Navy', .75]] } as const;
    const next = { value: 52, scale: 1000, parts: [['Army', .25], ['Navy', .75]] } as const;
    f.record(100, first);
    f.record(101, next);
    const edges = () => [BLUE, ORANGE].map(color => {
      const op = f.operations().find(op => (op.op === 'roundRect' || op.op === 'fillRect') && op.fillStyle === color);
      assert.ok(op, `expected segment ${color}`);
      return Number(op.args[0]) + Number(op.args[2]);
    });
    const hasLabel = (value: number) => f.operations().some(op => op.op === 'fillText' && op.args[0] === String(value));
    await f.request(100);
    const start = edges();
    f.canvas.clearOps();
    await f.request(101);
    const end = edges();
    for (const fraction of [.25, .5, .99]) {
      f.canvas.clearOps();
      f.clock(100 + fraction, 1, 1, true);
      f.tick(0);
      for (const [i, edge] of edges().entries()) {
        const expected = start[i]! + (end[i]! - start[i]!) * fraction;
        assert.ok(Math.abs(edge - expected) < .02, `segment ${i} at ${fraction}, got ${edge}, expected ${expected}`);
      }
      assert.equal(f.served.at(-1)?.changed, 1);
      assert.ok(hasLabel(first.value));
    }
    f.canvas.clearOps();
    f.clock(101, 1);
    f.tick(0);
    assert.deepEqual(edges(), end);
    assert.ok(hasLabel(next.value));
    f.canvas.clearOps();
    f.clock(100.5, 0);
    await f.request(100);
    assert.deepEqual(edges(), start);
    assert.ok(hasLabel(first.value));
  }));

  it('cuts ordered segment motion at segment membership, order, sign and proof changes', async () => {
    const sameParts = [['Army', .65], ['Navy', .35]] as const;
    for (const [hour, next, segmentsIncomplete] of [
      [101, { value: 80, parts: [['Army', 1]] }],
      [101, { value: 80, parts: [['Army', .65], ['Air', .35]] }],
      [101, { value: 80, parts: [['Navy', .35], ['Army', .65]] }],
      [101, { value: -80, parts: sameParts }],
      [101, { value: 80, parts: sameParts }, true],
      [101, { value: null }],
      [102, { value: 80, parts: sameParts }],
    ] as const) await withLane(async f => {
      f.bind(1, 1, false, 'segments');
      f.record(100, { value: 40, parts: sameParts, segmentsIncomplete });
      f.record(hour, next);
      await f.request(100);
      const before = f.barWidth();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.equal(f.barWidth(), before);
    });
  });

  it('keeps existing plain bars moving when a different row crosses zero', async () => withLane(async f => {
    f.record(100, { value: -10, france: 30 });
    f.record(101, { value: 20, france: 50 });
    await f.request(100);
    const topWidth = () => f.operations().find(op => op.op === 'roundRect' && op.fillStyle === BLUE)?.args[2];
    const previous = topWidth();
    f.canvas.clearOps();
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.ok(Number(topWidth()) > Number(previous));
  }));

  it('interpolates share bounds through a change to a complete bar while keeping recorded labels', async () => withLane(async f => {
    f.bind(1, 1, false, 'share');
    f.record(100, { form: 'share', value: 80, parts: [['Army', .3], ['Navy', .4]] });
    f.record(101, { form: 'share', value: 100, parts: [['Army', .45], ['Navy', .55]] });
    const edges = () => {
      const ops = f.operations();
      const bounds = [BLUE, ORANGE].flatMap(color => {
        const fill = ops.find(op => op.op === 'fillRect' && op.fillStyle === color);
        assert.ok(fill, `expected share segment ${color}`);
        return [Number(fill.args[0]), Number(fill.args[0]) + Number(fill.args[2])];
      });
      const remainder = ops.find(op => op.op === 'roundRect' && Number(op.args[0]) > bounds[3]!);
      return [...bounds, remainder ? Number(remainder.args[0]) : bounds[3]!];
    };
    const labels = () => f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
    await f.request(100);
    const initial = edges();
    f.canvas.clearOps();
    await f.request(101);
    const exact = edges();
    assert.ok(initial[4]! > initial[3]!);
    assert.equal(exact[4], exact[3]);
    for (const fraction of [.25, .5, .99]) {
      f.canvas.clearOps();
      f.clock(100 + fraction, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1);
      for (const [i, edge] of edges().entries()) {
        const expected = initial[i]! + (exact[i]! - initial[i]!) * fraction;
        assert.ok(Math.abs(edge - expected) < .01, `share edge ${i} at ${fraction}: ${edge} vs ${expected}`);
      }
      assert.ok(labels().includes('Army 30%'));
      assert.ok(labels().includes('80 units'));
    }
    f.canvas.clearOps();
    f.clock(100.5, 0);
    await f.request(100);
    assert.deepEqual(edges(), initial);
    assert.ok(labels().includes('80 units'));
  }));

  it('holds share bars when reading proof or active segments change', async () => {
    const first: Sample = { form: 'share', value: 80, parts: [['Army', .3], ['Navy', .2]] };
    const next = { ...first, value: 100 };
    for (const [reason, hour, sample] of [
      ['missing successor', 102, { ...next, parts: [['Army', .5], ['Navy', .3]] }],
      ['partial breakdown', 101, { ...next, parts: [['Army', .5], ['Navy', .3]], segmentsIncomplete: true }],
      ['missing total', 101, { ...next, value: null }],
      ['different part', 101, { ...next, parts: [['Army', .5], ['Air', .3]] }],
      ['reordered parts', 101, { ...next, parts: [['Navy', .5], ['Army', .3]] }],
      ['zero-width part', 101, { ...next, parts: [['Army', .5], ['Navy', 0]] }],
      ['changed rows', 101, { ...next, key: 'different-row' }],
    ] as const) await withLane(async f => {
      f.bind(1, 1, false, 'share');
      f.record(100, first);
      f.record(hour, sample);
      await f.request(100);
      f.canvas.clearOps();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      const diagnostic = f.served.at(-1)?.motionDiagnostics;
      assert.equal(f.served.at(-1)?.changed, 0, reason);
      assert.equal(diagnostic?.skipped[hour === 102 ? 'noBracket' : 'incompatible'], 1, reason);
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '80 units'), reason);
    });
  });

  it('cuts share motion when a segment label changes its cold fit decision', async () => withLane(async f => {
    f.bind(1, 1, false, 'share');
    f.record(100, { form: 'share', value: 80, parts: [['Army', .2], ['Navy', .4]] });
    f.record(101, { form: 'share', value: 100, parts: [['Army', .45], ['Navy', .55]] });
    await f.request(100);
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === 'Navy 40%'));
  }));

  it('cuts only the share row whose first label no longer fits its narrow endpoint', async () => withLane(async f => {
    f.bind(1, 1, false, 'share');
    f.record(100, { form: 'share', value: 100, shareRows: [
      { key: 'A', value: 100, parts: [['Army', .1, '10%'], ['Navy', .4, 'Navy 40%']] },
      { key: 'B', value: 100, parts: [['Army', .4, 'Army 40%'], ['Navy', .3, 'Navy 30%']] },
    ] });
    f.record(101, { form: 'share', value: 100, shareRows: [
      { key: 'A', value: 100, parts: [['Army', .45, '9%'], ['Navy', .55, 'Navy 55%']] },
      { key: 'B', value: 100, parts: [['Army', .6, 'Army 60%'], ['Navy', .4, 'Navy 40%']] },
    ] });
    await f.request(100);
    const edge = (y: number, color: string) => f.operations().filter(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === color && Number(op.args[1]) === y).at(-1)?.args[2];
    const first = [edge(12, BLUE), edge(38, BLUE)];
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    assert.equal(edge(12, BLUE), first[0]);
    assert.notEqual(edge(38, BLUE), first[1]);
  }));

  it('keeps zero-share prefixes aligned and rejects a positive segment reaching zero', async () => withLane(async f => {
    f.bind(1, 1, false, 'share');
    f.record(100, { form: 'share', value: 100, shareRows: [{ key: 'A', value: 100, parts: [['Zero', 0, '0%'], ['Positive', .3, '30%']] }] });
    f.record(101, { form: 'share', value: 100, shareRows: [{ key: 'A', value: 100, parts: [['Zero', 0, '0%'], ['Positive', .6, '60%']] }] });
    await f.request(100);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '30%'));
    f.clock(100.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 1);
    await f.request(101);
    f.record(102, { form: 'share', value: 100, shareRows: [{ key: 'A', value: 100, parts: [['Zero', 0, '0%'], ['Positive', 0, '0%']] }] });
    f.clock(101.5, 1, 1, true);
    f.tick(0);
    assert.equal(f.served.at(-1)?.changed, 0);
  }));

  it('cuts target motion when a marker disappears or proof has a gap', async () => {
    for (const [hour, target] of [[101, undefined], [102, 180]] as const) await withLane(async f => {
      f.bind(1, 1, false, 'target');
      f.record(100, { value: 40, target: 100 });
      f.record(hour, target === undefined ? { value: 0, zeroTarget: true } : { value: 80, target });
      await f.request(100);
      const width = f.barWidth();
      f.clock(100.5, 1, 1, true);
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 0);
      assert.equal(f.barWidth(), width);
      f.clock(hour, 1);
      f.canvas.clearOps();
      f.tick(0);
      const recorded = target === undefined ? '/ 0 a day' : '80';
      assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === recorded));
      assert.equal(f.operations().some(op => op.op === 'roundRect' && op.globalAlpha === 0.16), target !== undefined);
    });
  });

  it('draws exact transport and rank refusals within their proof and cuts across adjacent gaps', async () => {
    for (const origin of ['transport', 'rank']) await withLane(async f => {
      f.record(100, { value: 100 });
      f.lane.receive('panels', origin === 'transport' ? datedRecord(1, 101, 0, 'Unavailable') : datedPanel(1, 101, {
        branchId: '1', hour: 101, from: 101, until: 101, measures: [{ name: 'ownerDivisions', decimals: 0 }],
        refused: 'The ranking is incomplete', rows: [],
      }));
      f.record(103, { value: 300 });
      await f.request(100);
      const start = f.barWidth();
      for (const [position, unavailable] of [[100.5, false], [101.5, true], [102.5, false]] as const) {
        f.canvas.clearOps();
        f.clock(position, 1, 1, true);
        f.tick(0);
        const barDrawn = f.operations().some(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE);
        assert.equal(barDrawn, !unavailable, `${origin} at ${position}`);
        if (unavailable) assert.equal(f.served.at(-1)?.motionDiagnostics?.recorded, 1);
        else assert.equal(f.barWidth(), start);
      }
      f.clock(103.5, 1);
      f.tick(0);
      assert.equal(f.barWidth(), start * 3);
      assert.ok(!f.served.some(frame => frame.motionDiagnostics && frame.changed));
    });
  });

  it('repaints a changed measure exactly when the old bracket is no longer confirmed', async () => withLane(async f => {
    f.record(100, { value: 50 });
    f.record(101, { value: 100 });
    await f.request(100);
    const single = f.barWidth();
    f.clock(100.5, 1);
    f.tick(0);
    assert.ok(f.barWidth() > single);
    f.bind(3);
    f.lane.stream(1, 2, 100);
    f.record(100, { value: 50 }, 2);
    f.clock(100.5, 1, 2);
    await f.request(100, 1, 2);
    assert.equal(f.barWidth(), single * 3);
    f.tick(0);
    assert.equal(f.barWidth(), single * 3);
  }));

  it('holds the seek-carried reading through and beyond its proof until fresh facts arrive', async () => withLane(async f => {
    f.record(100, { value: 50 });
    f.record(123);
    f.record(124, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1);
    const exact = f.barWidth();
    await f.request(100, 1, 1, true);
    f.lane.stream(1, 2, 110);
    assert.ok(f.lane.facts.select(1, 110)?.carried);
    f.clock(110, 0, 2);
    await f.request(110, 0, 2);
    assert.equal(f.barWidth(), exact);

    f.clock(110.5, 1, 2, true);
    await f.request(110, 1, 2, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.barWidth(), exact);
    f.clock(124.5, 1, 2, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.barWidth(), exact);
    assert.equal(f.served.at(-1)?.motionDiagnostics?.skipped.unproven, 1);
    f.record(124, { value: 90 }, 2);
    f.clock(122.5, 1, 2, true);
    f.canvas.clearOps();
    f.tick(0);
    assert.equal(f.barWidth(), exact);
    assert.equal(f.served.at(-1)?.changed, 0);
  }));

  it('does not bring a seek-carried bar back past a recorded cut', async () => {
    for (const cut of ['transport refusal', 'rank refusal', 'missing reading', 'proof hole']) await withLane(async f => {
      f.record(100, { value: 50 });
      f.record(123);
      f.clock(100, 1);
      await f.request(100, 1);
      const width = f.barWidth();
      await f.request(100, 1, 1, true);
      f.lane.stream(1, 2, 110);
      f.clock(110, 0, 2);
      await f.request(110, 0, 2);
      f.clock(110.5, 1, 2, true);
      await f.request(110, 1, 2, true);
      f.canvas.clearOps();
      f.clock(124.5, 1, 2, true);
      f.tick(0);
      assert.equal(f.barWidth(), width, cut);

      if (cut === 'transport refusal') f.lane.receive('panels', datedRecord(1, 124, 0, 'Unavailable', 2));
      if (cut === 'rank refusal') f.lane.receive('panels', datedPanel(1, 124, { rows: [], refused: 'Incomplete rank' }, 2));
      if (cut === 'missing reading') f.record(124, { value: null }, 2);
      f.record(126, { value: 100 }, 2);
      assert.equal(f.lane.facts.select(1, 126)?.h, 126, cut);
      f.clock(125.5, 1, 2, true);
      f.canvas.clearOps();
      f.tick(0);
      assert.ok(!f.operations().some(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE), cut);

      if (cut === 'proof hole') {
        f.canvas.clearOps();
        f.lane.supply(1, { statics: {} });
        await f.request(125, 1, 2, false, false, 126);
        assert.ok(!f.operations().some(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE), 'reacquiring the renderer cannot bring the carried bar back');
      }

      f.clock(126.5, 1, 2, true);
      f.tick(0);
      assert.equal(f.barWidth(), width * 2, cut);
    });
  });

  it('paints a newly ready projection on the next ordinary playing request', async () => withLane(async f => {
    f.ready(false);
    f.clock(100.5, 1);
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    await f.request(100, 1);
    assert.equal(f.operations().length, 0);
    f.ready(true);
    f.lane.touch(1);
    await f.drain();
    assert.equal(f.operations().length, 0);
    await f.request(100, 1);
    const exact = f.barWidth();
    f.tick(0);
    assert.ok(f.barWidth() > exact);
  }));

  it('gives subsequent slots their turn when a repaint consumes the worker budget', async () => withLane(async f => {
    f.mount(3);
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    await f.request(100);
    f.paintCost(11);
    f.clock(100.2, 1);
    f.tick(0);
    assert.deepEqual(f.sampled, [1]);
    f.tick(16);
    assert.deepEqual(f.sampled, [1, 2]);
    f.tick(16);
    assert.deepEqual(f.sampled, [1, 2, 3]);
  }, 10));

  it('budgets fact selection even if each playing slot already shows its exact value', async () => withLane(async f => {
    f.mount(3);
    f.record(100, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1);
    f.spendOnFactSelection(11);
    f.tick(0);
    assert.deepEqual(f.sampled, [1]);
    f.tick(0);
    assert.deepEqual(f.sampled, [1, 2]);
  }, 10));

  it('uses extended date proof even when an unchanged entry is still pending', async () => withLane(async f => {
    f.lane.supply(1, { dated: { h: 100, c: 100 } });
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    const exact = f.barWidth();
    f.lane.supply(1, { dated: { h: 100, c: 101 } });
    f.tick(0);
    assert.ok(f.barWidth() > exact);
    await f.drain();
  }));

  it('restores the picture kept by the page when the paused hour is uncovered', async () => withLane(async f => {
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    const exact = f.barWidth();
    await f.request(100, 1, 1, true);
    f.tick(0);
    assert.ok(f.barWidth() > exact);
    const count = f.presented.flatMap(p => p.entries).length;
    f.clock(102, 0);
    await f.request(102);
    assert.equal(f.barWidth(), exact);
    assert.equal(f.presented.flatMap(p => p.entries).length, count);
  }));

  it('uses live proof to restore a playing picture when the page request has no selection', async () => {
    for (const [hour, value, refusal] of [
      [102.5, 100, false], [103, 300, false], [104, 300, false], [104, null, true], [105, 300, true],
    ] as const) await withLane(async f => {
      f.lane.supply(1, { dated: { h: 100, c: 101 } });
      f.record(100, { value: 100 });
      f.record(101, { value: 200 });
      f.clock(100.5, 1);
      await f.request(100, 1);
      const exact = f.barWidth();
      await f.request(100, 1, 1, true);
      f.tick(0);
      assert.ok(f.barWidth() > exact);
      f.lane.supply(1, { dated: { h: 103, c: refusal ? 104 : 103 } });
      f.record(103, { value: 300 });
      if (refusal) f.lane.receive('panels', datedPanel(1, 104, { rows: [], refused: 'Incomplete rank' }));
      f.clock(hour, 1);
      f.tick(0);
      const last = f.presented.flatMap(reply => reply.entries).at(-1);
      const samples = f.sampled.length;
      f.canvas.clearOps();
      await f.request(102, 1);
      if (value === null) {
        assert.equal(f.sampled.length, samples + 1, 'the renderer draws the covered refusal');
        assert.ok(!f.operations().some(op => (op.op === 'fillRect' || op.op === 'roundRect') && op.fillStyle === BLUE));
      } else {
        assert.equal(f.barWidth(), exact * value / 100, `live hour ${hour}`);
      }
      assert.equal(f.presented.flatMap(reply => reply.entries).at(-1), last, 'there is no new page picture for uncovered hour 102');
    });
  });

  it('keeps the recorded picture when a pin has no selection and the live clock does', async () => withLane(async f => {
    f.lane.supply(1, { dated: { h: 100, c: 101 } });
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100, 1);
    await f.request(100, 1);
    const width = f.barWidth();
    await f.request(100, 1, 1, true);

    f.bind(2, 1, false, false, 102);
    f.lane.supply(1, { dated: { h: 103, c: 103 } });
    f.record(103, { value: 150 });
    f.clock(103, 1);
    f.canvas.clearOps();
    const last = f.presented.flatMap(reply => reply.entries).at(-1);
    await f.request(103, 1);
    assert.equal(f.barWidth(), width);
    assert.equal(f.presented.flatMap(reply => reply.entries).at(-1), last);
  }));

  it('paints ready artwork on the next tick despite a matching unacknowledged page entry', async () => withLane(async f => {
    f.record(100, { value: 100, art: true });
    f.clock(100, 1);
    await f.request(100, 1);
    assert.ok(!f.operations().some(op => op.op === 'drawImage'));
    f.painted.length = 0;
    f.finishArtwork();
    await f.drain();
    assert.deepEqual(f.painted, []);
    f.tick(0);
    assert.equal(f.operations().filter(op => op.op === 'drawImage').length, 1);
    await f.request(100, 1);
    assert.deepEqual(f.painted, [1]);
    assert.equal(f.operations().filter(op => op.op === 'drawImage').length, 1);
    assert.equal(typeof f.presented.at(-1)?.entries[0]?.fields.meta, 'object');
    await f.request(100, 1);
    assert.deepEqual(f.painted, [1]);
  }));

  it('keeps the later preview when artwork completes before an older page request', async () => withLane(async f => {
    f.record(100, { value: 30, art: true });
    f.record(101, { value: 60, art: true });
    f.record(102, { value: 100, art: true });
    f.clock(100.5, 1);
    await f.request(100, 1);
    const width = f.barWidth();
    f.clock(101.5, 1);
    f.tick(0);
    const preview = f.barWidth();
    assert.ok(Math.abs(preview / width - 80 / 30) < .01);
    const entries = f.presented.length;
    f.finishArtwork();
    await f.drain();
    assert.equal(f.presented.length, entries);
    await f.request(100, 1);
    assert.equal(f.barWidth(), preview);
    f.tick(0);
    assert.equal(f.barWidth(), preview);
    assert.ok(f.operations().some(op => op.op === 'drawImage'));
  }));

  it('publishes exact recorded metadata without replacing a later preview on an ordinary request', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(101, { value: 60 });
    f.record(102, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1);
    const width = f.barWidth();
    f.clock(101.5, 1);
    f.tick(0);
    const preview = f.barWidth();
    assert.ok(Math.abs(preview / width - 80 / 30) < .01);
    await f.request(101, 1);
    assert.equal(f.barWidth(), preview);
    const entry = f.presented.at(-1)?.entries[0];
    assert.equal(entry?.lo, 101);
    assert.match(JSON.stringify(entry?.fields.audit), /60/);
    assert.ok(!entry?.repainted);
    assert.equal(entry?.recordedPicture, true);
    assert.notEqual(entry?.content[0], f.presented[0]?.entries[0]?.content[0]);
  }));

  it('several expensive artwork wakes do no work between exact playing page requests', async () => withLane(async f => {
    f.mount(3, true);
    f.record(100, { value: 100, art: true });
    f.record(101, { value: 200, art: true });
    f.clock(100.5, 1);
    await f.request(100, 1, 1, false, true);
    f.selectionCost(11);
    f.painted.length = 0;
    f.finishArtwork();
    await f.drain();
    assert.deepEqual(f.painted, []);
    assert.equal(f.selections(), 0);
  }, 10));

  it('selects the first static picture on the next same-hour page publish after dated supply', async () => withLane(async f => {
    f.lane.mount(1, [], 'bars', {});
    f.bind();
    f.clock(100, 1);
    const page = new Page<TestBitmap>({ lanes: 1, seek: 1, post: (_lane, request) => {
      if (request.type === 'frame') f.lane.frame(request);
    } });
    page.mount(1, { route: 1, lane: 0, surfaces: [] });
    page.publish(100, { playing: true, speed: 1 });
    await f.drain();
    assert.deepEqual(f.painted, []);
    f.lane.supply(1, { dated: { h: 100, c: 100 } });
    await f.drain();
    assert.deepEqual(f.painted, []);
    page.publish(100);
    await f.drain();
    assert.deepEqual(f.painted, [1]);
    assert.equal(f.presented.at(-1)?.entries[0]?.lo, 100);
  }));

  it('includes the affected route reset with the first entry after artwork becomes ready', async () => withLane(async f => {
    f.record(100, { value: 100, art: true });
    f.clock(100, 1);
    await f.request(100, 1);
    const before = f.presented.length;
    f.lane.receive('follow', message(100, [], true, 9, 1), 1);
    f.finishArtwork();
    await f.drain();
    await f.request(100, 1);
    const first = f.presented.slice(before).find(p => p.entries.some(entry => entry.gen.reset === 1));
    assert.ok(first);
    assert.ok(first.resets?.some(([route, reset]) => route === 1 && reset === 1));
  }));

  it('does not serve a target bar or its dirty sibling between page requests', async () => withLane(async f => {
    f.mount(2, true);
    f.bind(1, 1, false, true);
    f.record(100, { value: 100, target: true });
    f.clock(100, 1);
    await f.request(100, 1);
    const served = f.served.length;
    f.painted.length = 0;
    f.lane.touch(2);
    f.lane.touch(1);
    await f.drain();
    assert.equal(f.served.length, served);
    assert.deepEqual(f.painted, []);
  }));

  it('keeps eligible artwork and a dirty sibling pending for the next page request', async () => withLane(async f => {
    f.mount(2, true);
    f.record(100, { value: 100 });
    f.clock(100, 1);
    await f.request(100, 1);
    await f.request(100, 1, 1, true);
    f.painted.length = 0;
    f.lane.touch(2);
    f.lane.touch(1);
    await f.drain();
    assert.deepEqual(f.painted, []);
    await f.request(100, 1);
    assert.deepEqual(f.painted, [2, 1]);
  }));

  it('gives a sibling its ordinary paint before spending the pause budget on pending bar restorations', async () => withLane(async f => {
    f.mount(4, true);
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    f.tick(0);
    assert.deepEqual(f.sampled, [1, 2, 3]);
    f.painted.length = 0;
    f.selectionCost(6);
    f.clock(101, 0);
    await f.request(101);
    assert.equal(f.painted[0], 4);
    assert.ok(f.selections() <= 2, 'a pause slice cannot select every previewed bar before yielding');
    for (let i = 0; i < 4; i++) {
      f.tick(16);
      await f.drain();
    }
    assert.deepEqual(f.painted, [4, 1, 2, 3]);
  }, 10));

  it('gives a ready pause its turn even when uncovered bars use the earlier budget slices', async () => withLane(async f => {
    f.mount(3);
    for (const id of [1, 2]) f.lane.supply(id, { dated: { h: 102, c: 102 } });
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100.5, 1);
    await f.request(100, 1);
    f.tick(0);
    assert.deepEqual(f.sampled, [3]);
    f.painted.length = 0;
    f.spendOnFactSelection(11);
    f.clock(101, 0);
    await f.request(101);
    for (let i = 0; i < 3; i++) {
      f.tick(16);
      await f.drain();
    }
    assert.deepEqual(f.painted, [3]);
    assert.ok(f.operations().some(op => op.op === 'fillText' && op.args[0] === '200'));
    const served = f.served.length;
    f.tick(16);
    await f.drain();
    assert.equal(f.served.length, served, 'uncovered bars retry when data or another request arrives');
  }, 10));

  it('gives a sibling its ordinary paint before selecting bars due on the first Play request', async () => withLane(async f => {
    f.mount(4, true);
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    await f.request(100);
    await f.request(100, 0, 1, true);
    f.clock(101.5, 1);
    f.lane.touch(4);
    f.painted.length = 0;
    f.selectionCost(6);
    await f.request(101, 1);
    assert.equal(f.painted[0], 4);
    assert.ok(f.selections() <= 2);
  }, 10));

  it('restores a deferred playback renderer even when a sibling fills each lane slice', async () => withLane(async f => {
    f.mount(2, true);
    f.record(100, { value: 100 });
    f.record(101, { value: 200 });
    f.clock(100, 1);
    await f.request(100, 1);
    const exact = f.barWidth();
    await f.request(100, 1, 1, true);
    f.lane.supply(1, { statics: {} });
    f.painted.length = 0;
    f.siblingCost(11);
    for (let i = 0; i < 4; i++) {
      f.lane.touch(2);
      await f.request(100, 1, 1, true);
    }
    assert.equal(f.painted[0], 2);
    assert.equal(f.painted.filter(id => id === 1).length, 1);
    f.clock(100.5, 1);
    f.tick(0);
    assert.ok(Math.abs(f.barWidth() / exact - 1.5) < .01);
  }, 10));

  it('draws without posting a playback message when performance recording is off', async () => withLane(async f => {
    f.record(100, { value: 30 });
    f.record(101, { value: 60 });
    f.clock(100, 1);
    await f.request(100, 1);
    const start = f.barWidth();
    const served = f.served.length;
    f.tick(500);
    assert.ok(f.barWidth() > start);
    assert.equal(f.served.length, served);
  }));

  it('interpolates a recorded number zero to a recorded whole-number bigint', async () => withLane(async f => {
    f.record(100, { value: 0, whole: true });
    f.record(101, { value: 200, whole: true });
    f.clock(100.5, 1);
    await f.request(100, 1);
    f.tick(0);
    const between = f.barWidth();
    f.clock(101, 0);
    await f.request(101);
    assert.equal(f.barWidth(), between * 2);
  }));

  it('uses the same interpolated scale for the width and the axis', async () => withLane(async f => {
    f.record(100, { value: 60, scale: 200 });
    f.record(101, { value: 100, scale: 400 });
    const sample = () => {
      const tick = f.operations().find(op => op.op === 'fillText' && op.args[0] === '100');
      assert.ok(tick);
      return { width: f.barWidth(), oneHundred: Number(tick.args[1]) - Number(f.bar().args[0]) };
    };
    await f.request(100);
    const first = sample();
    f.canvas.clearOps();
    await f.request(101);
    const last = sample();
    f.canvas.clearOps();
    f.clock(100.5, 1);
    f.tick(0);
    const middle = sample();
    assert.ok(Math.abs(middle.width - (first.width + last.width) / 2) < .02);
    assert.ok(Math.abs(middle.oneHundred - (first.oneHundred + last.oneHundred) / 2) < 1);
  }));
});

function heatMatrixMidpoint(first: HeatMatrixModel, last: HeatMatrixModel, scrollLeft = 0, scrollTop = 0) {
  const layoutOf = (model: HeatMatrixModel) => layoutHeatMatrix({
    width: 260, height: 150, scrollLeft: 0, scrollTop: 0, rows: model.rows, columns: model.columns,
    legend: model.legend, shape: model.shape, margin: model.margin !== undefined,
  });
  const frame = { model: first, layout: layoutOf(first), theme: TEST_THEME, binding: { scrollLeft, scrollTop } } as never;
  return heatMatrixLane.playback!.frame(frame, last, 0.5, () => layoutOf(last), true) as
    (ReturnType<NonNullable<typeof heatMatrixLane.playback>['frame']> & { readonly playbackPaint: ReadonlyMap<number, MatrixValuePaint> }) | false | null;
}

const matrixTags = ['ENG', 'GER'];
const matrixCountry = (tag: string, index: number) => ({ tag, id: index + 1, factionId: null, factionName: null, factionNameMissing: null });
const matrixCountries = matrixTags.map(matrixCountry);
const casualtyCountries = [...matrixCountries, matrixCountry('FRA', 2)].map((country, index) => ({ ...country, slot: index + 1, countryId: index + 1,
  key: JSON.stringify([index + 1, index + 1]), shownHour: null, dealt: '20', taken: '20', missing: null }));
const agent = (id: number) => ({ id: String(id), name: `Agent ${id}`, nameMissing: null });

function matrixIdentity({ replacement = false, unresolved = false, colourArrives = false } = {}) {
  const index = new IdentityIndex({ sourceId: 'fixture', revision: '1', branchId: '1', content: 1 }, [100, 101]);
  const countries = [...matrixCountries, matrixCountry('FRA', 2)];
  index.setFacts({
    branchId: '1', known: [[100, 101]], names: countries.map(country => country.tag),
    reasons: [], flags: [{ keys: ['flag', null, null], reasons: [null, null, null] }], warnings: [],
    countries: countries.map(({ tag }, at) => ({
      tag, runs: colourArrives && at === 0 ? [[100, at, -1, -1, 0], [101, at, 0x334455, -1, 0]] : [[100, at, 0x334455, -1, 0]],
    })),
  }, true);
  index.setIdentities({
    branchId: '1', known: [{ firstHour: 100, lastHour: 101 }], unknown: [], warnings: [],
    countries: countries.map(({ tag, id }) => ({
      tag, unresolved: [],
      identities: id === 2 && unresolved ? [] : id === 2 && replacement
        ? [{ slot: id, countryId: id, firstHour: 100, lastHour: 100 }, { slot: id, countryId: 20, firstHour: 101, lastHour: 101 }]
        : [{ slot: id, countryId: id, firstHour: 100, lastHour: 101 }],
    })),
  });
  return createSnapshotIdentityProvider(index);
}

function casualtyMatrixPanel(value: number, partial?: 'counter' | 'total') {
  const reason = 'Some casualties were not recorded';
  return {
    countries: casualtyCountries.map((country, row) => row === 0 && partial === 'total' ? { ...country, dealt: null, missing: reason } : country),
    order: casualtyCountries.map(country => country.key),
    rows: casualtyCountries.map(({ key }, row) => ({ key, cells: [
      { key: casualtyCountries[(row + 1) % 3]!.key, dealt: String(row === 2 ? 10 : value), missing: null, incomplete: null },
      ...(row === 0 && partial === 'counter' ? [{ key: casualtyCountries[2]!.key, dealt: '0', missing: null, incomplete: reason }] : []),
    ] })),
    most: '10', largestDealt: '20', subject: null, opponents: [], largestSide: '0', missing: null, warnings: [],
  };
}

function matrixTrade(value: number) {
  const link = (from: number | null, to: number | null, total: number) => ({ from, to, total: String(total), others: null, amounts: [], missing: null });
  const side = (links: ReturnType<typeof link>[]) => ({ links, total: '20', missing: null, unranked: null });
  return {
    endpoints: matrixCountries.map(({ tag, id }) => ({ key: String(id), slot: id, tag, collective: false, unknown: null })),
    links: [link(0, 1, value), link(1, 0, 10)], senders: side([link(0, null, value), link(1, null, 10)]),
    receivers: side([link(null, 0, 10), link(null, 1, value)]), table: [], subject: null, decimals: 0, parts: [],
    incoming: side([]), outgoing: side([]), largest: '20', largestLink: '10', missing: null, warnings: [],
  };
}

function matrixOperatives(value: number, readHour: number, missingCapacity = false) {
  const cell = (row: number, column: number, count: number) => ({
    row, column, home: false, operatives: Array.from({ length: count }, (_, id) => agent(id + row * 20)),
  });
  return {
    countries: missingCapacity ? [...matrixCountries, matrixCountry('FRA', 2)] : matrixCountries,
    columns: missingCapacity ? [0, 1, 2] : [0, 1], rows: matrixCountries.map((_, country) => ({
      country,
      capacity: country === 0 && missingCapacity ? { kind: 'missing', reason: 'Capacity not recorded' } : { kind: 'known', active: 8, maximum: 10 },
      missing: null, unknownTarget: [],
    })),
    cells: [cell(0, 1, value), cell(1, 0, missingCapacity ? value : 10), ...(missingCapacity ? [cell(1, 2, 10)] : [])],
    most: 10, largestMaximum: 10, pairs: [], readHour, missing: null, warnings: [],
  };
}

function matrixCiphers(missingThreshold = false, brokenWithoutThreshold = false) {
  const pair = {
    owner: matrixCountries[0]!, target: matrixCountries[1]!, thresholdRaw: '1000000', thresholdUnknown: null,
    bonusActive: 0, decrypting: 1, broken: false, status: 'decrypting', started: { hour: 90, upperBound: false }, brokenAt: null,
    weekChangeTenths: 24, weekChangeUnknown: null,
  };
  const pairs = missingThreshold ? [
    pair,
    {
      ...pair, target: matrixCountry('FRA', 2), thresholdRaw: null, thresholdUnknown: 'Threshold not recorded',
      ...(brokenWithoutThreshold ? { bonusActive: 1, decrypting: 0, broken: true, status: 'broken' } : {}),
    },
    { ...pair, owner: matrixCountries[1]!, target: matrixCountry('FRA', 2) },
  ] : [pair];
  return {
    pairs, counts: { broken: 0, decrypting: pairs.length, paused: 0, breakUnknown: 0 },
    missing: null, attemptsUnknown: null, warnings: [],
  };
}

const matrixSamples: Readonly<Record<string, {
  readonly source?: string;
  readonly options: unknown;
  panel(value: number, hour: number): unknown;
  live?(value: number): ReadonlyMap<string, number>;
}>> = {
  'casualties-between/matrix': {
    options: {},
    panel: value => casualtyMatrixPanel(value),
  },
  'decryption/matrix': {
    options: { filter: { passing: null, unrecorded: [], bounds: [] }, filterAll: true, side: 'decryptor' },
    panel: () => matrixCiphers(),
    live: value => new Map([[liveKey('1:2', 'amount'), value * 100000]]),
  },
  'diplomatic-relations/default': {
    source: 'relations', options: { order: 'name', surface: TEST_THEME.surface },
    panel: value => ({
      owners: matrixCountries.map(({ tag, id }) => ({ tag, countryId: id, known: true, reason: null })),
      pairs: [{ row: 1, column: 0, cell: { kind: 'value', opinion: -40 } },
        ...(value > 2 ? [{ row: 0, column: 1, cell: { kind: 'value', opinion: -10 } }] : [])],
      domain: [-40, 0], chosenMissing: null, warnings: [],
    }),
  },
  'intel-network-coverage/default': {
    source: 'coverage', options: { measure: 'covered', surface: TEST_THEME.surface },
    panel: (value, readHour) => ({
      displayed: matrixCountries, pairs: [{ row: 0, column: 1, value }, { row: 1, column: 0, value: 10 }],
      maxValue: 10, scale: 1, chosenMissing: null, unlisted: null, readHour, missing: null, warnings: [],
    }),
  },
  'trade-flows/matrix': { options: {}, panel: matrixTrade },
  'who-spies-on-whom/matrix': {
    options: {},
    panel: matrixOperatives,
  },
};

async function matrixProjector(name: string, identity = matrixIdentity()) {
  const sample = matrixSamples[name]!;
  const entry = HEAT_MATRIX_VIEWS.find(entry => `${entry.kind}/${normalizeView(entry.view)}` === name)!;
  const { projection } = await entry.loadSpec();
  const source = sample.source ?? 'main';
  const flag = readyArt('fixture-flag', { frame: defaultArtFrame(16, 16) });
  return {
    playback: projection.playback?.(sample.options),
    project(hour: number, value: number, panel = sample.panel(value, hour), live = sample.live?.(value)): HeatMatrixModel {
      return projection.project(createBoundedReadView({
        hour, panels: new Map([[source, panel]]), identity, art: { resolve: () => flag },
        ...(live ? { live: new Map([[source, valuesOf(live, 'Not recorded')]]) } : {}),
      }), sample.options);
    },
  };
}

describe('Heat matrix playback', () => {
  for (const entry of HEAT_MATRIX_VIEWS) {
    const name = `${entry.kind}/${normalizeView(entry.view)}`;
    it(`produces an interpolated frame for ${name}`, async () => {
      assert.ok(matrixSamples[name], `Add recorded samples for ${name}`);
      const { project, playback } = await matrixProjector(name);
      assert.equal(playback, true);
      const first = project(100, 2);
      const moving = heatMatrixMidpoint(first, project(101, 6));
      assert.ok(moving, `${name} has compatible changing paint`);
      assert.equal(moving.model, first);
      assert.ok(moving.playbackPaint.size);
      if (entry.kind === 'decryption') assert.equal(moving.playbackPaint.values().next().value?.fraction, .4);
    });
  }

  it('holds an operative row with missing capacity while a complete row moves', async () => {
    const { project } = await matrixProjector('who-spies-on-whom/matrix');
    const first = project(100, 2, matrixOperatives(2, 100, true));
    const last = project(101, 6, matrixOperatives(6, 101, true));
    const moving = heatMatrixMidpoint(first, last);
    assert.ok(moving);
    assert.deepEqual([...moving.playbackPaint.keys()], [3]);
    assert.deepEqual(first.rows.map(row => row.partial), [true, undefined]);
  });

  it('holds a cipher owner row with a missing threshold while a complete row moves', async () => {
    const { project } = await matrixProjector('decryption/matrix');
    const sample = (hour: number, value: number) => project(hour, value, matrixCiphers(true),
      new Map(['1:2', '2:3'].map(pair => [liveKey(pair, 'amount'), value * 100000])));
    const first = sample(100, 2);
    const moving = heatMatrixMidpoint(first, sample(101, 6));
    assert.ok(moving);
    assert.deepEqual([...moving.playbackPaint.keys()], [3]);
    assert.deepEqual(first.rows.map(row => row.partial), [true, undefined]);
  });

  it('holds a cipher owner row whose broken cipher has no recorded threshold while a complete row moves', async () => {
    const { project } = await matrixProjector('decryption/matrix');
    const sample = (hour: number, value: number) => project(hour, value, matrixCiphers(true, true),
      new Map(['1:2', '2:3'].map(pair => [liveKey(pair, 'amount'), value * 100000])));
    const first = sample(100, 2);
    const moving = heatMatrixMidpoint(first, sample(101, 6));
    assert.ok(moving);
    assert.deepEqual([...moving.playbackPaint.keys()], [3]);
    assert.deepEqual(first.rows.map(row => row.partial), [true, undefined]);
    const broken = first.cells.present.get(1);
    assert.ok(broken?.kind === 'value' && broken.mark === 'square', 'the recorded broken square is kept');
  });

  for (const name of ['who-spies-on-whom/matrix', 'trade-flows/matrix']) {
    it(`holds ${name} when a dated holder changes under the same label and flag`, async () => {
      const { project } = await matrixProjector(name, matrixIdentity({ replacement: true }));
      const first = project(100, 2);
      const last = project(101, 6);
      const before = first.columns[1]!;
      const after = last.columns[1]!;
      assert.deepEqual([before.id, before.label, before.flag], [after.id, after.label, after.flag]);
      assert.equal(before.flag?.status, 'ready');
      assert.equal(heatMatrixMidpoint(first, last), null);
    });

    it(`holds ${name} when neither endpoint has a recorded holder`, async () => {
      const { project } = await matrixProjector(name, matrixIdentity({ unresolved: true }));
      assert.equal(heatMatrixMidpoint(project(100, 2), project(101, 6)), null);
    });
  }

  it('paints a fallback ring and holds the cipher row across a change in colour availability', async () => {
    const { project } = await matrixProjector('decryption/matrix', matrixIdentity({ colourArrives: true }));
    const first = project(100, 2);
    const last = project(101, 6);
    assert.equal(heatMatrixMidpoint(first, last), null);
    const ring = first.cells.present.get(0);
    assert.ok(ring?.kind === 'value');
    assert.equal(ring.color, undefined);
    assert.equal(matrixValuePaint(TEST_THEME, first.ramp, ring).color, TEST_THEME.accent);
  });

  it('holds casualty rows with either an incomplete zero or a missing total while complete rows move', () => {
    for (const partial of ['counter', 'total'] as const) {
      const project = (hour: number, value: number) => projectCasualtyMatrix(createBoundedReadView({
        hour, panels: new Map([['main', casualtyMatrixPanel(value, partial)]]),
      }));
      const moving = heatMatrixMidpoint(project(100, 2), project(101, 6));
      assert.ok(moving, partial);
      assert.deepEqual([...moving.playbackPaint.keys()], [5], partial);
    }
  });

  it('blends a scrolled cell, holds a mismatched row, and cuts at a changed scale despite identical legend text', () => {
    const axis = Array.from({ length: 40 }, (_, index) => ({ id: String(index), label: String(index) }));
    const changing = 24 * axis.length + 23;
    const cut = 25 * axis.length + 23;
    const lost = 25 * axis.length + 39;
    const make = (hour: number, color: string, missing = false): HeatMatrixModel => ({
      hour, rows: axis, columns: axis, scale: ['100000'],
      cells: {
        present: new Map<number, MatrixCell>([
          [changing, { kind: 'value', color, text: String(hour) }],
          [cut, { kind: 'value', color }],
          [lost, missing ? { kind: 'missing', reason: 'Not recorded' } : { kind: 'value', color }],
        ]),
        absent: { kind: 'empty' },
      },
    });
    const first = make(100, '#000000');
    const last = make(101, '#ffffff', true);
    const moving = heatMatrixMidpoint(first, last, 23 * 26, 24 * 26);
    assert.ok(moving);
    assert.equal(moving.model, first, 'cell readouts and inspection still use the recorded model');
    assert.deepEqual([...moving.playbackPaint], [[changing, { color: 'rgba(128, 128, 128, 1)', fraction: undefined }]]);
    assert.equal(heatMatrixMidpoint(first, { ...last, scale: ['100001'] }, 23 * 26, 24 * 26), null);
    assert.equal(heatMatrixMidpoint(first, { ...last, columns: [...axis].reverse() }, 23 * 26, 24 * 26), null);
    const otherHolder = axis.map((column, index) => index === 23 ? { ...column, holder: 700 } : column);
    assert.equal(heatMatrixMidpoint(first, { ...last, columns: otherHolder }, 23 * 26, 24 * 26), null);
  });
});

const TIMELINE_FIRST = engineHour({ year: 1936, month: 1, day: 1, hour: 1 })!;
const TIMELINE_HOUR = TIMELINE_FIRST + 36;

function timelineFixture(kind: string, hour: number, incomplete = false): ReadonlyMap<string, unknown> {
  const firstHour = TIMELINE_FIRST;
  const extent = { firstHour, lastHour: hour };
  const member = (tag: string) => ({ tag, ...extent });
  const groups: CountryGroupReply = {
    branchId: '1', humans: [], factions: [], wars: [], warStarts: [], capitulations: [], identityChanges: [], warnings: [],
    countryIdentities: ['GER', 'ITA'].map((tag, slot) => ({ tag, identities: [{ slot, countryId: slot + 1, ...extent }] })),
    unobserved: { humans: [], factions: [], wars: [], unattributed: [] },
  };
  const atGroups = { hour, nextChange: null, groups };
  const panel = (data: unknown) => new Map<string, unknown>([['main', data]]);
  switch (kind) {
    case 'wars':
      return panel({
        branchId: '1', hour, nextChange: null, available: true, viewpoints: [], capitulationsUnobserved: [], unobserved: [], warnings: [],
        wars: [{
          ...extent, id: '1', startedBy: false, endedBy: false, capitulations: [],
          observations: [{ ...extent, viewpointTag: 'GER', viewpointSide: [], opposingSide: [], attackersAreViewpoint: true,
            representative: ['GER', 'ITA'], name: { text: 'Fixture war', known: true, reason: null, key: null } }],
          participants: [{ ...member('GER'), side: 'attacker', joinedBy: false, leftBy: false }, { ...member('ITA'), side: 'defender', joinedBy: false, leftBy: false }],
        }],
      } satisfies WarTimelineReply);
    case 'civil-wars':
      return panel({
        branchId: '1', hour, nextChange: null, known: [extent], warnings: [],
        wars: [{ id: '1', ...extent, atWar: [extent], outcome: null,
          sides: ['GER', 'ITA'].map((tag, slot) => ({ ...extent, slot, tags: [{ hour: firstHour, tag }], parent: slot ? 0 : null, existedBefore: true, exit: null })) }],
      });
    case 'diplomatic-pacts':
      return panel({
        hour, nextChange: null, warnings: [], unobserved: [], kinds: [{ kind: 'guarantee', name: 'Guarantee' }],
        pacts: [{ kind: 'guarantee', first: 'GER', second: 'ITA', startHour: firstHour, endHour: null,
          firstSeen: firstHour, lastSeen: hour, held: true, endedBy: false, goneBy: null }],
      });
    case 'idea-timeline':
    case 'spirit-history': {
      const token = 'fixture-idea';
      return panel({
        branchId: '1', tag: 'GER', asked: 'GER', hour, nextChange: null, unrecorded: null, held: [0],
        holdings: [{ ...extent, token, start: 'heldBefore', end: { kind: 'held' }, look: 0, slot: null, character: null }],
        looks: [{ info: { token, category: 'fixture', slot: 'fixture-slot', law: true, designer: false, effects: [], targeted: [],
          equipment: [], research: [], traits: [], tooltips: [], effectsKnown: true, unknown: null, nameMissing: null },
          artwork: { token, name: 'Fixture holding', description: null, baseDurationDays: null, icon: null } }],
        categories: [{ token: 'fixture', name: 'Fixture category', kind: kind === 'spirit-history' ? 'national_spirit' : null,
          hidden: false, politicsTab: true, slots: [{ token: 'fixture-slot', name: 'Fixture slot', character: false, seats: 1, laws: [token] }] }],
        unobserved: [], modifiers: [], texts: [], warnings: [],
      } satisfies IdeaHistoryReply);
    }
    case 'general-career': {
      const role: LeaderRole = { owner: 'GER', kind: 1, category: 0, rank: 'General', attributeNames: [null, null, null, null], maximumSkill: 9 };
      const career = {
        reference: '1', hour, nextChange: null, name: 'Fixture leader', portraitHour: null,
        runs: [{ ...extent, role, skill: 1, components: [1, 1, 1, 1] }],
        traitGains: [], traits: [], commands: [{ ...extent, formation: '1', kind: 'army', name: 'Fixture army' }],
        battles: [], observed: [[firstHour, hour]], battlesPartialFrom: null, resultsMissing: '', missing: null, warnings: [],
      } satisfies LeaderCareerReply;
      return panel({ reference: '1', career, name: career.name, role, skill: 1, portrait: { image: null, missing: 'No portrait' },
        fought: 0, won: 0, lost: 0, battlesPartialFrom: null, missing: null, warnings: [] });
    }
    case 'factions':
      groups.factions.push({ ...extent, id: '1', name: 'Fixture faction', recordedName: 'Fixture faction', nameReason: null,
        names: [{ ...extent, name: 'Fixture faction', reason: null, token: null }], members: [member('GER'), member('ITA')],
        leaders: [member('GER')], incomplete: incomplete ? [{ firstHour: hour - 1, lastHour: hour }] : [] });
      return panel(atGroups);
    case 'subjects':
      return new Map<string, unknown>([['groups', atGroups], ['main', { hour, nextChange: null, subjects: {
        branchId: '1', warnings: [], unobserved: [], levels: [{ token: 'fixture-level', name: 'Fixture level', ordered: true }],
        runs: [{ ...extent, overlord: 'GER', subject: 'ITA', startHour: firstHour, steps: [{ ...extent, level: 'fixture-level' }] }],
      } }]]);
    case 'research':
      return panel({
        hour, nextChange: null, unrecorded: null, partial: null, completed: 0, coverage: [extent], artwork: [], folders: [],
        technologyFolders: [], definitions: [], unnamed: 'Fixture technology', warnings: [],
        slots: [{ index: 0, availability: [extent], items: [{ token: 'fixture', databaseIndex: 1, firstObservedHour: firstHour,
          outcome: 'active', pieces: [extent], start: { kind: 'heldBefore', hour: firstHour }, end: null, origin: null, tookDays: null }] }],
      } satisfies ResearchHistoryReply);
    case 'special-projects':
      return new Map([['projects:GER', {
        branchId: '1', tag: 'GER', unavailable: null, warnings: [],
        shown: { through: null, running: [], unknown: [], completed: [], undated: 0 },
        identities: [{ ...extent, slot: 1, countryId: 1 }], available: [extent], partial: [], unresolved: [], iterationTexts: { 0: 'No iterations' },
        people: [{ assigned: false, id: null, name: null, portrait: null, missing: null }], reads: [],
        presentations: [{ name: 'Fixture project', specialization: 'fixture', specializationName: 'Fixture', icon: null,
          iconMissing: 'No icon', scientist: 0, lastScientist: null }],
        projects: [{ id: '1', owner: 1, local: 1, firstRead: firstHour, firstState: 'running', entries: [], attempts: [],
          statuses: [{ ...extent, readHour: firstHour, presentation: 0, progress: 5, state: 'running', iterations: 0,
            scientistRead: null, lastScientistRead: null }] }],
      } satisfies SpecialProjectsReply]]);
    default: throw new Error(`No motion fixture for ${kind}`);
  }
}

describe('bounded line playback', () => {
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  const layout = (model: TimeChartModel) => layoutTimeChart(model, 720, 270, TEST_THEME.font, label => label.length * 6);
  const runs = [{ firstHour: 90, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 80 }];

  it('declares playback for all registered time-chart forms with cold geometry', async () => {
    const entries = await Promise.all(TIME_CHART_VIEWS.map(entry => entry.loadSpec()));
    assert.deepEqual(entries.filter(entry => !entry.projection.playback).map(entry => `${entry.kind}/${normalizeView(entry.view)}`), []);
    assert.equal(entries.length, 34);
    for (const detail of [fuelHistoryChartProjection, fuelSeriesChartProjection, stabilityPartsChartProjection]) assert.ok(detail.playback);
    for (const kind of ['command-power', 'political-power', 'fuel']) {
      const projection = entries.find(entry => entry.kind === kind)!.projection;
      assert.equal(projection.playback!({ tags: ['GER'], settings: { area: true }, area: true }), true);
      assert.equal(projection.playback!({ tags: ['GER'], settings: { area: false }, area: false }), true);
    }
    const breakdown = entries.find(entry => entry.kind === 'army-size' && entry.view === 'breakdown')!.projection;
    for (const measure of ['battalions', 'divisions', 'strength']) assert.equal(breakdown.playback?.({ measure }), measure === 'battalions');
  });

  for (const form of chartMotionForms) {
    it(`${form} paints the halfway geometry and keeps recorded inspection until its hour`, () => {
      const first = shapeMotionChart(form, 100);
      const next = shapeMotionChart(form, 101);
      const base = layout(first);
      const frame = playbackLineFrame(first, next, base, .5);
      assert.ok(frame);
      const held = playbackLineFrame(first, shapeMotionChart(form, 101, false), base, .5);
      assert.equal(held, null);
      assert.equal(playbackLineFrame(first, next, base, 0), null);
      assert.equal(playbackLineFrame(first, next, base, 1), null);
      const canvas = makeRecordingCanvas();
      const ctx = canvas.canvas.getContext('2d')!;
      drawTimeChart(ctx, first, frame.layout, TEST_THEME, null, 1, null, undefined, { playback: frame });
      const ops = canvas.directOps();
      let key = 'plot:100';
      if (form === 'area' || form === 'inline') {
        const x = frame.layout.toX(100.5);
        const y = base.toY(form === 'area' ? 55 : 30);
        assert.ok(ops.some(op => op.op === 'lineTo' && op.args[0] === x && Math.abs(Number(op.args[1]) - y) < 1e-9));
      } else if (form === 'stack' || form === 'step-stack') {
        const x = frame.layout.toX(100.5);
        const edge = form === 'stack' ? 55 : 30;
        for (const [color, values] of [['#14b878', [edge]], ['#cc5533', [edge, form === 'stack' ? 75 : 60]]] as const) {
          const fill = ops.findIndex(op => op.op === 'fill' && op.fillStyle === color);
          assert.ok(fill >= 0);
          let start = fill - 1;
          while (start >= 0 && ops[start]!.op !== 'beginPath') start--;
          assert.ok(start >= 0);
          const band = ops.slice(start, fill);
          for (const value of values) {
            assert.ok(band.some(op => op.op === 'lineTo' && op.args[0] === x && Math.abs(Number(op.args[1]) - base.toY(value)) < 1e-9));
          }
        }
      } else {
        const fills = ops.filter(op => op.op === 'fillRect' && op.fillStyle === '#14b878');
        assert.equal(fills.length, 2);
        if (form === 'columns') {
          assert.ok(Math.abs(Number(fills[0]!.args[3]) - base.plotHeight * .4) < 1e-9);
          assert.ok(Math.abs(Number(fills[1]!.args[3]) - base.plotHeight * .55) < 1e-9);
          key = 'month:1@24';
        } else {
          const reach = base.rows!.rows.rows[0]!.height * .38;
          assert.ok(Math.abs(Number(fills[1]!.args[3]) - reach * .75) < 1e-9);
          assert.ok(ops.some(op => op.op === 'fillText' && op.args[0] === '30'));
          key = 'cell:0:1@24';
        }
      }
      const recorded = deriveTimeChartTooltip(first, base, key);
      assert.ok(recorded);
      assert.deepEqual(deriveTimeChartTooltip(first, frame.layout, key), recorded);
      assert.match(JSON.stringify(recorded), /30/);
      assert.equal(frame.layout.endLabels, base.endLabels);
    });
  }

  it('moves a proven capacity line while an unproven fill outside the window holds', () => {
    const chart = (hour: number, fill: readonly Run[] | null, window = 20): TimeChartModel => {
      const capacity: TimeChartSeriesModel = { ...motionLine([{ firstHour: 60, lastHour: hour, value: 90 }], 1, true, 'capacity'),
        role: 'ceiling', headHolder: 'recorded-holder' };
      const fuel: TimeChartSeriesModel = { ...(fill ? motionLine(fill, fill.length, false, 'fuel') : { id: 'fuel', key: 'fuel', name: 'fuel',
        color: '#14b878', role: 'primary', step: false }), area: true, headProof: undefined, headHolder: 'recorded-holder' };
      return { ...motionChart(hour, [fuel, capacity], window), playbackHolder: 'recorded-holder' };
    };
    for (const [hour, window, fill] of [[100, 20, [{ firstHour: 10, lastHour: 30, value: 50 }]], [100, 20, null],
      [1000, 300, [{ firstHour: 600, lastHour: 699, value: 50 }]]] as const) {
      const first = chart(hour, fill, window);
      const frame = playbackLineFrame(first, chart(hour + 1, fill, window), layout(first), .5);
      assert.ok(frame && frame.visibleSeries.includes(1));
      assert.equal(frame.lines[0]?.tipY ?? null, null);
      assert.equal(frame.lines[1]?.tipY, layout(first).toY(90));
    }
    const capped = (hour: number, fill: readonly Run[] | null) => chart(hour, fill, 1200);
    const cap = [{ firstHour: 50, lastHour: 99, value: 50 }];
    assert.ok(playbackLineFrame(capped(1300, null), capped(1301, null), layout(capped(1300, null)), .5, null, 3));
    assert.equal(playbackLineFrame(capped(1300, cap), capped(1301, cap), layout(capped(1300, cap)), .5, null, 3), null);
    const shown = chart(100, [{ firstHour: 85, lastHour: 100, value: 50 }]);
    assert.equal(playbackLineFrame(shown, chart(101, [{ firstHour: 85, lastHour: 101, value: 50 }]), layout(shown), .5), null);
  });

  it('holds a joined stack with an absent or unmatched active-band witness', () => {
    const first = shapeMotionChart('stack', 100);
    const second = shapeMotionChart('stack', 101);
    for (const indices of [undefined, [0], [0, 0]]) {
      const withWitnesses = (model: TimeChartModel): TimeChartModel => {
        const stack = model.stack!;
        const head = stack.playbackHead!;
        return { ...model, stack: { ...stack, playbackHead: { ...head, lines: indices?.map(i => head.lines![i]!) } } };
      };
      const next = withWitnesses(second);
      assert.equal(playbackLineFrame(first, next, layout(first), .5), null);
      const current = withWitnesses(first);
      assert.equal(playbackLineFrame(current, next, layout(current), .5), null);
    }
  });

  it('holds inline tails when unordered completeness spans cover the recorded head', () => {
    const spans = [{ firstHour: 99, lastHour: 100, reason: 'Current' }, { firstHour: 50, lastHour: 51, reason: 'Earlier' }];
    for (const field of ['missingSpans', 'partialSpans'] as const) {
      const chart = (hour: number) => {
        const model = shapeMotionChart('inline', hour);
        return { ...model, series: [{ ...model.series[0]!, [field]: spans }] };
      };
      const current = chart(100);
      assert.equal(playbackLineFrame(current, chart(101), layout(current), .5), null, field);
    }
  });

  it('keeps the recorded step-stack band end for unordered historical gaps', () => {
    const chart = (hour: number) => {
      const model = shapeMotionChart('step-stack', hour);
      const stack = model.stack!;
      return {
        ...model,
        gaps: [{ firstHour: 50, lastHour: 54, reason: 'First in the projection' },
          { firstHour: 20, lastHour: 29, reason: 'Earlier in time' }],
        stack: {
          ...stack,
          hours: [10, 70, ...stack.hours],
          bands: stack.bands.map(band => ({ ...band, values: [10, 15, ...band.values] })),
          total: { ...stack.total, values: [20, 30, ...stack.total!.values] },
        },
      };
    };
    const current = chart(100);
    const base = layout(current);
    const moving = playbackLineFrame(current, chart(101), base, .5);
    assert.ok(moving);
    const edge = (shown: typeof base, playback?: typeof moving) => {
      const canvas = makeRecordingCanvas();
      drawTimeChart(canvas.canvas.getContext('2d')!, current, shown, TEST_THEME, null, 1, null, undefined, { playback });
      const ops = canvas.directOps();
      const fill = ops.findIndex(op => op.op === 'fill' && op.fillStyle === '#14b878');
      assert.ok(fill >= 0);
      let start = fill - 1;
      while (start >= 0 && ops[start]!.op !== 'beginPath') start--;
      assert.ok(start >= 0);
      return Math.max(...ops.slice(start, fill).filter(op => op.op === 'moveTo' || op.op === 'lineTo').map(op => Number(op.args[0])));
    };
    assert.equal(edge(base), base.toX(50));
    assert.equal(edge(moving.layout, moving), moving.layout.toX(50));
    drawTimeChart(makeRecordingCanvas().canvas.getContext('2d')!, current, moving.layout, TEST_THEME, null, 1, null, undefined, { playback: moving });
    assert.equal(hitTestTimeChart(current, moving.layout, [moving.layout.toX(60), base.toY(5)], moving), 'plot:60');
    assert.equal(hitTestTimeChart(current, moving.layout, [moving.layout.toX(45), base.toY(5)], moving), 'line:A@45', 'a step band is keyed to the recorded hour it holds under the pointer');
  });

  it('holds columns whose scale depends on an incomplete month or changes between readings', () => {
    const column = (hour: number, incomplete = false, auto = false): TimeChartModel => {
      const shape = shapeMotionChart('columns', hour);
      const [closed, open] = shape.columns!.months;
      return { ...shape, yAxis: auto ? { format: 'number' } : shape.yAxis,
        columns: { ...shape.columns!, months: auto ? [open!] : [{ ...closed!, partial: incomplete }, open!] } };
    };
    const partial = column(100, true);
    assert.equal(playbackLineFrame(partial, column(101, true), layout(partial), .5)?.column?.index, 1);
    const fitted = (hour: number, closed: Partial<ChartMonthSlot>): TimeChartModel => {
      const shape = column(hour);
      const [recorded, open] = shape.columns!.months;
      const peak = { ...recorded!, lastHour: 11, totalValue: 90, segments: [{ ...recorded!.segments[0]!, value: 90 }] };
      return { ...shape, yAxis: { format: 'number' },
        columns: { ...shape.columns!, months: [peak, { ...recorded!, firstHour: 12, ...closed }, open!] } };
    };
    const quiet = { status: 'no-rows', segments: [], totalValue: 0, scaleComplete: undefined } as const;
    for (const [closed, moves] of [[{}, true], [quiet, true], [{ partial: true }, false],
      [{ ...quiet, status: 'not-recorded', reason: 'Combat log not recorded' }, false]] as const) {
      const fit = fitted(100, closed);
      assert.equal(playbackLineFrame(fit, fitted(101, closed), layout(fit), .5)?.column?.index ?? null, moves ? 2 : null, JSON.stringify(closed));
    }
    const first = column(100, false, true);
    const next = column(101, false, true);
    assert.notDeepEqual(layout(first).yDomain, layout(next).yDomain);
    assert.equal(playbackLineFrame(first, next, layout(first), .5), null);
  });

  it('moves recorded resource rows with complete scale coverage and holds only the row with an incomplete older month', () => {
    const resource = (id: number, token: string, hour: number, older: number, open: number, incomplete: boolean) => ({
      resource: { id, token, ordinal: id, name: token, icon: null },
      net: open, missing: null,
      months: [
        { firstHour: 36, lastHour: 83, net: older, days: 2, recordedDays: incomplete ? 1 : 2, missing: null },
        { firstHour: 84, lastHour: hour, net: open, days: 1, recordedDays: 1, missing: null },
      ],
    });
    const project = (hour: number, incomplete: readonly string[] = []) => resourceTimeProjection.project(createBoundedReadView({
      hour,
      panels: new Map([['months', { tag: 'GER', hour, nextChange: null, warnings: [], resources: [
        resource(1, 'steel', hour, 60, hour === 100 ? 30 : 80, incomplete.includes('steel')),
        resource(2, 'oil', hour, 40, hour === 100 ? 10 : 20, incomplete.includes('oil')),
      ] }]]),
      identity: { resolve: (kind, key) => ({
        kind, key, holder: { status: 'ready', value: key }, name: { status: 'ready', value: key },
        countryHolderKey: 'country:holder:1:1', validInterval: [0, Infinity], nextChangeAt: Infinity,
      }) },
    }), { extent: [60, 120], surface: TEST_THEME.surface });
    const first = project(100);
    const frame = playbackLineFrame(first, project(101), layout(first), .5);
    assert.deepEqual(frame?.rows, [{ value: 80, scale: 80, lastHour: 101 }, { value: 20, scale: 40, lastHour: 101 }]);
    assert.equal(deriveTimeChartTooltip(first, frame.layout, 'row:0')?.payload?.note, '+30 a day');
    const partial = project(100, ['steel']);
    const base = layout(partial);
    const held = playbackLineFrame(partial, project(101, ['steel']), base, .5);
    assert.deepEqual(held?.rows, [null, { value: 20, scale: 40, lastHour: 101 }]);
    const heights = (shown: typeof base, playback?: typeof held) => {
      const canvas = makeRecordingCanvas();
      drawTimeChart(canvas.canvas.getContext('2d')!, partial, shown, TEST_THEME, null, 1, null, undefined, { playback: playback ?? undefined });
      const bars = canvas.directOps().filter(op => op.op === 'fillRect');
      return [1, 2].map(id => Number(bars.filter(op => op.fillStyle === colour(TEST_THEME.surface, id)).at(-1)!.args[3]));
    };
    const [steel, oil] = heights(base);
    const [heldSteel, movingOil] = heights(held.layout, held);
    assert.equal(heldSteel, steel, 'the incomplete row keeps its recorded scale and height');
    assert.ok(movingOil > oil, 'the complete row moves toward its next reading');
    assert.equal(deriveTimeChartTooltip(partial, held.layout, 'row:0')?.payload?.note, '+30 a day');
    const bothPartial = project(100, ['steel', 'oil']);
    assert.equal(playbackLineFrame(bothPartial, project(101, ['steel', 'oil']), layout(bothPartial), .5), null);
    const later = project(101);
    const moved = { ...later, rows: [{ ...later.rows![0]!, months: [{ ...later.rows![0]!.months[0]!, lastHour: 82 }, later.rows![0]!.months[1]!] }, later.rows![1]!] };
    assert.equal(playbackLineFrame(first, moved, layout(first), .5), null, 'a changed closed bucket boundary cuts every row');
  });

  it('keeps unsorted recording gaps visible and in projection order as the window slides', () => {
    const gaps = [{ firstHour: 50, lastHour: 54, reason: 'Late' }, { firstHour: 10, lastHour: 10, reason: 'Passed' },
      { firstHour: 20, lastHour: 35, reason: 'Early' }];
    const chart = (hour: number) => ({ ...motionChart(hour, [motionLine(runs, hour - 99)]), gaps,
      view: { x: [hour === 100 ? 10 : 12, hour] as const } });
    const first = chart(100);
    const base = layout(first);
    const moving = playbackLineFrame(first, chart(101), base, .5);
    assert.ok(moving);
    assert.deepEqual(moving.layout.gaps, [base.gaps[0], base.gaps[2]]);
    const key = hitTestTimeChart(first, moving.layout, [moving.layout.toX(52), moving.layout.top + 8]);
    assert.equal(key, 'gap:0@52');
  });

  it('keeps cold inline span lookup and nonzero column draw operations', () => {
    const inline = shapeMotionChart('inline', 100).series[0]!;
    const missingSpans = [{ firstHour: 99, lastHour: 100, reason: 'Current' }, { firstHour: 50, lastHour: 51, reason: 'Earlier' }];
    assert.equal(sampleSeriesValueAt({ ...inline, missingSpans }, 100, 100), null);

    const column = shapeMotionChart('columns', 100);
    const base = layout(column);
    const canvas = makeRecordingCanvas();
    drawTimeChart(canvas.canvas.getContext('2d')!, column, { ...base, toY: () => base.baseY }, TEST_THEME, null, 1);
    assert.deepEqual(canvas.directOps().filter(op => op.op === 'fillRect' && op.fillStyle === '#14b878').map(op => op.args[3]), [0, 0]);
  });

  it('paints only prepared visible line indices from a 1,500-country roster', () => {
    const shown = (hour: number) => motionLine(runs, hour - 99);
    const hidden = Array.from({ length: 1499 }, (_, i) => motionLine([{ firstHour: 0, lastHour: 1, value: 20 }], 1, false, String(i)));
    let visits = 0;
    const series = new Proxy([shown(100), ...hidden], { get(target, key, receiver) {
      if (typeof key === 'string' && /^\d+$/.test(key)) visits++;
      return Reflect.get(target, key, receiver);
    } });
    const first = motionChart(100, series, 5);
    const moving = playbackLineFrame(first, motionChart(101, [shown(101), ...hidden], 5), layout(first), .5);
    assert.deepEqual(moving?.visibleSeries, [0]);
    visits = 0;
    drawTimeChart(makeRecordingCanvas().canvas.getContext('2d')!, first, moving.layout, TEST_THEME, 'plot:100', 1, null, undefined, { playback: moving });
    assert.equal(visits, 2);
  });

  it('moves Supply health only when every band has an answered share from the same holder', () => {
    const project = (hour: number, missing = false, holder = 'country:holder:1:1', broken = false, constant = false) => {
      const states = ['noSupply', 'strained', 'inSupply'];
      const readings = constant ? [[29, 31, 40], [29, 31, 40]] : [[25, 25, 50], [29, 31, 40], [31, 33, 36]];
      const series = new Map(states.map((state, i) => {
        const initial = { firstHour: 98, lastHour: constant ? hour : 100, value: readings[0]![i]! / 100 };
        const runs = constant ? [initial] : [initial,
          { firstHour: 101, lastHour: 101, value: readings[1]![i]! / 100, ...(broken && i === 1 ? { breakBefore: true } : {}) },
          { firstHour: 102, lastHour: 102, value: readings[2]![i]! / 100 },
        ];
        const bounded = motionLine(runs, constant ? 1 : hour - 99).bounded!;
        return [state, new Map([['GER', { ...bounded, decimals: 2 }]])] as const;
      }));
      const panels = new Map(states.flatMap((state, index) => missing && index === 1 ? [] : [[state, {
        decimals: 2, states: [{ country: 'GER', missing: null, run: { valueRaw: String(readings[hour - 100]![index]) } }],
      }] as const]));
      return supplyHealthProjection.project(createBoundedReadView({
        hour, series,
        panels, identity: { resolve: (kind, key) => ({
          kind, key, holder: { status: 'ready', value: key }, name: { status: 'ready', value: key },
          countryHolderKey: holder, validInterval: [0, Infinity], nextChangeAt: Infinity,
        }) },
      }), { subject: 'GER', extent: [98, 120], gaps: [], surface: TEST_THEME.surface });
    };
    const first = project(100);
    const second = project(101);
    assert.deepEqual(playbackLineFrame(first, second, layout(first), .5)?.stack?.bands, [29, 31, 40]);
    assert.deepEqual(playbackLineFrame(second, project(102), layout(second), .5)?.stack?.bands, [31, 33, 36]);
    assert.equal(second.stack?.bands[0]?.endLabel?.value, '29%');
    assert.equal(playbackLineFrame(first, project(101, true), layout(first), .5), null);
    assert.equal(playbackLineFrame(first, project(101, false, 'country:holder:1:2'), layout(first), .5), null);
    assert.equal(playbackLineFrame(first, project(101, false, 'country:holder:1:1', true), layout(first), .5), null);
    const steady = (hour: number) => project(hour, false, 'country:holder:1:1', false, true);
    const current = steady(100);
    assert.deepEqual(playbackLineFrame(current, steady(101), layout(current), .5)?.stack?.bands, [29, 31, 40]);
  });

  it('finds inline hover readings and stack hits without scanning earlier samples', () => {
    const hour = 20_000;
    let visits = 0;
    function counted<T>(data: readonly T[]): readonly T[] {
      return new Proxy(data, { get(target, key, receiver) {
        if (typeof key === 'string' && /^\d+$/.test(key)) visits++;
        return Reflect.get(target, key, receiver);
      } });
    }
    const line = { ...shapeMotionChart('inline', 100).series[0]!,
      points: counted(Array.from({ length: hour }, (_, i) => ({ hour: i, value: i === hour - 4 ? null : i }))),
    };
    assert.equal(sampleSeriesValueAt(line, hour - 4, hour - 1), null);
    assert.equal(sampleSeriesValueAt(line, hour - 3, hour - 1)?.value, hour - 3);
    const chart = shapeMotionChart('stack', 100);
    const stack = { ...chart.stack!, hours: counted(Array.from({ length: hour }, (_, i) => i)),
      bands: chart.stack!.bands.map(band => ({ ...band, values: new Array<number>(hour).fill(30) })),
    };
    const model = { ...chart, hour, extent: [0, hour] as const, view: { x: [hour - 10, hour] as const }, stack };
    const base = layout({ ...model, stack: { ...stack, hours: Array.from({ length: hour }, (_, i) => i) } });
    assert.equal(hitTestTimeChart(model, base, [base.toX(hour - 2), base.toY(15)]), `line:A@${hour - 2}`);
    assert.ok(visits < 64, `read ${visits} points`);
  });

  for (const [kind, view, sources = ['main']] of [
    ['air-force-size', 'lines'], ['army-size', 'lines'], ['factories', 'lines'], ['game-score', 'lines'],
    ['navy-size', 'lines'], ['nuclear-arsenal', 'lines'], ['occupation-trend', 'lines'], ['territory', 'lines'],
    ['command-power', 'default', ['main', 'ceiling']], ['political-power', 'default'],
    ['experience', 'default', ['army', 'navy', 'air']], ['fuel', 'default', ['fuel', 'capacity']],
    ['stability', 'default', ['stability', 'warSupport']], ['occupation-trend', 'mix', ['main', 'second']],
    ['equipment-stockpile', 'time', ['stock']],
  ] as const) for (const area of kind === 'command-power' || kind === 'political-power' || kind === 'fuel' ? [false, true] : [false]) {
    it(`${kind}/${view}${area ? ' area' : ''} reveals a plain append with answered heads`, async () => {
      const { projection } = await TIME_CHART_VIEWS.find(entry => entry.kind === kind && entry.view === view)!.loadSpec();
      const countryOptions = {
        tag: 'GER', tags: ['GER'], top: null, unavailable: null, second: null, options: {},
        decimals: 0, digits: null, endLabels: true, gaps: [], extent: [0, 150], surface: TEST_THEME.surface,
      };
      const options = {
        ...countryOptions, countries: countryOptions, mode: 'countries', measureLabel: 'Fixture', measure: 'stock',
        settings: { ...DEFAULT_POWER_SETTINGS, area }, showCeiling: true, capacity: true, area,
        subject: 'GER', shown: 'both', rank: 'resistance', showStability: true, showWarSupport: true,
        chosen: ['fixture'], yMin: null, yMax: null,
      };
      const readings = kind === 'experience' || kind === 'fuel' ? runs.map(run => ({ ...run, value: run.value * 32768 })) : runs;
      const key = kind === 'equipment-stockpile' ? 'fixture' : 'GER';
      const model = (hour: number) => {
        const line = motionLine(readings, hour - 99, false, key);
        const panel = { states: [{ country: 'GER', hour, run: {
          firstHour: hour, lastHour: hour, valueRaw: String(line.headValue),
        } }] };
        const panels = kind === 'equipment-stockpile'
          ? new Map([['lines', { lines: [{ key, name: 'Fixture', value: line.headValue, missing: null, ordinal: 0 }] }]])
          : new Map(sources.map(name => [name, panel]));
        return projection.project(createBoundedReadView({
          hour, series: new Map(sources.map(name => [name, new Map([[key, line.bounded!]])])),
          panels,
          identity: { resolve: (kind, key) => ({
            kind, key, holder: { status: 'ready', value: key }, name: { status: 'ready', value: key },
            countryHolderKey: 'country:holder:1:1', validInterval: [0, Infinity], nextChangeAt: Infinity,
          }) },
        }), options) as TimeChartModel;
      };
      const first = model(100);
      const next = model(101);
      const from = layout(first);
      const frame = playbackLineFrame(first, next, from, .5);
      assert.equal(projection.playback?.(options), true);
      assert.equal(frame?.hour, 100.5);
      assert.equal(first.series[0]?.area ?? false, area);
      assert.equal(playbackLineFrame(first, next, from, 0), null);
      assert.equal(playbackLineFrame(first, next, from, 1), null);
      assert.ok(frame.lines.length > 0);
      for (const [i, line] of frame.lines.entries()) {
        const reading = (first.series[i]?.step ? first : next).series[i]?.headProof;
        assert.ok(reading);
        assert.equal(line?.tipY, from.toY(reading.value));
      }
    });
  }

  it('moves only when an hour spans at least one device pixel in the current window', () => {
    for (const window of [undefined, 100]) {
      const first = motionChart(100, [motionLine(runs, 1)], window);
      const next = motionChart(101, [motionLine(runs)], window);
      const base = { ...layout(first), plotWidth: 50 };
      for (const dpr of [1, 2, 3]) {
        const frame = playbackLineFrame(first, next, base, .5, null, dpr);
        assert.equal(frame !== null, window === undefined ? dpr > 2 : dpr >= 2);
      }
    }
    const zoom = [50, 100] as const;
    const first = { ...motionChart(100, [motionLine(runs, 1)]), view: { x: zoom } };
    const next = motionChart(101, [motionLine(runs)]);
    for (const plotWidth of [49, 50, 51]) {
      assert.equal(playbackLineFrame(first, next, { ...layout(first), plotWidth }, .5, zoom, 1) !== null, plotWidth >= 50);
    }
    const column = shapeMotionChart('columns', 100);
    const later = shapeMotionChart('columns', 101);
    const base = { ...layout(column), plotWidth: 51 };
    assert.equal(playbackLineFrame(column, later, base, .5, null, 1), null);
    assert.ok(playbackLineFrame(column, later, base, .5, null, 2));
  });

  it('cuts at an hour when Grow to now crosses the device pixel threshold', () => {
    const first = motionChart(99, [motionLine(runs, 1)]);
    const next = motionChart(100, [motionLine(runs, 1)]);
    const last = motionChart(101, [motionLine(runs)]);
    assert.ok(playbackLineFrame(first, next, { ...layout(first), plotWidth: 100 }, .99));
    assert.equal(playbackLineFrame(next, last, { ...layout(next), plotWidth: 100 }, 0), null);
    for (const fraction of [.01, .5, .99]) {
      assert.equal(playbackLineFrame(next, last, { ...layout(next), plotWidth: 100.5 }, fraction), null);
    }
  });

  it('reveals only an appended join or hold and saves a step change for the recorded hour', () => {
    assert.equal(appendedLineValue(motionLine(runs, 1), motionLine(runs), 100), 80);
    assert.equal(appendedLineValue(motionLine(runs, 1, true), motionLine(runs, 2, true), 100), 30);
    const open = (hour: number) => {
      const line = motionLine(runs, 1);
      return { ...line, headHour: hour, headProof: { hour, value: 30 }, bounded: {
        ...line.bounded!, runs: createBoundedSlice([], 0, { firstHour: 90, lastHour: hour, value: 30 }),
      } };
    };
    assert.equal(appendedLineValue(open(100), open(101), 100), 30);
    const bucket = (lastHour: number, lastValue: number) => ({
      firstHour: 100, lastHour, firstValue: 30, lastValue, lastValueHour: lastHour,
      minHour: 100, minValue: 30, maxHour: lastHour, maxValue: lastValue, firstBreak: false, hasBreak: false,
    });
    const coarse = (hour: number, value: number) => {
      const line = motionLine(runs, hour - 99);
      return { ...line, bounded: { ...line.bounded!, runs: undefined, binHours: 4, buckets: createBoundedSlice([bucket(hour, value)], 1) } };
    };
    assert.equal(appendedLineValue(coarse(100, 30), coarse(101, 80), 100), null);
    const first = motionLine(runs, 1);
    const next = motionLine(runs);
    for (const held of [
      motionLine([{ ...runs[0]!, value: 40 }, runs[1]!]),
      motionLine([runs[0]!, { ...runs[1]!, breakBefore: true }]),
      motionLine([{ ...runs[0]!, lastHour: 99 }, runs[1]!]),
      { ...next, headValue: 70 },
      { ...next, partialSpans: [{ firstHour: 101, lastHour: 101, reason: 'Partial' }] },
      { ...next, missingSpans: [{ firstHour: 101, lastHour: 101, reason: 'Missing' }] },
      { ...next, bounded: { ...next.bounded!, headValue: notRecorded('Missing') } },
      { ...next, absentReason: 'The country has no reading at this hour' },
    ]) assert.equal(appendedLineValue(first, held, 100), null);
  });

  it('uses the same time transform for history, playhead and inspection with the recorded value scale', () => {
    for (const window of [undefined, 24]) {
      const first = motionChart(100, [motionLine(runs, 1)], window);
      const next = { ...motionChart(101, [motionLine(runs)], window), yAxis: { format: 'number', fixed: [0, 200] } } as TimeChartModel;
      const base = layout(first);
      const shown = playbackLineFrame(first, next, base, .75)!;
      assert.deepEqual(shown.layout.xDomain, [window === undefined ? 0 : 100.75 - window, 100.75]);
      assert.equal(shown.layout.playheadX, shown.layout.toX(100.75));
      assert.equal(shown.layout.toY(30), base.toY(30));
      assert.equal(shown.lines[0]?.tipY, base.toY(80));
      const binding = { family: 'time-chart', kind: first.kind, options: {}, sources: {}, scrollTop: 0, extent: first.extent, width: 720, height: 270 } satisfies TimeChartBinding;
      const cold = timeChartLane.layout(first, binding, { width: 720, height: 270, dpr: 1 }, TEST_THEME, measure, 100, { previous: null, now: 0, speed: 1 });
      drawTimeChart(makeRecordingCanvas().canvas.getContext('2d')!, first, shown.layout, TEST_THEME, null, 1, null, undefined, { playback: shown });
      const frame = { model: first, layout: cold, moving: shown, surface: { width: 720, height: 270, dpr: 1 }, theme: TEST_THEME } as never;
      const key = timeChartLane.hit(frame, [shown.layout.toX(100.71), base.toY(30 + 50 * .71)]);
      assert.equal(key, 'line:A@100');
      const tip = timeChartLane.tooltip(frame, key!, false);
      assert.match(JSON.stringify(tip), /"value":"30"/);
      assert.equal(timeChartLane.hit(frame, [shown.layout.toX(100.71), base.toY(30)]), window === undefined ? 'line:A@100' : 'plot:100');
      assert.equal(playbackLineFrame(first, next, base, 0), null);
      assert.equal(playbackLineFrame(first, next, base, 1), null);
    }
  });

  const hitBinding = { family: 'time-chart', kind: 'bounded-line-motion', options: {}, sources: {}, scrollTop: 0, extent: [0, 110], width: 720, height: 270 } satisfies TimeChartBinding;
  const hitFrames = (first: TimeChartModel, next: TimeChartModel, fraction = .5) => {
    const base = layout(first);
    const moving = playbackLineFrame(first, next, base, fraction);
    assert.ok(moving);
    drawTimeChart(makeRecordingCanvas().canvas.getContext('2d')!, first, moving.layout, TEST_THEME, null, 1, null, undefined, { playback: moving });
    const cold = timeChartLane.layout(first, hitBinding, { width: 720, height: 270, dpr: 1 }, TEST_THEME, measure, first.hour, { previous: null, now: 0, speed: 1 });
    const at = (frame: never, hour: number, value: number, x = moving.layout.toX(hour)) => {
      const key = timeChartLane.hit(frame, [x, base.toY(value)]);
      return { key, tip: key === null ? null : JSON.stringify(timeChartLane.tooltip(frame, key, false)) };
    };
    const playing = { model: first, layout: cold, moving, surface: { width: 720, height: 270, dpr: 1 }, theme: TEST_THEME } as never;
    const paused = { model: first, layout: cold } as never;
    return {
      base, moving, playingFrame: playing,
      playing: (hour: number, value: number) => at(playing, hour, value),
      paused: (hour: number, value: number) => at(paused, hour, value, base.toX(hour)),
    };
  };

  const paintMoving = <T extends NonNullable<ReturnType<typeof playbackLineFrame>>>(model: TimeChartModel, moving: T): T => {
    drawTimeChart(makeRecordingCanvas().canvas.getContext('2d')!, model, moving.layout, TEST_THEME, null, 1, null, undefined, { playback: moving });
    return moving;
  };
  const paintedHit = (model: TimeChartModel, moving: NonNullable<ReturnType<typeof playbackLineFrame>>, point: readonly [number, number]) =>
    hitTestTimeChart(model, paintMoving(model, moving).layout, point, moving);

  it('hits a moving line tail where it is painted and the recorded height when paused', () => {
    const windowed = hitFrames(motionChart(100, [motionLine(runs, 1)], 10), motionChart(101, [motionLine(runs)], 10), .5);
    const tail = windowed.playing(100.4, 30 + 50 * .4);
    assert.equal(tail.key, 'line:A@100');
    assert.match(tail.tip!, /"hour":100/);
    assert.match(tail.tip!, /"value":"30"/);
    assert.equal(windowed.playing(100.4, 30).key, 'plot:100', 'the recorded height is not painted in the revealed strip');
    assert.equal(windowed.paused(100, 30).key, 'line:A@100');
    assert.equal(windowed.paused(100, 50).key, 'plot:100');

    const late = [{ firstHour: 0, lastHour: 400, value: 30 }, { firstHour: 401, lastHour: 401, value: 80 }];
    const dense = hitFrames(motionChart(400, [motionLine(late, 1)], 325), motionChart(401, [motionLine(late, 2)], 325), .5);
    assert.ok(dense.moving.layout.toX(400.5) - dense.moving.layout.toX(400) < 1);
    const steep = dense.playing(400, 30 + 50 * .25);
    assert.equal(steep.key, 'line:A@400', 'a steep revealed tail is hit by its distance to the stroke');
    assert.match(steep.tip!, /"value":"30"/);

    const bucket = { firstHour: 90, lastHour: 95, firstValue: 10, lastValue: 15, lastValueHour: 95,
      minHour: 92, minValue: 5, maxHour: 93, maxValue: 20, firstBreak: false, hasBreak: false };
    const coarse: TimeChartSeriesModel = { id: 'C', key: 'C', name: 'C', color: '#cc5533', role: 'primary', headValue: 35, headHour: 95,
      endLabel: { name: 'C', value: '35' }, bounded: {
      tag: 'C', decimals: 0, binHours: 6, from: 90, buckets: createBoundedSlice([bucket], 1), missing: createBoundedSlice([], 0),
      straddling: 'none', validInterval: [0, Infinity],
    } };
    const withCoarse = hitFrames(motionChart(100, [motionLine(runs, 1), coarse], 10), motionChart(101, [motionLine(runs), coarse], 10), .5);
    const minimum = withCoarse.playing(92, 5);
    assert.equal(minimum.key, 'line:C@92', 'a coarse line is hit at the minimum it draws');
    assert.match(minimum.tip!, /"label":"C","value":"5–20"/);
    assert.equal(withCoarse.playing(92.6, 14).key, 'line:C@93', 'a joined historical stroke is hit where it passes between recorded hours');
    const dot = withCoarse.playing(95, 35);
    assert.equal(dot.key, 'line:C@95', 'a labelled end dot stays a hover target');
    assert.match(dot.tip!, /"label":"C","value":"35"/);
    const strokeEnd = withCoarse.playing(95, 15);
    assert.equal(strokeEnd.key, 'line:C@95');
    assert.match(strokeEnd.tip!, /"label":"C","value":"5–20"/, 'the bucket stroke end reads its bucket, not the dot drawn at the same hour');

    const hold: TimeChartSeriesModel = { id: 'P', key: 'P', name: 'P', color: '#3355cc', role: 'primary', bounded: {
      tag: 'P', decimals: 0, binHours: 1, from: 0, runs: createBoundedSlice([], 0), buckets: createBoundedSlice([], 0),
      missing: createBoundedSlice([], 0), straddling: 'none', validInterval: [0, Infinity], panelRuns: [{ firstHour: 96, lastHour: 99, value: 12 }],
    } };
    const withHold = hitFrames(motionChart(100, [motionLine(runs, 1), hold], 10), motionChart(101, [motionLine(runs), hold], 10), .5);
    const held = withHold.playing(97, 12);
    assert.equal(held.key, 'line:P@97');
    assert.match(held.tip!, /"label":"P","value":"12"/, 'a painted hourly panel hold reads its drawn value');
  });

  it('hits a held line end on both sides of the recorded hour with its own hour, and not the empty space after it', () => {
    const late = [{ firstHour: 0, lastHour: 400, value: 30 }, { firstHour: 401, lastHour: 401, value: 80 }];
    const sparseHold = (hour: number, closed: number): TimeChartModel => motionChart(hour, [
      motionLine(late, closed), { ...motionLine([{ firstHour: 0, lastHour: 399, value: 70 }], 1, false, 'B'), headProof: undefined },
    ], 325);
    const dense = hitFrames(sparseHold(400, 1), sparseHold(401, 2));
    assert.deepEqual(dense.moving.lines[1]?.end, [399, 70]);
    assert.ok(dense.moving.layout.toX(400.25) - dense.moving.layout.toX(399) < 9);
    for (const hour of [399.75, 400.25]) {
      const held = dense.playing(hour, 70);
      assert.equal(held.key, 'line:B@399', `the held end is hit at ${hour}`);
      assert.match(held.tip!, /"hour":399/);
      assert.match(held.tip!, /"label":"B","value":"70"/);
    }

    const sparse = (hour: number): TimeChartModel => {
      const model = shapeMotionChart('inline', hour);
      const contributor = { ...model.series[0]!, id: 'B', key: 'B', name: 'B', headProof: undefined, headValue: 60, headHour: 93,
        points: [{ hour: 90, value: 60 }, { hour: 93, value: 60 }] };
      return { ...model, view: { x: [hour - 10, hour] }, series: [model.series[0]!, contributor] };
    };
    const quiet = hitFrames(sparse(100), sparse(101));
    assert.equal(quiet.moving.lines[1]?.tipY, null);
    assert.equal(quiet.playing(98, 60).key, 'plot:98', 'empty space after a held end is not hit');
    assert.equal(quiet.playing(100.1, 60).key, 'plot:100');
    assert.equal(quiet.playing(93.05, 60).key, 'line:B@93');

    const zoomed = (hour: number) => ({ ...motionChart(hour, [motionLine([{ firstHour: 0, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 30 }], hour - 99)], 23.5) });
    const edge = hitFrames(zoomed(100), zoomed(101), .1);
    assert.ok(Math.abs(edge.moving.layout.xDomain[0] - 76.6) < 1e-9);
    assert.equal(edge.playing(76.7, 30).key, 'line:A@77', 'a path clipped at a fractional window start is hit at the plot edge');
  });

  it('switches a moving step stack between bands at its painted step', () => {
    const step = hitFrames(shapeMotionChart('step-stack', 100), shapeMotionChart('step-stack', 101));
    const riser = step.playing(99.75, 25);
    assert.equal(riser.key, 'line:B@99', 'a step stack switches bands at its painted step');
    assert.match(riser.tip!, /"label":"B","value":"20"/);
    assert.equal(step.playing(100.25, 25).key, 'line:A@100');
    assert.equal(step.paused(100, 25).key, 'line:A@100');
  });

  it('hits the new cross-section of a moving joined stack where it is painted', () => {
    const joined = hitFrames(shapeMotionChart('stack', 100), shapeMotionChart('stack', 101), .5);
    const band = joined.playing(100.4, 65);
    assert.equal(band.key, 'line:B@100');
    assert.match(band.tip!, /"label":"B","value":"30"/);
    assert.equal(joined.playing(100.4, 45).key, 'line:A@100');
    assert.equal(joined.paused(100, 65).key, 'plot:100');
    assert.equal(joined.paused(100, 45).key, 'line:B@100');
    assert.equal(joined.playing(99.4, 23).key, 'line:A@100', 'the band is located on the painted edge between recorded hours');
  });

  it('hits nothing past the playhead on the first hour of a branch', () => {
    const opening = [{ firstHour: 100, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 80 }];
    const start = (hour: number) => ({ ...motionChart(hour, [motionLine(opening, hour - 99)]), extent: [100, 110] as const });
    const branch = hitFrames(start(100), start(101), .25);
    assert.ok(branch.moving.layout.xDomain[1] > 100.9);
    assert.equal(branch.playing(100.9, 30).key, 'plot:100', 'nothing is hit past the playhead');
    assert.equal(branch.playing(100.9, 30 + 50 * .9).key, 'plot:100');
    assert.equal(branch.playing(100.2, 40).key, 'line:A@100');

    const climb = [{ firstHour: 100, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 33 }];
    const steepStart = (hour: number): TimeChartModel => ({ ...start(hour), series: [motionLine(climb, hour - 99)], yAxis: { format: 'number', fixed: [30, 31] } });
    const steep = hitFrames(steepStart(100), steepStart(101), .25);
    const tipX = steep.moving.layout.toX(100.25);
    const tipY = steep.base.toY(30.75);
    const run = tipX - steep.moving.layout.toX(100);
    const rise = steep.base.toY(30) - tipY;
    const length = Math.hypot(run, rise);
    const [ux, uy] = [run / length, -rise / length];
    const off = (back: number, side: number) => [tipX - back * ux - side * uy, tipY - back * uy + side * ux] as const;
    const [farX, farY] = off(6, 7);
    assert.ok(farX > tipX, 'the probe lies past the playhead');
    assert.equal(paintedHit(steepStart(100), steep.moving, [farX, farY]), 'plot:100', 'past the playhead only the painted tip is hit');
    const [awayX, awayY] = off(6, 12);
    assert.equal(paintedHit(steepStart(100), steep.moving, [awayX, awayY]), 'plot:100', 'nothing farther than 9 px from a stroke is hit');
    const reach = steepStart(100);
    paintMoving(reach, steep.moving);
    assert.equal(hitTestTimeChart(reach, steep.moving.layout, [tipX + 30, tipY], steep.moving), 'plot:100');
    assert.equal(paintedHitsOf(steep.moving)?.indexed, false, 'a pointer past the horizontal reach builds no index');

    const pair = (hour: number) => {
      const base = layout(motionChart(hour, [], 12));
      const perHour = base.plotWidth / 12;
      const unit = base.toY(0) - base.toY(1);
      const value = (offset: number) => 50 - offset * perHour / 50 / unit;
      const line = (from: number, to: number, id: string) =>
        motionLine([{ firstHour: 90, lastHour: 100, value: value(from) }, { firstHour: 101, lastHour: 101, value: value(to) }], hour - 99, false, id);
      return { model: motionChart(hour, [line(60, -56, 'A'), line(18, 8, 'B')], 12), perHour };
    };
    const crossing = hitFrames(pair(100).model, pair(101).model, .5);
    const near = crossing.moving.layout.fromX(crossing.moving.layout.toX(100) + 18 * pair(100).perHour / 50);
    assert.equal(crossing.playing(near, 50).key, 'line:A@100', 'the one tail within reach is found by its painted tip');
    for (const form of ['stack', 'step-stack'] as const) {
      const opened = (hour: number) => ({ ...shapeMotionChart(form, hour), extent: [100, 110] as const });
      const stackStart = hitFrames(opened(100), opened(101), .25);
      assert.ok(stackStart.moving.layout.xDomain[1] > 100.9, form);
      assert.equal(stackStart.playing(100.9, 10).key, 'plot:100', form);
      assert.equal(stackStart.playing(100.1, 10).key, 'line:A@100', form);
    }
  });

  it('hits an end label from the base label geometry whichever series is hovered', () => {
    const chart = (hour: number) => motionChart(hour, [motionLine(runs, hour - 99), motionLine(runs.map(run => ({ ...run, value: run.value + 30 })), hour - 99, false, 'B')], 10);
    const frames = hitFrames(chart(100), chart(101));
    const label = frames.base.endLabels[0]!;
    const point = [label.x + 2, label.y] as const;
    const hit = (inspect: string | null) => timeChartLane.hit({ ...frames.playingFrame as object, inspect } as never, point);
    for (const inspect of [null, 'line:A@100', 'line:B@100']) assert.equal(hit(inspect), `label:${label.seriesId}`, `${inspect}`);
  });

  it('U1: a painted hit is confined to the painter clip', () => {
    const axis = (model: TimeChartModel, fixed: readonly [number, number]): TimeChartModel => ({ ...model, yAxis: { format: 'number', fixed } });
    const above = (hour: number) => axis(motionChart(hour, [motionLine([{ firstHour: 0, lastHour: 100, value: 51 }, { firstHour: 101, lastHour: 101, value: 51 }], hour - 99)], 10), [0, 50]);
    const clipped = hitFrames(above(100), above(101));
    assert.ok(clipped.base.top - 2 - clipped.base.toY(51) > 0, 'the line lies above the clip');
    assert.equal(timeChartLane.hit(clipped.playingFrame as never, [clipped.moving.layout.toX(95), clipped.base.top + 3]), 'plot:95', 'a fully clipped line above the plot is not hit');

    const climb = Array.from({ length: 101 }, (_, hour) => ({ firstHour: hour, lastHour: hour, value: hour })).concat([{ firstHour: 101, lastHour: 101, value: 101 }]);
    const zoomed = (hour: number) => axis(motionChart(hour, [motionLine(climb, hour + 1)]), [49.99, 50.01]);
    const narrow = hitFrames(zoomed(100), zoomed(101));
    timeChartLane.hit(narrow.playingFrame as never, [narrow.moving.layout.toX(50), narrow.base.toY(50)]);
    assert.ok(paintedHitsOf(narrow.moving)!.entries < 2000, `${paintedHitsOf(narrow.moving)!.entries} grid entries under a narrow value zoom`);
  });

  it('U2: a step riser foot carries the previous reading', () => {
    const riser = [{ firstHour: 90, lastHour: 95, value: 30 }, { firstHour: 96, lastHour: 100, value: 60 }, { firstHour: 101, lastHour: 101, value: 60 }];
    const step = hitFrames(motionChart(100, [motionLine(riser, 2, true)], 10), motionChart(101, [motionLine(riser, 3, true)], 10));
    const foot = step.playing(96, 32);
    assert.equal(foot.key, 'line:A@95', 'the riser foot carries the previous reading');
    assert.match(foot.tip!, /"value":"30"/);
    assert.equal(step.playing(96, 58).key, 'line:A@96');
  });

  it('U3: the nearer recorded vertex comes from the unclipped segment', () => {
    const diagonal = (hour: number): TimeChartModel => {
      const model = shapeMotionChart('inline', hour);
      const line = { ...model.series[0]!, step: false, points: [{ hour: 0, value: 0 }, { hour: 100, value: 30 }, { hour: 101, value: 80 }].slice(0, hour - 98) };
      return { ...model, view: { x: [hour - 10, hour] }, series: [line] };
    };
    const zoom = hitFrames(diagonal(100), diagonal(101));
    assert.equal(zoom.playing(91, 27.3).key, 'line:A@100', 'the nearer recorded vertex is chosen from the unclipped segment');
  });

  it('U9: an unbounded single vertex is not a hit target', () => {
    const isolated = (hour: number): TimeChartModel => {
      const model = shapeMotionChart('inline', hour);
      const points = [{ hour: 95, value: 40 }, { hour: 96, value: null }, { hour: 98, value: 30 }, { hour: 100, value: 30 }, { hour: 101, value: 80 }];
      return { ...model, view: { x: [hour - 10, hour] }, series: [{ ...model.series[0]!, points: points.slice(0, hour - 96) }] };
    };
    const lone = hitFrames(isolated(100), isolated(101));
    assert.equal(lone.playing(95, 40).key, 'plot:95', 'an unbounded single vertex is not drawn, so it is not hit');
  });

  it('U10: an end dot painted after every stroke wins a tie', () => {
    const pair = (hour: number) => motionChart(hour, [{ ...motionLine(runs, hour - 99), endLabel: null }, motionLine(runs, hour - 99, false, 'B')], 10);
    const dots = hitFrames(pair(100), pair(101));
    assert.equal(timeChartLane.hit(dots.playingFrame as never, [dots.moving.layout.toX(100), dots.base.toY(30)]), 'line:B@100', 'an end dot painted after every stroke wins a tie');
  });

  it('U6: zero-thickness bands and step band right edges do not win', () => {
    const shapeStack = (values: (band: number) => readonly number[]) => (hour: number): TimeChartModel => {
      const hours = [98, 100, 101].slice(0, hour - 98);
      const bands = [0, 1].map(i => ({ id: `S${i}`, key: `S${i}`, name: `S${i}`, color: '#14b878', values: values(i).slice(0, hours.length) }));
      const lines = bands.map(band => ({
        series: { ...motionLine(hours.map((at, i) => ({ firstHour: at, lastHour: at, value: band.values[i]! })), hours.length, false, band.id), headHolder: 'recorded-holder' },
        recorded: band.values.at(-1)!,
      }));
      return { ...motionChart(hour, []), playbackHolder: 'recorded-holder', mode: 'stack', stack: { hours, bands, step: false, playbackHead: { hour, holder: 'recorded-holder', lines } } };
    };
    const flat = shapeStack(band => band === 0 ? [10, 10, 10] : [0, 0, 0]);
    const zero = hitFrames(flat(100), flat(101));
    assert.equal(zero.playing(99.4, 10).key, 'line:S0@99', 'a zero-thickness band does not win its shared boundary');

    const nulls = (hour: number): TimeChartModel => {
      const model = shapeMotionChart('step-stack', hour);
      const stack = model.stack!;
      return { ...model, gaps: [{ firstHour: 30, lastHour: 34, reason: 'Gap' }], stack: { ...stack,
        hours: [10, 40, 70, ...stack.hours],
        bands: stack.bands.map(band => ({ ...band, values: [10, null, 15, ...band.values] })),
        total: { ...stack.total, values: [20, null, 30, ...stack.total!.values] } } };
    };
    const edge = hitFrames(nulls(100), nulls(101));
    assert.equal(edge.playing(40, 5).key, 'plot:40', 'a step band ends before the first null sample');
    assert.equal(edge.playing(39.5, 5).key, 'line:A@39');
  });

  it('hits a growing resource month where it is painted', () => {
    const lagging = (hour: number, lastHour: number): TimeChartModel => {
      const model = shapeMotionChart('rows', hour);
      const row = model.rows![0]!;
      return { ...model, rows: [{ ...row, months: [row.months[0]!, { ...row.months[1]!, lastHour }] }] };
    };
    const rows = hitFrames(lagging(100, 96), lagging(101, 101));
    const placed = rows.base.rows!.rows.rows[0]!;
    const middle = placed.top + placed.height / 2;
    const cellAt = (frame: 'moving' | 'base', hour: number) => {
      const rowsFrame = frame === 'moving' ? rows.moving.layout.rows! : rows.base.rows!;
      const cold = timeChartLane.layout(lagging(100, 96), hitBinding, { width: 720, height: 270, dpr: 1 }, TEST_THEME, measure, 100, { previous: null, now: 0, speed: 1 });
      return timeChartLane.hit({ model: lagging(100, 96), layout: cold, surface: { width: 720, height: 270, dpr: 1 }, theme: TEST_THEME, ...(frame === 'moving' ? { moving: rows.moving } : {}) } as never, [rowsFrame.toX(hour), middle]);
    };
    assert.equal(cellAt('moving', 98.5), 'cell:0:1@24', 'the growing month is hit where it is painted');
    assert.equal(cellAt('moving', 99.6), 'row:0');
    assert.equal(cellAt('base', 98.5), 'row:0');
    assert.equal(cellAt('base', 96.5), 'cell:0:1@24');
    assert.equal(paintedHitsOf(rows.moving), undefined, 'rows hit without recording painted geometry');
  });

  it('queries only the painted geometry near a still pointer while a moving line crosses it', () => {
    const roster = (hour: number) => motionChart(hour, [
      ...Array.from({ length: 300 }, (_, i) => ({ ...motionLine([{ firstHour: 0, lastHour: 100, value: 50 + i / 2 }], 1, false, `H${i}`), headProof: undefined })),
      motionLine(runs, hour - 99),
    ], 10);
    const first = roster(100);
    const next = roster(101);
    const base = layout(first);
    const px = base.left + .99 * base.plotWidth;
    const hover = (fraction: number, py = base.toY(50)) => {
      const moving = playbackLineFrame(first, next, base, fraction)!;
      const key = paintedHit(first, moving, [px, py]);
      const examined = paintedHitsOf(moving)!.examined;
      const again = hitTestTimeChart(first, moving.layout, [px, py], moving);
      return { key, examined, again, cached: paintedHitsOf(moving)!.examined, tip: key && JSON.stringify(deriveTimeChartTooltip(first, moving.layout, key)) };
    };
    const held = hover(.2);
    assert.equal(held.key, 'line:H0@100');
    assert.ok(held.examined > 0 && held.examined < 60, `${held.examined} strokes examined of ${first.series.length} series`);
    assert.deepEqual([held.again, held.cached], [held.key, 0], 'a still pointer on the same painted frame does not query again');
    const crossed = hover(.5);
    assert.equal(crossed.key, 'line:A@100', 'the moving tail now crosses the pointer');
    assert.match(crossed.tip!, /"label":"A","value":"30"/);
    assert.ok(crossed.examined < 60);
  });

  it('finds the nearest painted tail and the topmost painted band among hundreds near a still pointer', () => {
    const crossing = (hour: number) => motionChart(hour, Array.from({ length: 300 }, (_, i) =>
      motionLine([{ firstHour: 90, lastHour: 100, value: 40 }, { firstHour: 101, lastHour: 101, value: 60 + i }], hour - 99, false, `T${i}`)), 10);
    const first = crossing(100);
    const next = crossing(101);
    const base = layout(first);
    const px = base.left + .99 * base.plotWidth;
    const py = base.toY(50);
    for (const fraction of [.7, .76, .8]) {
      const moving = playbackLineFrame(first, next, base, fraction)!;
      const key = paintedHit(first, moving, [px, py]);
      const startX = moving.layout.toX(100);
      const tipX = moving.layout.toX(moving.hour);
      const distance = (i: number) => {
        const y0 = base.toY(40);
        const y1 = base.toY(40 + fraction * (20 + i));
        const along = Math.max(0, Math.min(1, ((px - startX) * (tipX - startX) + (py - y0) * (y1 - y0)) / ((tipX - startX) ** 2 + (y1 - y0) ** 2)));
        return Math.hypot(px - startX - along * (tipX - startX), py - y0 - along * (y1 - y0));
      };
      const nearest = first.series.reduce((best, _, i) => distance(i) <= distance(best) ? i : best, 0);
      assert.equal(key, `line:T${nearest}@100`, `${fraction}`);
      assert.ok(paintedHitsOf(moving)!.examined < 100, `${fraction}: ${paintedHitsOf(moving)!.examined} strokes examined`);
    }

    const stack = (hour: number, hours: readonly number[], values: (band: number) => readonly (number | null)[], count: number): TimeChartModel => {
      const shown = hours.slice(0, hours.length - (hour === hours.at(-2) ? 1 : 0));
      const bands = Array.from({ length: count }, (_, i) => ({
        id: `S${i}`, key: `S${i}`, name: `S${i}`, color: '#14b878', values: values(i).slice(0, shown.length),
      }));
      const lines = bands.map(band => ({
        series: { ...motionLine(shown.flatMap((at, i) => band.values[i] == null ? [] : [{ firstHour: at, lastHour: at, value: band.values[i]! }]),
          undefined, false, band.id), headHolder: 'recorded-holder' },
        recorded: band.values.at(-1)!,
      }));
      return { ...motionChart(hour, []), playbackHolder: 'recorded-holder', mode: 'stack', stack: { hours: shown, bands, step: false, playbackHead: { hour, holder: 'recorded-holder', lines } } };
    };
    type Moving = NonNullable<ReturnType<typeof playbackLineFrame>>;
    const stackHit = (model: TimeChartModel, nextModel: TimeChartModel, fraction: number, x: (moving: Moving) => number, value: number) => {
      const stackBase = layout(model);
      const moving = playbackLineFrame(model, nextModel, stackBase, fraction)!;
      const key = paintedHit(model, moving, [x(moving), stackBase.toY(value)]);
      return { key, examined: paintedHitsOf(moving)!.examined, hour: moving.layout.fromX(x(moving)) };
    };
    const right = (moving: Moving) => moving.layout.left + .999 * moving.layout.plotWidth;
    const growing = (band: number) => [.2, .2, band === 0 ? 20 : .2];
    for (const fraction of [.52, .56, .6]) {
      const { key, examined, hour } = stackHit(stack(100, [98, 100, 101], growing, 300), stack(101, [98, 100, 101], growing, 300), fraction, right, 40);
      const id = /^line:S(\d+)@100$/.exec(key ?? '');
      assert.ok(id, `${fraction}: ${key}`);
      const lower = .2 + (hour - 100) * 19.8;
      const band = Number(id[1]);
      assert.ok((band === 0 ? 0 : lower + (band - 1) * .2) <= 40 + 1e-9 && 40 <= lower + band * .2 + 1e-9, 'the chosen band is painted under the pointer');
      assert.ok(examined < 120, `${fraction}: ${examined} band pieces examined`);
    }

    const signed = (band: number) => band === 0 ? [1, 1, 100] : [.1, .1, .1].map(v => band % 2 ? v : -v);
    assert.equal(stackHit(stack(100, [98, 100, 101], signed, 300), stack(101, [98, 100, 101], signed, 300), .22, right, 50).key, 'plot:100');
    assert.equal(stackHit(stack(100, [98, 100, 101], signed, 300), stack(101, [98, 100, 101], signed, 300), .72, right, 50).key, 'line:S0@100');

    const overlap = (band: number) => band === 0 ? [10, 10, 10] : [-6, -6, -6];
    const overlapped = stackHit(stack(100, [98, 100, 101], overlap, 2), stack(101, [98, 100, 101], overlap, 2), .5, moving => moving.layout.toX(99.4), 7);
    assert.equal(overlapped.key, 'line:S1@99', 'the topmost painted band wins where a signed band overlaps another');

    const isolatedValues = (band: number) => band === 0 ? [null, 20, null, 30, 80] : [null, 20, null, 30, 10];
    const hours = [594, 596, 598, 600, 601];
    const sparse = stack(600, hours, isolatedValues, 2);
    const sparseNext = stack(601, hours, isolatedValues, 2);
    const one = layout(sparse);
    assert.ok(one.toX(597) - one.toX(596) < 1.5, 'about one pixel per hour');
    const isolated = (offset: number) => stackHit(sparse, sparseNext, .5, moving => moving.layout.toX(596) + offset, 10).key;
    assert.equal(isolated(.5), 'line:S0@596', 'an isolated sample is hit across its painted pixel');
    assert.match(isolated(1.6) ?? '', /^plot:/);
    assert.equal(stackHit(sparse, sparseNext, .5, moving => moving.layout.toX(600.2), 10).key, 'line:S0@600', 'the revealed cross-section is hit');
  });

  it('hits a step riser and the one painted tail within reach among three', () => {
    const riser = [{ firstHour: 90, lastHour: 95, value: 30 }, { firstHour: 96, lastHour: 100, value: 60 }, { firstHour: 101, lastHour: 101, value: 60 }];
    const step = hitFrames(motionChart(100, [motionLine(riser, 2, true)], 10), motionChart(101, [motionLine(riser, 3, true)], 10));
    assert.equal(step.playing(96, 50).key, 'line:A@96', 'the painted riser of a step line is a hover target');
    assert.equal(step.playing(97.5, 45).key, 'plot:98');

    const trio = (hour: number) => {
      const base = layout(motionChart(hour, [], 12));
      const perHour = base.plotWidth / 12;
      const unit = base.toY(0) - base.toY(1);
      const value = (offset: number) => 50 - offset * perHour / 50 / unit;
      const line = (from: number, to: number, id: string) =>
        motionLine([{ firstHour: 90, lastHour: 100, value: value(from) }, { firstHour: 101, lastHour: 101, value: value(to) }], hour - 99, false, id);
      return { model: motionChart(hour, [line(60, -56, 'A'), line(18, 8, 'B'), line(-30, -20, 'C')], 12), perHour };
    };
    const three = hitFrames(trio(100).model, trio(101).model, .5);
    const near = three.moving.layout.fromX(three.moving.layout.toX(100) + 18 * trio(100).perHour / 50);
    assert.equal(three.playing(near, 50).key, 'line:A@100', 'the only stroke within reach is found');

    const nulls = (hour: number): TimeChartModel => {
      const model = shapeMotionChart('step-stack', hour);
      const stack = model.stack!;
      return { ...model, gaps: [{ firstHour: 30, lastHour: 34, reason: 'Gap' }], stack: { ...stack,
        hours: [10, 40, 70, ...stack.hours],
        bands: stack.bands.map(band => ({ ...band, values: [10, null, 15, ...band.values] })),
        total: { ...stack.total, values: [20, null, 30, ...stack.total!.values] } } };
    };
    const gapped = hitFrames(nulls(100), nulls(101));
    assert.equal(gapped.playing(20, 5).key, 'line:A@20');
    assert.equal(gapped.playing(36, 5).key, 'line:A@36', 'a band followed by an all-null sample is painted, and hit, up to that sample');
    assert.equal(gapped.playing(45, 5).key, 'plot:45', 'an all-null sample paints nothing');
  });

  it('keeps a head-only faction dot in the moving crosshair until its reading is missing or replaced', () => {
    const faction = (hour: number, value: number | null): TimeChartSeriesModel => ({
      id: 'F', key: 'F', name: 'Faction', color: '#cc5533', role: 'primary', step: true,
      headValue: value, headHour: hour, headProof: lineHeadProof(hour, value), endLabel: null,
    });
    const dots = (model: TimeChartModel, when: ReturnType<typeof layout>, key: string, playback?: NonNullable<ReturnType<typeof playbackLineFrame>>) => {
      const canvas = makeRecordingCanvas();
      drawTimeChart(canvas.canvas.getContext('2d')!, model, when, TEST_THEME, key, 1, null, undefined, { playback });
      const ops = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
      return ops.flatMap((op, i) => op.op === 'arc'
        ? [[Number(op.args[0]), Number(op.args[1]), ops.slice(i).find(later => later.op === 'fill')?.fillStyle] as const] : []);
    };
    const first = motionChart(100, [faction(100, 50), motionLine(runs, 1), faction(100, 30)], 10);
    const next = motionChart(101, [faction(101, 55), motionLine(runs), faction(101, 30)], 10);
    const base = layout(first);
    const colours = dots(first, base, 'plot:100').map(([, , colour]) => colour);
    for (const fraction of [.25, .5, .75]) {
      const moving = playbackLineFrame(first, next, base, fraction)!;
      const shown = dots(first, moving.layout, 'plot:100', moving);
      assert.ok(shown.some(([x, y]) => Math.abs(x - moving.layout.toX(100)) < 1e-9 && Math.abs(y - base.toY(50)) < 1e-9), `fraction ${fraction}`);
      assert.deepEqual(shown.map(([, , colour]) => colour), colours, 'crosshair dots keep the series order');
    }
    const missing = motionChart(100, [faction(100, null), motionLine(runs, 1), faction(100, 30)], 10);
    const unread = playbackLineFrame(missing, next, layout(missing), .5)!;
    assert.ok(dots(missing, unread.layout, 'plot:100', unread).every(([, y]) => Math.abs(y - base.toY(50)) > 1e-9));
    const replaced = layout(next);
    assert.ok(dots(next, replaced, 'plot:100').every(([, y]) => Math.abs(y - replaced.toY(50)) > 1e-9 && Math.abs(y - replaced.toY(55)) > 1e-9));
  });

  it('takes the painted hit across a moving boundary for the same recorded reading and holds it for another', async () => {
    const kind = 'worker-moving-marker-hover';
    const history = [{ firstHour: 0, lastHour: 100, value: 30 }, { firstHour: 101, lastHour: 101, value: 80 }, { firstHour: 102, lastHour: 102, value: 50 }];
    registerFamilyProjection({
      kind, family: 'time-chart', playback: () => true,
      project: view => ({ ...motionChart(view.hour, [motionLine(history, view.hour - 99)], 10), markers: [{ id: 'm', hour: 95, title: 'Marker' }] }),
    }, 'main');
    type Shown = { readonly layout: { readonly base: ReturnType<typeof layout> }; readonly moving?: NonNullable<ReturnType<typeof playbackLineFrame>> };
    let shown: Shown | null = null;
    const chart: typeof timeChartLane = {
      ...timeChartLane,
      paint(ctx, frame) {
        shown = frame as unknown as Shown;
        return timeChartLane.paint(ctx, frame);
      },
    };
    await withLane(async f => {
      f.mountLine(kind, 1);
      for (const hour of [100, 101, 102]) f.record(hour, { value: hour });
      f.clock(100, 1);
      await f.request(100, 1);
      const first = f.presented.at(-1)!.entries[0]!;
      await f.request(100, 1, 1, true);
      f.tick(0);
      await f.drain();
      const at = async (position: number) => {
        f.clock(position, 1);
        f.tick(0);
        await f.drain();
        f.tick(0);
        const frame = shown as Shown | null;
        assert.ok(frame?.moving, `a fractional frame at ${position}`);
        return { recorded: frame.layout.base.markers[0]!.x, painted: frame.moving.layout.markers[0]!.x, y: frame.layout.base.baseY + 1 };
      };
      const crossing = await at(100.5);
      assert.ok(Math.abs(crossing.recorded - crossing.painted) > 11);
      f.lane.pointer(1, 0, [crossing.painted, crossing.y], first.id);
      assert.equal(f.hits.at(-1), 'marker:0@95');
      f.lane.pointer(1, 0, [crossing.recorded, crossing.y], first.id);
      assert.match(String(f.hits.at(-1)), /^plot:/);

      const later = await at(101.5);
      f.lane.pointer(1, 0, [later.painted, later.y], first.id);
      assert.equal(f.hits.at(-1), null);
    }, Infinity, false, (wake, options) => createLaneView(chart, wake, options));
  });

  it('holds an otherwise joined append without positive head proof', () => {
    const first = motionLine(runs, 1);
    const next = { ...motionLine(runs), headProof: undefined };
    assert.equal(appendedLineValue(first, next, 100), null);
  });

  it('holds an answered append when the successor reclassifies the recorded prefix as partial', () => {
    const first = motionLine(runs, 1);
    const next = motionLine(runs);
    const partial = [{ firstHour: 100, lastHour: 100, reason: 'Partial reading' }];
    for (const corrected of [
      { ...next, partialSpans: partial },
      { ...next, bounded: { ...next.bounded!, partial: createBoundedSlice(partial, partial.length) } },
    ]) assert.equal(appendedLineValue(first, corrected, 100), null);
  });

  it('holds a broken tip under the moving axis and cuts when ranked membership or order changes', () => {
    const first = motionChart(100, [motionLine(runs, 1), motionLine(runs, 1, false, 'B')]);
    const next = motionChart(101, [motionLine([runs[0]!, { ...runs[1]!, breakBefore: true }]), motionLine(runs, 2, false, 'B')]);
    const base = layout(first);
    const shown = playbackLineFrame(first, next, base, .5)!;
    assert.equal(shown.layout.xDomain[1], 100.5);
    assert.equal(shown.lines[0]?.tipY, null);
    assert.equal(shown.lines[1]?.tipY, base.toY(80));
    assert.equal(playbackLineFrame(first, { ...next, series: next.series.slice(1) }, base, .5), null);
    assert.equal(playbackLineFrame(first, { ...next, series: [...next.series].reverse() }, base, .5), null);
    assert.equal(playbackLineFrame(first, { ...next, hour: 102 }, base, .5), null);
  });

  it('holds a single-country Command power tip across a same-tag holder change', () => {
    const options = {
      tags: ['GER'], extent: [0, 120] as const, gaps: [], surface: TEST_THEME.surface, showCeiling: false,
      settings: { ...DEFAULT_POWER_SETTINGS, area: false },
      holders: { GER: [{ tag: 'GER', countryId: 1, firstHour: 0, lastHour: 100 }, { tag: 'GER', countryId: 2, firstHour: 101, lastHour: 120 }] },
    };
    const model = (hour: number) => commandPowerProjection.project(createBoundedReadView({
      hour,
      panels: new Map([['main', { decimals: 0, states: [{ country: 'GER', run: { valueRaw: hour === 100 ? '30' : '80' } }] }]]),
      series: new Map([['main', new Map([['GER', motionLine(runs, 1).bounded!]])]]),
    }), options);
    const first = model(100);
    const next = model(101);
    const shown = playbackLineFrame(first, next, layout(first), .5)!;
    assert.equal(shown.lines[0]?.tipY, null);
  });

  it('holds a joined tip with no position on the current logarithmic scale', () => {
    for (const value of [0, -10]) {
      const history = [runs[0]!, { ...runs[1]!, value }];
      const yAxis = { format: 'number' as const, log: true, min: 1, max: 100 };
      const first = { ...motionChart(100, [motionLine(history, 1)]), yAxis };
      const next = { ...motionChart(101, [motionLine(history)]), yAxis };
      const base = layout(first);
      assert.equal(base.logShown, true);
      assert.equal(playbackLineFrame(first, next, base, .5)?.lines[0]?.tipY, null);
    }
  });

  it('resolves the same marker hit and crosshair after an earlier marker slides out', () => {
    const first = { ...motionChart(100, [motionLine(runs, 1)], 10), markers: [
      { id: 'a', hour: 90, title: 'First' }, { id: 'b', hour: 92, title: 'Second' },
      { id: 'c', hour: 99, title: 'Third' },
    ] };
    const next = { ...motionChart(101, [motionLine(runs)], 10), markers: first.markers };
    const base = layout(first);
    const moving = playbackLineFrame(first, next, base, .5)!;
    const binding = { family: 'time-chart', kind: first.kind, options: {}, sources: {}, scrollTop: 0, extent: first.extent, width: 720, height: 270 } satisfies TimeChartBinding;
    const surface = { width: 720, height: 270, dpr: 1 };
    const canvas = makeRecordingCanvas();
    const ctx = canvas.canvas.getContext('2d')!;
    const frame = { layout: timeChartLane.layout(first, binding, surface, TEST_THEME, ctx, 100, { previous: null, now: 0, speed: 1 }), moving, surface, theme: TEST_THEME };
    const x = moving.layout.toX(92);
    const key = timeChartLane.hit(frame as never, [x, base.baseY + 1]);
    assert.equal(key, 'marker:1@92');
    assert.equal(timeChartLane.tooltip(frame as never, key, false)?.hour, 92);
    drawTimeChart(ctx, first, moving.layout, TEST_THEME, key, 1, null, undefined, { playback: moving });
    const ops = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
    const crosshair = ops.find(op => op.op === 'moveTo' && op.args[1] === base.top - 2
      && Math.abs(Number(op.args[0]) - x) <= 1);
    assert.ok(crosshair, 'the marker crosshair is at the transformed hour 92');
  });

  it('paints and inspects the surviving member of a marker group at DPR 2', () => {
    const hour = 1000;
    const history = [{ firstHour: 0, lastHour: hour, value: 30 }, { firstHour: hour + 1, lastHour: hour + 1, value: 80 }];
    const first = { ...motionChart(hour, [motionLine(history, 1)], 800), markers: [
      { id: 'a', hour: 200, title: 'First' }, { id: 'b', hour: 201, title: 'Second' },
    ] };
    const next = { ...motionChart(hour + 1, [motionLine(history)], 800), markers: first.markers };
    const base = layout(first);
    assert.deepEqual(base.markers[0]?.members?.map(mark => mark.id), ['a', 'b']);
    const moving = playbackLineFrame(first, next, base, .5, null, 2)!;
    const x = moving.layout.toX(201);
    const key = hitTestTimeChart(first, moving.layout, [x, base.baseY + 1]);
    assert.equal(key, 'marker:0@201');
    const tooltip = deriveTimeChartTooltip(first, moving.layout, key);
    assert.equal(tooltip?.hour, 201);
    assert.deepEqual(tooltip?.payload?.items?.filter(item => item.strong).map(item => item.label), ['Second']);
    assert.equal(hitTestTimeChart(first, moving.layout, [x, base.baseY + 1], moving), null, 'a replaced group representative holds without a hit');
    const canvas = makeRecordingCanvas();
    drawTimeChart(canvas.canvas.getContext('2d')!, first, moving.layout, TEST_THEME, key, 2, null, undefined, { playback: moving });
    const ops = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
    assert.ok(ops.some(op => op.op === 'moveTo' && op.args[0] === x && op.args[1] === base.markers[0]!.y - base.markers[0]!.size / 2));
    assert.ok(ops.some(op => op.op === 'moveTo' && Math.abs(Number(op.args[0]) - x) <= 1 && op.args[1] === base.top - 2));
  });

  it('fits another recorded tick when the first label slides into the gutter', () => {
    const first = motionChart(100, [motionLine(runs, 1)], 4);
    const next = motionChart(101, [motionLine(runs)], 4);
    const original = layout(first);
    const base = {
      ...original, small: true, plotWidth: 100, playheadX: original.left + 100,
      toX: (hour: number) => original.left + (hour - 96) * 25,
      rawAxisTicks: [{ hour: 96.8, label: 'Earlier', major: true }, { hour: 98, label: 'Later', major: true }],
    };
    const labels = (when: typeof base, playback?: NonNullable<ReturnType<typeof playbackLineFrame>>) => {
      const canvas = makeRecordingCanvas();
      drawTimeChart(canvas.canvas.getContext('2d')!, first, when, TEST_THEME, null, 1, null, undefined, { playback });
      const ops = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
      return ops.flatMap(op => op.op === 'fillText' && op.args[2] === when.axisY + 12 ? [op.args[0]] : []);
    };
    assert.deepEqual(labels(base), ['Earlier']);
    const moving = playbackLineFrame(first, next, base, .75)!;
    assert.deepEqual(labels({ ...base, ...moving.layout, rawAxisTicks: base.rawAxisTicks }, moving), ['Later']);
  });

  it('withholds tomorrow’s tick throughout the first hour of a branch', () => {
    const tomorrow = engineHour({ year: 1936, month: 1, day: 2, hour: 1 })!;
    const hour = tomorrow - 1;
    const readings = [{ firstHour: hour, lastHour: hour, value: 30 }, { firstHour: tomorrow, lastHour: tomorrow, value: 80 }];
    const model = (at: number) => ({ ...motionChart(at, [motionLine(readings, at - hour + 1)]), extent: [hour, tomorrow] as const });
    const first = model(hour);
    const next = model(tomorrow);
    const base = layout(first);
    assert.deepEqual(base.xDomain, [hour, tomorrow]);
    assert.ok(base.rawAxisTicks.some(tick => tick.hour === tomorrow));
    for (const fraction of [.01, .25, .5, .75, .99]) {
      const moving = playbackLineFrame(first, next, base, fraction);
      assert.ok(moving);
      assert.ok(moving.layout.rawAxisTicks.every(tick => tick.hour <= hour), `fraction ${fraction}`);
    }
    assert.ok(layout(next).rawAxisTicks.some(tick => tick.hour === tomorrow));
  });

  for (const [label, dpr, compatible] of [
    ['below the pixel threshold', 1, true],
    ['across a series change', 2, false],
    ['with a moving interval', 2, true],
  ] as const) it(`reuses the worker’s recorded layout and visible lines ${label}`, async () => {
    const hour = 20_000;
    const outside = hour - 1_000;
    let reads = 0;
    let vertices = 0;
    let layouts = 0;
    let artPaints = 0;
    let runReads = 0;
    let transformed = 0;
    let spanReads = 0;
    let paints = 0;
    const runs = Array.from({ length: hour + 2 }, (_, i) => ({
      firstHour: i, lastHour: i, value: 30 + i % 20,
    }));
    const raw = new Proxy(runs, {
      get(target, key, receiver) {
        if (typeof key === 'string' && /^\d+$/.test(key)) {
          runReads++;
          if (Number(key) < outside) reads++;
        }
        return Reflect.get(target, key, receiver);
      },
    });
    const missingSpans = new Proxy(Array.from({ length: 1_999 }, (_, i) => ({
      firstHour: i * 10, lastHour: i * 10 + 3, reason: 'Not recorded',
    })), {
      get(target, key, receiver) {
        if (typeof key === 'string' && /^\d+$/.test(key)) spanReads++;
        return Reflect.get(target, key, receiver);
      },
    });
    const kind = `worker-bounded-line-hour-cache-${dpr}`;
    const flag = { art: readyArt('art://recorded-line-cache', { frame: defaultArtFrame(20, 13) }) };
    registerFamilyProjection({
      kind, family: 'time-chart', playback: () => true,
      project(view) {
        const panel = view.panel<{ readonly value: number }>('s');
        const line = motionLine(runs, view.hour + 1);
        const bounded = { ...line.bounded!, runs: createBoundedSlice(raw, view.hour + 1) };
        const rendered = { ...line, bounded, missingSpans, headValue: panel?.value, endLabel: { ...line.endLabel!, flag } };
        if (!compatible && view.hour > hour) rendered.color = '#66aa33';
        return motionChart(view.hour, [rendered], 720);
      },
    }, 'main');
    const chart: typeof timeChartLane = {
      ...timeChartLane,
      layout(...args) {
        const made = timeChartLane.layout(...args);
        const base = made.base;
        if (!base || made.model.hour < hour) return made;
        layouts++;
        assert.equal(base.plotWidth * dpr < 720, dpr === 1);
        return { ...made, base: { ...base, toX(at: number) {
          transformed++;
          if (at < outside) vertices++;
          return base.toX(at);
        } } };
      },
      paint(ctx, frame) {
        paints++;
        if (frame.art.resolve(flag.art).status === 'ready') artPaints++;
        return timeChartLane.paint(ctx, frame);
      },
    };
    await withLane(async f => {
      f.mountLine(kind, dpr);
      f.record(hour - 1, { value: runs[hour - 1]!.value });
      f.clock(hour - 1, 1, 1, true);
      await f.request(hour - 1, 1, 1, false, true);
      f.tick(0);
      await f.drain();
      reads = 0;
      f.record(hour, { value: runs[hour]!.value });
      paints = spanReads = 0;
      f.tick(1000);
      await f.drain();
      const scans = () => ({ layouts, reads, vertices });
      const recorded = { layouts: 1, reads: outside, vertices: outside };
      assert.deepEqual(scans(), recorded, 'exact recorded hour');
      const heldCounts = () => ({ paints, layouts, runReads, transformed, spanReads });
      const recordCounts = heldCounts();
      assert.equal(paints, 1, 'one paint at the recorded hour');

      if (dpr === 1 || !compatible) {
        for (const elapsed of [100, 100, 100]) {
          f.tick(elapsed);
          await f.drain();
          assert.deepEqual(heldCounts(), recordCounts, 'held frames without a successor');
        }
        f.record(hour + 1, { value: runs[hour + 1]!.value });
        for (const elapsed of [100, 100, 100]) {
          f.tick(elapsed);
          await f.drain();
          assert.deepEqual(heldCounts(), recordCounts, 'held frames after the successor arrives');
        }
        assert.ok(spanReads > 0 && spanReads < 100, `exact paint read ${spanReads} of ${missingSpans.length} missing spans`);
        await f.request(hour, 1, 1, false, true);
        await f.request(hour, 1, 1, true, true);
        f.lane.pointer(1, 0, [100, 100], undefined, true);
        assert.ok(f.hits.at(-1), 'a pointer over the held plot has an installed hit');
        const hoverCounts = heldCounts();
        f.tick(100);
        await f.drain();
        assert.deepEqual(heldCounts(), hoverCounts, 'a stationary pointer does no history work on a held frame');
        f.lane.pointer(1, 0, null);
        f.tick(300);
        await f.drain();
        assert.equal(paints - hoverCounts.paints, 1, 'one paint at the next hour');
        assert.deepEqual(scans(), { layouts: 2, reads: 2 * outside, vertices: 2 * outside }, 'next recorded hour');
        const nextSpans = spanReads - hoverCounts.spanReads;
        assert.equal(runReads - hoverCounts.runReads, 20_004, 'next recorded hour reads');
        assert.equal(transformed - recordCounts.transformed, 20_179, 'next recorded hour transforms');
        assert.ok(nextSpans > 0 && nextSpans < 100, `next paint read ${nextSpans} of ${missingSpans.length} missing spans`);

        const nextCounts = heldCounts();
        const nextScans = scans();
        f.finishArtwork();
        await f.drain();
        f.tick(100);
        await f.drain();
        assert.ok(artPaints > 0);
        assert.equal(paints - nextCounts.paints, 1, 'artwork repaints the held reading');
        assert.deepEqual(scans(), nextScans, 'artwork uses visible geometry');
        assert.equal(runReads, nextCounts.runReads, 'artwork reads no runs');
        const artSpans = spanReads - nextCounts.spanReads;
        assert.ok(artSpans > 0 && artSpans < 100, `artwork repaint read ${artSpans} of ${missingSpans.length} missing spans`);
        return;
      }

      assert.ok(spanReads > 0 && spanReads < 100, `exact paint read ${spanReads} of ${missingSpans.length} missing spans`);

      f.record(hour + 1, { value: runs[hour + 1]!.value });
      f.tick(100);
      assert.deepEqual(scans(), recorded, 'pending successor');
      assert.deepEqual(heldCounts(), recordCounts, 'pending successor keeps the recorded pixels');
      await f.drain();
      const preparedSpans = spanReads;
      f.tick(100);
      assert.equal(f.served.at(-1)?.changed, 1, 'the prepared successor draws a fractional picture');
      assert.deepEqual(scans(), recorded, 'first fractional paint');
      assert.ok(spanReads > preparedSpans && spanReads - preparedSpans < 100, 'fractional paint finds visible missing spans by index');
      await f.drain();

      f.record(hour + 1, { value: runs[hour + 1]!.value, key: 'revised successor' });
      f.tick(100);
      await f.drain();
      f.tick(0);
      assert.equal(f.served.at(-1)?.changed, 1, 'the replacement successor draws a fractional picture');
      assert.deepEqual(scans(), recorded, 'revised successor');

      f.finishArtwork();
      await f.drain();
      f.tick(100);
      await f.drain();
      f.tick(100);
      assert.ok(artPaints > 0);
      assert.equal(f.served.at(-1)?.changed, 1, 'the art revision still draws the fractional picture');
      assert.deepEqual(scans(), recorded, 'art revision');

      f.bindLine(kind, 3);
      await f.request(hour, 1, 1, true, true);
      f.tick(100);
      await f.drain();
      assert.deepEqual(scans(), recorded, 'replacement renderer');
    }, Infinity, false, (wake, options) => createLaneView(chart, wake, options));
  });

  it('starts a displaced end-label leader at the moving recorded dot', () => {
    const first = motionChart(100, [motionLine(runs, 1), motionLine(runs, 1, false, 'B')], 3);
    const next = motionChart(101, [motionLine(runs), motionLine(runs, 2, false, 'B')], 3);
    const base = layout(first);
    const moving = playbackLineFrame(first, next, base, .5)!;
    const label = base.endLabels.find(item => item.hasLeader);
    assert.ok(label);
    const canvas = makeRecordingCanvas();
    drawTimeChart(canvas.canvas.getContext('2d')!, first, moving.layout, TEST_THEME, null, 1, null, undefined, { playback: moving });
    const ops = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
    const leader = ops.findIndex(op => op.op === 'lineTo' && op.args[0] === label.x - 3 && op.args[1] === label.y);
    assert.ok(leader >= 1);
    assert.deepEqual(ops[leader - 1]!.args, [moving.layout.toX(100) + 4, base.toY(30)]);
  });

  it('draws indexed line and missing-span geometry only around the visible window', () => {
    const hour = 20_000;
    const window = 24;
    let painting = false;
    let runReads = 0;
    const runs = new Proxy(Array.from({ length: hour + 2 }, (_, hour) => ({
      firstHour: hour, lastHour: hour, value: 30 + hour % 20,
    })), {
      get(target, key, receiver) {
        if (painting && typeof key === 'string' && /^\d+$/.test(key)) {
          runReads++;
          assert.ok(Number(key) >= hour - window - 1, `read historical run ${key}`);
        }
        return Reflect.get(target, key, receiver);
      },
    });
    let spanReads = 0;
    const spans = new Proxy(Array.from({ length: 3_000 }, (_, i) => ({
      firstHour: i * 6, lastHour: i * 6 + 1, reason: 'Not recorded',
    })), {
      get(target, key, receiver) {
        if (typeof key === 'string' && /^\d+$/.test(key)) spanReads++;
        return Reflect.get(target, key, receiver);
      },
    });
    const model = (at: number) => motionChart(at, [{ ...motionLine(runs, at + 1), missingSpans: spans }], window);
    const first = model(hour);
    const next = model(hour + 1);
    const base = layout(first);
    const canvas = makeRecordingCanvas();
    drawTimeChart(canvas.canvas.getContext('2d')!, first, base, TEST_THEME, null, 1);
    spanReads = 0;
    painting = true;
    assert.equal(sampleLinePlayback(first, next, base, .1), null, 'an unprepared fractional paint does not read history');
    assert.equal(runReads, 0);
    assert.ok(prepareLinePlayback(first, next, base));
    assert.equal(runReads, 1, 'preparation reads only the newly closed run');
    for (const fraction of [.1, .5, .9]) {
      const moving = sampleLinePlayback(first, next, base, fraction)!;
      let vertices = 0;
      const visible = { ...moving.layout, toX(at: number) {
        assert.ok(at >= hour - window - 1 && at <= moving.hour, `transformed historical hour ${at}`);
        vertices++;
        return moving.layout.toX(at);
      } };
      drawTimeChart(canvas.canvas.getContext('2d')!, first, visible, TEST_THEME, null, 1, null, undefined, { playback: moving });
      assert.ok(vertices >= window && vertices < window * 2, `transformed ${vertices} hours`);
    }
    assert.equal(runReads, 1, 'the first and subsequent fractional paints read no runs');
    assert.ok(spanReads < 100, `indexed lookups visited ${spanReads} of ${spans.length} spans`);
  });
});

describe('registered timeline playback', () => {
  for (const entry of TIMELINE_VIEWS) {
    const view = normalizeView(entry.view);
    it(`${entry.kind}/${view} produces an interpolated frame from its projection`, async () => {
      const { projection } = await entry.loadSpec();
      assert.equal(typeof projection.playback, 'function');
      registerFamilyProjection(projection, view);
      const options = {
        firstHour: TIMELINE_FIRST, branchFirstHour: TIMELINE_FIRST, surface: TEST_THEME.surface,
        view, colourBy: 'war', countryTag: 'GER', reference: '1', category: '', showEnded: true, iconsOnBars: true,
        order: entry.kind === 'factions' ? 'founded' : 'first', members: 'joined', subjects: 'since',
        selected: null, kinds: null, holders: null, membership: null, countryReason: null, styles: {}, shared: {},
        tags: ['GER'], unobserved: [], folders: '', levelNames: true,
      };
      const binding: FamilyTimelineBinding = {
        family: 'timeline', kind: entry.kind, view, options, sources: {}, width: 900, height: 340,
        scrollTop: 0, expanded: {}, pauseFlush: 0, theme: TEST_THEME, selectedKey: null, focusedKey: null,
      };
      const lane = createLaneView(timelineLane, () => {});
      assert.equal(lane.playbackEligible?.(1, binding), true);
      assert.equal(lane.playbackEligible?.(1, { ...binding, reducedMotion: true }), false);
      const identity = datedIdentity({ GER: [{ from: TIMELINE_FIRST, name: 'Fixture country' }], ITA: [{ from: TIMELINE_FIRST, name: 'Fixture neighbour' }] });
      const model = (hour: number, incomplete = false): TimelineModel => projection.project(createBoundedReadView({
        hour, identity, panels: timelineFixture(entry.kind, hour, incomplete),
      }), options);
      const anchor = entry.kind === 'civil-wars' ? TIMELINE_HOUR + 2 : TIMELINE_HOUR;
      const first = model(anchor);
      const next = model(anchor + 1);
      const surface = { width: binding.width, height: binding.height, dpr: 1 };
      const measure = makeRecordingCanvas().canvas.getContext('2d')!;
      const layout = (model: TimelineModel) => timelineLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 1 });
      assert.ok(first.lanes.some(lane => lane.spans.some(span => span.open)), 'the production projection supplies an open span');
      const moving = timelineLane.playback!.frame({
        binding, theme: TEST_THEME, model: first, layout: layout(first), hour: first.hour,
      } as never, next, .5, () => layout(next), true);
      assert.ok(moving, 'compatible proven readings interpolate');
      assert.equal(moving.model, first, 'the current recorded model is kept intact');
      if (entry.kind === 'research') {
        const slots: ResearchSlotsReply = {
          tag: 'GER', readHour: anchor, missing: 'Research slots were not recorded', slots: [],
          grants: { nextId: null, grants: [], unavailable: null }, warnings: [],
        };
        const missingSlots = (hour: number) => projection.project(createBoundedReadView({
          hour, identity, panels: new Map([...timelineFixture('research', hour), ['slots', slots]]),
        }), options);
        const missing = missingSlots(anchor);
        const nextMissing = missingSlots(anchor + 1);
        assert.deepEqual(missing.notes, [`Head: ${slots.missing}`]);
        assert.ok(timelineLane.playback!.frame({
          binding, theme: TEST_THEME, model: missing, layout: layout(missing), hour: missing.hour,
        } as never, nextMissing, .5, () => layout(nextMissing), true) === null, 'a complete history does not animate when the slots reading reports missing');
      }
      if (entry.kind === 'factions') {
        const partial = model(anchor, true);
        assert.equal(partial.incomplete, true);
        assert.deepEqual(partial.unobserved, [], 'independent roster coverage');
        assert.equal(timelineLane.playback!.frame({
          binding, theme: TEST_THEME, model: partial, layout: layout(partial), hour: partial.hour,
        } as never, partial, .5, () => layout(partial), true), null);
      }
    });
  }
});

const flowIdentity = (options?: Parameters<typeof flowIdentitySnapshot>[1]) =>
  createSnapshotIdentityProvider(IdentityIndex.fromSnapshot(flowIdentitySnapshot('fixture', options)));
const flowRead = (hour: number, reply: ReturnType<typeof flowReply>, identity = flowIdentity()) =>
  createBoundedReadView({ hour, identity, panels: new Map([['main', reply]]) });

function tableMotionFrame(from: TableModel, to: TableModel, sort: string, expanded?: Readonly<Record<string, boolean>>) {
  const surface = { width: 900, height: 240, dpr: 1 };
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  const binding: FamilyTableBinding = {
    family: 'table', kind: 'test', options: {}, sources: {}, ...surface, theme: TEST_THEME, scrollLeft: 0, scrollTop: 0,
    settings: tableDefaults(from.columns, { density: 'normal', sort: { column: sort, direction: 'descending' } }),
    expanded,
  };
  const layoutOf = (model: TableModel) => tableLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 0 });
  const frame = { model: from, layout: layoutOf(from), binding, surface, theme: TEST_THEME } as Parameters<typeof tableLane.paint>[1];
  return tableLane.playback!.frame(frame, to, .5, () => layoutOf(to), true);
}

function readTableMotion(from: TableModel, to: TableModel, sort: string) {
  const moving = tableMotionFrame(from, to, sort);
  return moving && (moving as typeof moving & { playbackFills: TablePlaybackFills }).playbackFills.shapes;
}

it('Fuel consumption bars move behind their exact amounts for the same holder and hold on a negative demand', () => {
  const options = { tag: 'GER', mode: 'consumption', digits: 1, branchId: '1' } as const;
  const at = (hour: number, raws: readonly [string | null, string | null, string | null], holder = 'country:holder:1:1') =>
    fuelAccountingTableProjection.project(createBoundedReadView({
      hour,
      identity: { resolve: (kind, key) => ({
        kind, key, holder: { status: 'ready', value: key }, name: { status: 'ready', value: key },
        countryHolderKey: holder, validInterval: [0, Infinity], nextChangeAt: Infinity,
      }) },
      panels: new Map([['fuel', {
        consumerNames: ['Army', 'Air Force', 'Navy'], warnings: [], consumptionMissing: null,
        consumption: { nativeDailyRaw: raws, knownDailyRaw: raws, positiveDailyRaw: raws, reasons: [null, null, null] },
      }]]),
    }), options);
  assert.equal(fuelAccountingTableProjection.playback?.(options), true);
  const from = at(100, ['100000', '50000', '200000']);
  const moving = tableMotionFrame(from, at(101, ['300000', '50000', '200000']), 'amount');
  assert.ok(moving, 'the consumption bars move');
  const army = (moving as typeof moving & { playbackFills: TablePlaybackFills }).playbackFills.columns.get('amount')?.get('0');
  assert.ok(army && army[0] < army[1], 'the army bar grows toward the next reading');
  assert.ok(!tableMotionFrame(from, at(101, ['300000', '50000', '200000'], 'country:holder:1:2'), 'amount'), 'a new holder holds');
  assert.ok(!tableMotionFrame(from, at(101, ['-300000', '50000', '200000']), 'amount'), 'a negative native demand holds');
  assert.ok(!tableMotionFrame(from, at(101, [null, '50000', '200000']), 'amount'), 'a missing family holds');
});

it('Generals slides on Skill and holds a win-rate split when the dated holder changes', () => {
  const at = (hour: number, won: number, identity = flowIdentity(), skill = 3) => {
    const leader = {
      reference: '1', name: 'Leader', portrait: { image: null, missing: 'No portrait' },
      role: { owner: 'FRA', kind: 1, category: 0, rank: 'General', attributeNames: [null, null, null, null], maximumSkill: 9 },
      skill, components: [3, 3, 3, 3], traits: [], traitDates: [], firstSeenHour: 100, fought: 4, won, lost: 4 - won,
    } satisfies UnitLeadersReply['leaders'][number];
    const reply: UnitLeadersReply = {
      leaders: [leader, { ...leader, reference: '2', name: 'Peer', skill: 4, won: 2, lost: 2 }],
      traits: [], withheld: [], missing: null, battlesPartialFrom: null, resultsMissing: 'Results not recorded',
      skillIcons: { land: [], navy: [] }, warnings: [],
    };
    return generalsProjection.project(createBoundedReadView({ hour, identity, panels: new Map([['main', reply]]) }),
      { filter: { passing: null, unrecorded: [], bounds: [] }, kind: 'land' });
  };
  const from = at(100, 1), to = at(101, 3);
  const replaced = at(101, 3, flowIdentity({ replace: true }));
  assert.deepEqual(replaced.rows[0]!.cells.country, to.rows[0]!.cells.country, 'the recorded appearance stays equal');
  const movement = readTableMotion(from, to, 'winRate');
  assert.ok(movement && movement.has('winRate'));
  const ranked = tableMotionFrame(from, at(101, 3, flowIdentity(), 5), 'skill');
  assert.ok(ranked && ranked.hitFollowsPaint);
  assert.equal(readTableMotion(from, replaced, 'winRate'), null);
  assert.equal(readTableMotion(from, at(101, 3, flowIdentity({ unresolved: true })), 'winRate'), null);
});

function generalsTieReading(hour: number, won: number, partial = false, skill = 3) {
  const leader = (reference: string, wins: number): UnitLeadersReply['leaders'][number] => ({
    reference, name: `Leader ${reference}`, portrait: { image: null, missing: 'No portrait' },
    role: { owner: 'FRA', kind: 1, category: 0, rank: 'General', attributeNames: [null, null, null, null], maximumSkill: 9 },
    skill: 3, components: [3, 3, 3, 3], traits: [], traitDates: [], firstSeenHour: 100, fought: 4, won: wins, lost: 4 - wins,
  });
  const changing = { ...leader('1', won), skill }, peer = leader('2', 2);
  const reply: UnitLeadersReply = {
    leaders: skill > 3 || won > 2 ? [changing, peer] : [peer, changing], traits: [], withheld: [], missing: null,
    battlesPartialFrom: partial ? hour : null, resultsMissing: 'Results not recorded', skillIcons: { land: [], navy: [] }, warnings: [],
  };
  const model = generalsProjection.project(createBoundedReadView({ hour, identity: flowIdentity(), panels: new Map([['main', reply]]) }),
    { filter: { passing: null, unrecorded: [], bounds: [] }, kind: 'land' });
  return { ...model, columns: model.columns.filter(column => column.key === 'commander' || column.key === 'skill') };
}

it('Generals slides an equal-Skill reversal only with a proven product tie-break', () => {
  const at = generalsTieReading;
  const from = at(100, 1);
  const slide = tableMotionFrame(from, at(101, 3), 'skill');
  assert.ok(slide && slide.hitFollowsPaint, 'recorded wins decide the tied Skill order');
  for (const [start, end] of [[at(100, 1, true), at(101, 3)], [from, at(101, 3, true)]] as const) {
    assert.equal(tableMotionFrame(start, end, 'skill'), false, 'hidden partial wins cut a tied reversal');
  }
});

it('Generals uses the tie-break proof from the hour with tied Skill', () => {
  const from = generalsTieReading(100, 1);
  const end = generalsTieReading(101, 1, true, 4);
  const moving = tableMotionFrame(from, end, 'skill');
  assert.ok(moving && moving.hitFollowsPaint, 'partial wins at the distinct-Skill reading cannot veto the earlier proven tie');
  const reverse = tableMotionFrame({ ...end, hour: 100 }, { ...from, hour: 101 }, 'skill');
  assert.ok(reverse && reverse.hitFollowsPaint, 'the same proof applies when the successor is the tied reading');
});

it('Division equipment cuts a tied reversal decided by a placeholder name', () => {
  const identity = datedIdentity({ GER: [{ from: 0, name: 'Germany', holderKey: 'recorded-holder' }] });
  const at = (hour: number, tankCount: number, name: string | null) => {
    const type = (key: string, count: number, recordedName: string | null): DivisionEquipmentReply['types'][number] => ({
      key, unclassified: false, archetype: key, name: recordedName, nameMissing: recordedName === null ? 'Equipment name unavailable' : null,
      heldRaw: String(count * 100_000), neededRaw: '2000000', filledRaw: String(count * 100_000), missingRaw: String((20 - count) * 100_000),
      divisionsShort: 1, unknownDivisions: 0, stockpileRaw: null, stockpileHour: null, variants: [], variantsMissing: null,
    });
    const data: DivisionEquipmentReply = {
      tag: 'GER', countFor: 'owner', missing: null, poolHour: hour, divisions: 1, divisionsShort: 1, unknownDivisions: 0,
      types: [type('artillery', 10, name), type('tanks', tankCount, 'Tanks')], templates: [], warnings: [],
    };
    return equipmentTypeProjection.project(createBoundedReadView({ hour, identity, panels: new Map([['main', data]]) }), { playBars: true });
  };
  const withNames = tableMotionFrame(at(100, 10, 'Artillery'), at(101, 11, 'Artillery'), 'held');
  assert.ok(withNames && withNames.hitFollowsPaint, 'recorded names prove the tied order');
  const withPlaceholder = tableMotionFrame(at(100, 10, null), at(101, 11, null), 'held');
  assert.ok(!withPlaceholder || !withPlaceholder.hitFollowsPaint);
});

it('cuts table share motion when otherwise matching rows exchange panes', () => {
  const columns = [{ key: 'share', label: 'Share', as: 'plain', offered: ['plain'], priority: 1, numeric: true, cellKind: 'share' }] as const;
  const at = (hour: number, swap = false): TableModel => ({
    hour, columns, rows: [], fillPlayback: { columns: [], shapeColumns: ['share'], structure: { fields: [] } },
    panes: ['First pane', 'Second pane'].map((key, index) => {
      const name = (index === 0) !== swap ? 'Alpha' : 'Beta';
      const value = knownValue(hour === 100 ? .25 : .75);
      return { key, title: { name: knownValue(key) }, rows: [{ key: name, name, cells: { share: { value, bar: { fraction: value } } } }] };
    }),
  });
  const start = at(100);
  assert.ok(readTableMotion(start, at(101), 'share'));
  assert.equal(readTableMotion(start, at(101, true), 'share'), null);
});

it('Trade flows uses proven resource maxima and dated partners for table tints', () => {
  const at = (hour: number, oil: number | null, steel: number, identity = flowIdentity(), gap?: string) => {
    const reply = flowReply(oil ?? 30);
    const unread = "A deal's daily delivery was not recorded at this hour";
    const [known, partner] = reply.incoming.links;
    if (oil === null || gap) reply.incoming = {
      ...reply.incoming, total: null, missing: gap ?? unread,
      links: [known!, { ...partner!, total: null, missing: oil === null ? unread : gap!,
        amounts: [{ part: 0, amount: oil === null ? null : String(oil) }, { part: 1, amount: String(steel) }] }],
    };
    reply.table = [{ partner: 1, cells: ['100', '100'], net: '200' },
      { partner: 2, cells: [oil === null ? null : String(oil), String(steel)], net: oil === null || gap ? null : String(oil + steel) }];
    if (oil !== null && !gap && oil + steel > 200) reply.table.reverse();
    return tradeTableProjection.project(flowRead(hour, reply, identity), {});
  };
  const from = at(100, 20, 20);
  const ranked = tableMotionFrame(from, at(101, 160, 70), 'net');
  assert.ok(ranked && ranked.hitFollowsPaint, 'the product’s ranking can slide without a local sort');
  const reversed = tableMotionFrame(at(100, 160, 70), at(101, -130, -70), 'net');
  assert.ok(!reversed || !reversed.hitFollowsPaint,
    'equal absolute net amounts need the product tie-break even with opposite signs');
  assert.deepEqual([...(readTableMotion(from, at(101, 60, 70), 'net') || new Map()).keys()], ['part:oil', 'part:steel']);
  assert.deepEqual([...(readTableMotion(from, at(101, null, 70), 'net') || new Map()).keys()], ['part:steel']);
  assert.equal(readTableMotion(at(100, null, 150), at(101, null, 200), 'net'), false,
    'a partner with unread net sets the changing steel maximum even when both orders agree');
  assert.equal(readTableMotion(from, at(101, null, 70, flowIdentity(), 'Some trade deals were not read'), 'net'), null);
  assert.equal(readTableMotion(from, at(101, 60, 70, flowIdentity({ replace: true })), 'net'), null);
});

it('War contribution moves the recorded shares in their panes and holds the side with an incomplete denominator', () => {
  const viewpointSide = ['GER', 'FRA'], opposingSide = ['ENG'];
  const wars: WarsReply = {
    branchId: '1', available: true, viewpoints: [], countryNames: [], unobserved: [], capitulationsUnobserved: [], warnings: [],
    wars: [{ id: '1', firstHour: 100, lastHour: 110, startedBy: false, endedBy: false, participants: [], capitulations: [],
      observations: [{ firstHour: 100, lastHour: 110, viewpointTag: 'GER', viewpointSide, opposingSide, attackersAreViewpoint: true,
        representative: null, name: { text: 'War', known: true, reason: null, key: null } }],
    }],
  };
  const side = (tags: string[], amounts: readonly number[], partial = false): WarMeasureSide => {
    const total = amounts.reduce((sum, amount) => sum + amount, 0);
    return { total: String(total), shareOfWar: null, partial,
      members: tags.map((tag, i) => ({
        tag, value: String(amounts[i]), shareOfSide: total > 0 ? amounts[i]! * 100 : null, shareOfWar: null, partial: false,
      })),
    };
  };
  const at = (hour: number, amounts: readonly number[], partial = false) => {
    const reply: WarContributionsReply = { branchId: '1', hour, available: true, missing: null, warnings: [], contributions: [{
      viewpointSide, opposingSide, participants: [], reason: null,
      measures: [
        { key: 'participation', viewpoint: side(viewpointSide, amounts, partial), opposing: side(opposingSide, [100]) },
        { key: 'occupation', viewpoint: side(viewpointSide, [0, 0]), opposing: side(opposingSide, [0]) },
      ],
    }] };
    return warContributionSidesProjection.project(createBoundedReadView({
      hour, identity: flowIdentity(), panels: new Map([['live', reply]]),
    }), { wars, saved: '1' });
  };
  const from = at(100, [75, 25]), to = at(101, [25, 75]);
  const ranked = tableMotionFrame(from, to, 'participation');
  assert.ok(ranked && ranked.hitFollowsPaint, 'compatible rows slide inside their own pane');
  const motion = readTableMotion(from, to, 'participation');
  assert.ok(motion);
  assert.deepEqual([...motion.get('participation')!.keys()].sort(), ['viewpoint:FRA', 'viewpoint:GER']);
  assert.equal(readTableMotion(from, at(101, [25, 75], true), 'participation'), false);
});

it('Operatives roster, Faction goals and Training queue move their recorded progress tracks', () => {
  const moved = (frame: ReturnType<typeof tableMotionFrame>, column: string, key: string) => {
    assert.ok(frame, `${column} ${key}`);
    const fill = (frame as typeof frame & { playbackFills: TablePlaybackFills }).playbackFills.columns.get(column)?.get(key);
    assert.ok(fill && fill[0] < fill[1], `${column} ${key} grows toward its next recorded width`);
  };
  for (const projection of [rosterProjection, factionGoalsProjection, trainingQueueProjection, electionsProjection, decisionsProjection, espionageLogProjection]) {
    assert.equal((projection.playback as ((options: unknown) => boolean) | undefined)?.({}), true, projection.kind);
  }


  const operative = (ratio: number | null, skill = 2) => ({
    id: '7', roster: 'GER', owner: { id: 1, tag: 'GER' }, name: 'Invented operative', unnamed: false, nameMissing: null, portrait: null, portraitMissing: 'No portrait',
    skill, experienceRaw: '0', experienceText: null, experienceRatio: ratio, experienceMissing: ratio === null ? 'Experience was not read' : null, experienceAtCap: false,
    assignment: 3, assignmentName: null, assignmentDuration: null, assignmentProgress: null, assignmentMissing: 'Mission not recorded', assignmentIcon: null, assignmentIconMissing: null,
    target: null, captured: false, capturer: null, capturedHour: null, traitsMissing: null, traits: [],
  });
  const roster = (hour: number, ...operatives: ReturnType<typeof operative>[]) => rosterProjection.project(createBoundedReadView({ hour, panels: new Map([['main', {
    artwork: [], operatives, unheld: [], agencyFeature: true, readHour: hour, missing: null, warnings: [],
  }]]) }), {});
  const before = roster(100, operative(.2));
  moved(tableMotionFrame(before, roster(101, operative(.3)), 'operative'), 'progress', JSON.stringify(['GER', '7']));
  assert.equal(tableMotionFrame(before, roster(101, operative(.05, 3)), 'operative'), null, 'a skill level gained cuts instead of sliding back');
  const unread = tableMotionFrame(before, roster(101, operative(null)), 'operative');
  assert.ok(!unread || !(unread as typeof unread & { playbackFills: TablePlaybackFills }).playbackFills.columns.get('progress')?.size, 'an unread progress holds');

  const goals = (hour: number, progress: number) => factionGoalsProjection.project(createBoundedReadView({ hour,
    panels: new Map([['main', {
      faction: '9', goalReason: null, membershipMissing: null, warnings: [],
      definitions: [{ token: 'conquest', name: 'Conquest and Domination', description: null, icon: null, category: null, categoryName: null, bands: [], reason: null }],
      goals: [{ key: 'goal:0', definition: 0, state: 'inProgress', ordinal: 0, unrecognisedStatus: null }],
    }]]),
    live: new Map([['main', valuesOf(new Map([[liveKey('goal:0', 'progress'), progress]]), 'Not in the answer')]]) }), {});
  moved(tableMotionFrame(goals(100, 40_000), goals(101, 45_000), 'goal'), 'progress', 'goal:0');

  const queue = (hour: number, training: string, maxTraining = '100000', needRaw = '100000000') => trainingQueueProjection.project(createBoundedReadView({ hour, panels: new Map([['main', {
    tag: 'GER', readHour: hour, missing: null, inTraining: 1, warnings: [],
    orders: [{
      order: '1', ordinal: 0, template: '5', templateName: 'Infantry 1940 A', templateMissing: null, icon: null, iconMissing: 'Template icon not recorded',
      amount: 1, priority: 1, priorityName: null, priorityMissing: null, location: 9, locationName: null, locationMissing: null,
      closed: false, exile: null, manpower: 10, manpowerNeeded: 10,
      divisions: [{ line: '197', ordinal: 0, name: '197. Infanterie-Division', nameMissing: null, trainingRaw: training, maxTrainingRaw: maxTraining,
        manpower: 10, manpowerNeeded: 10, manpowerMissing: null, maxManpower: 10, contributors: [], equipment: [],
        need: [{ archetype: 'infantry_equipment', name: 'Infantry equipment', needRaw, heldRaw: '50000000' }], needMissing: null,
        comparisonMissing: null, equipmentFillRaw: '50000', halted: false }],
    }],
  }]]) }), {});
  moved(tableMotionFrame(queue(100, '20000'), queue(101, '30000'), 'division', { 'order:1': true }), 'training', 'line:197');
  assert.equal(tableMotionFrame(queue(100, '20000'), queue(101, '30000', '200000'), 'division', { 'order:1': true }), null, 'a changed training maximum cuts');
  assert.equal(tableMotionFrame(queue(100, '20000'), queue(101, '20000', '100000', '200000000'), 'division', { 'order:1': true }), null, 'a changed equipment requirement cuts');
});

it('Decisions and Espionage operations move their day countdowns inside one paged window, and a changed timer or window cuts', () => {
  const fill = (frame: ReturnType<typeof tableMotionFrame>, column: string, key: string) =>
    frame ? (frame as typeof frame & { playbackFills: TablePlaybackFills }).playbackFills.columns.get(column)?.get(key) : undefined;
  const decision = (days: number): ScriptPageRow => ({
    key: 'd-run', hour: 104, observed: 104, live: true, status: 'active',
    occurrence: { id: 'd-run', opened: true, edges: [{
      row: { id: 'd-run-1', hour: 104, readHour: 104, nameHour: 104, exact: true, category: 'politics', kind: 'decisionSelected', tags: ['GER'],
        participants: ['GER', null], item: { token: 'dec_two', name: 'Mobilize', description: null, icon: null }, amount: null },
      costs: null, lifecycle: null, days, option: null,
    }] },
  });
  const decisions = (hour: number, days = 10, first = 10) => decisionsProjection.project(createBoundedReadView({ hour, rowWindow: { first, count: 1 },
    rows: new Map([['main', buildRowSourceFromHead('dec', { offset: '10', total: '40', rows: [decision(days)], missing: [] }, undefined, hour)!]]) }),
  { artwork: false, breaks: [] });
  const today = decisions(130);
  assert.ok(today.windowOffset! > 0 && today.totalRows! > today.rows.length, 'the decision sits inside a paged window');
  const tomorrow = decisions(today.nextChangeAt!);
  const timer = fill(tableMotionFrame(today, tomorrow, 'date'), 'timer', 'd-run');
  assert.ok(timer && timer[0] > timer[1], 'the time left shrinks toward the next recorded day');
  assert.equal(fill(tableMotionFrame(today, decisions(today.nextChangeAt!, 12), 'date'), 'timer', 'd-run'), undefined, 'a changed duration cuts');
  assert.equal(fill(tableMotionFrame(today, decisions(today.nextChangeAt!, 10, 11), 'date'), 'timer', 'd-run'), undefined, 'a moved window cuts');

  const operation = (durationDays: number) => ({
    key: 'op:100', hour: 240, exact: true, observed: 240, live: true, status: 'running' as const,
    owner: { tag: 'SOV', slot: 2, missing: null }, target: { tag: 'GER', slot: 1, missing: null },
    operationToken: 'operation_make_resistance_contacts', operationName: 'Make Resistance Contacts', operationMissing: null, icon: null, iconMissing: null,
    startHour: 240, firstSeen: 120, lastSeen: 480, endedHour: null, durationDays, preparationRatio: 100_000, phaseCount: 3, currentPhase: 0,
    assignedSlots: 2, autoRepeat: false, autoCommence: true, outcomeMissing: null, completion: null,
  });
  const operations = (hour: number, durationDays = 90, first = 10) => espionageLogProjection.project(createBoundedReadView({ hour, rowWindow: { first, count: 1 },
    rows: new Map([['main', buildRowSourceFromHead('ops', { branchId: '1', total: '40', offset: '10', live: '1', counts: [], operationTypes: [],
      rows: [operation(durationDays)], missing: [], nextChange: null, unavailable: null, warnings: [] }, undefined, hour)!]]) }),
  { artwork: false, selected: [] });
  const running = operations(300);
  assert.ok(running.windowOffset! > 0 && running.totalRows! > running.rows.length, 'the operation sits inside a paged window');
  const next = operations(running.nextChangeAt!);
  const progress = fill(tableMotionFrame(running, next, 'date'), 'progress', 'op:100');
  assert.ok(progress && progress[0] < progress[1], 'execution progress grows toward the next recorded day');
  assert.equal(fill(tableMotionFrame(running, operations(running.nextChangeAt!, 60), 'date'), 'progress', 'op:100'), undefined, 'a changed duration cuts');
  assert.equal(fill(tableMotionFrame(running, operations(running.nextChangeAt!, 90, 11), 'date'), 'progress', 'op:100'), undefined, 'a moved window cuts');
});

it('Equipment stockpile slides complete variant ranks and keeps collapsed type membership', () => {
  const identity = datedIdentity({ GER: [{ from: 0, name: 'Germany', holderKey: 'recorded-holder' }] });
  const known = (n: number) => ({ raw: String(n * 100_000), missing: null });
  const variant = (id: string, amount: number | null) => ({
    id, name: id, origin: null, stored: amount === null ? { raw: null, missing: 'Stored amount not recorded' } : known(amount),
    produced: known(0),
  });
  const type = (key: string, balance: number, variants: readonly ReturnType<typeof variant>[] = [], need = 10) => ({
    key, name: key, balance: known(balance), need: known(need), produced: known(balance + need), stored: known(10),
    share: balance / need, variants,
  });
  const at = (hour: number, rows: readonly ReturnType<typeof type>[]) => {
    const data = { hour, validUntil: hour, decimals: 5, warnings: [], rows, needMissing: null, rowsMissing: null };
    return stockpileProjection.project(createBoundedReadView({ hour, identity, panels: new Map([['main', data]]) }),
      { country: 'GER', layout: 'sum' });
  };
  const from = at(100, [type('Trucks', -8, [variant('A', 8), variant('B', 5)]), type('Tanks', -2)]);
  const reordered = [variant('B', 9), variant('A', 8)];
  const inside = tableMotionFrame(from, at(101, [type('Trucks', -8, reordered), type('Tanks', -2)]), 'equipment', { Trucks: true });
  assert.ok(inside && inside.hitFollowsPaint);
  const collapsed = tableMotionFrame(from, at(101, [type('Tanks', -8), type('Trucks', -2, reordered)]), 'equipment');
  assert.ok(collapsed && collapsed.hitFollowsPaint);
  const replaced = at(101, [type('Tanks', -8), type('Trucks', -2, [variant('A', 8), variant('C', 5)])]);
  const replacement = tableMotionFrame(from, replaced, 'equipment');
  assert.ok(!replacement || !replacement.hitFollowsPaint, 'replacing a hidden variant cuts the slide even when the count is unchanged');
  const tied = at(101, [type('Tanks', -4), type('Trucks', -8, reordered, 20)]);
  const tiedOrder = tableMotionFrame(from, tied, 'equipment');
  assert.ok(!tiedOrder || !tiedOrder.hitFollowsPaint, 'the product ties on share of need, not on the balance');
  assert.equal(tableMotionFrame(from, at(101, [type('Trucks', -8, [variant('B', 9), variant('A', null)]), type('Tanks', -2)]),
    'equipment', { Trucks: true }), false);
});

it('Equipment stockpile keeps a stationary bar moving when a tied reorder cuts', () => {
  const identity = datedIdentity({ GER: [{ from: 0, name: 'Germany', holderKey: 'recorded-holder' }] });
  const known = (amount: number) => ({ raw: String(amount * 100_000), missing: null });
  const type = (key: string, balance: number) => ({
    key, name: key, balance: known(balance), need: known(10), produced: known(balance + 10), stored: known(10),
    share: balance / 10, variants: [],
  });
  const at = (hour: number, rows: readonly ReturnType<typeof type>[]) => {
    const data = { hour, validUntil: hour, decimals: 5, warnings: [], rows, needMissing: null, rowsMissing: null };
    return stockpileProjection.project(createBoundedReadView({ hour, identity, panels: new Map([['main', data]]) }),
      { country: 'GER', layout: 'sum' });
  };
  const from = at(100, [type('Trucks', -4), type('Tanks', -4), type('Supplies', 2)]);
  const to = at(101, [type('Tanks', -5), type('Trucks', -4), type('Supplies', 4)]);
  const frame = tableMotionFrame(from, to, 'equipment');
  assert.ok(frame && !frame.hitFollowsPaint);
  const fills = (frame as typeof frame & { playbackFills: TablePlaybackFills }).playbackFills;
  const bar = fills.shapes?.get('net')?.get('Supplies');
  assert.ok(bar && bar.from[0]! < bar.to[0]!);
  assert.equal(fills.fraction, .5);
});

const projectFlow = (value: number, hour = 100, reply = flowReply(value), identity = flowIdentity()) =>
  tradeFlowProjection.project(flowRead(hour, reply, identity), {});
const flowLayout = (model: FlowModel) => layoutFlow(model, 480, 240);

function flowFrame(first: FlowModel, next: FlowModel, fraction = 0.5, layouts: readonly [FlowLayout, FlowLayout] = [flowLayout(first), flowLayout(next)], scrollTop = 0) {
  const [layout, endpoint] = layouts;
  return flowLane.playback!.frame({
    model: first, layout, theme: TEST_THEME, binding: { scrollTop }, surface: { height: 240 },
  } as never, next, fraction, () => endpoint, true);
}

function longFlow(count: number, amount: number, hour = 100): FlowModel {
  const model = projectFlow(30, hour);
  const node = model.left[0]!;
  const ribbon = model.ribbons[0]!;
  const left = Array.from({ length: count }, (_, index) => ({
    ...node, key: `left:s${index + 10}`, holder: String(index + 10), numeric: index % 2 === 0 ? amount : 30,
  }));
  const ribbons = left.map(({ key, numeric }) => ({
    ...ribbon, key: `${key}>${ribbon.to}`, from: key, numeric, bands: [{ part: 0, numeric }],
  }));
  return { ...model, left, ribbons };
}

describe('Flow playback', () => {
  for (const entry of FLOW_VIEWS) {
    const view = normalizeView(entry.view);
    it(`${entry.kind}/${view} moves centred and bipartite geometry with recorded values`, async () => {
      const { projection } = await entry.loadSpec();
      registerFamilyProjection(projection, view);
      const binding: FamilyFlowBinding = {
        family: 'flow', kind: entry.kind, view, options: {}, sources: {},
        width: 480, height: 240, scrollTop: 0, theme: TEST_THEME,
      };
      const lane = createLaneView(flowLane, () => {});
      assert.equal(lane.playbackEligible?.(1, binding), true);
      assert.equal(lane.playbackEligible?.(1, { ...binding, reducedMotion: true }), false);
      for (const bipartite of [false, true]) {
        const first: FlowModel = projection.project(flowRead(100, flowReply(30, bipartite)), {});
        const last: FlowModel = projection.project(flowRead(101, flowReply(90, bipartite)), {});
        const frame = flowFrame(first, last);
        assert.ok(frame);
        assert.equal(frame.model, first);
        const firstLayout = flowLayout(first);
        const lastLayout = flowLayout(last);
        const node = frame.layout.nodes.find(box => box.node.key === 'left:s2')!;
        const a = firstLayout.nodes.find(box => box.node.key === node.node.key)!;
        const b = lastLayout.nodes.find(box => box.node.key === node.node.key)!;
        assert.notEqual(a.height, b.height);
        assert.equal(node.height, a.height + (b.height - a.height) * 0.5);
        assert.equal(node.node.figure, '30');
        assert.equal(hitFlow(frame.layout, 20, node.y + node.height / 2), 'node:left:s2');
        assert.equal(findFlowTooltip(frame.model, 'node:left:s2')?.hour, 100);
      }
    });
  }

  it('interpolates painted band edges while keeping labels and exact tooltip readings at their hour', () => {
    const start = projectFlow(0);
    const last = projectFlow(90, 101);
    const half = flowFrame(start, last);
    assert.ok(half);
    const ribbon = half.layout.ribbons.find(box => box.ribbon.from === 'left:s2')!;
    const band = ribbon.bands[0]!;
    assert.ok(band.visible && band.a1 > band.a0, 'a witnessed zero can grow along the same recorded link');
    const coldLast = flowLayout(last).ribbons.find(box => box.ribbon.key === ribbon.ribbon.key)!.bands[0]!;
    assert.equal(band.a1 - band.a0, (coldLast.a1 - coldLast.a0) / 2);
    assert.equal(findFlowTooltip(half.model, `ribbon:${ribbon.ribbon.key}`)?.items?.[0]?.value, '0 per day');
    assert.equal(findFlowTooltip(last, `ribbon:${ribbon.ribbon.key}`)?.items?.[0]?.value, '90 per day');
    const labels = (layout: ReturnType<typeof flowLayout>) => {
      const canvas = makeRecordingCanvas();
      drawFlow(canvas.canvas.getContext('2d')!, { model: start, layout, theme: TEST_THEME, inspected: null, focused: null });
      return (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps.filter(op => op.op === 'fillText').map(op => op.args.slice(0, 2));
    };
    assert.deepEqual(labels(half.layout), labels(flowLayout(start)));
  });

  it('keeps each recorded label, figure and focus outline with its shrinking node', () => {
    const reply = (a: number, b: number) => {
      const read = flowReply(b);
      const withAmount = (link: CountryFlowReply['links'][number], amount: number) => ({
        ...link, amounts: [{ part: 0, amount: String(amount) }], total: String(amount),
      });
      return {
        ...read, parts: read.parts.slice(0, 1), largest: '100', largestLink: '100',
        incoming: { ...read.incoming, links: [withAmount(read.incoming.links[0]!, a), withAmount(read.incoming.links[1]!, b)], total: String(a + b) },
        outgoing: { ...read.outgoing, links: [withAmount(read.outgoing.links[0]!, 100)], total: '100' },
      };
    };
    const first = projectFlow(40, 100, reply(60, 40));
    const last = projectFlow(4, 101, reply(6, 4));
    const layouts = [flowLayout(first), flowLayout(last)] as const;
    for (const fraction of [0.2, 0.5, 0.8, 0.95]) {
      const frame = flowFrame(first, last, fraction, layouts);
      assert.ok(frame);
      const canvas = makeRecordingCanvas();
      drawFlow(canvas.canvas.getContext('2d')!, {
        model: first, layout: frame.layout, theme: TEST_THEME, inspected: null, focused: 'node:left:s1',
      });
      const operations = (canvas.canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps;
      for (const [key, name, figure] of [['left:s1', 'Germany', '60'], ['left:s2', 'France', '40']]) {
        const node: FlowNodeBox = frame.layout.nodes.find(box => box.node.key === key)!;
        const middle = node.y + node.height / 2;
        for (const text of [name, figure]) {
          assert.ok(operations.some(op => op.op === 'fillText' && op.args[0] === text && op.args[2] === middle),
            `${text} is at the centre of its own bar at fraction ${fraction}`);
        }
        assert.equal(hitFlow(frame.layout, 20, middle), `node:${key}`);
      }
      const focused = frame.layout.nodes.find(box => box.node.key === 'left:s1')!;
      const outline = operations.find(op => op.op === 'strokeRect' && op.strokeStyle === TEST_THEME.accent);
      assert.equal(outline?.args[1], focused.slotTop - 1);
      assert.equal(outline?.args[3], focused.slotHeight + 2);
    }
  });

  it('holds the recorded flow when the next reading changes the scroll extent', () => {
    const first = projectFlow(30, 100);
    const last = projectFlow(60, 101);
    const [from, to] = [flowLayout(first), flowLayout(last)];
    assert.ok(flowFrame(first, last, 0.5, [from, to]));
    assert.equal(flowFrame(first, last, 0.5, [from, { ...to, height: to.height + 24 }]), null);
  });

  it('refreshes the layout when a paused flow changes font', () => {
    const model = projectFlow(30);
    const theme = { ...TEST_THEME, font: 'Changed font' };
    const surface = { width: 480, height: 240, dpr: 1 };
    const binding: FamilyFlowBinding = {
      family: 'flow', kind: 'trade-flows', options: {}, sources: {}, scrollTop: 0, ...surface,
    };
    const measure = makeRecordingCanvas().canvas.getContext('2d')!;
    const step = { previous: null, now: 0, speed: 0 };
    const first = flowLane.layout(model, { ...binding, revisions: { theme: 1 } }, surface, TEST_THEME, measure, 100, step);
    assert.equal(flowLane.layout(model, { ...binding, revisions: { theme: 1 } }, surface, TEST_THEME, measure, 101, step), first);
    const changed = flowLane.layout(model, { ...binding, revisions: { theme: 2 } }, surface, theme, measure, 100, step);
    assert.notEqual(changed, first);
  });

  it('hit-tests only visible nodes and ribbons on a blank-space miss', () => {
    const layout = flowLayout(longFlow(1500, 90));
    const scrollTop = 1500;
    const height = 240;
    let nodes = 0;
    let ribbons = 0;
    let windowScans = 0;
    const counted = {
      ...layout,
      nodes: layout.nodes.map(box => ({
        ...box, get node() { nodes++; return box.node; },
        get slotTop() {
          if (box.slotTop > scrollTop + height + 8) windowScans++;
          return box.slotTop;
        },
      })),
      ribbons: layout.ribbons.map(box => ({ ...box, get x0() { ribbons++; return box.x0; } })),
    };
    const afterGap = layout.nodes.find(box => box.node.side === 'left' && box.slotTop > scrollTop + 10)!;
    const frame = { layout: counted, binding: { scrollTop }, surface: { height } } as never;
    const point = [0, afterGap.slotTop - scrollTop - 3] as const;
    assert.equal(flowLane.hit(frame, point), null);
    nodes = ribbons = windowScans = 0;
    assert.equal(flowLane.hit(frame, point), null);
    assert.equal(nodes, layout.nodes.filter(box => box.slotTop <= scrollTop + height + 8 && box.slotTop + box.slotHeight >= scrollTop - 8).length);
    assert.equal(ribbons, layout.ribbons.filter(box => Math.min(box.a0, box.b0) <= scrollTop + height + 8 && Math.max(box.a1, box.b1) >= scrollTop - 8).length);
    assert.ok(nodes > 0 && nodes < layout.nodes.length && ribbons > 0 && ribbons < layout.ribbons.length);
    assert.equal(windowScans, 0, 'the next hit reuses the visible window');
  });

  it('reuses the same endpoint layouts after scrolling and seeking back', () => {
    const first = longFlow(40, 90);
    const last = longFlow(40, 60, 101);
    const layouts = [flowLayout(first), flowLayout(last)] as const;
    const initial = flowFrame(first, last, 0.5, layouts);
    assert.ok(initial);
    const later = flowFrame(first, last, 0.9, layouts, 400);
    assert.ok(later);
    assert.notDeepEqual(later.layout.nodes.map(box => box.node.key), initial.layout.nodes.map(box => box.node.key));
    assert.deepEqual(flowFrame(first, last, 0.5, layouts), initial);
  });

  it('holds partial readings and cuts unproven holders, folded partners, membership and order', () => {
    const start = projectFlow(30);
    const last = flowReply(90);
    const incoming = last.incoming;
    const [a, b] = incoming.links;
    const missing = 'Some of the reading was not recorded';
    const end = (change: Partial<typeof incoming>) => projectFlow(90, 101, { ...last, incoming: { ...incoming, ...change } });
    assert.equal(flowFrame(start, end({ missing, total: null })), null);
    assert.equal(flowFrame(start, end({ links: [a!, { ...b!, total: null, missing }] })), null);
    assert.equal(flowFrame(start, end({ links: [a!] })), null);
    assert.equal(flowFrame(start, end({ links: [b!, a!] })), null);
    assert.equal(flowFrame(start, end({ links: [a!, { ...b!, amounts: b!.amounts.slice(0, 1) }] })), null);
    for (const identity of [flowIdentity({ replace: true }), flowIdentity({ unresolved: true })]) {
      assert.equal(flowFrame(projectFlow(30, 100, flowReply(30), identity), projectFlow(90, 101, last, identity)), null);
    }
    const folded = (value: number, hour: number) => {
      const reply = flowReply(value);
      const [first, second] = reply.incoming.links;
      return projectFlow(value, hour, { ...reply, incoming: { ...reply.incoming, links: [first!, { ...second!, from: null, others: 2 }] } });
    };
    assert.equal(flowFrame(folded(30, 100), folded(90, 101)), null, 'matching aggregate counts do not identify the folded partners');
  });

  it('moves a proven single-part flow when only its tooltip name is missing', () => {
    const reply = (value: number, recorded: boolean) => {
      const read = flowReply(value);
      const strip = ({ links, ...side }: typeof read.incoming) => ({
        ...side, links: links.map(link => ({ ...link, amounts: [{ part: 0, amount: link.total }] })),
      });
      const name = recorded ? read.parts[0]! : { ...read.parts[0]!, name: null, nameMissing: 'Oil name was not recorded' };
      return { ...read, parts: [name], incoming: strip(read.incoming), outgoing: strip(read.outgoing) };
    };
    const start = projectFlow(30, 100, reply(30, false));
    const last = projectFlow(90, 101, reply(90, true));
    const moving = flowFrame(start, last);
    assert.ok(moving);
    assert.ok(findFlowTooltip(moving.model, 'node:left:s2')?.items?.some(item => item.label === 'Oil name was not recorded'));
  });
});

function breakdownPart(key: string, value: number, ordinal: number): BreakdownPart {
  return { key, name: key, ordinal, value, text: String(value), share: value / 100 };
}

function breakdownReading(hour: number, lead: number): BreakdownModel {
  return {
    hour, rootLabel: 'Used', total: { known: true, value: 100, text: '100', unit: 'IC', verb: 'Used' },
    parts: [breakdownPart('Alpha', lead, 0), breakdownPart('Beta', 100 - lead, 1)],
  };
}

function breakdownPanel(hour: number, lead: number, countries = false) {
  const parts = breakdownReading(hour, lead).parts.map((part): WireBreakdownPart => ({
    key: countries ? `slot:${part.ordinal + 1}` : part.key, name: part.name, ordinal: part.ordinal, nameMissing: null,
    other: false, state: 'known', reason: null, amount: { numerator: part.text, denominator: '1' },
    share: part.share!, parentShare: part.share!, art: null, count: null, last: null, children: [],
  }));
  const breakdown: WireBreakdown = {
    parts, total: { amount: { numerator: '100', denominator: '1' }, state: 'known', reason: null }, unrecordedHours: 0,
  };
  return {
    from: 90, hour, through: hour, breakdown, warnings: [], landSource: 'destruction', direction: 'taken',
    gained: null, gainedReason: null, lostAtCap: null, lostAtCapReason: null,
  };
}

const breakdownIdentity = {
  resolve(_kind: string, key: string, hour: number) {
    return {
      kind: 'country' as const, key, countryHolderKey: `holder:${key}`, holder: { status: 'ready' as const, value: key },
      name: { status: 'absent' as const, reason: 'Fixture uses the recorded name' },
      validInterval: [hour, hour] as const, nextChangeAt: Infinity,
    };
  },
};

function breakdownBinding(view: BreakdownViewMode): FamilyBreakdownBinding {
  return {
    family: 'breakdown', kind: 'fixture', view: 'main', options: { view, namesInRing: true },
    sources: {}, width: 481, height: 235, scrollTop: 0, expanded: {}, theme: TEST_THEME,
  };
}

function breakdownFrame(binding: FamilyBreakdownBinding, first: BreakdownModel, next: BreakdownModel) {
  const surface = { width: binding.width, height: binding.height, dpr: 1 };
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  const layout = (model: BreakdownModel) => breakdownLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 0 });
  const recorded = {
    binding, theme: TEST_THEME, model: first, layout: layout(first), hour: first.hour,
  } as Parameters<NonNullable<typeof breakdownLane.playback>['frame']>[0];
  const nextLayout = layout(next);
  return {
    recorded, next: nextLayout.layout,
    at: (fraction: number) => breakdownLane.playback!.frame(recorded, next, fraction, () => nextLayout, true),
  };
}

describe('Breakdown playback', () => {
  for (const entry of BREAKDOWN_FAMILY_VIEWS) {
    const view = normalizeView(entry.view);
    it(`${entry.kind}/${view} moves its recorded shapes`, async () => {
      const { projection } = await entry.loadSpec();
      registerFamilyProjection(projection, view);
      const mode = view === 'ring' || view === 'mosaic' ? view : 'parts';
      const binding = { ...breakdownBinding(mode), kind: entry.kind, view };
      const lane = createLaneView(breakdownLane, () => {});
      assert.equal(lane.playbackEligible?.(1, binding), true);
      assert.equal(lane.playbackEligible?.(1, { ...binding, reducedMotion: true }), false);
      const model = (hour: number, value: number): BreakdownModel => projection.project(createBoundedReadView({
        hour, identity: breakdownIdentity,
        panels: new Map([['main', breakdownPanel(hour, value, entry.kind.startsWith('territory'))]]),
      }), { ...binding.options, digits: 2, rule: 'owned', measure: 'states', nothing: 'spending', notRecorded: 'Missing' });
      const first = model(100, 80);
      const next = model(101, 70);
      const moving = breakdownFrame(binding, first, next).at(.5);
      assert.ok(moving);
      assert.equal(moving.model, first);
      const tooltip = breakdownLane.tooltip(moving, `row:${first.parts[0]!.key}`, false);
      assert.match(tooltip?.payload?.items?.[0]?.value ?? '', /^80\b/);
    });
  }

  it('glides spending shapes across a proven multi-hour stretch and holds at a gap', async () => {
    const entry = BREAKDOWN_FAMILY_VIEWS.find(view => view.kind === 'construction-spending')!;
    const { projection } = await entry.loadSpec();
    const view = normalizeView(entry.view);
    registerFamilyProjection(projection, view);
    const run = (successor: boolean, skipped = false) => withLane(async f => {
      const payloads = new PayloadSender(message => f.lane.payloads(message));
      const { wire } = payloads.acquire({
        ...breakdownBinding('parts'), kind: entry.kind, view, sources: { main: 1 }, width: 480, height: 240,
        options: { view: 'parts', namesInRing: true, digits: 0 } as FamilyBreakdownBinding['options'],
      } satisfies FamilyBreakdownBinding);
      f.lane.mount(1, [1], 'time-chart', {});
      f.lane.bind(1, { generation: 2, owner: 'track', surfaces: [{ width: 480, height: 240, dpr: 1 }], offset: 0, pin: null }, wire);
      f.lane.receive('panels', datedPanel(1, 100, breakdownPanel(100, 80)));
      f.lane.receive('panels', datedPanel(1, 103));
      if (successor) f.lane.receive('panels', datedPanel(1, skipped ? 105 : 104, breakdownPanel(skipped ? 105 : 104, 60)));
      await f.request(100);
      const labels = () => f.operations().filter(op => op.op === 'fillText').map(op => op.args[0]);
      const changed: number[] = [];
      for (const position of [101.5, 102.5, 103.5]) {
        f.canvas.clearOps();
        f.clock(position, 1, 1, true, 110);
        f.tick(0);
        changed.push(f.served.at(-1)?.changed ?? -1);
        if (successor && !skipped) assert.ok(labels().includes('80') && !labels().includes('60'), 'amounts stay at the recorded reading');
      }
      assert.deepEqual(changed, successor && !skipped ? [1, 1, 1] : [0, 0, 0]);
    }, Infinity, false, (wake, options) => createLaneView(breakdownLane, wake, options));
    await run(true);
    await run(false);
    await run(true, true);
  });

  it('interpolates visible segment bounds and keeps recorded labels, readouts and hit values on a seek', () => {
    const base = breakdownReading(100, 80);
    const subdivided = (model: BreakdownModel, share: number): BreakdownModel => {
      const [first, second] = model.parts;
      return { ...model, parts: [{ ...first!, children: [
        { ...breakdownPart(`Alpha${PATH}one`, first!.value! * share, 0), name: 'One', parentShare: share },
        { ...breakdownPart(`Alpha${PATH}two`, first!.value! * (1 - share), 1), name: 'Two', parentShare: 1 - share },
      ] }, second!] };
    };
    const binding = { ...breakdownBinding('parts'), expanded: { Alpha: false } };
    const frame = breakdownFrame(binding, subdivided(base, .65), subdivided(breakdownReading(101, 70), .55));
    const first = frame.recorded.layout.layout;
    assert.equal(first.view, 'parts');
    assert.equal(frame.next.view, 'parts');
    const mid = frame.at(.5);
    assert.ok(mid);
    const layout = mid.layout.layout;
    assert.equal(layout.view, 'parts');
    const painted = layout.paintedRows?.get(0)!;
    const left = first.rows[0]!.segments[1]!;
    const right = frame.next.rows[0]!.segments[1]!;
    assert.equal(painted.segments[1]!.x, (left.x + right.x) / 2);
    assert.equal(painted.segments[1]!.labelX, left.x);
    assert.equal(painted.part.text, '80');
    assert.equal(breakdownLane.hit(mid, [painted.segments[1]!.x + 2, first.bodyTop + 5]), `row:Alpha${PATH}two`);
    frame.at(.75);
    assert.deepEqual(frame.at(.5), mid);
    assert.ok(left.inlineLabel, 'the second segment has a recorded label');
    const widerFirstSegment = breakdownFrame(binding, subdivided(base, .65), subdivided(breakdownReading(101, 70), .9)).at(.5);
    assert.ok(widerFirstSegment);
    const wider = widerFirstSegment.layout.layout;
    assert.equal(wider.view, 'parts');
    assert.ok(!wider.paintedRows?.has(0), 'a segment cannot move past the recorded label of another segment');
  });

  it('holds a mosaic tile and ring slice when the recorded label would cross a moving boundary', () => {
    const first = breakdownReading(100, 70);
    const larger = breakdownReading(101, 120);
    const next = {
      ...larger, total: { ...larger.total, value: 150, text: '150' },
      parts: [{ ...larger.parts[0]!, share: .8 }, { ...first.parts[1]!, share: .2 }],
    };
    const mosaic = breakdownFrame(breakdownBinding('mosaic'), first, next);
    const cold = mosaic.recorded.layout.layout;
    assert.equal(cold.view, 'mosaic');
    assert.equal(mosaic.next.view, 'mosaic');
    assert.deepEqual(cold.packing, mosaic.next.packing);
    assert.equal(mosaic.at(.5), null);
    const ring = breakdownFrame(breakdownBinding('ring'), breakdownReading(100, 80), breakdownReading(101, 96));
    assert.equal(ring.at(.5), null);
  });

  it('holds an expanding mosaic header when its recorded amount overflows the old tile', () => {
    const grouped = (model: BreakdownModel): BreakdownModel => {
      const [alpha, beta] = model.parts;
      return { ...model, parts: [alpha!, { ...beta!, text: '30.000000000000000001', children: [
        { ...breakdownPart(`Beta${PATH}Type`, beta!.value!, 0), parentShare: 1 },
      ] }] };
    };
    const frame = breakdownFrame(breakdownBinding('mosaic'), grouped(breakdownReading(100, 70)), grouped(breakdownReading(101, 63)));
    const first = frame.recorded.layout.layout;
    assert.equal(first.view, 'mosaic');
    assert.equal(frame.next.view, 'mosaic');
    const beta = first.tiles[1]!;
    const label = beta.labels.find(label => label.align === 'right')!;
    assert.ok(beta.isGroup && label.bounds.x < beta.x && label.bounds.x >= frame.next.tiles[1]!.x);
    assert.equal(frame.at(.5), null);
  });

  it('holds a Parts fill when a signed reading crosses zero', () => {
    const reading = (hour: number, second: number) => {
      const model = breakdownReading(hour, 100);
      return { ...model, parts: [model.parts[0]!, { ...breakdownPart('Beta', second, 1), share: null }] };
    };
    const binding = breakdownBinding('parts');
    assert.equal(breakdownFrame(binding, reading(100, -13), reading(101, 2)).at(.5), false);
    assert.equal(breakdownFrame(binding, reading(100, 2), reading(101, -13)).at(.5), false);
  });

  it('holds an expanded Casualties fill that reaches its recorded readout column', () => {
    const childKey = `Beta${PATH}Enemy`;
    const reading = (hour: number, enemy: number): BreakdownModel => {
      const model = breakdownReading(hour, 100);
      const war = enemy - 60;
      return {
        ...model, parts: [model.parts[0]!, { ...breakdownPart('Beta', war, 1), children: [
          { ...breakdownPart(childKey, enemy, 0), share: null },
          { ...breakdownPart(`Beta${PATH}Correction`, -60, 1), share: null },
        ] }],
      };
    };
    const binding = { ...breakdownBinding('parts'), width: 600, expanded: { Beta: true } };
    for (const [from, to] of [[90, 140], [140, 90]] as const) {
      const frame = breakdownFrame(binding, reading(100, from), reading(101, to));
      const moving = frame.at(.5);
      assert.ok(moving);
      const layout = moving.layout.layout;
      assert.equal(layout.view, 'parts');
      const child = layout.rows.findIndex(row => row.key === childKey);
      assert.ok(child >= 0);
      assert.equal(layout.rows[child]?.part.text, String(from));
      assert.equal(layout.rows[child]?.barFillWidth, from / 100 * layout.rows[child]!.barWidth);
      assert.ok(!layout.paintedRows?.has(child));
      assert.ok(layout.paintedRows?.has(1), 'the war total can still move');
    }
  });

  it('holds Territory Share when the reply cannot prove the requested top countries', async () => {
    const { projection } = await BREAKDOWN_FAMILY_VIEWS.find(view => view.kind === 'territory')!.loadSpec();
    const binding = breakdownBinding('parts');
    const reading = (hour: number, value: number, proven: boolean): BreakdownModel => {
      const panel = breakdownPanel(hour, value, true);
      panel.breakdown.parts[1] = { ...panel.breakdown.parts[1]!, key: '~rest', name: 'Rest of the world', other: true };
      return projection.project(createBoundedReadView({
        hour, identity: breakdownIdentity, panels: new Map([['main', {
          ...panel, measure: 'states',
          warnings: proven ? [] : ["The top 1 is not proven: 1 countries' states are not recorded at this hour; they count in the rest of the world."],
        }]]),
      }), { ...binding.options, rule: 'owned', measure: 'states' });
    };
    for (const [firstProven, nextProven] of [[false, false], [false, true], [true, false]] as const) {
      const first = reading(100, 80, firstProven);
      const next = reading(101, 70, nextProven);
      assert.ok(first.total.known && next.total.known);
      assert.equal(breakdownFrame(binding, first, next).at(.5), null);
    }
    assert.ok(breakdownFrame(binding, reading(100, 80, true), reading(101, 70, true)).at(.5));
  });

  it('reuses breakdown layout across held hours and refreshes it for theme and size changes', () => {
    const model = breakdownReading(100, 80);
    const binding = { ...breakdownBinding('mosaic'), revisions: { theme: 1 } };
    const measure = makeRecordingCanvas().canvas.getContext('2d')!;
    const layout = (hour: number, opts = binding, width = binding.width) => breakdownLane.layout(
      model, opts, { width, height: opts.height, dpr: 1 }, opts.theme!, measure, hour, { previous: null, now: 0, speed: 0 },
    );
    const first = layout(100);
    assert.strictEqual(layout(101), first);
    assert.strictEqual(layout(120), first);
    const revised = { ...binding, revisions: { theme: 2 } };
    const next = layout(120, revised);
    assert.notStrictEqual(next, first);
    assert.strictEqual(layout(121, revised), next);
    const retyped = { ...revised, theme: { ...TEST_THEME, font: 'serif' } };
    const themed = layout(121, retyped);
    assert.equal(themed.layout.view, 'mosaic');
    assert.match(themed.layout.tiles[0]?.labels[0]?.font ?? '', / serif$/);
    assert.notStrictEqual(layout(121, retyped, 720), themed);
  });

  it('holds an expanding narrow ring slice whose label straddles its recorded boundary', () => {
    const reading = (hour: number, shares: readonly number[]): BreakdownModel => ({
      ...breakdownReading(hour, shares[0]!),
      parts: shares.map((share, index) => breakdownPart(['Alpha', 'Beta', 'Gamma'][index]!, share, index)),
    });
    const frame = breakdownFrame({ ...breakdownBinding('ring'), width: 320, height: 125 },
      reading(100, [83.5, 9.5, 7]), reading(101, [70, 29, 1]));
    const cold = frame.recorded.layout.layout;
    assert.equal(cold.view, 'ring');
    assert.equal(cold.innerSlices[1]?.label?.line1, '9.5%');
    assert.equal(frame.at(.5), null);
  });

  it('cuts on membership, order, parent, holder, period or mosaic packing changes', () => {
    const first = breakdownReading(100, 80);
    const next = breakdownReading(101, 70);
    for (const changed of [
      { ...next, parts: next.parts.slice(0, 1) },
      { ...next, parts: [...next.parts].reverse() },
      { ...next, parts: [{ ...next.parts[0]!, children: [next.parts[1]!] }] },
      { ...next, parts: [{ ...next.parts[0]!, holder: null }, next.parts[1]!] },
      { ...next, holder: 'different holder' },
      { ...next, periodStart: 100 },
    ]) {
      assert.equal(breakdownFrame(breakdownBinding('parts'), first, changed).at(.5), null);
    }
    assert.equal(breakdownFrame(breakdownBinding('mosaic'), first, breakdownReading(101, 54)).at(.5), null);
  });

  it('holds geometry with missing dependencies and moves an expanded bar with an unread child', () => {
    const lead = (model: BreakdownModel): BreakdownModel => {
      const [first, second] = model.parts;
      return { ...model, parts: [{ ...first!, children: [
        { ...breakdownPart(`Alpha${PATH}unread`, 0, 0), value: null, notRecorded: true, text: '' },
      ] }, second!] };
    };
    const first = lead(breakdownReading(100, 30));
    const next = lead(breakdownReading(101, 40));
    const binding = { ...breakdownBinding('parts'), width: 600, expanded: { Alpha: true } };
    const moving = breakdownFrame(binding, first, next).at(.5);
    assert.ok(moving);
    const shown = moving.layout.layout;
    assert.equal(shown.view, 'parts');
    assert.ok(shown.paintedRows?.has(0));
    assert.ok(!shown.paintedRows?.has(1), 'the unread child holds');
    const collapsed = breakdownFrame({ ...binding, expanded: { Alpha: false } }, first, next).at(.5);
    assert.equal(collapsed, false);
    assert.equal(breakdownFrame(breakdownBinding('ring'), first, next).at(.5), null);
    const partial = { ...next, parts: [{ ...next.parts[0]!, partial: true }, next.parts[1]!] };
    assert.equal(breakdownFrame(binding, first, partial).at(.5), null, 'a partial root can affect the scale of every bar');
  });

  it('holds equipment losses before the newly unread lend-lease part arrives', async () => {
    const entry = BREAKDOWN_FAMILY_VIEWS.find(view => view.kind === 'equipment-losses')!;
    const { projection } = await entry.loadSpec();
    const project = (hour: number, panel: ReturnType<typeof breakdownPanel>): BreakdownModel =>
      projection.project(createBoundedReadView({ hour, panels: new Map([['main', panel]]) }), breakdownBinding('parts').options);
    const valid = breakdownPanel(108, 80);
    const expired = breakdownPanel(109, 70);
    expired.breakdown.parts.push({
      ...expired.breakdown.parts[0]!, key: 'lendLeaseSunk', name: 'Lend-lease sunk', state: 'notRecorded', amount: null,
      share: null, parentShare: null, reason: 'A lend-lease exchange ended after its last read',
    });
    const first = project(108, valid);
    const next = project(109, expired);
    assert.equal(valid.through, 108);
    assert.equal(breakdownFrame(breakdownBinding('parts'), first, next).at(.5), null);
    assert.equal(next.parts.at(-1)?.missingReason, expired.breakdown.parts.at(-1)?.reason);
  });
});

function heatLanePanels(kind: string, hour: number, retainedFrom = hour): ReadonlyMap<string, unknown> {
  const firstHour = 96;
  const lastHour = retainedFrom;
  const base = { firstHour, lastHour, gaps: [], warnings: [], rankMissing: null, empty: null, activeUnlisted: { ids: [], missing: null } };
  switch (kind) {
    case 'air-superiority-timeline': return new Map([['now', {
      ...base, dayHours: 24, days: [lastHour], excluded: [0], sides: [], legend: [], viewpoint: null,
      scale: 100000, badBelow: 0, goodAbove: 0,
      rows: [{ region: 5, name: 'Fixture region', nameMissing: null, pinned: false,
        cells: [[1, { kind: 'sides', lead: { kind: 'contested' }, parts: [], viewpoints: [], unknown: [], noAirObject: [], filtered: false }]] }],
    } satisfies AirTimelineReply]]);
    case 'convoy-health': return new Map([['now', {
      ...base, branchId: '1', tag: 'GER', view: 'regions', validThrough: hour, scale: 100000,
      known: [[{ firstHour, lastHour }], [], []], unheld: [], deals: [], leases: [], resources: [],
      regions: [{ region: 5, name: 'Fixture region', missing: null, pinned: false, efficiency: [],
        cells: [{ firstHour, lastHour, state: { kind: 'efficiency', value: 62500n } }], readout: { kind: 'efficiency', value: 62500n } }],
    } satisfies ConvoyHealthReply]]);
    case 'naval-supremacy': return new Map([['now', {
      ...base, firstDayHour: firstHour, dayHours: 24, validThrough: hour, days: 1, unknown: [],
      viewerName: 'Fixture country', legend: [], scale: 100000,
      regions: [{ id: '5', name: 'Fixture region', pinned: false, ownShips: { kind: 'counted', ships: 0 }, enemyShips: { kind: 'counted', ships: 0 },
        runs: [{ firstDay: 0, lastDay: 0, control: -1, friendly: '1', enemy: '9', share: '10000', own: '0' }] }],
    } satisfies NavalSupremacyReply]]);
    case 'weather-by-region': return new Map([['weather', {
      ...base, validThrough: hour, dayHours: 24, flags: [{ id: 'light_rain', name: 'Light rain' }], modifiers: [],
      regions: [{ id: '5', name: 'Fixture region' }], temperature: 'available', legend: [],
      columns: { days: 1, columns: [{ firstHour, lastHour, readHour: lastHour, sampledHour: lastHour, recorded: 1 }],
        regions: [{ id: '5', pinned: false, observed: [1], clear: [0], measures: [{ id: 'light_rain', days: [1] }] }] },
    } satisfies RegionalWeatherReply]]);
    default: throw new Error(`No heat-lanes fixture for ${kind}`);
  }
}

function heatLaneSample(first: HeatLanesModel, next: HeatLanesModel, hour = first.hour, fraction = .5, width = 700) {
  const surface = { width, height: 300, dpr: 1 };
  const binding: FamilyHeatLanesBinding = { family: 'heat-lanes', kind: 'motion-fixture', ...surface, scrollTop: 0, theme: TEST_THEME, options: {}, sources: {} };
  const measure = makeRecordingCanvas().canvas.getContext('2d')!;
  const layout = (model: HeatLanesModel) => heatLanesLane.layout(model, binding, surface, TEST_THEME, measure, model.hour, { previous: null, now: 0, speed: 1 });
  const frame = { binding, theme: TEST_THEME, model: first, layout: layout(first), hour, inspect: null } as Parameters<typeof heatLanesLane.hit>[0];
  const moving = heatLanesLane.playback!.frame(frame, next, fraction, () => layout(next), true) as
    (typeof frame & { readonly moving: MovingHeatLanes }) | null;
  return { frame, moving };
}

describe('heat-lanes playback', () => {
  for (const entry of HEAT_LANES_VIEWS) {
    const view = normalizeView(entry.view);
    it(`${entry.kind}/${view} continues a recorded heat lane`, async () => {
      const projection = (await entry.loadSpec()).projection as HeatLanesProjection<unknown>;
      registerFamilyProjection(projection, view);
      const options = { surface: TEST_THEME.surface, historyStart: 96, tiles: 0, show: 'conditions', view: 'regions' };
      const binding: FamilyHeatLanesBinding = { family: 'heat-lanes', kind: entry.kind, view, options, sources: {}, scrollTop: 0, width: 700, height: 300, theme: TEST_THEME };
      const lane = createLaneView(heatLanesLane, () => {});
      assert.equal(lane.playbackEligible?.(1, binding), true);
      assert.equal(lane.playbackEligible?.(1, { ...binding, reducedMotion: true }), false);
      const at = (hour: number, retainedFrom = hour) => createBoundedReadView({ hour, panels: heatLanePanels(entry.kind, hour, retainedFrom) });
      const first = projection.project(at(100), options);
      const next = projection.project(at(101), options);
      const { moving } = heatLaneSample(first, next);
      assert.ok(moving && moving.moving.rows.get(0));
      assert.equal(moving.model, first);
      if (entry.kind === 'convoy-health' || entry.kind === 'weather-by-region') {
        assert.equal(projection.nextChange?.(at(100, 99), options), Infinity);
        const held = heatLanePanels(entry.kind, 101, 100);
        const projected = (hour: number) => projection.project(createBoundedReadView({ hour, panels: held }), options);
        const from = createBoundedReadView({ hour: 100, panels: held });
        assert.equal(projection.nextChange?.(from, options), 101);
        assert.deepEqual(projected(100).rows.map(row => row.runs.at(-1)?.lastHour), first.rows.map(row => row.runs.at(-1)?.lastHour));
        assert.deepEqual(projected(101).rows.map(row => row.runs.at(-1)?.lastHour), next.rows.map(row => row.runs.at(-1)?.lastHour));
        assert.ok(heatLaneSample(projected(100), projected(101)).moving?.moving.rows.get(0));
      }
    });
  }

  const blue: HeatLaneCell = { kind: 'solid', color: '#0000ff', label: 'Recorded blue' };
  const red: HeatLaneCell = { kind: 'solid', color: '#ff0000', label: 'Recorded red' };
  const missing: HeatLaneCell = { kind: 'missing', reason: 'Reading missing' };
  const partial: HeatLaneCell = { kind: 'parts', look: 'split', parts: [{ id: 'blue', label: 'Blue', color: '#0000ff', share: .75 }] };
  const model = (hour: number, cells: readonly HeatLaneCell[]): HeatLanesModel => ({
    hour, firstHour: 96, lastHour: 108, dayHours: 24, playhead: hour,
    rows: cells.map((cell, i) => ({ id: `lane-${i}`, label: `Lane ${i}`, runs: [{ firstHour: 99, lastHour: hour, readHour: hour, cell }] })),
  });

  it('moves a proven edge and playhead while cuts and missing lanes keep the recorded paint and tooltip', () => {
    const first = model(100, [blue, blue, missing, blue, partial]);
    const next = model(101, [blue, missing, blue, red, partial]);
    const { frame, moving } = heatLaneSample(first, next);
    assert.ok(moving);
    const motion = moving.moving;
    assert.equal(motion.playhead, 100.5);
    assert.ok(motion.playheadX > heatLanesHourX(frame.layout, 100));
    const start = laneSpans(motion.from, first.rows[0]!.runs).at(-1)!;
    const end = motion.rows.get(0)?.at(-1)!;
    assert.ok(end.x + end.width > start.x + start.width);
    assert.deepEqual([...motion.rows.values()].slice(1), [null, null, null, null]);
    const x = start.x + start.width + (end.x + end.width - start.x - start.width) / 4;
    const y = frame.layout.plotTop + frame.layout.rowHeight / 2;
    const key = heatLanesLane.hit(moving, [x, y]);
    assert.equal(key, 'lane:#0@100:100|lane-0');
    const tooltip = heatLanesLane.tooltip(moving, key, false);
    assert.equal(tooltip?.payload?.exactValue, 'Recorded blue');
    assert.equal(tooltip?.rowKey, key.slice(5));
    assert.equal(heatLanesLane.hit(frame, [x, y]), null);
    assert.equal(heatLanesLane.tooltip(frame, 'lane:#2@100|lane-2', false)?.payload?.missingReason, 'Reading missing');
    assert.equal(heatLanesLane.playback!.sameHit?.(key, 'lane:#0@101|other-lane'), false);
  });

  it('holds a changed terminal reading even when the cold painter coalesces it', () => {
    const at = (hour: number, value: bigint) => {
      const now = heatLanePanels('convoy-health', hour).get('now') as ConvoyHealthReply;
      now.regions[0]!.cells = [
        { firstHour: 96, lastHour: 97, state: { kind: 'efficiency', value: 30000n } },
        { firstHour: 98, lastHour: hour, state: { kind: 'efficiency', value } },
      ];
      now.regions[0]!.readout = { kind: 'efficiency', value };
      return projectConvoyHealth(createBoundedReadView({ hour, panels: new Map([['now', now]]) }), {
        view: 'regions', surface: TEST_THEME.surface, country: null, tiles: 0, historyStart: 96,
      });
    };
    const before = at(100, 62000n);
    const after = at(101, 62001n);
    assert.deepEqual(before.rows[0]!.runs.at(-1)?.cell, after.rows[0]!.runs.at(-1)?.cell);
    assert.notDeepEqual(before.rows[0]!.readout, after.rows[0]!.readout);
    assert.equal(heatLaneSample(before, after).moving?.moving.rows.get(0), null);

    const split = (share: number): HeatLaneCell => ({ kind: 'parts', look: 'split', parts: [
      { id: 'a', label: 'A', color: '#0000ff', share }, { id: 'b', label: 'B', color: '#ff0000', share: 1 - share },
    ] });
    const folded = (hour: number, share: number): HeatLanesModel => {
      const first = model(hour, [split(share)]);
      const row = first.rows[0]!;
      return { ...first, rows: [{ ...row, runs: [
        { firstHour: 96, lastHour: 98, readHour: 98, cell: split(.5) }, ...row.runs,
      ] }] };
    };
    const { frame, moving } = heatLaneSample(folded(100, .5), folded(101, .50001));
    assert.equal(laneSpans(frame.layout, frame.model.rows[0]!.runs).length, 1);
    assert.equal(moving?.moving.rows.get(0), null);
  });

  it('keeps historical gap paint aligned to both moving and held rows', () => {
    const at = (hour: number, cells: readonly HeatLaneCell[]): HeatLanesModel => {
      const first = model(hour, cells);
      return { ...first, firstHour: 0, lastHour: hour, gaps: [{ firstHour: 20, lastHour: 22 }],
        rows: first.rows.map(row => ({ ...row, runs: [{ ...row.runs[0]!, firstHour: 0 }] })) };
    };
    const { moving } = heatLaneSample(at(35, [blue, blue]), at(36, [blue, red]), 35, .5, 484);
    assert.ok(moving && moving.moving.rows.get(0));
    const { canvas } = makeRecordingCanvas();
    heatLanesLane.paint(canvas.getContext('2d')!, moving);
    const bands = (canvas as unknown as { __bpOps: CanvasOp[] }).__bpOps.filter(op =>
      op.op === 'fillRect' && op.fillStyle === resolveKitTokens(TEST_THEME).headerBand);
    const { layout } = moving;
    const edgeAt = (row: number) => {
      const mid = layout.plotTop + layout.rowTops[row]! + layout.rowHeight / 2;
      const band = bands.find(op => {
        const [, y, , height] = op.args.map(Number);
        return y! <= mid && mid < y! + height!;
      });
      assert.ok(band);
      return Number(band.args[0]) + Number(band.args[2]);
    };
    assert.equal(edgeAt(0), heatLanesHourX(layout, 23, moving.moving));
    assert.equal(edgeAt(1), heatLanesHourX(layout, 23));
  });

  it('holds naval control without a recorded share while known idle rows continue', () => {
    const at = (hour: number, idle: boolean) => {
      const now = heatLanePanels('naval-supremacy', hour).get('now') as NavalSupremacyReply;
      const region = now.regions[0]!;
      const run = region.runs[0]!;
      run.share = null;
      if (idle) Object.assign(run, { friendly: '0', enemy: '0', control: 0 });
      return projectSupremacyTimeline(createBoundedReadView({ hour, panels: new Map([['now', now]]) }), {
        surface: TEST_THEME.surface, viewer: null, tiles: 0, historyStart: 96,
      });
    };
    assert.equal(at(100, false).rows[0]?.runs[0]?.cell.kind, 'solid');
    assert.equal(heatLaneSample(at(100, false), at(101, false)).moving?.moving.rows.get(0), null);
    assert.ok(heatLaneSample(at(100, true), at(101, true)).moving?.moving.rows.get(0));
  });

  it('hits the recorded terminal hour when its one-pixel span overlaps earlier spans', () => {
    const at = (hour: number): HeatLanesModel => {
      const first = model(hour, [red]);
      const row = first.rows[0]!;
      return { ...first, firstHour: 0, lastHour: hour, rows: [{ ...row, runs: [
        { firstHour: 0, lastHour: 4798, readHour: 4798, cell: blue },
        { firstHour: 4799, lastHour: 4799, readHour: 4799, cell: { kind: 'solid', color: '#00ff00' } },
        { firstHour: 4800, lastHour: hour, readHour: hour, cell: red },
      ] }] };
    };
    const { frame, moving } = heatLaneSample(at(4800), at(4801), 4800, .5, 484);
    assert.ok(moving);
    const { layout } = moving;
    const point = [layout.plotLeft + layout.plotWidth - .5, layout.plotTop + layout.rowHeight / 2] as const;
    assert.deepEqual([frame, moving].map(picture => heatLanesLane.hit(picture, point)), ['lane:#0@4800:4800|lane-0', 'lane:#0@4800:4800|lane-0']);
  });

  it('drops a hover when playback paints another recorded cell in the same row', () => {
    assert.equal(heatLanesLane.playback!.sameHit?.('lane:#0@100|lane-0', 'lane:#0@101|lane-0'), false);
    assert.equal(heatLanesLane.playback!.sameHit?.('lane:#0@100:100|lane-0', 'lane:#0@100:101|lane-0'), false);
    assert.equal(heatLanesLane.playback!.sameHit?.('lane:#0@98:98|lane-0', 'lane:#0@98:98|lane-0'), true);
  });

  it('keeps the hovered convoy hour when an unchanged run extends', () => {
    const at = (hour: number) => projectConvoyHealth(createBoundedReadView({ hour, panels: heatLanePanels('convoy-health', hour) }), {
      view: 'regions', surface: TEST_THEME.surface, country: null, tiles: 0, historyStart: 96,
    });
    const before = at(100);
    const after = at(101);
    const first = heatLaneSample(before, after).frame;
    const next = heatLaneSample(after, after).frame;
    const { layout } = first;
    const point = [layout.plotLeft + 2, layout.plotTop + layout.rowTops[0]! + layout.rowHeight / 2] as const;
    const oldHit = heatLanesLane.hit(first, point);
    const newHit = heatLanesLane.hit(next, point);
    assert.equal(oldHit, 'lane:#0@96:96|r:5');
    assert.equal(newHit, oldHit);
  });

  it('gives a reading that became missing its own hover key, and the hour after a finished run its own hit', () => {
    const recorded = model(100, [blue]);
    const row = recorded.rows[0]!;
    const unread: HeatLanesModel = { ...recorded, inspect: () => ({ title: row.label, missingReason: 'Region not read' }) };
    const { layout } = heatLaneSample(recorded, recorded).frame;
    const point = [heatLanesHourX(layout, 100) + 1, layout.plotTop + layout.rowHeight / 2] as const;
    const [before, after] = [recorded, unread].map(at => heatLanesLane.hit(heatLaneSample(at, at).frame, point));
    assert.equal(before, 'lane:#0@100:100|lane-0');
    assert.equal(after, 'lane:#0@100:undated!Region%20not%20read|lane-0');
    assert.equal(heatLanesLane.playback!.sameHit?.(before!, after!), false);

    const ended: HeatLanesModel = { ...recorded, rows: [{ ...row, runs: [{ firstHour: 96, lastHour: 99, readHour: 99, cell: blue }] }] };
    const frame = heatLaneSample(ended, ended).frame;
    const start = heatLanesHourX(frame.layout, 100);
    assert.equal(laneSpans(frame.layout, ended.rows[0]!.runs).at(-1)!.x + laneSpans(frame.layout, ended.rows[0]!.runs).at(-1)!.width, start);
    assert.match(heatLanesLane.hit(frame, [start, point[1]])!, /^lane:#0@100:/);
  });

  it('cuts on gaps, unavailable readings, and changes to lane identity or plot layout', () => {
    const first = model(100, [blue, red]);
    const next = model(101, [blue, red]);
    for (const incompatible of [
      { ...next, gaps: [{ firstHour: 101, lastHour: 101 }] },
      { ...next, refused: 'Reading refused' },
      { ...next, waiting: true },
      { ...next, rows: next.rows.slice().reverse() },
      { ...next, rows: next.rows.slice(1) },
      { ...next, firstHour: 97 },
      { ...next, rowHeight: 18 },
      model(102, [blue, red]),
    ]) assert.equal(heatLaneSample(first, incompatible).moving, null);
    assert.equal(heatLaneSample(first, next, 99).moving, null);
  });
});
