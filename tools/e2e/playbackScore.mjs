import { traceSpans } from './trace.mjs';
import { playbackPace, windowLosses } from './verdicts.mjs';

export const SCORE_CLOCK = 'score-clock';
export const SCORE_TRACE = ['disabled-by-default-display.framedisplayed', 'blink.user_timing', 'toplevel'];
const FRAME_BUDGET_US = Math.ceil(1e6 / 60);

export function playbackPasses(results) {
  const scores = results.filter(result => result.area === 'playback' && result.playbackPass === 'score');
  const verdicts = results.filter(result => result.area === 'playback-verdict');
  const disturbed = [...results.filter(result => result.area === 'playback' && result.playbackPass !== 'score'), ...verdicts];
  const key = ({ session, page, speed, scroll }) => JSON.stringify([session, page, speed, scroll]);
  const scoreKeys = new Set(scores.map(key)), verdictKeys = new Set(verdicts.map(key));
  const missing = [...scores.filter(row => !verdictKeys.has(key(row))).map(row => ({ ...row, required: 'verdict' })),
    ...verdicts.filter(row => !scoreKeys.has(key(row))).map(row => ({ ...row, required: 'score' }))];
  return { scores, disturbed, missing };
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
      const surfaces = new Set(widget.placements.map(placement => placement.surface));
      if (label === 'after') {
        for (const placement of previous?.placements ?? [])
          if (placement.visible) surfaces.add(placement.surface);
      }
      for (const surface of surfaces) {
        if (!widget.placements.some(placement => placement.surface === surface && placement.visible))
          reasons.push(`${label} playback: ${name} has no visible ${surface} placement`);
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

export function scoreTiming(events, records, { anchor, end, seconds, speed }) {
  const reasons = [];
  const ticks = records.filter(record => record.t === 'tick' && record.at >= anchor && record.at <= end)
    .sort((a, b) => a.at - b.at);
  const first = ticks.findIndex(tick => tick.playing);
  const from = ticks[first]?.at ?? null;
  const to = from === null ? null : from + seconds * 1000;
  const active = [];
  if (first >= 0) for (const tick of ticks.slice(first)) {
    if (!tick.playing || tick.speed !== speed || tick.seek !== ticks[first].seek) break;
    active.push(tick);
  }
  if (from === null || end < to || !(active.at(-1)?.at >= to))
    return { from, to, reasons: ['playback did not cover the requested score window'] };
  if (!playbackPace(active[0], active.at(-1), speed).pass) reasons.push(`clock did not advance at ${speed} h/s`);
  const lost = windowLosses(records, from, to);
  if (lost.count) reasons.push(`the perf log lost ${lost.count} score records (${lost.sources.join(', ')})`);

  const mark = events.find(event => event.name === SCORE_CLOCK);
  if (!mark) return { from, to, reasons: [...reasons, 'the renderer score clock was not recorded'] };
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
    reasons.push(`only ${displays.length} native presentations in ${seconds} s, below 60 fps`);

  const samples = traceSpans(events.filter(event => event.pid === mark.pid && event.tid === mark.tid))
    .filter(span => ['RunTask', 'ThreadControllerImpl::RunTask'].includes(span.name) && Number.isFinite(span.tts))
    .flatMap(span => [{ at: span.ts, cpu: span.tts },
      ...(Number.isFinite(span.tdur) && span.tdur >= 0 ? [{ at: span.ts + span.dur, cpu: span.tts + span.tdur }] : [])])
    .sort((a, b) => a.at - b.at || a.cpu - b.cpu);
  const startCpu = threadClockAt(samples, low), endCpu = threadClockAt(samples, high);
  const rendererCpuMsPerSecond = startCpu !== null && endCpu !== null && endCpu >= startCpu
    ? (endCpu - startCpu) / (seconds * 1000) : null;
  if (rendererCpuMsPerSecond === null) reasons.push('the renderer CPU clock was not recorded');
  return { from, to, presented, presentation, rendererCpuMsPerSecond, reasons };
}
