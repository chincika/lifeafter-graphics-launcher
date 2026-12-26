'use strict';

// Retain the last unacknowledged event per independent signed feed, even without a window.
function createHotfixProgress({ visible, send, notify }) {
  const jobs = new Map();
  let serial = 0;
  function snapshot() {
    return [...jobs.values()].filter(job => job.finished || !job.background);
  }
  function publish() { if (visible()) send(snapshot()); }
  function report(event) {
    const { profile, phase } = event;
    const old = jobs.get(profile);
    const first = !old || old.finished;
    const background = !visible() || (!first && old.background);
    let state = phase;
    if (phase === 'saved') state = profile === 'updater' ? 'apply' : 'done';
    const finished = state === 'done' || state === 'failed';
    const job = { ...event, phase: state, background, finished,
      key: first ? ++serial : old.key };
    jobs.set(profile, job);
    if (finished && !visible()) notify(job);
    else if (!background || finished) publish();
  }
  function finishUpdater(outcome) {
    const job = jobs.get('updater');
    if (!job || job.finished) return;
    report({ ...job, phase: outcome?.ok ? 'done' : 'failed',
      deferred: !!outcome?.deferred, error: outcome?.error });
  }
  function action(key, op) {
    for (const [profile, job] of jobs) {
      if (job.key !== key) continue;
      if (op === 'dismiss' && job.finished) jobs.delete(profile);
      else if (op === 'background' && !job.finished) job.background = true;
      publish();
      return;
    }
  }
  function hide() {
    for (const job of jobs.values()) if (!job.finished) job.background = true;
  }
  return {report, finishUpdater, snapshot, publish, hide, action};
}
module.exports = {createHotfixProgress};
