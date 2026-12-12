import assert from 'node:assert/strict';
import test from 'node:test';
import { FAIL, PARTIAL, PASS, UNMEASURABLE, floorOf, pacedRows, spread, wholeHarness } from './playbackVerdicts.mjs';

const T = 1e6 / 60;
const FROM = 1000;

function paced(n = 120, edit = () => {}, { seeks = null, exit = 0 } = {}) {
  const frames = Array.from({ length: n }, (_, k) => ({ frame: k, start_us: k * T, wall_us: 5000, thread_us: 3000, head_hour: FROM + 24 * k,
    drawn_hour: k ? FROM + 24 * k - 30 : null, lag_hours: k ? 30 : null, new_hour: k > 0, layers: { drawn: FROM + 24 * k - 10, lag_hours: 10 } }));
  edit(frames);
  const args = ['--playback-cost', 'rec', '--from-hour', String(FROM), '--hours', String(24 * n), '--refresh-hz', '60', '--paced', '1440',
    ...(seeks ? ['--seeks', String(seeks.length)] : [])];
  const report = { from_hour: FROM, game_hours: 24 * n, memory: { working_set_peak_bytes: 2 ** 30, private_peak_bytes: 2 ** 31 },
    paced: { frames: n, refresh_hz: 60, speed_hours_per_second: 1440, seconds: frames.at(-1).start_us / 1e6 + 1 / 60 }, layers: { seeks: seeks ?? [] } };
  return { run: { exit, args, playhead: true, label: 'layers' }, report, frames: { frames, cut: false } };
}

const verdictOf = (rows, bar) => rows.find(row => row.bar === bar).verdict;

test('a paced run is whole only when it exited 0, ran its span to the end and made every seek', () => {
  const run = paced();
  assert.deepEqual(wholeHarness(run.run, run.report, run.frames), { whole: true, reasons: [], accepted: null });
  const unreconciled = { ...run.report, cpu_reconciliation: { passed: false, process_minus_scopes_ns: -8e7, process_cpu_ns: 1e9 } };
  assert.match(wholeHarness({ ...run.run, exit: 1 }, unreconciled, run.frames).reasons[0], /CPU reconciliation failed \(process CPU off its scopes by -8\.0% on 1\.0 s/);
  assert.match(wholeHarness({ ...run.run, exit: 1 }, unreconciled, run.frames, { acceptReconciliation: true }).accepted, /not a result under the rule/);
  assert.equal(wholeHarness({ ...run.run, exit: 2 }, unreconciled, run.frames, { acceptReconciliation: true }).whole, false);
  assert.match(wholeHarness({ ...run.run, exit: 1 }, run.report, run.frames).reasons[0], /exit 1/);
  assert.match(wholeHarness({ ...run.run, stopped: 'stopped after 10 s, as asked', exit: 1 }, run.report, run.frames).reasons[0], /stopped by the runner/);
  assert.match(wholeHarness(run.run, run.report, { ...run.frames, cut: true }).reasons.join(), /cut line/);
  assert.match(wholeHarness({ ...run.run, memory: { least_free_mb: 900 } }, run.report, run.frames).reasons[0], /the machine was paging: 900 MB/);
  assert.equal(wholeHarness({ ...run.run, memory: { least_free_mb: 9000 } }, run.report, run.frames).whole, true);
  const short = paced(60);
  const cut = { ...short.report, game_hours: 24 * 120 };
  assert.match(wholeHarness({ ...short.run, args: short.run.args.map(value => (value === String(24 * 60) ? String(24 * 120) : value)) }, cut, short.frames).reasons.join(), /the head reached 2440, asked 3880/);
  assert.match(wholeHarness({ ...run.run, args: [...run.run.args, '--seeks', '2'] }, { ...run.report, layers: { seeks: [{ frame: 90, frames_to_shown: 2 }] } }, run.frames).reasons.join(), /1 of 2 seeks shown/);
  const back = paced(120, frames => { for (let k = 100; k < 120; k++) frames[k].head_hour = FROM + 240 + 24 * (k - 100); frames[99].head_hour = FROM + 24 * 120; });
  const sought = { ...back.run, args: [...back.run.args, '--seek-back', String(FROM + 240)] };
  const shown = { ...back.report, seek_back: FROM + 240, layers: { seeks: [{ hour: FROM + 240, frame: 100, frames_to_shown: 2 }] } };
  assert.deepEqual(wholeHarness(sought, shown, back.frames), { whole: true, reasons: [], accepted: null });
  assert.match(wholeHarness(sought, { ...shown, layers: { seeks: [] } }, back.frames).reasons.join(), /the seek back to 1240 was not shown/);
  assert.match(wholeHarness(sought, { ...shown, seek_back: null }, back.frames).reasons.join(), /asked to seek back to 1240, the report says none/);
  assert.match(wholeHarness(back.run, back.report, back.frames).reasons.join(), /the head reached 1720, asked 3880/);
  const step = (extra = []) => ({ exit: 0, args: ['--playback-cost', 'rec', '--from-hour', String(FROM), '--hours', '3', '--speed', 'max', ...extra], playhead: true, label: 'layers' });
  const stepped = n => ({ frames: Array.from({ length: n }, (_, k) => ({ frame: k })), cut: false });
  assert.equal(wholeHarness(step(['--seek-back', String(FROM)]), { from_hour: FROM, game_hours: 3, seek_back: FROM }, stepped(4)).whole, true);
  assert.match(wholeHarness(step(['--seek-back', String(FROM)]), { from_hour: FROM, game_hours: 3, seek_back: FROM }, stepped(3)).reasons.join(), /3 of 4 frames/);
});

test('a run whose last frame was long reached its end inside that frame, so it is whole', () => {
  const run = paced(100, frames => { frames[99].wall_us = 650_000; });
  run.report.paced.seconds = (run.frames.frames[99].start_us + 650_000) / 1e6;
  assert.equal(wholeHarness(run.run, run.report, run.frames).whole, true);
});

test('the map\'s bars name the worst frame, and a partial run judges nothing', () => {
  const run = paced(120, frames => {
    frames[50].thread_us = 12_000;
    frames[70].wall_us = 30_000;
    for (let k = 71; k < 120; k++) frames[k].start_us = Math.max(k * T, frames[k - 1].start_us + frames[k - 1].wall_us);
    frames[90].layers.lag_hours = 60;
  });
  const rows = pacedRows({ ...run, label: 'layers', floor: { rate: 0, late: 0, frames: 600 } });
  const thread = rows.find(row => row.bar === 'window-thread CPU a frame');
  assert.equal(thread.verdict, FAIL);
  assert.deepEqual(thread.worst, { frame: 50, hour: FROM + 24 * 50 });
  const interval = rows.find(row => row.bar === 'presented frame interval');
  assert.equal(interval.verdict, FAIL);
  assert.equal(interval.values.over, 1);
  assert.equal(interval.worst.frame, 70);
  assert.equal(verdictOf(rows, 'late frames against the floor'), FAIL);
  const layers = rows.find(row => row.bar === 'content lag, the layers');
  assert.equal(layers.verdict, FAIL, 'worst 60 h is over two steps');
  assert.deepEqual([layers.values.p99, layers.worst.frame], [10, 90]);
  assert.equal(verdictOf(rows, 'playhead step time'), UNMEASURABLE);
  const fine = pacedRows({ ...paced(), label: 'layers', floor: { rate: 0, late: 0, frames: 600 } });
  assert.deepEqual(['window-thread CPU a frame', 'presented frame interval', 'late frames against the floor', 'content lag, the layers'].map(bar => verdictOf(fine, bar)), [PASS, PASS, PASS, PASS]);
  const neverDrawn = pacedRows({ ...paced(120, frames => frames.forEach(frame => { frame.layers = {}; })), label: 'layers' })
    .find(row => row.bar === 'content lag');
  assert.deepEqual([neverDrawn.verdict, neverDrawn.measured], [FAIL, 'no picture was drawn']);
  const partial = pacedRows({ ...run, run: { ...run.run, exit: null, stopped: 'stopped after 5 s, as asked' }, label: 'layers' });
  assert.ok(partial.every(row => row.verdict === PARTIAL && row.measured === '–'));
});

test('a seek is timed from its frame to the present of the frame showing it, with no frame over budget meanwhile', () => {
  const seeks = [{ frame: 30, frames_to_shown: 2, frames_to_lag_within_a_step: 3, hour: 1500 }, { frame: 60, frames_to_shown: 9, frames_to_lag_within_a_step: 10, hour: 1600 }];
  const run = paced(120, frames => { frames[33].layers.lag_hours = 900; }, { seeks });
  const rows = pacedRows({ ...run, label: 'layers-seeks' });
  const seek = rows.find(row => row.bar === 'seek: sought hour on screen');
  assert.equal(seek.verdict, FAIL, 'the second seek takes 9 frames, 155 ms');
  assert.deepEqual([Math.round(seek.values.median), Math.round(seek.values.worst), seek.worst.frame], [38, 155, 60]);
  assert.equal(verdictOf(rows, 'content lag, the layers'), PASS, 'lag inside a seek window is the seek\'s');
});

test('the floor is paced frames at a held hour, a frame late when presented over one and a half intervals after the one before', () => {
  const frames = Array.from({ length: 11 }, (_, k) => ({ frame: k, start_us: k * T, wall_us: k === 5 ? 30_000 : 4000, head_hour: FROM }));
  const args = ['--playback-cost', 'rec', '--from-hour', String(FROM), '--hours', '11', '--refresh-hz', '60', '--paced', '1440', '--paused', '--pan', '8'];
  const report = { from_hour: FROM, game_hours: 11, paced: { frames: 11, refresh_hz: 60, speed_hours_per_second: 1440, seconds: 0.2 } };
  const floor = floorOf({ run: { exit: 0, args }, report, frames: { frames, cut: false } });
  assert.deepEqual([floor.whole, floor.late, floor.frames, floor.worst.frame], [true, 1, 10, 5]);
  assert.match(wholeHarness({ exit: 0, args }, report, { frames: frames.slice(0, 9), cut: false }).reasons.join(), /9 of 11 frames at the held hour/);
});

test("each layer is judged against its own bar on its own CPU, and the map reports step time and memory", () => {
  const run = paced(120, frames => frames.forEach((frame, k) => Object.assign(frame.layers, { steps: 1, step_ms: k === 40 ? 12 : 2, cpu_ms: [[0.05, 0.05, k === 60 ? 2 : 0.1], [0.4, 0, 0]] })));
  const scope = { wall_ms: { p99: 0.2 }, cpu_ms: { p99: 0.1 } };
  run.report.layers.layers = [{ name: 'political', cpu_ms: { p50: 0.2, p99: 0.25, max: 2.1 }, wall_ms: { p99: 0.3, max: 2.2 }, apply: scope, settle: scope, upload: scope },
    { name: 'vision', cpu_ms: { p50: 0.4, p99: 0.4, max: 0.4 }, wall_ms: { p99: 0.4, max: 0.4 } }, { name: 'naval', cpu_ms: { p50: 0, p99: 0, max: 0 }, wall_ms: {} }];
  run.report.layers.step_ms = { p50: 2, p99: 2, max: 12 };
  run.report.map_host = { bytes: 40e6 };
  const rows = pacedRows({ ...run, label: 'layers' });
  const political = rows.find(row => row.bar === 'layer political: apply, settle and upload');
  assert.deepEqual([political.verdict, political.worst.frame], [FAIL, 60], 'worst 2.1 ms over its 1 ms');
  assert.equal(verdictOf(rows, 'layer vision: apply, settle and upload'), PASS);
  assert.equal(verdictOf(rows, 'layer naval: apply, settle and upload'), 'reported');
  assert.equal(rows.find(row => row.bar === 'window-thread CPU a frame, less the vision layer').values.p99, 2.6);
  const step = rows.find(row => row.bar === 'playhead step time');
  assert.deepEqual([step.verdict, step.worst.frame], [FAIL, 40]);
  assert.equal(rows.find(row => row.bar === 'map memory').values.bytes, 40e6);
});

test('a run cut short says what it covered', () => {
  const run = paced(60);
  assert.match(wholeHarness({ ...run.run, exit: 1, stopped: 'stopped after 9 s, as asked' }, null, run.frames).reasons.join('; '), /covered 60 frames, the head to 2416 of 2440/);
  assert.equal(wholeHarness(run.run, run.report, run.frames).whole, true);
});

test('repeats give each figure\'s spread over whole runs', () => {
  const rows = [1, 2, 3].map(repeat => ({ page: 'map', run: 'layers', bar: 'b', repeat, verdict: PASS, values: { p99: repeat * 2 } }));
  assert.deepEqual(spread([...rows, { ...rows[0], repeat: 4, verdict: PARTIAL, values: { p99: 99 } }])[0].values, { p99: [2, 6] });
});
