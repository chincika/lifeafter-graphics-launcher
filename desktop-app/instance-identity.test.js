const assert = require('node:assert/strict');
const { InstanceIdentity, accountName } = require('./instance-identity');

const data = { primaryAccount: '' };
const store = { get: () => ({ ...data }), update: patch => Object.assign(data, patch) };
const tracker = new InstanceIdentity({ settingsStore: store, now: () => 100000 });
const snapshot = (at, instances) => ({ capturedAt: at, instances });
const game = (pid, name, runningSeconds) => ({ pid, name, runningSeconds });

assert.equal(accountName(game(1, '主号', 3)), '');
assert.equal(accountName(game(2, '小号 1', 3)), '');
assert.equal(accountName(game(2, '青山不语', 3)), '青山不语');

// The old client sorts by window area, which is not a main-account identity.
let result = tracker.observe(snapshot(100000, [game(22, '乙', 80), game(11, '甲', 100)]));
assert.equal(result.instances.filter(item => item.isPrimary).length, 0);
assert.equal(tracker.select(result.instances[1], 100000), true);
assert.equal(data.primaryAccount, '甲');
result = tracker.observe(snapshot(102000, [game(22, '乙', 82), game(11, '甲', 102)]));
assert.equal(result.instances.find(item => item.pid === 11).isPrimary, true);

// A recycled PID must not inherit the prior process's identity.
result = tracker.observe(snapshot(110000, [game(11, '乙', 1), game(22, '乙', 90)]));
assert.equal(result.instances.some(item => item.isPrimary), false);

// A previously selected, uniquely identified account is restored on relaunch.
result = tracker.observe(snapshot(112000, [game(32, '甲', 2), game(22, '乙', 92)]));
assert.equal(result.instances.find(item => item.pid === 32).isPrimary, true);

// A uniquely observed main launch is recognized, but simultaneous new
// candidates remain unassigned instead of guessing from process ordering.
tracker.queueMainLaunch([32, 22], 120000);
result = tracker.observe(snapshot(122000, [game(32, '甲', 12), game(22, '乙', 102), game(44, '主号', 2)]));
assert.equal(result.instances.find(item => item.pid === 44).isPrimary, true);
assert.equal(data.primaryAccount, '');
result = tracker.observe(snapshot(124000, [game(44, '新主号', 4)]));
assert.equal(data.primaryAccount, '新主号');

tracker.queueMainLaunch([44], 130000);
result = tracker.observe(snapshot(132000, [game(44, '新主号', 12), game(51, '丙', 2), game(52, '丁', 2)]));
assert.equal(result.instances.find(item => item.pid === 44).isPrimary, true);
assert.equal(result.instances.find(item => item.pid === 51).isPrimary, false);
assert.equal(result.instances.find(item => item.pid === 52).isPrimary, false);

// Placeholder selection never saves an artificial account name.
tracker.select(game(52, '小号 2', 2), 132000);
assert.equal(data.primaryAccount, '');
console.log('instance identity tests passed');
