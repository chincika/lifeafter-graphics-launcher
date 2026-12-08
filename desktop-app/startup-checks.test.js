const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { startRequiredChecks, startHotfixChecks } = require('./startup-checks');
const { ComponentHotfix, INTERVAL } = require('./component-hotfix');

(async () => {
  for (const frequency of ['startup', 'daily', 'weekly', 'monthly']) {
    const calls = []; let tick;
    let finishNotice;
    const slowNotice = new Promise(resolve => { finishNotice = resolve; });
    const started = startRequiredChecks({
      showCached: () => calls.push('cached'),
      checkNotices: () => { calls.push('notices'); return slowNotice; },
      checkUpdates: notice => { calls.push('updates'); assert.equal(notice, started.noticeCheck); },
      pollPolicy: () => calls.push('poll'),
      getSettings: () => ({ updateFrequency: frequency, lastUpdateCheckAt: Date.now() }),
      shouldCheck: () => false,
      intervalMs: 60000,
      schedule: (callback, interval) => { assert.equal(interval, 60000); tick = callback; return {}; }
    });
    await started.updateCheck;
    assert.deepEqual(calls, ['cached', 'notices', 'updates'], `${frequency} must check both on every launch`);
    finishNotice(); await started.noticeCheck;
    tick(); await Promise.resolve();
    assert.equal(calls.at(-1), 'poll');
  }
  // Exercise the real hotfix throttle with a simulated clock. The first
  // periodic attempt must be at least INTERVAL after the delayed first check.
  let now = 0, unrefCount = 0;
  const tasks = [], results = [];
  const schedule = (callback, delay) => {
    const timer = { callback, due: now + delay, unref() { unrefCount++; } };
    tasks.push(timer);
    return timer;
  };
  const hotfix = new ComponentHotfix({
    dataDir: path.join(os.tmpdir(), `hotfix-schedule-${process.pid}`),
    currentVersion: '3.3.8-hotfix.1', publicKey: '', base: {}, now: () => now,
    feedUrls: ['https://example.invalid/updater.json'],
    fetchImpl: async () => new Response('', { status: 404 })
  });
  startHotfixChecks({ check: async () => results.push(await hotfix.check()), intervalMs: INTERVAL, schedule });
  assert.equal(tasks[0].due, 5000);
  now = tasks[0].due; await tasks.shift().callback();
  assert.equal(results[0].noFeed, true);
  assert.equal(tasks[0].due, 5000 + INTERVAL);
  now = tasks[0].due; await tasks.shift().callback();
  assert.equal(results[1].noFeed, true, 'first periodic check must not be throttled');
  assert.equal(unrefCount, 3);

  // Slow or failed checks must not overlap or stop future attempts.
  const delayedTasks = []; let finish;
  const pending = new Promise(resolve => { finish = resolve; });
  startHotfixChecks({ check: () => pending, intervalMs: INTERVAL,
    schedule: (callback, delay) => { delayedTasks.push({ callback, delay }); return {}; } });
  const running = delayedTasks.shift().callback();
  assert.equal(delayedTasks.length, 0);
  finish(); await running;
  assert.equal(delayedTasks.shift().delay, INTERVAL);
  const failedTasks = [];
  startHotfixChecks({ check: () => { throw new Error('offline'); }, intervalMs: INTERVAL,
    schedule: (callback, delay) => { failedTasks.push({ callback, delay }); return {}; } });
  await failedTasks.shift().callback();
  assert.equal(failedTasks.shift().delay, INTERVAL);

  // Keep the production startup and packaging wiring covered by the release test.
  const main = fs.readFileSync(require.resolve('./main.js'), 'utf8');
  const pkg = require('./package.json');
  assert.match(main, /startRequiredChecks\(\{/);
  assert.match(main, /checkNotices:\s*refreshNotices/);
  assert.match(main, /checkUpdates:\s*noticeCheck\s*=>/);
  assert.equal((main.match(/startHotfixChecks\(\{/g) || []).length, 2);
  assert.ok(pkg.build.files.includes('startup-checks.js'));
  assert.match(pkg.scripts.preportable, /npm test/);
  console.log('mandatory startup checks tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
