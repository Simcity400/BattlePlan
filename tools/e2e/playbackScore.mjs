import { PNG } from 'pngjs';
import { mergeWidgetOutcomes } from './sweepHelpers.mjs';
import { windowLosses } from './verdicts.mjs';

export const SCORE_CLOCK = 'score-clock';
export const SCORE_TRACE = ['disabled-by-default-display.framedisplayed', 'blink.user_timing'];
const FRAME_BUDGET = 1000 / 60;
const MAX_TICK_GAP = 1000;

export function playbackPasses(results, run = {}) {
  if (run.runId) results = results.filter(row => row.runId === run.runId);
  const scores = results.filter(result => result.area === 'playback' && result.playbackPass === 'score');
  const verdicts = results.filter(result => result.area === 'playback-verdict');
  const disturbed = [...results.filter(result => result.area === 'playback' && result.playbackPass !== 'score'), ...verdicts];
  const key = ({ playbackGroup, session, page, speed, scroll }) => JSON.stringify([playbackGroup ?? session, page, speed, scroll]);
  const scoreKeys = new Set(scores.map(key)), verdictKeys = new Set(verdicts.map(key));
  const missing = [...scores.filter(row => !verdictKeys.has(key(row))).map(row => ({ ...row, required: 'verdict' })),
    ...verdicts.filter(row => !scoreKeys.has(key(row))).map(row => ({ ...row, required: 'score' }))];
  if (!run.playbackPlan) return { scores, disturbed, missing };
  const pairs = Map.groupBy([...scores, ...verdicts], key);
  for (const { group, page, speeds, fixedScroll, plannedScrolls = [] } of run.playbackPlan) {
    const matching = [...scores, ...verdicts].filter(row => row.playbackGroup === group && row.page === page);
    const scrolls = fixedScroll == null ? new Set([0, ...plannedScrolls, ...matching.map(row => row.scroll)]) : [fixedScroll];
    for (const scroll of scrolls) for (const speed of speeds) {
      const row = { playbackGroup: group, page, speed, scroll };
      if (!pairs.has(key(row))) pairs.set(key(row), [row]);
    }
  }
  const errors = [];
  for (const rows of pairs.values()) {
    const a = rows.filter(row => row.playbackPass === 'score'), b = rows.filter(row => row.playbackPass === 'verdict');
    const add = reason => errors.push({ ...rows[0], reason });
    if (!a.length || !b.length) add(`missing playback ${!a.length && !b.length ? 'score and verdict passes' : !a.length ? 'score pass' : 'verdict pass'}`);
    if (a.length > 1 || b.length > 1) add(`duplicate playback ${a.length > 1 ? 'score' : 'verdict'} rows`);
    if (a.length !== 1 || b.length !== 1) continue;
    if (!a[0].session || !b[0].session || a[0].session === b[0].session) add('score and verdict require distinct sessions');
    if (run.sessions && [a[0], b[0]].some(row => !run.sessions.some(session => session.name.replaceAll(' ', '-') === row.session &&
      session.playbackPass === row.playbackPass && session.playbackGroup === row.playbackGroup && session.appExit === 0 && session.sweepExit === 0)))
      add('score and verdict did not come from the planned sessions with clean exits');
    for (const field of ['fixture', 'branch', 'page', 'startHour', 'placementIds', 'viewport', 'scroll', 'speed', 'motion', 'seconds']) {
      if (field === 'seconds' && !a[0].binding?.seconds && !b[0].binding?.seconds) continue;
      if (a[0].binding?.[field] == null || JSON.stringify(a[0].binding[field]) !== JSON.stringify(b[0].binding?.[field])) add(`missing or different ${field} in score and verdict`);
    }
    if (a[0].binding?.fixture !== run.fixture?.sha256 || a[0].binding?.page !== a[0].page || a[0].binding?.speed !== a[0].speed || a[0].binding?.scroll !== a[0].scroll)
      add('score did not measure the planned fixture, page, speed and scroll');
  }
  return { scores, disturbed, missing: errors };
}

export async function capturePlaybackWindow(pass, { app, play, wait, pause, snapshot, unwatch, samplePixels }) {
  const score = pass === 'score';
  const before = snapshot && await app.evaluate(snapshot);
  const beforePixels = await samplePixels?.();
  const anchor = score ? await app.evaluate(`performance.timeOrigin + performance.mark(${JSON.stringify(SCORE_CLOCK)}).startTime`) : before?.at;
  try {
    await play();
    const initial = await wait();
    const after = await app.evaluate(snapshot);
    if (score) return { before, anchor, after, ...(samplePixels ? { beforePixels, afterPixels: await samplePixels() } : {}) };
    const outcomes = await app.evaluate('__e2e.endWidgetOutcomes()');
    const inventory = new Map(initial.map(widget => [widget.id, widget]));
    const afterWidgets = after.widgets ?? after;
    for (const widget of afterWidgets)
      if (widget.visible && !inventory.get(widget.id)?.visible) inventory.set(widget.id, widget);
    if (!outcomes || typeof outcomes !== 'object' || Array.isArray(outcomes) ||
        [...inventory.values()].some(widget => widget.visible && !Object.hasOwn(outcomes, widget.id)))
      throw new Error('missing playback widget outcomes');
    const settled = Object.fromEntries(afterWidgets.map(widget => [widget.id, widget.outcome === 'loading' ? { ...widget, outcome: 'error' } : widget]));
    const widgets = mergeWidgetOutcomes(mergeWidgetOutcomes([...inventory.values()], outcomes), settled);
    const outcomeReasons = widgets.filter(widget => widget.visible).flatMap(widget => {
      const name = widget.title ?? widget.id;
      if (['error', 'refusal', 'loading-recovered'].includes(widget.outcome))
        return [`${name}: ${widget.detail ?? widget.outcome}`];
      return widget.loading ? [`${name}: showed loading during playback`] : [];
    });
    return { initial, before, anchor, after, widgets, outcomeReasons, placeholders: await unwatch?.() };
  } finally {
    await pause();
  }
}

function visibleBySurface(placements) {
  const byId = new Map();
  for (const placement of placements) {
    const held = byId.get(placement.id);
    if (!held || (held.surface === 'page' && placement.surface !== 'page') || (held.surface === placement.surface && placement.visible))
      byId.set(placement.id, placement);
  }
  const counts = new Map();
  for (const { surface, visible } of byId.values()) counts.set(surface, (counts.get(surface) ?? 0) + Number(visible));
  return counts;
}

export function scoreBoundaries(before, after, expected, { requirePlacements = false } = {}) {
  const reasons = [];
  const beforeById = new Map(before.widgets.map(widget => [widget.id, widget]));
  for (const [label, snapshot] of [['before', before], ['after', after]]) {
    const widgets = snapshot === before ? beforeById : new Map(snapshot.widgets.map(widget => [widget.id, widget]));
    for (const id of expected) {
      const widget = widgets.get(id);
      const previous = beforeById.get(id);
      const name = widget?.title ?? previous?.title ?? id;
      if (!widget?.visible) { reasons.push(`${label} playback: ${name} is missing or hidden`); continue; }
      if (['loading', 'error', 'refusal'].includes(widget.outcome))
        reasons.push(`${label} playback: ${name}: ${widget.detail ?? (widget.outcome === 'loading' ? 'still loading' : widget.outcome)}`);
      if (widget.outcome !== 'content') continue;
      const visible = visibleBySurface(widget.placements);
      if (requirePlacements && !visible.size) reasons.push(`${label} playback: ${name} has no visible placement`);
      const required = new Map([...visible.keys()].map(surface => [surface, 1]));
      if (label === 'after') {
        for (const [surface, count] of visibleBySurface(previous?.placements ?? []))
          if (count) required.set(surface, count);
      }
      for (const [surface, count] of required) {
        const shown = visible.get(surface) ?? 0;
        if (shown === 0 && count === 1)
          reasons.push(`${label} playback: ${name} has no visible ${surface} placement`);
        else if (shown < count)
          reasons.push(`${label} playback: ${name} has ${shown} of ${count} visible ${surface} placements`);
      }
    }
    for (const name of snapshot.placeholders) reasons.push(`${label} playback: visible loading placeholder (${name})`);
  }
  if (!expected.length) reasons.push('no visible dashboard placements');
  return reasons;
}

export function windowBinding(snapshot, fixture, seconds) {
  const placementIds = [], placements = [];
  for (const widget of snapshot.widgets) {
    if (!widget.visible) continue;
    const bySurface = new Map();
    const visible = new Map();
    for (const placement of widget.placements) {
      if (!placement.visible) continue;
      if (!visible.has(placement.id) || placement.surface !== 'page') visible.set(placement.id, placement.surface);
    }
    for (const [id, surface] of visible) {
      const ordinal = bySurface.get(surface) ?? 0;
      bySurface.set(surface, ordinal + 1);
      placements.push([widget.id, id, surface]);
      placementIds.push([widget.id, surface, ordinal]);
    }
  }
  return { ...snapshot.surface, fixture, seconds, placements: placements.sort(), placementIds: placementIds.sort() };
}

export function checkBoundaryPixels(before, after, left, right, content) {
  if (!left || !right || !content) return null;
  const a = PNG.sync.read(left), b = PNG.sync.read(right);
  if (a.width !== b.width || a.height !== b.height) return null;
  const [width, height] = before.surface.viewport;
  const box = (frame, id) => frame.widgets.find(widget => widget.id === id)?.crop;
  const checked = [];
  const byWidget = Map.groupBy(content, row => row.widget);
  for (const [widget, rows] of byWidget) {
    const rect = box(before, widget);
    if (!rect || JSON.stringify(rect) !== JSON.stringify(box(after, widget))) continue;
    const [l, t, r, btm] = rect;
    const x1 = Math.max(0, Math.ceil(l * a.width / width)), x2 = Math.min(a.width, Math.floor(r * a.width / width));
    const y1 = Math.max(0, Math.ceil(t * a.height / height)), y2 = Math.min(a.height, Math.floor(btm * a.height / height));
    if (x1 >= x2 || y1 >= y2) continue;
    let changed = false;
    for (let y = y1; y < y2 && !changed; y++) {
      const from = (y * a.width + x1) * 4, to = (y * a.width + x2) * 4;
      changed = !a.data.subarray(from, to).equals(b.data.subarray(from, to));
    }
    checked.push({ widget, pixelsChanged: changed, loggedChange: rows.every(row => row.recorded) ? rows.some(row => row.changes > 0) : null });
  }
  return checked;
}

export function playingWindow(records, { anchor, end, seconds, speed, startHour, lastHour, playingAtEnd }) {
  const reasons = [];
  const ticks = records.filter(r => r.t === 'tick' && r.at >= anchor && r.at <= end).sort((a, b) => a.at - b.at);
  const start = ticks.findIndex(tick => tick.playing);
  const first = ticks[start];
  const from = first?.at ?? null;
  const to = from === null ? null : from + seconds * 1000;
  const active = first ? ticks.slice(start) : [];
  const last = active.find(tick => tick.at >= to);
  if (!first || !last || !playingAtEnd || active.some(tick => !tick.playing || tick.speed !== speed || tick.seek !== first.seek))
    reasons.push('playback did not run uninterrupted to the trailing boundary');
  if (startHour != null && first && Math.floor(first.hour) !== startHour)
    reasons.push('the playing clock did not start at the bound start hour');
  if (!Number.isFinite(lastHour) || active.some(tick => tick.hour >= lastHour)) reasons.push('playback reached or did not record the end of the branch');
  const time = tick => tick.composedAt ?? tick.at;
  let longestTickGap = 0, gameHours = null;
  let lastAdvanceAt = from;
  for (let i = 1; i < active.length && active[i - 1].at < to; i++) {
    const previous = active[i - 1], next = active[i];
    const gap = next.at - previous.at;
    const expected = (time(next) - time(previous)) * speed / 1000;
    const progress = next.hour - previous.hour;
    longestTickGap = Math.max(longestTickGap, gap);
    if (gap >= MAX_TICK_GAP || expected < 0 || (progress === 0 && next.at - lastAdvanceAt > 2 * FRAME_BUDGET) || Math.abs(progress - expected) > .02 * expected + .02)
      reasons.push(`playback clock stalled or skipped between observations at ${previous.hour} and ${next.hour}`);
    if (progress > 0) lastAdvanceAt = next.at;
    if (next.at >= to && gap > 0) gameHours = previous.hour - first.hour + progress * (to - previous.at) / gap;
  }
  if (from !== null) {
    const lost = windowLosses(records, anchor, end);
    if (lost.count) reasons.push(`the perf log lost ${lost.count} playback records (${lost.sources.join(', ')})`);
  }
  return { from, to, seconds, gameHours, longestTickGap, reasons };
}

function cpuWindow(samples, start, end, threads, gameHours, pictures) {
  const reasons = [];
  const boundary = (at, read) => {
    const i = samples.findIndex(sample => sample.at >= at);
    const next = samples[i];
    if (next?.at === at) return read(next);
    const previous = samples[i - 1];
    if (!previous || !next || next.at - previous.at > 250) return NaN;
    const a = read(previous), b = read(next);
    return a + (b - a) * (at - previous.at) / (next.at - previous.at);
  };
  const delta = read => boundary(end, read) - boundary(start, read);
  const work = threads.map(({ role, pid, tid }) => {
    const ms = delta(row => row.threads[`${pid}:${tid}`]) / 10000;
    if (!(ms >= 0)) reasons.push(`Windows thread CPU missing for ${role}`);
    return { role, pid, tid, ms: ms >= 0 ? ms : null, msPerGameHour: ms >= 0 && gameHours > 0 ? ms / gameHours : null,
      msPerPicture: ms >= 0 && pictures > 0 ? ms / pictures : null };
  });
  const capacity = delta(row => row.capacity);
  const outsideCpu = capacity > 0 ? 100 * Math.max(0, capacity - delta(row => row.idle) - delta(row => row.job)) / capacity : null;
  if (!Number.isFinite(outsideCpu)) reasons.push('outside-Job CPU load was not recorded');
  return { work, outsideCpu, reasons };
}

export function scoreTiming(events, records, window, { samples, lanes, placements, traceLost, throttle }) {
  const clock = playingWindow(records, window);
  const { from, to, gameHours } = clock;
  const { reasons } = clock;
  if (traceLost !== false) reasons.push(traceLost ? 'Chromium trace lost events' : 'Chromium did not report trace integrity');
  const marks = events.filter(event => event.name === SCORE_CLOCK);
  if (marks.length !== 1) return { ...clock, reasons: [...reasons, 'the renderer score clock was not recorded uniquely'] };
  const [mark] = marks;
  const workerMarks = events.filter(event => /^score-draw-\d+$/.test(event.name) && event.pid === mark.pid);
  const threads = [mark, ...workerMarks].map(({ name, pid, tid }) => ({ role: name === SCORE_CLOCK ? 'renderer main' : name.slice(6).replace('-', ' worker '), pid, tid }));
  if (workerMarks.length !== lanes || new Set(threads.map(thread => thread.tid)).size !== threads.length || new Set(workerMarks.map(event => event.name)).size !== lanes)
    reasons.push('the trace did not uniquely identify every draw worker');
  if (from === null) return clock;
  const origin = window.anchor - mark.ts / 1000;
  const native = [...new Set(events.filter(event => event.name === 'Display::FrameDisplayed').map(event => origin + event.ts / 1000))]
    .sort((a, b) => a - b);
  const presented = native.filter(at => at >= from && at <= to);
  const baselinePresentation = native.findLast(at => at < from);
  if (baselinePresentation === undefined) reasons.push('no native dashboard presentation before the score interval');
  const gaps = presented.slice(1).map((at, i) => at - presented[i]).sort((a, b) => a - b);
  const quantile = q => gaps[Math.ceil(gaps.length * q) - 1] ?? null;
  const longestGap = gaps.length ? Math.max(presented[0] - from, gaps.at(-1), to - presented.at(-1)) : null;
  const presentation = { count: presented.length, p95: quantile(.95), longestGap,
    covers: longestGap !== null && longestGap <= 2 * FRAME_BUDGET && presented.length >= Math.floor(window.seconds * 60),
    assumption: 'The hosted dashboard is the only presenting output.' };
  if (!presented.length) reasons.push('no native dashboard presentations recorded');

  const byPlacement = new Map(placements.map(([widget, id, surface]) => [String(id), { widget, id, surface, changes: 0, missingFrames: 0, recorded: false }]));
  const visible = new Map(), pending = new Map();
  let matched = 0, measured = 0, i = 0;
  const changes = records.filter(r => r.t === 'content-change' && r.at <= to && byPlacement.has(String(r.placement)))
    .sort((a, b) => a.at - b.at);
  while (i < changes.length && changes[i].at < (baselinePresentation ?? from)) {
    const row = changes[i++];
    visible.set(String(row.placement), row.version);
    byPlacement.get(String(row.placement)).recorded = true;
  }
  for (const at of presented) {
    while (i < changes.length && changes[i].at < at) {
      const row = changes[i++], id = String(row.placement);
      byPlacement.get(id).recorded = true;
      measured++;
      if (at - row.at <= 2 * FRAME_BUDGET) matched++;
      pending.set(id, row.version);
    }
    for (const [id, version] of pending) {
      if (version !== null && visible.get(id) !== version) byPlacement.get(id).changes++;
      visible.set(id, version);
    }
    for (const [id, row] of byPlacement) if (visible.get(id) == null) row.missingFrames++;
    pending.clear();
  }
  const content = [...byPlacement.values()];
  const unrecorded = content.filter(row => !row.recorded);
  if (!content.length || unrecorded.length) reasons.push(`content diagnostics missing for ${unrecorded.map(row => row.id).join(', ') || 'all placements'}`);
  const pictures = content.reduce((n, row) => n + row.changes, 0);
  const cpu = cpuWindow(samples, from, to, threads, gameHours, pictures);
  reasons.push(...cpu.reasons);
  return { ...clock, content, pictures, presentation, work: cpu.work, outsideCpu: Number.isFinite(cpu.outsideCpu) ? cpu.outsideCpu : null,
    throttle, association: { matched, records: measured + changes.length - i }, reasons };
}
