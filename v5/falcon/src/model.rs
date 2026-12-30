//! Pure gesture/pulse state machine. No hooks, threads, globals or system calls.
//!
//! Adapter contract: call only for physical left-button events; pass all synthetic
//! events through the hook separately. Supply monotonic millisecond timestamps, the
//! *verified* destination (including its PID), and report every foreground change,
//! even if a later event returns to the same foreground. Recheck the destination
//! just before actually sending a down/tap. Only send an Up if a synthetic Down
//! was successfully delivered. Abort queued input on shutdown/input faults.
//!
//! A swallowed physical press owns its eventual matching release even if stopped,
//! so a mid-hold disable or window switch must never restart it. This is a
//! logical stream of Win32 mouse messages, not a raw-HID/game-input guarantee.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Target(pub usize, pub u32);

impl Target {
    fn valid(self) -> bool {
        self.0 != 0 && self.1 != 0
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Fx {
    /// One short tap; the adapter submits a single ordered pair.
    Tap(Target),
    /// Start a timed pulse to this exact foreground identity.
    Down(Target),
    /// Balance our previous pulse; never a second click.
    Up,
}

#[derive(Clone, Debug)]
pub struct Cfg {
    pub cps: u32,
    pub hold: u32,
}
impl Default for Cfg {
    fn default() -> Self {
        Self { cps: 8, hold: 220 }
    }
}
impl Cfg {
    fn hold_ms(&self) -> u64 {
        u64::from(self.hold.clamp(100, 600))
    }
    fn period_ms(&self) -> u64 {
        // Round up: even the ideal timer cannot exceed the requested CPS.
        let cps = u64::from(self.cps.clamp(2, 16));
        (1000 + cps - 1) / cps
    }
}

/// Grace after the host first detects loss of freshness from an otherwise
/// healthy, bound, still-live WGC session. It is NOT an extended frame age:
/// there is no synthetic input during this interval, and no new capture.
pub const VISUAL_WAIT_MAX_MS: u64 = 500;

#[derive(Debug, Clone, Copy)]
struct VisualWait {
    started: u64,
    deadline: u64,
    /// Respect the already scheduled quiet interval after a balanced pulse.
    resume_not_before: u64,
}

#[derive(Default, Debug, Clone)]
pub struct Mapper {
    pub cfg: Cfg,
    pub enabled: bool,
    /// Own the physical button until its matching up, even after cancellation.
    pub caught: bool,
    target: Option<Target>,
    /// Deadline for threshold or next pulse.
    next: Option<u64>,
    /// Deadline for the balancing up of an outstanding scheduled pulse.
    up: Option<u64>,
    repeating: bool,
    skill_paused: bool,
    visual_wait: Option<VisualWait>,
    /// A physical down we did NOT consume; it always stays native until Up.
    pass_through: bool,
}

impl Mapper {
    /// Idempotent state setting, suitable for UI, hotkeys and an embedding host.
    pub fn set_enabled(&mut self, enabled: bool) -> Option<Fx> {
        if self.enabled == enabled {
            return None;
        }
        self.enabled = enabled;
        self.cancel()
    }

    pub fn skill_paused(&self) -> bool {
        self.skill_paused
    }
    /// A genuinely recognized active skill pauses only automation. Retain an
    /// already-owned continuous gesture for the host's later confirmed Clear.
    /// The host MUST cancel() on genuine Unknown/error/focus/geometry loss.
    /// For a temporary healthy frame gap, use the separate bounded visual
    /// wait API. Only explicit, confirmed visual evidence may resolve it.
    /// A newly pressed native button during any pause is never captured.
    pub fn set_skill_paused(
        &mut self,
        paused: bool,
        foreground: Option<Target>,
        now: u64,
    ) -> Option<Fx> {
        let cancelled = self.change(foreground);
        // The driver must use resolve_visual_wait after fresh evidence and
        // rechecking continuous physical ownership. This ordinary state setter
        // cannot accidentally treat stale Clear as a wait resolution.
        if self.visual_wait.is_some() {
            return cancelled;
        }
        if self.skill_paused == paused {
            return cancelled;
        }
        self.skill_paused = paused;
        if paused {
            self.next = None;
            // An owned short press interrupted by a real active skill must
            // not become a late synthetic tap on release.
            if self.caught {
                self.repeating = true;
            }
            return self.up.take().map(|_| Fx::Up).or(cancelled);
        }
        if self.enabled
            && self.caught
            && !self.pass_through
            && self.target.is_some()
            && self.target == foreground
        {
            self.repeating = true;
            self.next = Some(now); // no catch-up or queued missed taps
        }
        cancelled
    }

    // Allow a real neutral interval between ending a skill hold and repeating.
    pub fn after_skill_up(&mut self,now:u64){
        if let Some(next)=self.next.as_mut(){
            *next=(*next).max(now.saturating_add(32));
        }
    }

    pub fn visual_waiting(&self) -> bool {
        self.visual_wait.is_some()
    }

    pub fn visual_wait_expired(&self, now: u64) -> bool {
        self.visual_wait.is_some_and(|w| now < w.started || now >= w.deadline)
    }

    /// Begin a distinct, bounded ordinary-frame-gap hold. This is allowed ONLY
    /// if the adapter independently proves the same verified target/geometry/
    /// session generation and continuous real physical hold. A CLEAR-admitted
    /// press keeps its original threshold even before its first pulse.
    /// Native presses and canceled gestures never gain ownership.
    pub fn begin_visual_wait(
        &mut self,
        foreground: Option<Target>,
        now: u64,
        physical_held: bool,
    ) -> Option<Fx> {
        let cancelled = self.change(foreground);
        if !physical_held
            || !self.enabled
            || !self.caught
            || self.pass_through
            || self.target.is_none()
            || self.target != foreground
            || self.visual_wait_expired(now)
        {
            // Hard-block until actual visual evidence clears. Preserve only the
            // original physical release latch; a later new down remains native.
            self.skill_paused = true;
            return self.cancel().or(cancelled);
        }
        if self.visual_wait.is_some() {
            return cancelled;
        }
        let Some(deadline) = now.checked_add(VISUAL_WAIT_MAX_MS) else {
            self.skill_paused = true;
            return self.cancel().or(cancelled);
        };
        let quiet = match (self.up, self.next) {
            // Up happens now, possibly before the planned pulse end. Preserve
            // the intended neutral interval and never replay missed periods.
            (Some(up), Some(next)) => now.checked_add(next.saturating_sub(up)),
            (_, Some(next)) => Some(next),
            _ => Some(now),
        };
        let Some(resume_not_before) = quiet else {
            self.skill_paused = true;
            return self.cancel().or(cancelled);
        };
        self.visual_wait = Some(VisualWait { started: now, deadline, resume_not_before });
        self.next = None;
        self.up.take().map(|_| Fx::Up).or(cancelled)
    }

    /// Resolve the soft gap only on verified actual fresh Active or two
    /// distinct new Clear samples. Those proofs and same epoch/geometry are
    /// the host's responsibility. Re-check real physical continuity here too.
    /// An expired/cancelled/released/native gesture is never resurrected.
    pub fn resolve_visual_wait(
        &mut self,
        foreground: Option<Target>,
        now: u64,
        physical_held: bool,
        active: bool,
    ) -> Option<Fx> {
        let cancelled = self.change(foreground);
        let Some(wait) = self.visual_wait else {
            // Even a redundant resolve call cannot activate a retained normal
            // Active gesture after losing proof of the physical hold.
            if !physical_held {
                self.skill_paused = active;
                return self.cancel().or(cancelled);
            }
            return self.set_skill_paused(active, foreground, now).or(cancelled);
        };
        if now < wait.started
            || now >= wait.deadline
            || !physical_held
            || !self.enabled
            || !self.caught
            || self.pass_through
            || self.target.is_none()
            || self.target != foreground
        {
            self.skill_paused = active;
            return self.cancel().or(cancelled);
        }
        self.visual_wait = None;
        self.skill_paused = active;
        if active { self.repeating = true; }
        if !active {
            self.next = Some(now.max(wait.resume_not_before));
        }
        cancelled
    }

    pub fn pass_through(&self) -> bool {
        self.pass_through
    }

    /// The hook is being removed or session reset. Balance any pending
    /// synthetic Down before forgetting ownership of physical state.
    pub fn forget_physical(&mut self) -> Option<Fx> {
        self.caught = false;
        self.pass_through = false;
        self.cancel()
    }

    /// The host may observe an already-held physical button before installing
    /// the hook. Do not capture that gesture or any repeated Down until its
    /// physical Up. Call only on a neutral/unowned model.
    pub fn mark_pass_through(&mut self) {
        if !self.caught {
            self.pass_through = true;
        }
    }

    /// Abort the pulse without forgetting the swallowed physical press.
    pub fn cancel(&mut self) -> Option<Fx> {
        self.visual_wait = None;
        self.target = None;
        self.next = None;
        self.repeating = false;
        self.up.take().map(|_| Fx::Up)
    }

    pub fn change(&mut self, foreground: Option<Target>) -> Option<Fx> {
        if self.target.is_some() && self.target != foreground {
            self.cancel()
        } else {
            None
        }
    }

    /// Return true when the adapter should consume the physical LEFTDOWN.
    pub fn down(&mut self, foreground: Option<Target>, now: u64) -> bool {
        // A genuine new physical DOWN during a gap may follow an unobserved
        // release. Never keep swallowing a new gesture in order to preserve
        // the old one. Its entire native pair must pass through.
        if self.visual_wait.is_some() {
            // begin_visual_wait already balanced any synthetic Down.
            debug_assert!(self.up.is_none());
            self.cancel();
            self.skill_paused = true;
            self.caught = false;
            self.pass_through = true;
            return false;
        }
        // Never steal a gesture whose original down reached Windows/the game.
        if self.pass_through {
            return false;
        }
        // A previously swallowed down owns exactly its corresponding up.
        // While paused or cancelled, duplicate downs must not create actions.
        if self.caught {
            if self.target.is_none() {
                // The owned gesture was retired. A new physical Down arrived
                // before its expected Up (lost/coalesced release or hook reset).
                // Fail open: there is no active synthetic gesture to preserve,
                // and swallowing another complete click would lock user input.
                self.caught = false;
                self.pass_through = true;
                return false;
            }
            return true;
        }
        let t = foreground.filter(|t| t.valid());
        if !self.enabled || self.skill_paused || t.is_none() {
            self.pass_through = true;
            return false;
        }
        // Overflow is invalid. Fail open and preserve the native pair.
        let Some(deadline) = now.checked_add(self.cfg.hold_ms()) else {
            self.pass_through = true;
            return false;
        };
        self.caught = true;
        self.target = t;
        self.next = Some(deadline);
        self.repeating = false;
        true
    }

    /// Start the first pulse on a verified physical press. Keep the original
    /// hold threshold for repeats and never replay a tap on release.
    pub fn first_shot(&mut self, t:Target, now:u64)->Option<Fx>{
        if !self.enabled||!self.caught||self.pass_through||self.repeating||
            self.skill_paused||self.visual_wait.is_some()||self.target!=Some(t){return None}
        let threshold=self.next?;
        self.next=Some(now);
        let fx=self.tick(Some(t),now)?;
        self.next=self.next.map(|due|due.max(threshold));
        Some(fx)
    }
    /// Only after an explicit hook rejection. No extra pulse if the previous
    /// one was accepted or its original firing window has already elapsed.
    pub fn retime_rejected(&mut self,t:Target,now:u64)->Option<Fx>{
        if self.target!=Some(t)||!self.enabled||!self.caught||!self.repeating||
            self.skill_paused||self.visual_wait.is_some()||now>=self.up?{return None}
        let period=self.cfg.period_ms();
        self.up=Some(now.checked_add((period/2).clamp(24,45))?);
        self.next=Some(self.next?.max(now.checked_add(period)?));
        Some(Fx::Down(t))
    }
    /// Consume only the up paired with a swallowed down. If no timer got time to
    /// run before release, replay at most one tap, never a catch-up burst.
    pub fn release(&mut self, foreground: Option<Target>) -> (bool, Option<Fx>) {
        if self.pass_through {
            self.pass_through = false;
            return (false, None);
        }
        if !self.caught {
            return (false, None);
        }
        let waiting = self.visual_wait.is_some();
        if waiting { self.skill_paused = true; }
        let tap = self.enabled
            && !waiting
            && !self.skill_paused
            && !self.repeating
            && self.target.is_some()
            && self.target == foreground;
        let origin = self.target;
        self.caught = false;
        let up = self.cancel();
        (true, if tap { origin.map(Fx::Tap) } else { up })
    }

    /// No deadline means idle: the adapter need not schedule a poll.
    pub fn deadline(&self) -> Option<u64> {
        self.up.or(self.next).or(self.visual_wait.map(|w| w.deadline))
    }

    /// Consume at most one transition per callback. When a balancing up arrives
    /// late, rebase the next press on the *actual* up to preserve a real neutral
    /// interval. Never emit a flurry of missed clicks after a busy message pump.
    pub fn tick(&mut self, foreground: Option<Target>, now: u64) -> Option<Fx> {
        if let Some(f) = self.change(foreground) {
            return Some(f);
        }
        if self.visual_wait.is_some() {
            if self.visual_wait_expired(now) {
                self.skill_paused = true;
                return self.cancel();
            }
            return None;
        }
        if !self.enabled || !self.caught || self.skill_paused {
            return None;
        }
        let target = self.target?;
        if let Some(up_due) = self.up {
            if now < up_due {
                return None;
            }
            self.up = None;
            self.next = self
                .next
                .and_then(|n| now.checked_add(n.saturating_sub(up_due)));
            return Some(Fx::Up);
        }
        if self.next.map_or(true, |n| now < n) {
            return None;
        }
        let period = self.cfg.period_ms();
        let pulse = (period / 2).clamp(24, 45);
        let Some(next_due) = now.checked_add(period) else {
            // Do not emit Down if no balancing timer can be scheduled.
            self.cancel();
            return None;
        };
        self.next = Some(next_due);
        self.up = Some(now + pulse); // <= next_due
        self.repeating = true;
        Some(Fx::Down(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Target = Target(3, 12);
    const B: Target = Target(5, 17);
    const T: Option<Target> = Some(A);
    fn setup() -> Mapper {
        let mut m = Mapper::default();
        assert_eq!(m.set_enabled(true), None);
        m
    }
    #[test]
    fn initially_disabled() {
        let mut m = Mapper::default();
        assert!(!m.enabled);
        assert!(!m.down(T, 0));
        assert_eq!(m.release(T), (false, None));
        assert_eq!(m.tick(T, 999), None);
        assert_eq!(m.deadline(), None);
    }
    #[test]
    fn other_windows_pass() {
        let mut m = setup();
        assert!(!m.down(None, 0));
        assert_eq!(m.release(None), (false, None));
    }
    #[test]
    fn short_single() {
        let mut m = setup();
        assert!(m.down(T, 0));
        assert_eq!(m.tick(T, 219), None);
        assert_eq!(m.release(T), (true, Some(Fx::Tap(A))));
        assert_eq!(m.deadline(), None);
        assert_eq!(m.release(T), (false, None));
    }
    #[test]
    fn long_has_no_physical_leak() {
        let mut m = setup();
        assert!(m.down(T, 0));
        assert_eq!(m.tick(T, 220), Some(Fx::Down(A)));
        assert_eq!(m.tick(T, 264), None);
        assert_eq!(m.tick(T, 265), Some(Fx::Up));
        assert_eq!(m.tick(T, 345), Some(Fx::Down(A)));
        assert_eq!(m.release(T), (true, Some(Fx::Up)));
        assert_eq!(m.tick(T, 900), None);
    }
    #[test]
    fn focus_loss_stops() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.change(None), Some(Fx::Up));
        assert_eq!(m.tick(T, 900), None);
        assert_eq!(m.release(None), (true, None));
    }
    #[test]
    fn replacement_window_not_accepted() {
        let mut m = setup();
        m.down(T, 0);
        assert_eq!(m.release(Some(Target(4, 12))), (true, None));
    }
    #[test]
    fn lost_while_pending() {
        let mut m = setup();
        m.down(T, 0);
        m.change(None);
        assert_eq!(m.release(T), (true, None));
    }
    #[test]
    fn disabling_drains_physical_up() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.set_enabled(false), Some(Fx::Up));
        assert_eq!(m.release(None), (true, None));
        assert!(!m.down(T, 600));
    }
    #[test]
    fn reenable_no_resumed_hold() {
        let mut m = setup();
        m.down(T, 0);
        m.set_enabled(false);
        m.set_enabled(true);
        assert!(!m.down(T, 400));
        assert_eq!(m.tick(T, 900), None);
        assert_eq!(m.release(T), (false, None));
        assert!(m.down(T, 1000));
        assert_eq!(m.release(T), (true, Some(Fx::Tap(A))));
    }
    #[test]
    fn no_catchup_burst() {
        let mut m = setup();
        m.down(T, 0);
        assert_eq!(m.tick(T, 9000), Some(Fx::Down(A)));
        assert_eq!(m.tick(T, 9000), None);
        assert_eq!(m.deadline(), Some(9045));
    }
    #[test]
    fn repeated_down_is_ignored() {
        let mut m = setup();
        m.down(T, 0);
        m.down(T, 100);
        assert_eq!(m.deadline(), Some(220));
    }
    #[test]
    fn release_between_pulses_no_extra_click() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        m.tick(T, 265);
        assert_eq!(m.release(T), (true, None));
        assert_eq!(m.deadline(), None);
    }
    #[test]
    fn enabling_mid_unowned_hold_does_not_capture_its_up() {
        let mut m = Mapper::default();
        assert!(!m.down(T, 0));
        m.set_enabled(true);
        assert_eq!(m.release(T), (false, None));
    }
    #[test]
    fn pass_through_then_enter_no_late_tap() {
        let mut m = setup();
        assert!(!m.down(None, 10));
        m.change(T);
        assert_eq!(m.tick(T, 400), None);
        assert_eq!(m.release(T), (false, None));
    }
    #[test]
    fn same_handle_different_pid_rejected() {
        let mut m = setup();
        m.down(T, 0);
        assert_eq!(m.tick(Some(Target(A.0, 578)), 220), None);
        assert_eq!(m.deadline(), None);
        assert_eq!(m.release(T), (true, None));
    }
    #[test]
    fn zero_or_null_identity_never_captures() {
        for t in [Target(0, 0), Target(1, 0), Target(0, 12)] {
            let mut m = setup();
            assert!(!m.down(Some(t), 0));
            assert_eq!(m.release(Some(t)), (false, None));
        }
    }
    #[test]
    fn repeated_identical_focus_reports_do_not_cancel() {
        let mut m = setup();
        m.down(T, 0);
        for _ in 0..5 {
            assert_eq!(m.change(T), None);
        }
        assert_eq!(m.tick(T, 220), Some(Fx::Down(A)));
    }
    #[test]
    fn multiple_focus_changes_do_not_resurrect_old_hold() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        for (i, t) in [Some(B), None, T, Some(B), T].into_iter().enumerate() {
            assert_eq!(m.change(t), if i == 0 { Some(Fx::Up) } else { None });
            assert_eq!(m.tick(t, 1000 + i as u64), None);
        }
        assert_eq!(m.release(T), (true, None));
        assert_eq!(m.deadline(), None);
        assert!(m.down(Some(B), 2000));
        assert_eq!(m.release(Some(B)), (true, Some(Fx::Tap(B))));
    }
    #[test]
    fn set_enabled_is_idempotent_during_hold_and_drain() {
        let mut m = setup();
        m.down(T, 0);
        assert_eq!(m.tick(T, 220), Some(Fx::Down(A)));
        assert_eq!(m.set_enabled(true), None);
        assert_eq!(m.deadline(), Some(265));
        assert_eq!(m.set_enabled(false), Some(Fx::Up));
        assert_eq!(m.set_enabled(false), None);
        assert_eq!(m.deadline(), None);
        assert_eq!(m.release(T), (true, None));
    }
    #[test]
    fn focus_wrong_at_release_still_balances_outstanding_press() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.release(Some(B)), (true, Some(Fx::Up)));
        assert_eq!(m.tick(Some(B), 9999), None);
    }
    #[test]
    fn excessively_late_up_has_full_silent_interval_not_a_catchup_down() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.tick(T, 9999), Some(Fx::Up));
        assert_eq!(m.tick(T, 9999), None);
        assert_eq!(m.deadline(), Some(10079));
        assert_eq!(m.tick(T, 10078), None);
        assert_eq!(m.tick(T, 10079), Some(Fx::Down(A)));
    }
    #[test]
    fn stale_early_ticks_have_no_side_effects() {
        let mut m = setup();
        m.down(T, 100);
        assert_eq!(m.tick(T, 99), None);
        assert_eq!(m.deadline(), Some(320));
        assert_eq!(m.tick(T, 320), Some(Fx::Down(A)));
        assert_eq!(m.tick(T, 319), None);
        assert_eq!(m.tick(T, 100), None);
        assert_eq!(m.tick(T, 365), Some(Fx::Up));
        assert_eq!(m.tick(T, 320), None);
    }
    #[test]
    fn clamped_configuration_and_conservative_cps_ceiling() {
        for (cps, hold, due, period) in [
            (0, 0, 100, 500),
            (8, 220, 220, 125),
            (3, 200, 200, 334),
            (99999, u32::MAX, 600, 63),
        ] {
            let mut m = setup();
            m.cfg = Cfg { cps, hold };
            m.down(T, 0);
            assert_eq!(m.deadline(), Some(due));
            assert_eq!(m.tick(T, due), Some(Fx::Down(A)));
            let up_due = m.deadline().unwrap();
            assert!(up_due < due + period);
            assert_eq!(m.tick(T, up_due), Some(Fx::Up));
            assert_eq!(m.deadline(), Some(due + period));
        }
    }
    #[test]
    fn configuration_change_cannot_cut_short_an_outstanding_pulse() {
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        m.cfg = Cfg { cps: 16, hold: 100 };
        assert_eq!(m.deadline(), Some(265));
        assert_eq!(m.tick(T, 265), Some(Fx::Up));
        assert_eq!(m.deadline(), Some(345));
        assert_eq!(m.tick(T, 345), Some(Fx::Down(A)));
        assert_eq!(m.deadline(), Some(376));
    }
    #[test]
    fn overflow_is_safe_and_emits_no_unbalanceable_down() {
        let mut m = setup();
        assert!(!m.down(T, u64::MAX - 1));
        assert_eq!(m.release(T), (false, None));
        assert_eq!(m.deadline(), None);
        assert!(m.down(T, u64::MAX - 220));
        assert_eq!(m.tick(T, u64::MAX), None);
        assert_eq!(m.release(T), (true, None));
        let mut m = setup();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.tick(T, u64::MAX), Some(Fx::Up));
        assert_eq!(m.deadline(), None);
    }
    #[test]
    fn exhaust_short_interleavings_keep_output_balanced_and_scoped() {
        // All 7^6 paths, including repeated down/up, timers, A/B focus, both
        // switch directions. The ledger is outside the model, like SendInput.
        fn visit(m: Mapper, fg: Option<Target>, held: bool, now: u64, remaining: u8) {
            if remaining == 0 {
                let mut m = m;
                assert_eq!(m.cancel(), if held { Some(Fx::Up) } else { None });
                assert_eq!(m.cancel(), None);
                assert_eq!(m.deadline(), None);
                return;
            }
            for op in 0..7 {
                let (mut m, mut fg, mut held) = (m.clone(), fg, held);
                let now = now + if op == 2 { 300 } else { 31 };
                let out = match op {
                    0 => {
                        let old = m.caught;
                        let native = m.pass_through;
                        assert_eq!(
                            m.down(fg, now),
                            !native
                                && ((old && m.target.is_some())
                                    || (!old && m.enabled && fg.is_some()))
                        );
                        None
                    }
                    1 => {
                        let old = m.caught;
                        let (eat, out) = m.release(fg);
                        assert_eq!(eat, old);
                        out
                    }
                    2 => m.tick(fg, now),
                    3 => {
                        fg = if fg == Some(B) { T } else { Some(B) };
                        m.change(fg)
                    }
                    4 => {
                        fg = None;
                        m.change(fg)
                    }
                    5 => m.set_enabled(!m.enabled),
                    _ => m.cancel(),
                };
                match out {
                    Some(Fx::Up) => {
                        assert!(held);
                        held = false;
                    }
                    Some(Fx::Down(t)) => {
                        assert!(m.enabled && m.caught && !held);
                        assert_eq!(Some(t), fg);
                        held = true;
                    }
                    Some(Fx::Tap(t)) => {
                        assert!(m.enabled && !m.caught && !held);
                        assert_eq!(Some(t), fg);
                    }
                    None => {}
                }
                if held {
                    assert!(m.enabled && m.caught);
                    assert!(m.deadline().is_some());
                }
                if !m.caught || !m.enabled {
                    assert!(m.deadline().is_none());
                }
                visit(m, fg, held, now, remaining - 1);
            }
        }
        visit(setup(), T, false, 0, 6);
    }
}

#[cfg(test)]
mod skill_gate_tests {
    use super::*;
    const A: Target = Target(7, 77);
    const B: Target = Target(8, 88);
    const T: Option<Target> = Some(A);
    fn m() -> Mapper {
        let mut m = Mapper::default();
        m.set_enabled(true);
        m
    }

    #[test]
    fn paused_short_and_long_native_pairs_are_not_consumed() {
        let mut m = m();
        m.set_skill_paused(true, T, 0);
        for n in [1, 100, 1200] {
            assert!(!m.down(T, n));
            assert!(!m.caught);
            assert_eq!(m.tick(T, n + 50_000), None);
            assert_eq!(m.release(T), (false, None));
            assert_eq!(m.deadline(), None);
        }
    }
    #[test]
    fn native_hold_started_while_unknown_stays_native_after_clear() {
        let mut m = m();
        m.set_skill_paused(true, T, 0);
        assert!(!m.down(T, 10));
        m.set_skill_paused(false, T, 1000);
        // Even duplicated/reported Down while the old physical button is still
        // held must remain a native event; no synthetic timer is armed.
        assert!(!m.down(T, 1001));
        assert_eq!(m.tick(T, 9000), None);
        assert_eq!(m.release(T), (false, None));
        assert!(m.down(T, 10000));
        assert_eq!(m.release(T), (true, Some(Fx::Tap(A))));
    }
    #[test]
    fn confirmed_active_pauses_old_hold_and_clear_resumes_only_that_hold() {
        let mut m = m();
        assert!(m.down(T, 0));
        assert_eq!(m.tick(T, 220), Some(Fx::Down(A)));
        assert_eq!(m.set_skill_paused(true, T, 240), Some(Fx::Up));
        assert_eq!(m.set_skill_paused(true, T, 250), None);
        assert_eq!(m.deadline(), None);
        assert_eq!(m.tick(T, 9900), None);
        assert_eq!(m.set_skill_paused(false, T, 10000), None);
        assert_eq!(m.tick(T, 10000), Some(Fx::Down(A)));
        assert_eq!(m.tick(T, 10000), None);
        assert_eq!(m.release(T), (true, Some(Fx::Up)));
        assert!(m.down(T, 12000));
        assert_eq!(m.tick(T, 12220), Some(Fx::Down(A)));
    }
    #[test]
    fn unknown_or_fault_cancels_old_hold_even_after_active() {
        let mut m = m();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.cancel(), Some(Fx::Up));
        assert_eq!(m.set_skill_paused(true, T, 240), None);
        assert_eq!(m.set_skill_paused(false, T, 1000), None);
        assert_eq!(m.tick(T, 4000), None);
        assert_eq!(m.release(T), (true, None));
        assert!(m.down(T, 4100));
        assert_eq!(m.tick(T, 4320), Some(Fx::Down(A)));
        assert_eq!(m.set_skill_paused(true, T, 4340), Some(Fx::Up));
        assert_eq!(m.cancel(), None); // Unknown arrived during Active.
        assert_eq!(m.set_skill_paused(false, T, 5000), None);
        assert_eq!(m.tick(T, 5001), None);
        assert_eq!(m.release(T), (true, None));
    }
    #[test]
    fn pause_during_initial_delay_does_not_emit_late_tap() {
        let mut m = m();
        m.down(T, 0);
        m.set_skill_paused(true, T, 10);
        assert_eq!(m.release(T), (true, None));
        m.set_skill_paused(false, T, 100);
        assert_eq!(m.tick(T, 900), None);
    }
    #[test]
    fn pause_after_a_completed_pulse_never_creates_extra_up() {
        let mut m = m();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.tick(T, 265), Some(Fx::Up));
        assert_eq!(m.set_skill_paused(true, T, 280), None);
        assert_eq!(m.release(T), (true, None));
        assert_eq!(m.set_skill_paused(false, T, 1000), None);
        assert_eq!(m.tick(T, 1001), None);
    }
    #[test]
    fn native_hold_survives_focus_switch_and_manual_toggle() {
        let mut m = m();
        m.set_skill_paused(true, T, 0);
        assert!(!m.down(T, 1));
        m.change(Some(B));
        m.set_enabled(false);
        m.set_enabled(true);
        m.set_skill_paused(false, Some(B), 10);
        assert!(!m.down(Some(B), 12));
        assert_eq!(m.tick(Some(B), 500), None);
        assert_eq!(m.release(Some(B)), (false, None));
        assert!(m.down(Some(B), 600));
        assert_eq!(m.release(Some(B)), (true, Some(Fx::Tap(B))));
    }
    #[test]
    fn swallowed_old_gesture_never_reappears_after_tab_or_disable() {
        let mut m = m();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.set_skill_paused(true, T, 240), Some(Fx::Up));
        m.change(Some(B));
        m.set_enabled(false);
        m.set_enabled(true);
        m.change(T);
        m.set_skill_paused(false, T, 1000);
        assert_eq!(m.release(T), (true, None));
        assert_eq!(m.tick(T, 2000), None);
    }
    #[test]
    fn hook_removed_forgets_swallowed_and_native_state() {
        let mut m = m();
        m.down(T, 0);
        m.tick(T, 220);
        assert_eq!(m.forget_physical(), Some(Fx::Up));
        assert!(!m.caught);
        assert_eq!(m.release(T), (false, None));
        assert_eq!(m.deadline(), None);
        m.set_skill_paused(true, T, 0);
        assert!(!m.down(T, 1));
        m.forget_physical();
        m.set_skill_paused(false, T, 50);
        assert!(m.down(T, 60));
        assert_eq!(m.release(T), (true, Some(Fx::Tap(A))));
    }
    #[test]
    fn held_before_hook_enable_never_stolen() {
        let mut m = m();
        m.mark_pass_through();
        assert!(!m.down(T, 0));
        assert_eq!(m.tick(T, 800), None);
        assert_eq!(m.release(T), (false, None));
        assert!(m.down(T, 900));
    }
    #[test]
    fn physical_release_after_lost_focus_is_owned_only_if_original_down_swallowed() {
        let mut m = m();
        m.set_skill_paused(true, T, 0);
        assert!(!m.down(T, 1));
        m.change(None);
        assert_eq!(m.release(None), (false, None));
        m.set_skill_paused(false, T, 5);
        m.down(T, 6);
        m.change(None);
        assert_eq!(m.release(None), (true, None));
        assert_eq!(m.release(T), (false, None));
    }
    #[test]
    fn disabling_vision_keeps_normal_new_short_press() {
        let mut m = m();
        m.set_skill_paused(true, T, 0);
        m.set_skill_paused(false, T, 30);
        assert!(m.down(T, 50));
        assert_eq!(m.release(T), (true, Some(Fx::Tap(A))));
    }
    #[test]
    fn enumerate_safety_interleavings_with_pause() {
        // Test 9^6 event paths, including alternating focus, toggles, unknown/
        // clear, and repeated physically delivered Down/Up. A native original
        // down must always receive an unconsumed matching up; even when stopped.
        fn visit(m: Mapper, fg: Option<Target>, owned_synth: bool, now: u64, n: u8) {
            if n == 0 {
                let mut m = m;
                assert_eq!(
                    m.forget_physical(),
                    if owned_synth { Some(Fx::Up) } else { None }
                );
                assert_eq!(m.deadline(), None);
                return;
            }
            for op in 0..9 {
                let (mut m, mut fg, mut synth) = (m.clone(), fg, owned_synth);
                let now = now + if op == 2 { 300 } else { 41 };
                let fx = match op {
                    0 => {
                        let pass = m.pass_through;
                        let caught = m.caught;
                        let want = !pass
                            && ((caught && m.target.is_some())
                                || (!caught && m.enabled && !m.skill_paused && fg.is_some()));
                        assert_eq!(m.down(fg, now), want);
                        None
                    }
                    1 => {
                        let caught = m.caught;
                        let pass = m.pass_through;
                        let (eat, out) = m.release(fg);
                        assert_eq!(eat, caught);
                        if pass {
                            assert!(!eat);
                            assert_eq!(out, None)
                        }
                        out
                    }
                    2 => m.tick(fg, now),
                    3 => {
                        fg = if fg == Some(B) { T } else { Some(B) };
                        m.change(fg)
                    }
                    4 => {
                        fg = None;
                        m.change(fg)
                    }
                    5 => m.set_enabled(!m.enabled),
                    6 => m.cancel(),
                    7 => m.set_skill_paused(true, fg, now),
                    _ => m.set_skill_paused(false, fg, now),
                };
                match fx {
                    Some(Fx::Down(t)) => {
                        assert!(
                            !synth && m.enabled && !m.skill_paused && m.caught && !m.pass_through
                        );
                        assert_eq!(Some(t), fg);
                        synth = true;
                    }
                    Some(Fx::Up) => {
                        assert!(synth);
                        synth = false;
                    }
                    Some(Fx::Tap(t)) => {
                        assert!(!synth && m.enabled && !m.skill_paused && !m.pass_through);
                        assert_eq!(Some(t), fg);
                    }
                    None => {}
                }
                assert!(!(m.caught && m.pass_through));
                if m.skill_paused || m.pass_through || !m.enabled {
                    assert!(m.deadline().is_none());
                    assert!(!synth)
                }
                visit(m, fg, synth, now, n - 1);
            }
        }
        visit(m(), T, false, 0, 6);
    }
    #[test]
    fn new_click_after_cancelled_gesture_lost_up_is_native_not_swallowed() {
        for reason in 0..3 {
            let mut m = m();
            assert!(m.down(T, 0));
            assert_eq!(m.tick(T, 220), Some(Fx::Down(A)));
            let other = Some(B);
            match reason {
                0 => {
                    assert_eq!(m.change(other), Some(Fx::Up));
                }
                1 => {
                    assert_eq!(m.set_enabled(false), Some(Fx::Up));
                }
                _ => {
                    assert_eq!(m.cancel(), Some(Fx::Up));
                    m.set_skill_paused(true, T, 240);
                }
            }
            // Simulate missing old physical Up and then a new physical click.
            assert!(!m.down(other, 1000));
            assert!(!m.caught);
            assert!(m.pass_through());
            assert_eq!(m.release(other), (false, None));
            assert_eq!(m.tick(other, 4000), None);
            m.set_enabled(true);
            m.set_skill_paused(false, other, 4001);
            assert!(m.down(other, 5000));
            assert_eq!(m.release(other), (true, Some(Fx::Tap(B))));
        }
    }
}


#[cfg(test)]
mod visual_wait_tests {
    use super::*;
    const A:Target=Target(3,12);
    const B:Target=Target(4,12);
    const T:Option<Target>=Some(A);
    fn held()->Mapper{let mut m=Mapper::default();m.set_enabled(true);assert!(m.down(T,0));assert_eq!(m.tick(T,220),Some(Fx::Down(A)));m}
    fn idle()->Mapper{let mut m=Mapper::default();m.set_enabled(true);m}

    #[test]
    fn gap_balances_and_clear_resumes_same_hold_with_quiet_period() {
        let mut m=held();
        assert_eq!(m.begin_visual_wait(T,230,true),Some(Fx::Up));
        assert!(m.visual_waiting());assert!(!m.skill_paused());
        assert_eq!(m.deadline(),Some(730));
        assert_eq!(m.tick(T,280),None);
        assert_eq!(m.set_skill_paused(false,T,280),None); // ordinary setter cannot resolve gap
        assert!(m.visual_waiting());
        // Scheduled original off interval is 125-45=80ms from actual balance.
        assert_eq!(m.resolve_visual_wait(T,290,true,false),None);
        assert!(!m.visual_waiting());assert_eq!(m.deadline(),Some(310));
        assert_eq!(m.tick(T,309),None);
        assert_eq!(m.tick(T,310),Some(Fx::Down(A)));
        assert_eq!(m.tick(T,310),None);
        assert_eq!(m.release(T),(true,Some(Fx::Up)));
    }
    #[test]
    fn gap_then_active_remains_paused_until_confirmed_clear() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        assert_eq!(m.resolve_visual_wait(T,300,true,true),None);
        assert!(!m.visual_waiting());assert!(m.skill_paused());
        assert_eq!(m.tick(T,900),None);assert!(m.caught);
        assert_eq!(m.set_skill_paused(false,T,950),None);
        assert_eq!(m.tick(T,950),Some(Fx::Down(A)));
        assert_eq!(m.release(T),(true,Some(Fx::Up)));
    }
    #[test]
    fn held_active_then_gap_then_active_then_real_clear() {
        let mut m=held();assert_eq!(m.set_skill_paused(true,T,230),Some(Fx::Up));
        assert_eq!(m.begin_visual_wait(T,280,true),None);assert!(m.visual_waiting());
        assert_eq!(m.resolve_visual_wait(T,340,true,true),None);
        assert!(m.skill_paused());assert!(!m.visual_waiting());assert_eq!(m.tick(T,400),None);
        m.set_skill_paused(false,T,500);assert_eq!(m.tick(T,500),Some(Fx::Down(A)));
    }
    #[test]
    fn fixed_gap_deadline_never_extended_and_no_resume_at_boundary() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        for now in 231..730{assert_eq!(m.begin_visual_wait(T,now,true),None);assert_eq!(m.tick(T,now),None)}
        assert!(m.visual_wait_expired(730));
        assert_eq!(m.resolve_visual_wait(T,730,true,false),None);
        assert!(!m.visual_waiting());assert_eq!(m.tick(T,731),None);
        assert_eq!(m.release(T),(true,None));
        assert!(m.down(T,800));assert_eq!(m.release(T),(true,Some(Fx::Tap(A))));
    }
    #[test]
    fn tick_timeout_hard_blocks_and_late_clear_cannot_resurrect() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        assert_eq!(m.tick(T,730),None);assert!(!m.visual_waiting());assert!(m.skill_paused());
        m.resolve_visual_wait(T,800,true,false);assert_eq!(m.tick(T,1000),None);
        assert_eq!(m.release(T),(true,None));
    }
    #[test]
    fn release_during_gap_is_never_tap_or_late_hold() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        assert_eq!(m.release(T),(true,None));assert!(!m.visual_waiting());
        m.resolve_visual_wait(T,260,false,false);assert_eq!(m.tick(T,1000),None);
    }
    #[test]
    fn gap_new_down_after_lost_release_is_native_through_up() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        assert!(!m.down(T,240));assert!(m.pass_through());assert!(!m.caught);assert!(!m.visual_waiting());
        m.resolve_visual_wait(T,260,true,false);assert_eq!(m.tick(T,1000),None);
        assert_eq!(m.release(T),(false,None));assert!(m.down(T,1100));
        assert_eq!(m.release(T),(true,Some(Fx::Tap(A))));
    }
    #[test]
    fn owned_threshold_survives_wait_but_native_press_never_converts() {
        let mut m=idle();assert!(m.down(T,0));
        assert_eq!(m.begin_visual_wait(T,130,true),None);assert!(m.visual_waiting());assert_eq!(m.tick(T,400),None);
        m.resolve_visual_wait(T,420,true,false);assert_eq!(m.tick(T,420),Some(Fx::Down(A)));assert_eq!(m.release(T),(true,Some(Fx::Up)));
        let mut n=idle();n.mark_pass_through();n.begin_visual_wait(T,2,true);
        assert!(!n.visual_waiting());n.resolve_visual_wait(T,3,true,false);assert_eq!(n.tick(T,1000),None);
        assert_eq!(n.release(T),(false,None));
    }
    #[test]
    fn first_pulse_respects_original_threshold_and_real_release() {
        for start in [1,50,100,190,219] {
            let mut m=idle();assert!(m.down(T,0));m.begin_visual_wait(T,start,true);
            m.begin_visual_wait(T,start+1,true);
            m.resolve_visual_wait(T,start+1,true,false);
            if start<219 {assert_eq!(m.tick(T,219),None)}
            assert_eq!(m.tick(T,220),Some(Fx::Down(A)));
            assert_eq!(m.release(T),(true,Some(Fx::Up)));
            let mut m=idle();m.down(T,0);m.begin_visual_wait(T,start,true);
            assert_eq!(m.release(T),(true,None));
            m.resolve_visual_wait(T,250,false,false);assert_eq!(m.tick(T,500),None);
        }
    }
    #[test]
    fn real_hard_unknown_focus_epoch_or_disable_cancels_retained_hold() {
        for which in 0..5 {
            let mut m=held();m.begin_visual_wait(T,230,true);
            match which{0=>{m.cancel();},1=>{m.change(Some(B));},2=>{m.forget_physical();},
                3=>{m.set_enabled(false);m.set_enabled(true);},_=>{m.begin_visual_wait(T,250,false);}}
            assert!(!m.visual_waiting());
            m.resolve_visual_wait(T,300,true,false);assert_eq!(m.tick(T,1000),None);
        }
    }
    #[test]
    fn missed_physical_up_or_backward_or_overflow_fails_closed() {
        for how in 0..3 {
            let mut m=held();
            if how==0 {m.begin_visual_wait(T,230,true);m.resolve_visual_wait(T,300,false,false);}
            if how==1 {m.begin_visual_wait(T,230,true);m.resolve_visual_wait(T,229,true,false);}
            if how==2 {m.begin_visual_wait(T,u64::MAX-3,true);}
            assert!(!m.visual_waiting());assert_eq!(m.tick(T,2000),None);
        }
    }
    #[test]
    fn repeated_gap_after_real_resume_has_a_new_independent_deadline() {
        let mut m=held();m.begin_visual_wait(T,230,true);
        m.resolve_visual_wait(T,300,true,false);assert_eq!(m.tick(T,310),Some(Fx::Down(A)));
        assert_eq!(m.begin_visual_wait(T,320,true),Some(Fx::Up));assert_eq!(m.deadline(),Some(820));
        assert_eq!(m.resolve_visual_wait(T,500,true,false),None);
        assert_eq!(m.tick(T,500),Some(Fx::Down(A)));assert_eq!(m.tick(T,500),None);
    }
    #[test]
    fn exhaustive_wait_safety_interleavings() {
        // 10^5 additional five-event paths from an actual held pulse. This
        // checks the independent soft state in addition to the older 7^6/9^6
        // base/skill interleaving suites. Each model path is isolated.
        for mut script in 0..100_000usize {
            let mut m=held();let mut balance=true;let mut fg=T;
            for i in 0..5 {
                let op=script%10;script/=10;let now=230+i as u64*130;
                let f=match op{
                    0=>m.begin_visual_wait(fg,now,true),
                    1=>m.resolve_visual_wait(fg,now,true,false),
                    2=>m.resolve_visual_wait(fg,now,true,true),
                    3=>m.tick(fg,now),
                    4=>{let (_,x)=m.release(fg);x},
                    5=>{let _=m.down(fg,now);None},
                    6=>m.cancel(),
                    7=>{fg=Some(B);m.change(fg)},
                    8=>{fg=T;m.change(fg)},
                    _=>m.begin_visual_wait(fg,now,false),
                };
                match f {
                    Some(Fx::Down(t))=>{assert!(!balance);assert_eq!(Some(t),fg);assert!(!m.visual_waiting());assert!(!m.skill_paused());balance=true;}
                    Some(Fx::Tap(t))=>{assert!(!balance);assert_eq!(Some(t),fg);assert!(!m.visual_waiting());}
                    Some(Fx::Up)=>{assert!(balance);balance=false;}
                    None=>{}
                }
                if m.visual_waiting(){assert!(!balance);assert!(m.up.is_none());assert!(m.next.is_none());}
            }
            if let Some(Fx::Up)=m.cancel(){assert!(balance);balance=false}
            assert!(!balance);
        }
    }
}

#[cfg(test)]
mod first_shot_tests{
 use super::*;
 #[test]fn first_now_repeat_at_threshold_single_release(){
  let t=Target(1,2);
  for cps in 2..=16{
   let mut m=Mapper::default();m.cfg=Cfg{hold:220,cps};m.set_enabled(true);
   assert!(m.down(Some(t),0));assert_eq!(m.first_shot(t,3),Some(Fx::Down(t)));
   assert_eq!(m.first_shot(t,5),None);
   let mut tap=m.clone();assert_eq!(tap.release(Some(t)),(true,Some(Fx::Up)));assert_eq!(tap.tick(Some(t),400),None);
   let up=m.deadline().unwrap();assert_eq!(m.tick(Some(t),up),Some(Fx::Up));
   let due=220.max(3+m.cfg.period_ms());
   assert_eq!(m.tick(Some(t),due-1),None);assert_eq!(m.tick(Some(t),due),Some(Fx::Down(t)));
   assert_eq!(m.retime_rejected(t,due+3),Some(Fx::Down(t)));
   let up=m.deadline().unwrap();assert_eq!(m.tick(Some(t),up),Some(Fx::Up));
   assert_eq!(m.tick(Some(t),due+2+m.cfg.period_ms()),None);
   m.release(Some(t));assert_eq!(m.retime_rejected(t,due+4),None);
  }
 }
 #[test]fn active_or_wait_never_issues_first_shot(){
  let t=Target(1,2);let mut m=Mapper::default();m.set_enabled(true);m.down(Some(t),2);
  m.begin_visual_wait(Some(t),5,true);assert_eq!(m.first_shot(t,6),None);
  m.resolve_visual_wait(Some(t),10,true,true);assert_eq!(m.first_shot(t,11),None);
 }
}
