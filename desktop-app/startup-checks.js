// Every launch checks both channels. The preference controls only additional
// checks while the process remains running.
function startRequiredChecks({ showCached, checkNotices, checkUpdates, pollPolicy, getSettings, shouldCheck, intervalMs, schedule = setInterval }) {
  showCached();
  const noticeCheck = Promise.resolve().then(checkNotices).catch(() => {});
  const updateCheck = Promise.resolve().then(() => checkUpdates(noticeCheck)).catch(() => {});
  const timer = schedule(() => {
    Promise.resolve().then(pollPolicy).catch(() => {});
    const settings = getSettings();
    if (settings.updateFrequency !== 'startup' && shouldCheck(settings.updateFrequency, settings.lastUpdateCheckAt)) {
      Promise.resolve().then(() => checkUpdates(noticeCheck)).catch(() => {});
    }
  }, intervalMs);
  timer?.unref?.();
  return { noticeCheck, updateCheck, timer };
}

// Schedule the next check after the previous one finishes. ComponentHotfix
// enforces its own minimum interval, so a separate interval started before the
// first delayed check could otherwise be skipped for being a few seconds early.
function startHotfixChecks({ check, intervalMs, initialDelayMs = 5000, schedule = setTimeout }) {
  const run = async () => {
    try {
      await check();
    } catch {
      // A failed check must not prevent the next automatic attempt.
    } finally {
      schedule(run, intervalMs)?.unref?.();
    }
  };
  const timer = schedule(run, initialDelayMs);
  timer?.unref?.();
  return timer;
}

module.exports = { startRequiredChecks, startHotfixChecks };
