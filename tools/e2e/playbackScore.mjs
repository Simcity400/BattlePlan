import { PNG } from 'pngjs';
import { mergeWidgetOutcomes } from './sweepHelpers.mjs';
import { windowLosses } from './verdicts.mjs';

export const SCORE_CLOCK = 'score-clock';
export const SCORE_TRACE = ['disabled-by-default-display.framedisplayed', 'blink.user_timing'];
const FRAME_BUDGET = 1000 / 60;
const MAX_TICK_GAP = 1000;

export function playbackPasses(results, run = {}) {
  if (run.runId) results = results.filter(row => !row.runId || row.runId === run.runId);
  const scores = results.filter(result => result.area === 'playback' && result.playbackPass === 'score');
  const verdicts = results.filter(result => result.area === 'playback-verdict');
  const disturbed = [...results.filter(result => result.area === 'playback' && result.playbackPass !== 'score'), ...verdicts];
  const key = ({ playbackGroup, page, speed, scroll }) => JSON.stringify([playbackGroup, page, speed, scroll]);
  const pairs = Map.groupBy([...scores, ...verdicts], key);
  for (const { group, page, speeds, fixedScroll, plannedScrolls = [] } of run.playbackPlan ?? []) {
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
    const add = (reason, unverified = false) => errors.push({ ...rows[0], reason, unverified });
    if (!a.length || !b.length) add(`missing playback ${!a.length && !b.length ? 'score and verdict passes' : !a.length ? 'score pass' : 'verdict pass'}`);
    if (a.length > 1 || b.length > 1) add(`duplicate playback ${a.length > 1 ? 'score' : 'verdict'} rows`);
    const hasSession = row => run.sessions?.some(session => session.name?.replaceAll(' ', '-') === row.session &&
      session.playbackPass === row.playbackPass && session.playbackGroup === row.playbackGroup && session.appExit === 0 && session.sweepExit === 0);
    if (!run.runId || !run.fixture?.sha256 || [...a, ...b].some(row => row.runId !== run.runId || !row.playbackGroup || !hasSession(row)))
      add('unverified split provenance: run, fixture and clean session metadata are required', true);
    if (a.length !== 1 || b.length !== 1) continue;
    if (!a[0].session || !b[0].session || a[0].session === b[0].session) add('score and verdict require distinct sessions');
    if (!a[0].binding || !b[0].binding) {
      add('unverified split provenance: both surface bindings are required', true);
      continue;
    }
    for (const field of ['fixture', 'branch', 'page', 'startHour', 'placementIds', 'viewport', 'scroll', 'speed', 'motion', 'seconds']) {
      if (field === 'seconds' && !a[0].binding?.seconds && !b[0].binding?.seconds) continue;
      if (a[0].binding?.[field] == null || JSON.stringify(a[0].binding[field]) !== JSON.stringify(b[0].binding?.[field])) add(`missing or different ${field} in score and verdict`);
    }
    if (a[0].binding?.fixture !== run.fixture?.sha256 || a[0].binding?.page !== a[0].page || a[0].binding?.speed !== a[0].speed || a[0].binding?.scroll !== a[0].scroll)
      add('score did not measure the planned fixture, page, speed and scroll');
  }
  return { scores, disturbed, missing: errors };
}

export async function capturePlaybackWindow(pass, { app, play, wait, pause, snapshot, inventory, unwatch, samplePixels }) {
  const split = pass !== 'combined';
  const score = pass === 'score';
  const before = split && snapshot ? await app.evaluate(snapshot) : undefined;
  const beforePixels = await samplePixels?.();
  const anchor = score ? await app.evaluate(`performance.timeOrigin + performance.mark(${JSON.stringify(SCORE_CLOCK)}).startTime`) : before?.at;
  try {
    await play();
    const initial = await wait();
    const after = split ? await app.evaluate(snapshot) : { widgets: await app.evaluate(inventory).catch(() => []) };
    if (score) return { before, anchor, after, ...(samplePixels ? { beforePixels, afterPixels: await samplePixels() } : {}) };
    const outcomes = split ? await app.evaluate('__e2e.endWidgetOutcomes()') :
      await app.evaluate('__e2e.endWidgetOutcomes?.() ?? {}').catch(() => ({}));
    const observed = new Map(initial.map(widget => [widget.id, widget]));
    const afterWidgets = after.widgets ?? after;
    for (const widget of afterWidgets)
      if (split && widget.visible && !observed.get(widget.id)?.visible) observed.set(widget.id, widget);
    if (split && (!outcomes || typeof outcomes !== 'object' || Array.isArray(outcomes) ||
        [...observed.values()].some(widget => widget.visible && !Object.hasOwn(outcomes, widget.id))))
      throw new Error('missing playback widget outcomes');
    const settled = Object.fromEntries(afterWidgets.map(widget => [widget.id, widget.outcome === 'loading' ? { ...widget, outcome: 'error' } : widget]));
    const widgets = mergeWidgetOutcomes(mergeWidgetOutcomes([...observed.values()], outcomes), settled);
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

function logicalPlacements(widget) {
  const byId = new Map();
  for (const placement of widget?.placements ?? []) {
    const held = byId.get(placement.id);
    if (!held || (held.surface === 'page' && placement.surface !== 'page') || (held.surface === placement.surface && placement.visible))
      byId.set(placement.id, placement);
  }
  if (!byId.size && widget?.notice) return [{ id: null, surface: 'notice', identity: 'notice', visible: true, notice: widget.notice }];
  return [...byId.values()].map(placement => {
    const notice = placement.notice ?? (byId.size === 1 ? widget.notice : null);
    return { ...placement, identity: placement.identity ?? placement.surface, visible: Boolean(notice) || placement.visible, notice };
  });
}

export function scoreBoundaries(before, after, expected, { requirePlacements = false } = {}) {
  const reasons = [];
  const start = new Map(before.widgets.map(widget => [widget.id, widget]));
  const end = new Map(after.widgets.map(widget => [widget.id, widget]));
  for (const id of expected) {
    const first = start.get(id), last = end.get(id), name = first?.title ?? last?.title ?? id;
    const initial = logicalPlacements(first), final = logicalPlacements(last);
    const required = new Set([...initial, ...final].filter(place => place.id !== null).map(place => place.identity));
    for (const [label, widget, placements] of [['before', first, initial], ['after', last, final]]) {
      const at = `${label} playback: ${name}`;
      if (!widget?.visible) { reasons.push(`${at} is missing or hidden`); continue; }
      if (['loading', 'error'].includes(widget.outcome) || (widget.outcome !== 'content' && !widget.notice))
        reasons.push(`${at}: ${widget.detail ?? (widget.outcome === 'loading' ? 'still loading' : widget.outcome)}`);
      const identities = new Set(placements.map(place => place.identity));
      if (identities.size !== placements.length) reasons.push(`${at} has ambiguous placement identities`);
      if (requirePlacements && !placements.length) reasons.push(`${at} has no visible placement`);
      const visible = new Set(placements.filter(place => place.visible).map(place => place.identity));
      if (placements.length === 1 && placements[0].id === null && required.size === 1) continue;
      for (const identity of required) if (!visible.has(identity)) reasons.push(`${at} has no visible ${identity} placement`);
    }
  }
  for (const [label, snapshot] of [['before', before], ['after', after]]) {
    for (const name of snapshot.placeholders) reasons.push(`${label} playback: visible loading placeholder (${name})`);
  }
  if (!expected.length) reasons.push('no visible dashboard placements');
  return reasons;
}

export function windowBinding(snapshot, fixture, seconds) {
  const placementIds = snapshot.widgets.filter(widget => widget.visible).flatMap(widget =>
    logicalPlacements(widget).filter(place => place.visible).map(place => [widget.id, place.identity]));
  return { ...snapshot.surface, fixture, seconds, placementIds: placementIds.sort() };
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
    checked.push({ widget, pixelsChanged: changed,
      loggedChange: rows.every(row => row.sampled || row.notice) ? rows.some(row => row.changes > 0 || row.noticeChanges > 0) : null });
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
  if (gameHours !== null && Math.abs(gameHours - seconds * speed) > .02 * seconds * speed + .02)
    reasons.push(`total playback pace ${(gameHours / seconds).toFixed(1)} h/s differed from ${speed} h/s`);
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

function sampledAdoptions(records, { from, to }, before, after, reasons) {
  const pictures = records.filter(record => record.t === 'picture' && record.renderer === 'page' &&
    !record.detached && (record.shownAt ?? record.at) <= to);
  const byPlacement = Map.groupBy(pictures, record => JSON.stringify([record.widget, String(record.placement)]));
  const final = new Map(after.widgets.map(widget => [widget.id, widget]));
  const content = [];
  for (const widget of before.widgets.filter(widget => widget.visible)) {
    const last = final.get(widget.id), trailing = logicalPlacements(last);
    const leading = logicalPlacements(widget);
    for (const placement of leading.filter(placement => placement.visible)) {
      const end = trailing.find(p => p.identity === placement.identity) ?? (trailing.length === 1 ? trailing[0] : undefined);
      const { id, surface, identity, notice } = placement;
      const noticeChanges = Number((Boolean(notice) || Boolean(end?.notice)) && (notice ?? null) !== (end?.notice ?? null));
      const samples = byPlacement.get(JSON.stringify([widget.id, String(id)])) ?? [];
      const generations = Map.groupBy(samples, record => record.generation);
      const generation = generations.size === 1 ? generations.keys().next().value ?? null : null;
      if (generations.size > 1 || (end?.id != null && id != null && id !== end.id))
        reasons.push(`${widget.title ?? widget.id} placement ${identity} changed pipeline generation or placement ID`);
      const visible = new Map();
      for (const record of generation === null ? [] : generations.get(generation)) {
        const face = record.face ?? record.entry;
        if (record.mode === 'picture' && !record.dim && face !== undefined) visible.set(record.shownAt ?? record.at, face);
      }
      let changes = 0, lastFace;
      if (!notice || !end?.notice) {
        for (const [at, face] of [...visible].sort(([a], [b]) => a - b)) {
          if (at >= from && lastFace !== undefined && face !== lastFace) changes++;
          lastFace = face;
        }
      }
      content.push({ widget: widget.id, id, surface, identity, generation, changes, noticeChanges,
        notice: end?.notice ?? notice ?? null, sampled: visible.size > 0 });
    }
  }
  return content;
}

function visibleVersions(records, { from }, presented, before, after, reasons) {
  const byPlacement = Map.groupBy(records.filter(record => record.t === 'version'), record => JSON.stringify([record.widget, String(record.placement)]));
  const rows = [];
  const unrecorded = (widget, id, identity, extra = {}) => rows.push({ widget, id, identity, recorded: false, changes: null, routes: null, ...extra });
  const leading = new Set();
  for (const widget of before.widgets.filter(widget => widget.visible)) {
    for (const { id, identity, visible, notice } of logicalPlacements(widget)) {
      if (!visible) continue;
      leading.add(JSON.stringify([widget.id, identity]));
      if (id === null) { unrecorded(widget.id, id, identity, { notice }); continue; }
      const history = (byPlacement.get(JSON.stringify([widget.id, String(id)])) ?? []).sort((a, b) => a.at - b.at);
      const startAt = history.findLastIndex(record => record.at < from);
      const lastAt = presented.length ? history.findLastIndex(record => record.at <= presented.at(-1)) : -1;
      const span = startAt < 0 ? [] : history.slice(startAt, Math.max(startAt, lastAt) + 1);
      const generations = new Set(span.map(record => record.generation));
      if (generations.size > 1) reasons.push(`${widget.title ?? widget.id} placement ${identity} changed pipeline generation during the version window`);
      if (startAt < 0 || !presented.length || generations.size > 1 || span.some(record => record.lost) || span[0].version === null) {
        unrecorded(widget.id, id, identity);
        continue;
      }
      const routes = {};
      let changes = 0, shown = span[0], at = 0;
      for (const frame of presented) {
        while (at + 1 < span.length && span[at + 1].at <= frame) at++;
        if (span[at].version === shown.version) continue;
        changes++;
        routes[span[at].route ?? 'removed'] = (routes[span[at].route ?? 'removed'] ?? 0) + 1;
        shown = span[at];
      }
      rows.push({ widget: widget.id, id, identity, recorded: true, changes, routes, version: shown.version });
    }
  }
  for (const widget of after.widgets.filter(widget => widget.visible)) {
    for (const { id, identity, visible } of logicalPlacements(widget)) {
      if (visible && id !== null && !leading.has(JSON.stringify([widget.id, identity]))) unrecorded(widget.id, id, identity, { arrived: true });
    }
  }
  return rows;
}

export function scoreTiming(events, records, window, { samples, lanes, before, after, traceLost, throttle }) {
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
  const gaps = presented.slice(1).map((at, i) => at - presented[i]).sort((a, b) => a - b);
  const quantile = q => gaps[Math.ceil(gaps.length * q) - 1] ?? null;
  const longestGap = gaps.length ? Math.max(presented[0] - from, gaps.at(-1), to - presented.at(-1)) : null;
  const presentation = { count: presented.length, p95: quantile(.95), longestGap,
    covers: longestGap !== null && longestGap <= 2 * FRAME_BUDGET && presented.length >= Math.floor(window.seconds * 60),
    assumption: 'The hosted dashboard is the only presenting output.' };
  if (!presented.length) reasons.push('no native dashboard presentations recorded');

  const start = records.findLast(record => record.t === 'start' && record.at <= window.anchor)?.at ?? -Infinity;
  const content = sampledAdoptions(records.filter(record => record.at >= start), clock, before, after, reasons);
  const pageAdoptions = content.reduce((n, row) => n + row.changes, 0);
  const noticeChanges = content.reduce((n, row) => n + row.noticeChanges, 0);
  const versions = visibleVersions(records.filter(record => record.at >= start), clock, presented, before, after, reasons);
  const placed = versions.filter(row => row.id !== null);
  const visibleChanges = placed.length && placed.every(row => row.recorded) ? placed.reduce((n, row) => n + row.changes, 0) : null;
  const cpu = cpuWindow(samples, from, to, threads, gameHours, pageAdoptions);
  reasons.push(...cpu.reasons);
  return { ...clock, content, pageAdoptions, noticeChanges, versions, visibleChanges, presentation, work: cpu.work,
    outsideCpu: Number.isFinite(cpu.outsideCpu) ? cpu.outsideCpu : null, throttle, reasons };
}
