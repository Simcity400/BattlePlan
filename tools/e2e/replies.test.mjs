import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { ReplyRecorder } from './replies.mjs';

test('recorded replies stop inspecting existing and newly attached workers during a score pass', async t => {
  const folder = await mkdtemp(path.join(tmpdir(), 'bp-reply-capture-'));
  const listeners = new Map(), calls = [];
  const app = {
    on(method, listener) {
      listeners.set(method, listener);
      return () => listeners.delete(method);
    },
    async send(method, params, _timeout, session) { calls.push({ method, params, session }); return {}; },
    async evaluate(expression) {
      calls.push({ method: 'page', expression });
      return { parts: [], more: false };
    },
  };
  const recorder = await ReplyRecorder.start(app, path.join(folder, 'replies.gz'), {
    revision: 'HEAD', root: fileURLToPath(new URL('../..', import.meta.url)),
  });
  t.after(async () => { await recorder.finish(); await rm(folder, { recursive: true }); });
  const attach = (sessionId, waitingForDebugger) => listeners.get('Target.attachedToTarget')({
    sessionId, targetInfo: { type: 'worker', url: `https://example.test/assets/lane.worker-${sessionId}.js` }, waitingForDebugger,
  });
  const sent = (session, expression) => calls.some(call => call.session === session && call.params?.expression?.endsWith(expression));
  attach('old', true);
  await recorder.pause();
  assert.ok(sent('old', '__battleplanReplyCapture(true)'));
  assert.ok(sent('old', '__battleplanReplyCapture(false)'));
  assert.deepEqual([...recorder.workerUrls], [['old', 'https://example.test/assets/lane.worker-old.js']]);
  assert.equal(calls.filter(call => call.method === 'Target.setAutoAttach').at(-1).params.waitForDebuggerOnStart, false);
  const start = calls.length;
  attach('new', false);
  assert.equal(calls.length, start);
  await recorder.resume();
  assert.ok(sent('new', '__battleplanReplyCapture(true)'));
  assert.equal(calls.filter(call => call.method === 'Target.setAutoAttach').at(-1).params.waitForDebuggerOnStart, true);
  listeners.get('Target.detachedFromTarget')({ sessionId: 'old' });
  assert.deepEqual([...recorder.workerUrls.keys()], ['new']);
});
