//! The guest's cursor pushed onto another display by its own mouse (added in this fork).
//!
//! An arm64 guest tells nobody where its displays lie in its desktop. Its kext guesses, and where
//! the guess is wrong the cursor stays behind: on 27.3.1 with display 1 the main one, a crossing
//! aimed at four points, and none of them was on display 0. A mouse needs no place: moved far
//! enough towards the side the display is on, the cursor goes over the edge between the two, as it
//! does on a Mac. So the device moves the guest's relative pointing device each way in turn until
//! the cursor shows on the display, and keeps the way for the next time. The host's tablet then
//! puts the cursor at its pixel there.

use crate::wire::RGFX_DISPLAYS_MAX;

const DISPLAYS: usize = RGFX_DISPLAYS_MAX as usize;

/// How many reports of the mouse one push is: many small ones, as one long move is held at the
/// edge where it ends past the display beside it.
pub(super) const REPORTS: usize = 16;
/// The least one report moves, in counts.
const LEAST: u32 = 24;
/// How long a push waits for the guest to show where it brought the cursor, in nanoseconds: an
/// emulated guest shows a move 18 to 153 ms after it.
const WAIT_NS: u64 = 120_000_000;
/// The most pushes one way: macOS's own acceleration says how far one goes.
const MOST: u32 = 4;
/// How near its display's edge the cursor is at it, in pixels.
const AT_EDGE: i64 = 4;

/// The side of its display the cursor leaves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Right,
    Left,
    Down,
    Up,
}

impl Way {
    fn back(self) -> Way {
        match self {
            Way::Right => Way::Left,
            Way::Left => Way::Right,
            Way::Down => Way::Up,
            Way::Up => Way::Down,
        }
    }
}

/// Where the cursor is on its display, and the display's size, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct At {
    pub(super) place: (i32, i32),
    pub(super) size: (u32, u32),
}

impl At {
    /// How far the cursor is from the edge it leaves by.
    fn to_edge(self, way: Way) -> i64 {
        let (x, y) = (i64::from(self.place.0), i64::from(self.place.1));
        let (width, height) = (i64::from(self.size.0), i64::from(self.size.1));
        match way {
            Way::Right => width - 1 - x,
            Way::Left => x,
            Way::Down => height - 1 - y,
            Way::Up => y,
        }
        .max(0)
    }

    /// One report of a push that way: together they go a third further than the edge.
    fn report(self, way: Way) -> (i32, i32) {
        let by = u32::try_from(self.to_edge(way) / 12)
            .unwrap_or(0)
            .max(LEAST);
        let by = i32::try_from(by).unwrap_or(i32::MAX);
        match way {
            Way::Right => (by, 0),
            Way::Left => (-by, 0),
            Way::Down => (0, by),
            Way::Up => (0, -by),
        }
    }
}

/// A crossing under way.
#[derive(Clone, Copy, Debug)]
struct Push {
    /// The displays the cursor goes to and comes from.
    over: u32,
    from: u32,
    way: Way,
    /// The ways not tried yet, the next one last.
    left: [Option<Way>; 3],
    /// When the last push went, how many went this way, and whether it began at the edge.
    at: u64,
    pushes: u32,
    from_edge: bool,
}

/// What a look at a crossing comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// None goes on, or it waits for the guest.
    Wait,
    /// [`REPORTS`] reports of this motion go to the guest's mouse.
    Push(i32, i32),
    /// No way led there.
    Missed,
}

/// The crossing under way, and the way from each display to each other that led there last.
#[derive(Clone, Debug, Default)]
pub(super) struct Pushes {
    push: Option<Push>,
    ways: [[Option<Way>; DISPLAYS]; DISPLAYS],
}

impl Pushes {
    /// Whether a crossing goes on.
    pub(super) fn active(&self) -> bool {
        self.push.is_some()
    }

    /// Ends the crossing, wherever the cursor is.
    pub(super) fn end(&mut self) {
        self.push = None;
    }

    /// Begins a crossing onto display `over` from `from`, where the cursor is `at`: each report of
    /// its first push.
    pub(super) fn begin(&mut self, over: u32, from: u32, at: At, now: u64) -> (i32, i32) {
        let known = (self.ways.get(from as usize))
            .and_then(|ways| ways.get(over as usize).copied())
            .flatten();
        // macOS places new displays side by side in their order.
        let first = known.unwrap_or(if over > from { Way::Right } else { Way::Left });
        let mut left = [None; 3];
        let others = [Way::Up, Way::Down, Way::Left, Way::Right];
        let others = (others.into_iter()).filter(|way| ![first, first.back()].contains(way));
        for (slot, way) in left.iter_mut().zip(others.chain([first.back()])) {
            *slot = Some(way);
        }
        self.push = Some(Push {
            over,
            from,
            way: first,
            left,
            at: now,
            pushes: 1,
            from_edge: at.to_edge(first) <= AT_EDGE,
        });
        at.report(first)
    }

    /// Looks at `now` whether the crossing pushes on, the cursor being `at` on the display it
    /// comes from.
    pub(super) fn look(&mut self, at: At, now: u64) -> Look {
        let Some(push) = &mut self.push else {
            return Look::Wait;
        };
        if now.saturating_sub(push.at) < WAIT_NS {
            return Look::Wait;
        }
        // Held at the edge by a push that began there, the cursor has no display beside it there.
        if push.from_edge || push.pushes >= MOST {
            let Some(next) = push.left.iter_mut().rev().find_map(Option::take) else {
                self.push = None;
                return Look::Missed;
            };
            push.way = next;
            push.pushes = 0;
        }
        push.pushes += 1;
        push.at = now;
        push.from_edge = at.to_edge(push.way) <= AT_EDGE;
        let (dx, dy) = at.report(push.way);
        Look::Push(dx, dy)
    }

    /// The cursor shows on `display`: where the crossing led there, it is over, and its way kept.
    pub(super) fn shown_on(&mut self, display: u32) {
        let Some(push) = self.push.filter(|push| push.over == display) else {
            return;
        };
        self.push = None;
        let (over, from) = (push.over as usize, push.from as usize);
        if over < DISPLAYS && from < DISPLAYS {
            self.ways[from][over] = Some(push.way);
            self.ways[over][from] = Some(push.way.back());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS's cursor on displays placed anywhere, its mouse `gain` times as fast as the reports.
    struct Desk {
        rects: Vec<(i32, i32, i32, i32)>,
        cursor: (i32, i32),
        gain: f64,
    }

    impl Desk {
        fn on(&self, (x, y): (i32, i32)) -> Option<usize> {
            (self.rects.iter()).position(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
        }

        /// A report: a point past every display is held on the display the cursor was on.
        fn report(&mut self, (dx, dy): (i32, i32)) {
            let by = |d: i32| (f64::from(d) * self.gain) as i32;
            let to = (self.cursor.0 + by(dx), self.cursor.1 + by(dy));
            self.cursor = if self.on(to).is_some() {
                to
            } else {
                let r = self.rects[self.on(self.cursor).unwrap()];
                (
                    to.0.clamp(r.0, r.0 + r.2 - 1),
                    to.1.clamp(r.1, r.1 + r.3 - 1),
                )
            };
        }

        fn at(&self, display: usize) -> At {
            let r = self.rects[display];
            At {
                place: (self.cursor.0 - r.0, self.cursor.1 - r.1),
                size: (r.2 as u32, r.3 as u32),
            }
        }

        /// How long a crossing takes, in waits of the guest; `None` where it misses.
        fn cross(&mut self, pushes: &mut Pushes, over: usize) -> Option<u32> {
            let from = self.on(self.cursor).unwrap();
            let mut now = 1;
            let mut report = pushes.begin(over as u32, from as u32, self.at(from), now);
            for waits in 0.. {
                (0..REPORTS).for_each(|_| self.report(report));
                let on = self.on(self.cursor).unwrap();
                pushes.shown_on(on as u32);
                if on == over {
                    assert!(!pushes.active());
                    return Some(waits);
                }
                assert_eq!(pushes.look(self.at(from), now), Look::Wait);
                now += WAIT_NS;
                match pushes.look(self.at(from), now) {
                    Look::Push(dx, dy) => report = (dx, dy),
                    Look::Missed => return None,
                    Look::Wait => panic!("waited long enough"),
                }
            }
            None
        }
    }

    /// Wherever the other display lies, whichever of the two is the main one, however fast the
    /// mouse, the cursor gets there and back, and the next time without a second push.
    #[test]
    fn the_cursor_crosses_in_every_arrangement() {
        const W: i32 = 1920;
        const H: i32 = 1080;
        let main = (0, 0, W, H);
        for other in [(W, 0), (-W, 0), (0, H), (0, -H), (W, 300), (-W, -300)] {
            let other = (other.0, other.1, W, H);
            for rects in [vec![main, other], vec![other, main]] {
                for gain in [0.5, 1.0, 3.0, 8.0] {
                    for spot in [(960, 540), (0, 540), (1919, 540), (700, 400)] {
                        let r = rects[0];
                        let mut desk = Desk {
                            cursor: (r.0 + spot.0, r.1 + spot.1),
                            rects: rects.clone(),
                            gain,
                        };
                        let mut pushes = Pushes::default();
                        let case = format!("{rects:?} at {gain} from {spot:?}");
                        assert!(desk.cross(&mut pushes, 1).is_some(), "{case}");
                        assert!(desk.cross(&mut pushes, 0).is_some(), "{case}, back");
                        // From where the tablet puts it, the way known.
                        desk.cursor = (r.0 + 960, r.1 + 540);
                        let waits = desk.cross(&mut pushes, 1);
                        assert!(waits.is_some_and(|n| n <= 3), "{case}, again: {waits:?}");
                    }
                }
            }
        }
    }

    /// A display that no edge leads to is given up, each way tried.
    #[test]
    fn a_display_out_of_reach_is_missed() {
        let mut desk = Desk {
            rects: vec![(0, 0, 1920, 1080), (9000, 9000, 1920, 1080)],
            cursor: (960, 540),
            gain: 1.0,
        };
        let mut pushes = Pushes::default();
        assert_eq!(desk.cross(&mut pushes, 1), None);
        assert!(!pushes.active());
    }
}
