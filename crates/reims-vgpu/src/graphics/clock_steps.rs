//! Whether the host's wall clock was set, as a time service sets it soon after a PC starts, where
//! QEMU took that for the host's wake from sleep (added in this fork).
//!
//! On Linux QEMU learns of a wake by a timer the kernel ends as the wall clock steps
//! (`system/host-wake.c`), which it does at a wake and at any other setting of the clock. A guest
//! told that it slept counts the step as time asleep, and one at its login window can be left
//! without it. Only a sleep moves `CLOCK_BOOTTIME` on against `CLOCK_MONOTONIC`, so the two are
//! told apart here.

/// The host's clocks at one moment, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Clocks {
    /// The time that counts no sleep.
    pub(crate) mono: i64,
    /// The wall clock, less `mono`: a step, or a sleep, changes it.
    pub(crate) wall: i64,
    /// The time slept since the host's start.
    pub(crate) slept: i64,
}

/// A change below this is the time between two reads of the clocks.
const LEAST_NS: i64 = 5_000_000;
/// How long after a step QEMU's second word of it can come: as the host's next second begins.
const SECOND_WORD_NS: i64 = 1_500_000_000;

/// The clocks as they were when last looked at.
#[derive(Debug)]
pub(crate) struct ClockSteps {
    last: Clocks,
    /// Up to when, by `mono`, a word of a wake is a step's.
    until: i64,
}

impl ClockSteps {
    /// From the clocks `now`.
    pub(crate) fn new(now: Clocks) -> ClockSteps {
        ClockSteps {
            last: now,
            until: i64::MIN,
        }
    }

    /// Whether what QEMU says at `now` is about a step of the wall clock alone. A sleep since the
    /// last look is a sleep, whatever else set the clock; a stop of the VM changes no clock.
    pub(crate) fn step(&mut self, now: Clocks) -> bool {
        let last = std::mem::replace(&mut self.last, now);
        if now.slept - last.slept > LEAST_NS {
            self.until = i64::MIN;
        } else if (now.wall - last.wall).abs() > LEAST_NS {
            self.until = now.mono + SECOND_WORD_NS;
            log::info!(
                "the host's clock was set by {} ms: not a wake from sleep, so the guest isn't told of one",
                (now.wall - last.wall) / 1_000_000
            );
        }
        now.mono < self.until
    }
}

/// The host's clocks now, read close together; elsewhere than on Linux, whose word of a wake is
/// the system's own, always the same ones, which show no step.
#[cfg(target_os = "linux")]
pub(crate) fn clocks() -> Clocks {
    let read = |id| {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a valid out-pointer; the clocks exist on every Linux this runs on.
        unsafe { libc::clock_gettime(id, &raw mut t) };
        t.tv_sec * 1_000_000_000 + t.tv_nsec
    };
    let look = || {
        let mono = read(libc::CLOCK_MONOTONIC);
        let (wall, boot) = (read(libc::CLOCK_REALTIME), read(libc::CLOCK_BOOTTIME));
        let took = read(libc::CLOCK_MONOTONIC) - mono;
        let clocks = Clocks {
            mono,
            wall: wall - mono,
            slept: boot - mono,
        };
        (took, clocks)
    };
    // Of a few looks the one least held up between its first clock and its last.
    let mut best = look();
    for _ in 0..7 {
        let next = look();
        if next.0 < best.0 {
            best = next;
        }
    }
    best.1
}

/// The host's clocks now, read close together; elsewhere than on Linux, whose word of a wake is
/// the system's own, always the same ones, which show no step.
#[cfg(not(target_os = "linux"))]
pub(crate) fn clocks() -> Clocks {
    Clocks {
        mono: 0,
        wall: 0,
        slept: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn at(mono: i64, wall: i64, slept: i64) -> Clocks {
        Clocks { mono, wall, slept }
    }

    /// A step, back or forward, is one at both of QEMU's words of it, and no longer.
    #[test]
    fn a_set_clock_is_no_wake() {
        for by in [-3600 * S, S / 10, 40 * S] {
            let mut steps = ClockSteps::new(at(0, 100 * S, 0));
            assert!(steps.step(at(20 * S, 100 * S + by, 0)));
            assert!(steps.step(at(21 * S, 100 * S + by, 0)));
            assert!(!steps.step(at(30 * S, 100 * S + by, 0)));
        }
    }

    /// A sleep, a clock set as the host woke from one, and a stop of the VM are told.
    #[test]
    fn a_sleep_and_a_stop_are_told() {
        let mut steps = ClockSteps::new(at(0, 100 * S, 0));
        assert!(!steps.step(at(5 * S, 100 * S, 0)));
        assert!(!steps.step(at(20 * S, 700 * S, 600 * S)));
        assert!(!steps.step(at(21 * S, 700 * S, 600 * S)));
        assert!(!steps.step(at(30 * S, 703 * S + 1, 602 * S)));
        assert!(steps.step(at(40 * S, 710 * S, 602 * S)));
        assert!(!steps.step(at(40 * S + 1, 720 * S, 612 * S)));
    }

    /// The host's own clocks, left alone, show neither.
    #[test]
    fn the_hosts_clocks_show_no_step() {
        let mut steps = ClockSteps::new(clocks());
        for _ in 0..100 {
            assert!(!steps.step(clocks()));
        }
    }
}
