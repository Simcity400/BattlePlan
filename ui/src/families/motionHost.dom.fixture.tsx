import { Profiler } from 'react';
import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { tooltipStore } from '../charts/tooltip.ts';
import type { DashboardClient, DashboardSource } from '../dashboard/client.ts';
import type { WidgetRuntime } from '../dashboard/definitions.ts';
import { datedPanel } from '../dashboard/follow/messages.fixture.ts';
import { pipelineFor, type LaneWorker } from '../dashboard/follow/pipeline.ts';
import { SharedSurfaceContext, SharedSurfaceHost } from '../dashboard/follow/sharedSurface.ts';
import { PlaybackController } from '../dashboard/playback.ts';
import { laneDispatch } from '../draw/laneDispatch.ts';
import type { FromLane, ToLane } from '../draw/laneMessages.ts';
import { FrameEngine } from '../engine/frame.ts';
import type { DiplomacyPactsReply, EquipmentLossesReply } from '../generated/dashboard.ts';
import { armySizeRaceProjection } from '../widgets/army-size/armySizeRaceProjection.ts';
import { diplomaticPactsProjection } from '../widgets/diplomatic-pacts/diplomaticPactsProjection.ts';
import { equipmentLossesBreakdown } from '../widgets/equipment-losses/equipmentLossesProjection.ts';
import { productionLinesProjection } from '../widgets/production-lines/productionLinesProjection.ts';
import { barsHostAdapter } from './bars/hostAdapter.ts';
import { barsLane } from './bars/laneView.ts';
import { breakdownHostAdapter } from './breakdown/hostAdapter.ts';
import { breakdownDeclaration } from './breakdown/declaration.ts';
import { breakdownLane } from './breakdown/laneView.ts';
import FamilyHost from './host/FamilyHost.tsx';
import type { FamilyTooltipField } from './host/tooltips.ts';
import { createLaneView } from './laneRuntime.ts';
import { timelineHostAdapter } from './timeline/hostAdapter.ts';
import { timelineLane } from './timeline/laneView.ts';
import { PLOT_GAP, RIGHT_PAD } from './timeline/layout.ts';
import { tableHostAdapter } from './table/hostAdapter.ts';
import TableChrome from './table/TableChrome.tsx';
import { tableLane } from './table/laneView.ts';
import { productionMotionPanel, productionMotionReading, productionMotionSettings } from './table/productionMotion.fixture.ts';
import { formatDateHover, formatDateOnly } from './valueFormat.ts';
import '../styles.css';
import '../dashboard/dashboard.css';

const lossesDeclaration = breakdownDeclaration(equipmentLossesBreakdown);

const until = async (ready: () => boolean) => {
  for (let i = 0; i < 80; i++) {
    if (ready()) return true;
    await new Promise<void>(done => requestAnimationFrame(() => done()));
  }
  return false;
};

async function mountHostedMotion(family: 'bars' | 'timeline' | 'breakdown' | 'table' = 'bars') {
  const table = family === 'table';
  let port: MessagePort | undefined;
  let read: { id: number; route: number } | undefined;
  const client = {
    available: true,
    openFollow: async (ports: readonly MessagePort[]) => { port = ports[0]; },
    product: async (request: { product: string; params: { id: number; route: number } }) => {
      if (request.product === 'follow') read = request.params;
      return { data: { available: true, route: request.params.route } };
    },
  } as unknown as DashboardClient;
  const branch = { id: '1', firstHour: 100, lastHour: 110 };
  const source = { id: 'motion-host', revision: 'fixture', path: 'motion-host', metadata: { branches: [branch] } } as unknown as DashboardSource;
  const frames = new FrameEngine({ request() {} });
  const clock = new PlaybackController(frames, 'motion-host-fixture');
  clock.setBounds(branch);
  const runtime = { client, clock, tracks: [{ id: 't', source, branch, axisOffset: 0 }] } as unknown as WidgetRuntime;
  let now = performance.now();
  const labels = new Set<string>();
  const trackWidths = new Set<number>();
  let commits = 0;
  let installReads = 0;
  let heldPresentations: FromLane[] | null = null;
  const deliver = (message: FromLane) => worker.onmessage?.({ data: message } as MessageEvent<FromLane>);
  const worker: LaneWorker = {
    onmessage: null,
    postMessage(message: ToLane) {
      if (message.type === 'lane-surface') {
        const ctx = message.canvas.getContext('2d')!;
        const fillText = ctx.fillText.bind(ctx);
        ctx.fillText = (label, x, y, width) => {
          labels.add(label);
          if (width === undefined) fillText(label, x, y);
          else fillText(label, x, y, width);
        };
        if (table) {
          const roundRect = ctx.roundRect.bind(ctx);
          ctx.roundRect = (x, y, w, h, radii) => {
            if (h === 6) trackWidths.add(w);
            roundRect(x, y, w, h, radii);
          };
        }
      }
      queueMicrotask(() => dispatch(message));
    },
  };
  const dispatch = laneDispatch(message => queueMicrotask(() => {
    if (heldPresentations && message.type === 'presentation') heldPresentations.push(message);
    else deliver(message);
  }), {
    views: (_kind, wake) => table ? createLaneView(tableLane, wake)
      : family === 'timeline' ? createLaneView(timelineLane, wake)
      : family === 'breakdown' ? createLaneView(breakdownLane, wake) : createLaneView(barsLane, wake),
    crop: async canvases => Promise.all(canvases.map(canvas => createImageBitmap(canvas as OffscreenCanvas))),
    later: draw => requestAnimationFrame(draw),
    clock: () => now,
  });
  const pipeline = pipelineFor(clock, client, () => ({
    lanes: [worker], open: ports => client.openFollow!(ports), channel: () => new MessageChannel(), frameRate: () => 60, rate: () => 1,
  }));
  if (table) {
    const internal = pipeline as unknown as { flush(): void };
    const flush = internal.flush.bind(pipeline);
    internal.flush = () => {
      const rect = Element.prototype.getBoundingClientRect;
      const style = window.getComputedStyle;
      Element.prototype.getBoundingClientRect = function () { installReads++; return rect.call(this); };
      window.getComputedStyle = (...args) => { installReads++; return style.apply(window, args); };
      try { flush(); }
      finally {
        Element.prototype.getBoundingClientRect = rect;
        window.getComputedStyle = style;
      }
    };
  }
  const viewport = document.createElement('div');
  viewport.style.cssText = 'position:relative;overflow:auto;width:480px;height:240px';
  document.body.append(viewport);
  const mount = document.createElement('div');
  mount.style.cssText = 'position:relative;width:480px;height:240px';
  viewport.append(mount);
  const shared = new SharedSurfaceHost(pipeline, viewport);
  const root = createRoot(mount);
  const close = () => {
    clock.stop();
    flushSync(() => root.unmount());
    shared.dispose();
    pipeline.close();
    viewport.remove();
  };
  try {
    flushSync(() => root.render(<SharedSurfaceContext.Provider value={shared}>
      {table ? <Profiler id="production-lines" onRender={() => { commits++; }}>
        <FamilyHost adapter={tableHostAdapter} chrome={TableChrome} declaration={productionLinesProjection} view="default"
          options={{ country: 'GER', playEfficiency: true }} settings={productionMotionSettings()}
          label="Production lines" subject="production lines"
          widget={{ id: 'production', kind: 'production-lines', configVersion: 1, title: 'Production lines', trackIds: ['t'], countries: { kind: 'all' }, time: { mode: 'follow' } }}
          runtime={runtime} active subscriptions={[{
            name: 'main', source, branch: '1', offset: 0, query: { panel: 'production-lines-at', branchId: '1', country: { tag: 'GER' } },
            channel: 'panel', product: 'production-lines-at',
          }]} offset={0} pin={null} />
      </Profiler>
        : family === 'timeline' ? <FamilyHost adapter={timelineHostAdapter} declaration={diplomaticPactsProjection} view="default"
        options={{ surface: '#16181d', countryTag: 'GER', kinds: null, showEnded: true, firstHour: 92 }}
        label="Diplomatic agreements" subject="diplomacy"
        widget={{ id: 'timeline', kind: 'diplomatic-pacts', configVersion: 1, title: 'Diplomatic agreements', trackIds: ['t'], countries: { kind: 'all' }, time: { mode: 'follow' } }}
        runtime={runtime} active subscriptions={[{
          name: 'main', source, branch: '1', offset: 0, query: { panel: 'diplomatic-pacts', branchId: '1', country: { tag: 'GER' } },
          channel: 'panel', product: 'diplomatic-pacts',
        }]} offset={0} pin={null} />
        : family === 'breakdown' ? <FamilyHost adapter={breakdownHostAdapter} declaration={lossesDeclaration.projection} view="default"
          options={{ view: 'parts', namesInRing: false }}
          label="Equipment losses" subject="equipment losses"
          widget={{ id: 'breakdown', kind: 'equipment-losses', configVersion: 1, title: 'Equipment losses', trackIds: ['t'], countries: { kind: 'all' }, time: { mode: 'follow' } }}
          runtime={runtime} active subscriptions={[{
            name: 'main', source, branch: '1', offset: 0, query: { panel: 'equipment-losses', branchId: '1', country: 'GER' },
            channel: 'panel', product: 'equipment-losses',
          }]} offset={0} pin={null} />
        : <FamilyHost adapter={barsHostAdapter} declaration={armySizeRaceProjection} view="race"
        options={{ surface: '#16181d', top: 10, group: false, split: false, measure: 'divisions', countFor: 'owner' }}
        label="Army size" subject="armies"
        widget={{ id: 'rank', kind: 'army-size', configVersion: 1, title: 'Army size', trackIds: ['t'], countries: { kind: 'all' }, time: { mode: 'follow' } }}
        runtime={runtime} active subscriptions={[{
          name: 'main', source, branch: '1', offset: 0, query: { panel: 'series-rank', branchId: '1' },
          channel: 'panel', product: 'series-rank',
        }]} offset={0} pin={null} />}
    </SharedSurfaceContext.Provider>));
    if (!await until(() => !!read && pipeline.status(read.id).status === 'followed')) throw new Error('Rank subscription did not open');
    const send = (hour: number, value: number | null, france?: number) => port!.postMessage({
      kind: 'panels',
      bytes: datedPanel(read!.id, hour, {
        branchId: '1', hour, from: hour, until: hour, measures: [{ name: 'ownerDivisions', decimals: 0 }],
        refused: value === null ? 'The ranking is incomplete' : null,
        rows: value === null ? [] : (france === undefined ? [{ country: 'GER', reading: value, id: 1 }]
          : [{ country: 'GER', reading: value, id: 1 }, { country: 'FRA', reading: france, id: 2 }])
          .sort((a, b) => b.reading - a.reading).map(({ country, reading, id }) => ({ country, readings: [{
            country, hour, drop: null, missing: null,
            run: { valueRaw: String(reading), firstHour: hour, lastHour: hour, slot: id, countryId: id, startsSegment: false, segmentFirstHour: 0, firstExact: true, lastExact: true },
          }] })),
      }, clock.getSnapshot().seekSequence, read!.route),
    });
    const sendTimeline = (hour: number, reading: 'same' | 'one-pact' | 'two-pacts' = 'one-pact') => port!.postMessage({
      kind: 'panels',
      bytes: datedPanel(read!.id, hour, reading === 'same' ? undefined : {
        hour, nextChange: null, warnings: [], unobserved: [],
        kinds: [{ kind: 'guarantee', name: 'Guarantee', count: reading === 'two-pacts' ? 2 : 1, reason: null }],
        pacts: (reading === 'two-pacts' ? ['ITA', 'FRA'] : ['ITA']).map((second, i) => ({
          kind: 'guarantee', first: 'GER', second, startHour: 92 + i, endHour: null,
          firstSeen: 92 + i, lastSeen: hour, held: true, endedBy: false, goneBy: null,
        })),
      } satisfies DiplomacyPactsReply, clock.getSnapshot().seekSequence, read!.route),
    });
    const sendTable = (hour: number, efficiencies: readonly number[]) => {
      const seek = clock.getSnapshot().seekSequence, { id, route } = read!;
      const first = hour === 100;
      port!.postMessage({ kind: 'panels', bytes: first ? productionMotionPanel(id, hour, seek, route) : datedPanel(id, hour, undefined, seek, route) });
      port!.postMessage({ kind: 'follow', bytes: productionMotionReading(hour, seek, route, efficiencies, first) });
    };
    const sendBreakdown = (hour: number, lead: number) => {
      const amount = (value: number) => ({ numerator: String(value), denominator: '1' });
      const data: EquipmentLossesReply = {
        hour, from: 90, through: hour, landSource: 'destruction', warnings: [],
        breakdown: {
          total: { amount: amount(100), state: 'known', reason: null }, unrecordedHours: 0,
          parts: [lead, 100 - lead].map((value, ordinal) => ({
            key: ordinal ? 'convoys' : 'land', name: ordinal ? 'Convoys' : 'Land', ordinal, nameMissing: null, other: false,
            amount: amount(value), state: 'known', reason: null, share: value / 100, parentShare: value / 100,
            count: null, art: null, last: null, children: [],
          })),
        },
      };
      port!.postMessage({ kind: 'panels', bytes: datedPanel(read!.id, hour, data, clock.getSnapshot().seekSequence, read!.route) });
    };
    const overlay = () => mount.querySelector('.fh-overlay')?.textContent ?? null;
    const sharedActive = () => mount.querySelector('.fh-frame')?.getAttribute('data-shared-surface') === '1';
    const canvas = () => mount.querySelector<HTMLCanvasElement>('canvas.fh-canvas')!;
    const placement = () => Number(canvas()?.dataset.placement);
    const view = () => pipeline.view(placement());
    const inspecting = () => pipeline.inspecting(placement());
    const delayPresentations = () => {
      const pending: FromLane[] = heldPresentations = [];
      return () => {
        heldPresentations = null;
        for (const message of pending) deliver(message);
      };
    };
    const initial = async (france?: number) => {
      send(100, 37, france);
      if (!await until(() => sharedActive() && labels.has('37') && view()?.through === 100)) {
        throw new Error('Initial rank did not install on the shared canvas');
      }
    };
    const play = () => {
      clock.setPlaying(true);
      const anchor = clock.composedAt();
      return (offset: number, publish = true) => { now = anchor + offset; if (publish) frames.tick(now); };
    };
    return { send, sendTimeline, sendBreakdown, sendTable, initial, play, view, inspecting, delayPresentations, overlay, sharedActive, labels, canvas, mount, close,
      trackWidths, counters: () => ({ commits, installReads }) };
  } catch (error) {
    close();
    throw error;
  }
}

async function checkHostedRefusal() {
  const { send, initial, play, view, overlay, sharedActive, labels, mount, close } = await mountHostedMotion();
  try {
    await initial();
    send(101, null);
    const tick = play();
    const refusal = await until(() => {
      tick(1500);
      return view()?.through === 101 && sharedActive() && overlay()?.includes('The ranking is incomplete') === true;
    });
    if (!refusal) throw new Error('Rank refusal did not install while keeping the shared canvas active');
    labels.clear();
    const held = await until(() => {
      tick(2500);
      return overlay() === null && sharedActive() && labels.has('37');
    });
    if (!held) throw new Error('Expired rank refusal did not reveal the held reading');
    const gap = view();
    labels.clear();
    mount.querySelector<HTMLElement>('.fh-body')!.focus();
    const rebound = await until(() => {
      tick(2500);
      const rebound = view();
      return overlay() === null && labels.has('37') && rebound?.through === 100
        && (rebound.installedBinding ?? 0) > (gap?.installedBinding ?? 0);
    });
    send(103, 83);
    labels.clear();
    const resumed = await until(() => {
      tick(3500);
      return overlay() === null && labels.has('83') && view()?.through === 103;
    });
    return { through: gap?.through, painted: gap?.painted, rebound, resumed };
  } finally { close(); }
}

let hoverRank: Awaited<ReturnType<typeof mountHostedMotion>> | null = null;

async function mountHostedHover() {
  const rank = hoverRank = await mountHostedMotion();
  await rank.initial(20);
  const output = rank.view()!;
  const nav = output.fields!.nav as readonly (readonly unknown[])[];
  const [, , , , , , top, height] = nav[0]!;
  const box = rank.canvas().getBoundingClientRect();
  return { x: box.left + 32 * box.width / output.viewport!.width, y: box.top + (Number(top) + Number(height) / 2) * box.height / output.viewport!.height };
}

async function checkHostedHover() {
  const rank = hoverRank!;
  const currentTip = () => tooltipStore.get()?.content;
  const tipShows = (value: string) => currentTip()?.rows?.some(row => row.value === value) === true;
  const rowKey = () => (rank.view()?.fields?.tooltip as FamilyTooltipField | undefined)?.text?.rowKey;
  try {
    if (!await until(() => tipShows('37'))) throw new Error('The initial tooltip did not show the recorded 37 divisions');
    const before = rowKey();
    const tick = rank.play();
    rank.send(101, 37, 83);
    rank.labels.clear();
    tick(1500, false);
    if (!await until(() => rank.labels.has('83'))) throw new Error('The worker did not paint the new rank before publication');
    const behind = rank.view()?.through;
    const closed = await until(() => currentTip() === undefined);
    const replaced = await until(() => {
      tick(1500);
      return rank.view()?.through === 101 && tipShows('83');
    });
    return { before, behind, closed, replaced, after: rowKey(), installed: rank.view()?.through };
  } finally {
    hoverRank = null;
    rank.close();
  }
}

type HostedMotion = Awaited<ReturnType<typeof mountHostedMotion>>;
let hoverTimeline: HostedMotion | null = null;

async function mountHostedTimelineHover(twoPacts = false) {
  const timeline = await mountHostedMotion('timeline');
  try {
    timeline.sendTimeline(100, twoPacts ? 'two-pacts' : 'one-pact');
    if (!await until(() => timeline.sharedActive() && timeline.view()?.through === 100 && !!timeline.view()?.fields?.nav)) {
      throw new Error('Initial timeline did not install');
    }
    const output = timeline.view()!;
    const nav = output.fields!.nav as readonly (readonly unknown[])[];
    const box = timeline.canvas().getBoundingClientRect();
    const width = output.viewport!.width;
    const left = Math.floor(width * .38) + PLOT_GAP;
    const x = left + (width - RIGHT_PAD - left) * .86;
    hoverTimeline = timeline;
    return nav.filter(([key]) => String(key).startsWith('agreement:')).map(([, , , , , , top, height]) => ({
      x: box.left + x * box.width / width,
      y: box.top + (Number(top) + Number(height) / 2) * box.height / output.viewport!.height,
    }));
  } catch (error) {
    timeline.close();
    throw error;
  }
}

async function checkHostedTimelineHover() {
  const timeline = hoverTimeline!;
  const tip = () => (timeline.view()?.fields?.tooltip as FamilyTooltipField | undefined);
  const shown = () => tooltipStore.get()?.content.subtitle;
  let closed = 0;
  let measuring = false;
  const stop = tooltipStore.subscribe(() => { if (measuring && !tooltipStore.get()) closed++; });
  try {
    if (!await until(() => tip()?.key.startsWith('span:') === true && shown() === formatDateHover(99))) {
      throw new Error(`The initial tooltip did not show the span at hour 99: ${tip()?.key} ${shown()}`);
    }
    const target = tip()!.key.split('\u001f').slice(0, 2).join('\u001f');
    const tick = timeline.play();
    const hours = [];
    for (const hour of [101, 102, 103, 104]) {
      timeline.sendTimeline(hour, 'same');
      if (!await until(() => {
        tick((hour - 100) * 1000);
        return tip()?.key.startsWith(target + '\u001f') === true && shown() === formatDateHover(hour - 1);
      })) throw new Error(`The tooltip did not refresh to hour ${hour - 1}: ${tip()?.key} ${shown()}`);
      if (measuring) hours.push(tip()?.text?.hour);
      measuring = true;
    }
    return { closed, hours };
  } finally {
    stop();
    hoverTimeline = null;
    timeline.close();
  }
}

async function checkTimelineHoverAcrossReadings() {
  const timeline = hoverTimeline!;
  const shown = () => tooltipStore.get()?.content.subtitle;
  let closed = 0;
  try {
    if (!await until(() => shown() === formatDateHover(99))) throw new Error('The initial agreement tooltip did not open');
    const stop = tooltipStore.subscribe(() => { if (!tooltipStore.get()) closed++; });
    try {
      const tick = timeline.play();
      timeline.sendTimeline(102, 'two-pacts');
      tick(2000, false);
      if (!await until(() => timeline.labels.has('2 in force'))) throw new Error('The worker did not paint the reading with a second agreement');
      const behind = timeline.view()?.through;
      const held = shown() === formatDateHover(99);
      const refreshed = await until(() => {
        tick(2000);
        return timeline.view()?.through === 102 && shown() === formatDateHover(101);
      });
      return { behind, held, refreshed, closed };
    } finally { stop(); }
  } finally {
    hoverTimeline = null;
    timeline.close();
  }
}

let releaseTimelineHover: (() => void) | undefined;

async function pauseTimelineHoverReplacement() {
  const timeline = hoverTimeline!;
  if (!await until(() => tooltipStore.get()?.content.subtitle === formatDateHover(99))) throw new Error('The initial agreement tooltip did not open');
  releaseTimelineHover = timeline.delayPresentations();
}

async function checkTimelineHoverReplacement() {
  const timeline = hoverTimeline!;
  const field = () => (timeline.view()?.fields?.tooltip as FamilyTooltipField | undefined)?.key;
  try {
    if (!await until(() => timeline.inspecting()?.includes('FRA') === true)) throw new Error('The pointer did not reach the second agreement');
    const pending = field()?.includes('ITA');
    const closed = !tooltipStore.get();
    releaseTimelineHover!();
    const replaced = await until(() => field()?.includes('FRA') === true
      && tooltipStore.get()?.content.rows.some(row => row.label === 'Since' && row.value === formatDateOnly(93)) === true);
    return { pending, closed, replaced };
  } finally {
    releaseTimelineHover = undefined;
    hoverTimeline = null;
    timeline.close();
  }
}

let productionHost: HostedMotion | null = null;

async function mountHostedTableHover() {
  const table = productionHost = await mountHostedMotion('table');
  try {
    table.sendTable(100, [20, 60]);
    if (!await until(() => table.sharedActive() && table.view()?.through === 100 && !!table.view()?.fields?.nav)) {
      throw new Error('Initial Production lines did not install');
    }
    const output = table.view()!;
    const nav = output.fields!.nav as readonly (readonly unknown[])[];
    const [, , , , , , top, height] = nav[0]!;
    const box = table.canvas().getBoundingClientRect();
    return { x: box.left + 32 * box.width / output.viewport!.width, y: box.top + (Number(top) + Number(height) / 2) * box.height / output.viewport!.height };
  } catch (error) {
    productionHost = null;
    table.close();
    throw error;
  }
}

async function checkHostedTableMotion() {
  const table = productionHost!;
  const currentTip = () => tooltipStore.get()?.content;
  const tipShows = (value: string) => currentTip()?.rows?.some(row => row.label === 'Efficiency' && row.valueState?.kind === 'known' && row.valueState.text === value) === true;
  try {
    if (!await until(() => tipShows('60%'))) throw new Error('The initial tooltip did not show the recorded 60% efficiency');
    const tick = table.play();
    table.sendTable(101, [80, 10]);
    const initialWidths = new Set(table.trackWidths);
    const before = table.counters();
    tick(500, false);
    if (!await until(() => [...table.trackWidths].some(width => !initialWidths.has(width)))) throw new Error('The worker did not paint an intermediate Efficiency width');
    const after = table.counters();
    const held = tipShows('60%') && table.view()?.through === 100;
    table.labels.clear();
    tick(1000, false);
    if (!await until(() => table.labels.has('80%'))) throw new Error('The worker did not paint the recorded reorder');
    const behind = table.view()?.through;
    const closed = await until(() => currentTip() === undefined);
    const replaced = await until(() => {
      tick(1000);
      return table.view()?.through === 101 && tipShows('80%');
    });
    return { commits: after.commits - before.commits, installReads: after.installReads - before.installReads, held, behind, closed, replaced };
  } finally {
    productionHost = null;
    table.close();
  }
}

Object.assign(window, {
  checkHostedRefusal, mountHostedHover, checkHostedHover, mountHostedTimelineHover, checkHostedTimelineHover,
  checkTimelineHoverAcrossReadings, pauseTimelineHoverReplacement, checkTimelineHoverReplacement,
  mountHostedTableHover, checkHostedTableMotion,
});


let hoverBreakdown: HostedMotion | null = null;

async function mountHostedBreakdownHover() {
  const breakdown = hoverBreakdown = await mountHostedMotion('breakdown');
  try {
    breakdown.sendBreakdown(100, 80);
    if (!await until(() => breakdown.sharedActive() && breakdown.view()?.through === 100 && !!breakdown.view()?.fields?.nav)) {
      throw new Error('Initial breakdown did not install');
    }
    const { fields, viewport } = breakdown.view()!;
    const rows = fields!.nav as readonly (readonly unknown[])[];
    const [, , , , , , top, height] = rows[1]!;
    const box = breakdown.canvas().getBoundingClientRect();
    const bodyTop = viewport!.width < 420 ? 44 : 46;
    return { x: box.left + 42, y: box.top + (bodyTop + Number(top) + Number(height) / 2) * box.height / viewport!.height };
  } catch (error) {
    breakdown.close();
    throw error;
  }
}

async function checkHostedBreakdownHover() {
  const breakdown = hoverBreakdown!;
  const tip = () => (breakdown.view()?.fields?.tooltip as FamilyTooltipField | undefined)?.text;
  const recorded = (hour: number, value: string) =>
    tip()?.hour === hour && tip()?.rowKey === 'convoys' &&
    tooltipStore.get()?.content.rows?.some(row => row.value === value) === true;
  try {
    if (!await until(() => recorded(100, '20 units'))) throw new Error('The initial Convoys tooltip did not open');
    breakdown.sendBreakdown(101, 70);
    const tick = breakdown.play();
    const midpoint = await until(() => {
      tick(500);
      return breakdown.view()?.through === 100 && recorded(100, '20 units');
    });
    const next = await until(() => {
      tick(1500);
      return breakdown.view()?.through === 101 && recorded(101, '30 units');
    });
    return { midpoint, next };
  } finally {
    hoverBreakdown = null;
    breakdown.close();
  }
}

Object.assign(window, { mountHostedBreakdownHover, checkHostedBreakdownHover });
