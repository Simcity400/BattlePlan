import { readFile, writeFile } from 'node:fs/promises';
import { parseArgs } from 'node:util';
import { cdpSession, sleep } from '../e2e/cdp.mjs';
import { pageShown } from '../e2e/verdicts.mjs';
import { allWidgetPages, costPages, HEAVIEST, SHELL_HEADER_HEIGHT, screenMetrics } from '../e2e/allWidgets.mjs';
import PRESETS from '../../ui/src/dashboard/playback-speeds.json' with { type: 'json' };

const LOAD = '.sidebar-menu button.sidebar-row[aria-label^="Load "]';
const PAGE_ROW = '.sidebar-page-list button.sidebar-subrow';
const WIDGET = '.dash-grid article.dash-widget[data-widget]';
const PLAY = 'button.header-play[aria-label=Play]';
const PAUSE = 'button.header-play[aria-label=Pause]';

const { values: args } = parseArgs({ options: {
  port: { type: 'string' }, out: { type: 'string' }, page: { type: 'string' }, view: { type: 'string' },
  costs: { type: 'string' }, seek: { type: 'string', default: '0.3' }, speed: { type: 'string', default: '1440' },
  seconds: { type: 'string', default: '4' }, throttle: { type: 'string', default: '1' }, cores: { type: 'string' },
  'worker-throttle': { type: 'boolean', default: false }, motion: { type: 'string', default: 'full' },
  screenshot: { type: 'string' }, screen: { type: 'string', default: '3840x2160' },
} });
const [screenWidth, screenHeight] = args.screen.split('x').map(Number);
if (!(screenWidth > 0 && screenHeight > 0)) throw Error('--screen is WIDTHxHEIGHT in device pixels');
const screen = { width: screenWidth, height: screenHeight };
const speed = Number(args.speed), seconds = Number(args.seconds), rate = Number(args.throttle), seek = Number(args.seek);
if (!PRESETS.includes(speed)) throw Error(`--speed must be one of ${PRESETS.join(', ')}`);
if (!(seek >= 0 && seek <= 1)) throw Error('--seek is a share of the branch, 0 to 1');

let target;
for (let attempt = 0; attempt < 240 && !target; attempt++) {
  try {
    target = (await (await fetch(`http://127.0.0.1:${args.port}/json/list`)).json())
      .find(entry => entry.type === 'page' && entry.url.startsWith('http://tauri.localhost/') && entry.title === 'BattlePlan');
  } catch { }
  if (!target) await sleep(500);
}
if (!target) throw Error('the app showed no BattlePlan page');
const app = await cdpSession(target.webSocketDebuggerUrl);
const evaluate = async expression => {
  const reply = await app.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (reply.exceptionDetails) throw Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
  return reply.result.value;
};
const until = async (expression, limit = 15_000) => {
  const deadline = Date.now() + limit;
  while (Date.now() < deadline) {
    let value;
    try { value = await evaluate(expression); } catch { }
    if (value) return value;
    await sleep(90);
  }
  throw Error(`timed out waiting for ${expression}`);
};
const clickAt = async (x, y) => {
  await app.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'none' });
  await app.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
  await app.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 });
};
const click = async (selector, text = null) => clickAt(...await until(`(() => {
  const found = [...document.querySelectorAll(${JSON.stringify(selector)})]
    .find(e => e.checkVisibility() && (${JSON.stringify(text)} === null || e.textContent.trim() === ${JSON.stringify(text)}));
  if (!found) return null;
  found.scrollIntoView({ block: 'center' });
  const r = found.getBoundingClientRect();
  return [r.x + r.width / 2, r.y + r.height / 2];
})()`));
const throttle = async on => {
  await app.send('Emulation.setCPUThrottlingRate', { rate: on ? rate : 1 });
  if (args['worker-throttle']) await evaluate(`window.__weakCpu = ${on ? rate : 1}`);
};
const emulate = async () => {
  if (args.cores) await app.send('Emulation.setHardwareConcurrencyOverride', { hardwareConcurrency: Number(args.cores) });
  await app.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: args.motion === 'reduced' ? 'reduce' : 'no-preference' }] });
};

const [kind, view] = (args.view ?? '').split('/');
let label = args.page, expected = null, fixture = null;
if (args.view !== undefined) {
  const built = await costPages(kind ? [kind] : [], { allViews: Boolean(view) });
  const chosen = kind ? built.kinds.find(entry => view ? entry.view === view : entry.isDefaultView) : built.empty;
  if (!chosen) throw Error(`no view ${args.view}: ${built.kinds.map(entry => `${entry.kind}/${entry.view}`).join(', ')}`);
  ({ label } = chosen);
  expected = kind ? 1 : 0;
  fixture = built.entries;
} else if (label === HEAVIEST) {
  if (!args.costs) throw Error(`the ${HEAVIEST} page is built from a widget-costs.json: pass --costs`);
  const built = await allWidgetPages({ costs: JSON.parse(await readFile(args.costs, 'utf8')) });
  expected = built.pages[HEAVIEST].widgets.length;
  fixture = built.entries;
}
if (!label) throw Error('name a page (--page) or a view (--view kind[/view], or --view "" for the empty page)');

await app.send('Page.enable');
await emulate();
if (fixture) {
  await evaluate(`(${JSON.stringify(fixture)}.forEach(([key, value]) => localStorage.setItem(key, value)), true)`);
  const loaded = new Promise(resolve => { const off = app.on('Page.loadEventFired', () => { off(); resolve(); }); });
  await app.send('Page.reload');
  await loaded;
  await emulate();
}
if (!await evaluate(`!!document.querySelector(${JSON.stringify(LOAD)})`))
  await click('.sidebar-library button.sidebar-group-toggle[aria-expanded="false"]').catch(() => {});
await click(LOAD);
await until(`document.querySelector("input.header-timeline:not([disabled])") && document.querySelectorAll(${JSON.stringify(PAGE_ROW)}).length > 0`, 180_000);
await click(PAGE_ROW, label);
await until(pageShown(label));
if (expected !== null) await until(`document.querySelectorAll(${JSON.stringify(WIDGET)}).length === ${expected}`);
const needed = await evaluate('document.querySelector(".dash-grid-scroll")?.scrollHeight ?? 0');
await app.send('Emulation.setDeviceMetricsOverride', { ...screenMetrics(Math.max(needed + SHELL_HEADER_HEIGHT, screen.height), screen), mobile: false });
const speedMenu = '.playback-speed-menu:popover-open';
const speedTooltip = `${speed} game ${speed === 1 ? 'hour' : 'hours'} per second`;
const preset = `${speedMenu} button[data-preset][data-tooltip=${JSON.stringify(speedTooltip)}]`;
await click('.header-speed');
await until(`!!document.querySelector(${JSON.stringify(`${speedMenu} button[data-preset]`)})`);
if (await evaluate(`!!document.querySelector(${JSON.stringify(preset)})`)) {
  await click(preset);
} else {
  await click(`${speedMenu} .playback-speed-custom`);
  const inputSelector = `${speedMenu} input[type=number]`;
  await until(`document.querySelector(${JSON.stringify(inputSelector)})?.checkVisibility()`);
  await evaluate(`(() => {
    const input = document.querySelector(${JSON.stringify(inputSelector)});
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, ${JSON.stringify(String(speed))});
    input.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await click(`${speedMenu} button[type=submit]:enabled`);
}
await until(`document.querySelector(".header-speed")?.dataset.tooltip === ${JSON.stringify(speedTooltip)}`);
const [x, y] = await evaluate(`(() => { const r = document.querySelector("input.header-timeline").getBoundingClientRect();
  return [r.left + 7 + ${seek} * (r.width - 14), r.top + r.height / 2]; })()`);
await clickAt(x, y);
const settleBy = Date.now() + 15_000;
let idleSince = null, settled = false;
while (Date.now() < settleBy) {
  const busy = await evaluate('Object.values(window.__busy?.kinds?.() ?? {}).some(n => n > 0)');
  idleSince = busy ? null : idleSince ?? Date.now();
  if (idleSince !== null && Date.now() - idleSince >= 300) { settled = true; break; }
  await sleep(100);
}
const setup = await evaluate(`({ width: innerWidth, height: innerHeight, dpr: devicePixelRatio, cores: navigator.hardwareConcurrency,
  lanes: window.__perf?.lanes?.() ?? null, widgets: document.querySelectorAll(${JSON.stringify(WIDGET)}).length, perf: !!window.__perf,
  suiteProbe: !!window.__e2e, hour: window.__perf?.hour?.() ?? null })`);
if (!setup.perf) throw Error('the app was not started with BATTLEPLAN_PERF_LOG');
const now = () => evaluate('performance.timeOrigin + performance.now()');
let windowFrom = null, windowTo = null, playedTo = null;
if (seconds > 0) {
  await throttle(true);
  await evaluate('window.__perf.start()');
  windowFrom = await now();
  await click(PLAY);
  await sleep(seconds * 1000);
  windowTo = await now();
  if (await evaluate(`!!document.querySelector(${JSON.stringify(PAUSE)})`)) await click(PAUSE);
  else playedTo = 'the clock stopped before the window ended';
  await throttle(false);
  await evaluate('window.__perf.stop()');
}
const hour = await evaluate('window.__perf?.hour?.() ?? null');
if (args.screenshot) {
  await sleep(500);
  const shot = await app.send('Page.captureScreenshot', { format: 'png' });
  await writeFile(args.screenshot, Buffer.from(shot.data, 'base64'));
}
await writeFile(args.out, JSON.stringify({ label, settled, setup, window: windowFrom === null ? null : { from: windowFrom, to: windowTo },
  stopped: playedTo, hourAtEnd: hour, screenshot: args.screenshot ?? null }));
app.close();
