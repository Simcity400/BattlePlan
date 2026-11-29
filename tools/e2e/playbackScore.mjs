import { traceSpans } from './trace.mjs';
import { mergeWidgetOutcomes } from './sweepHelpers.mjs';
import { playbackPace, windowLosses } from './verdicts.mjs';

export const SCORE_CLOCK = 'score-clock';
export const SCORE_TRACE = ['disabled-by-default-display.framedisplayed', 'blink.user_timing', 'toplevel'];
const FRAME_BUDGET_US = Math.ceil(1e6 / 60);

export function playbackPasses(results) {
  const scores = results.filter(result => result.area === 'playback' && result.playbackPass === 'score');
  const verdicts = results.filter(result => result.area === 'playback-verdict');
  const disturbed = [...results.filter(result => result.area === 'playback' && result.playbackPass !== 'score'), ...verdicts];
  const key = ({ playbackGroup, session, page, speed, scroll }) => JSON.stringify([playbackGroup ?? session, page, speed, scroll]);
  const scoreKeys = new Set(scores.map(key)), verdictKeys = new Set(verdicts.map(key));
  const missing = [...scores.filter(row => !verdictKeys.has(key(row))).map(row => ({ ...row, required: 'verdict' })),
    ...verdicts.filter(row => !scoreKeys.has(key(row))).map(row => ({ ...row, required: 'score' }))];
  return { scores, disturbed, missing };
}

export async function capturePlaybackWindow(pass, { app, play, wait, pause, snapshot, unwatch }) {
  const score = pass === 'score';
  const before = score ? await app.evaluate(snapshot) : null;
  const anchor = score ? await app.evaluate(`performance.timeOrigin + performance.mark(${JSON.stringify(SCORE_CLOCK)}).startTime`) : null;
  try {
    await play();
    const initial = await wait();
    const after = await app.evaluate(snapshot);
    if (score) return { before, anchor, after };
    const outcomes = await app.evaluate('__e2e.endWidgetOutcomes()');
    const inventory = new Map(initial.map(widget => [widget.id, widget]));
    for (const widget of after)
      if (widget.visible && !inventory.get(widget.id)?.visible) inventory.set(widget.id, widget);
    if (!outcomes || typeof outcomes !== 'object' || Array.isArray(outcomes) ||
        [...inventory.values()].some(widget => widget.visible && !Object.hasOwn(outcomes, widget.id)))
      throw new Error('missing playback widget outcomes');
    const settled = Object.fromEntries(after.map(widget => [widget.id, widget.outcome === 'loading' ? { ...widget, outcome: 'error' } : widget]));
    const widgets = mergeWidgetOutcomes(mergeWidgetOutcomes([...inventory.values()], outcomes), settled);
    const outcomeReasons = widgets.filter(widget => widget.visible).flatMap(widget => {
      const name = widget.title ?? widget.id;
      if (['error', 'refusal', 'loading-recovered'].includes(widget.outcome))
        return [`${name}: ${widget.detail ?? widget.outcome}`];
      return widget.loading ? [`${name}: showed loading during playback`] : [];
    });
    return { initial, after, widgets, outcomeReasons, placeholders: await unwatch?.() };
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

export function scoreBoundaries(before, after, expected) {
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

function threadClockAt(samples, at) {
  const next = samples.findIndex(sample => sample.at >= at);
  if (next < 0) return null;
  const right = samples[next];
  if (right.at === at) return right.cpu;
  if (next === 0) return null;
  const left = samples[next - 1];
  return left.cpu + (right.cpu - left.cpu) * (at - left.at) / (right.at - left.at);
}

export function scoreTiming(events, records, { anchor, end: to, seconds: requested, speed, playingAtEnd }) {
  const reasons = [];
  const ticks = records.filter(record => record.t === 'tick' && record.at >= anchor && record.at <= to)
    .sort((a, b) => a.at - b.at);
  const first = ticks.findIndex(tick => tick.playing);
  const from = ticks[first]?.at ?? null;
  const seconds = from === null ? null : (to - from) / 1000;
  const active = first < 0 ? [] : ticks.slice(first);
  if (seconds === null || seconds < requested || !playingAtEnd || active.length < 2 ||
      active.some(tick => !tick.playing || tick.speed !== speed || tick.seek !== ticks[first].seek))
    return { from, to, seconds, reasons: ['playback did not cover the requested score window'] };
  const last = active.at(-1);
  if (!playbackPace(active[0], last, speed).pass) reasons.push(`clock did not advance at ${speed} h/s`);
  if ((to - (last.composedAt ?? last.at)) * 1000 > 2 * FRAME_BUDGET_US)
    reasons.push('the playback clock did not reach the trailing score boundary');
  const lost = windowLosses(records, from, to);
  if (lost.count) reasons.push(`the perf log lost ${lost.count} score records (${lost.sources.join(', ')})`);

  const mark = events.find(event => event.name === SCORE_CLOCK);
  if (!mark) return { from, to, seconds, reasons: [...reasons, 'the renderer score clock was not recorded'] };
  const origin = anchor - mark.ts / 1000;
  const low = mark.ts + Math.round((from - anchor) * 1000), high = low + Math.round(seconds * 1e6);
  const displays = [...new Set(events.filter(event => event.name === 'Display::FrameDisplayed' && event.ts >= low && event.ts <= high)
    .map(event => event.ts))].sort((a, b) => a - b);
  const presented = displays.map(at => origin + at / 1000);
  const gaps = displays.slice(1).map((at, index) => at - displays[index]).sort((a, b) => a - b);
  const atRank = rank => gaps[Math.ceil(gaps.length * rank) - 1];
  const ms = us => us === undefined ? null : us / 1000;
  const presentation = { count: displays.length, p50: ms(atRank(.50)), p95: ms(atRank(.95)), p99: ms(atRank(.99)) };
  if (!gaps.length || Math.max(displays[0] - low, gaps.at(-1), high - displays.at(-1)) > 2 * FRAME_BUDGET_US)
    reasons.push('native presentations did not cover the requested score window');
  if (atRank(.95) > FRAME_BUDGET_US) reasons.push(`presented p95 ${presentation.p95.toFixed(2)} ms misses 60 fps`);
  if (displays.length < Math.floor(seconds * 60) - 1)
    reasons.push(`only ${displays.length} native presentations in ${seconds.toFixed(2)} s, below 60 fps`);

  const samples = traceSpans(events.filter(event => event.pid === mark.pid && event.tid === mark.tid))
    .filter(span => ['RunTask', 'ThreadControllerImpl::RunTask'].includes(span.name) && Number.isFinite(span.tts))
    .flatMap(span => [{ at: span.ts, cpu: span.tts },
      ...(Number.isFinite(span.tdur) && span.tdur >= 0 ? [{ at: span.ts + span.dur, cpu: span.tts + span.tdur }] : [])])
    .sort((a, b) => a.at - b.at || a.cpu - b.cpu);
  const startCpu = threadClockAt(samples, low), endCpu = threadClockAt(samples, high);
  const rendererCpuMsPerSecond = startCpu !== null && endCpu !== null && endCpu >= startCpu
    ? (endCpu - startCpu) / (seconds * 1000) : null;
  if (rendererCpuMsPerSecond === null) reasons.push('the renderer CPU clock was not recorded');
  return { from, to, seconds, presented, presentation, rendererCpuMsPerSecond, reasons };
}
