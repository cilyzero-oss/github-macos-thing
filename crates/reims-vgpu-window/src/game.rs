//! A pointer for games: what a window decides of the host's pointer while the guest hides its
//! cursor, with no OS in it (the SDL window's input, `native/sdl_thread/input.rs`, drives it on
//! Linux and Windows, and the macOS window's input on macOS).
//!
//! The guest's pointer is the host's absolute one (QEMU's USB tablet), sent over the image alone.
//! A game that hides the cursor and turns its camera by the mouse's motion (a disassociated
//! cursor's deltas, GCMouse) then gets no motion past the image's edge: the tablet stays where it
//! is. Where the guest has its own mouse ([`PointerMotion`], the reims-graphics device's
//! `POINTER_MOTION`), the window, while it has the keyboard and the pointer is over the image,
//! once the guest has hidden its cursor on every display and kept it hidden for [`SETTLE_NS`] past
//! the hide's first move, which the tablet takes ([`Game::begin`]), holds the host's pointer still
//! where it is ([`Hold::Raw`]: the OS's pointer lock, which hides it and reports its moves as the
//! device's own counts) and hands each move to the guest's mouse ([`Game::moved`]), which the
//! guest accelerates once, as its own settings say: the camera turns as far as the mouse moves.
//! The hide is the one sign the window has: nothing the guest's kernel shows tells a game's lock
//! from any other hide (measured on an x86-64 26.7.2 guest, potluck job 85480: `ioreg -l`
//! and `hidutil list` stayed as they were, beyond the probing program's own user clients, while it
//! disassociated the cursor, hid it, took GCMouse, hid it until the mouse moved, or did each with
//! the cursor shown). A cursor hidden until the mouse moves, as macOS hides it while text is
//! typed, shows at that first move, so the pointer stays the window's and no move of it is lost.
//! A guest that stands still at that move, as one under emulation or on a loaded host does, shows
//! the cursor only once it goes on, so the settle is time the guest answered in
//! ([`PointerMotion::settle`]). A guest that answers all the while may still take longer than that
//! over typing's hide: an emulated arm64 one showed the cursor up to 646 ms into the move
//! ([`TYPED_SETTLE_NS`]). The window knows the keys, so a hide that began as the person typed
//! ([`Game::typed`]) settles for longer, and in time the pointer moved alone. macOS also hides the
//! cursor, and draws a large one into the picture, where the person shakes the pointer to find it.
//! The window looks for the shake itself ([`crate::shake`]): a hide that began in one settles only
//! once it is over, and then as one typing began. A guest that takes nothing for [`UNANSWERED_NS`]
//! while the pointer drives its mouse has the pointer let go ([`Game::moved`]): its picture stands, and the pointer
//! is the person's to do something else with. The rest of that hide is the tablet's, as after the
//! release chord: a hide typing began ends as the guest goes on.
//! Once the guest shows its cursor again ([`Game::shown`]), the pointer is the window's again, the
//! host's pointer let go over the guest's cursor where it shows on the window's display, else
//! where it was held; the release chord, the keyboard lost and the window's end let it go where it
//! was held ([`Game::end`]). The release chord (Ctrl+Alt+Super, Ctrl+Alt+Win, or ⌃⌥⌘ on macOS,
//! where it ends the lock alone: `crate::grab`) also leaves the rest of that hide to the tablet,
//! until the guest shows its cursor or, on Linux and Windows in this fork, the person comes back to
//! the window from another ([`Game::returned`]; [`Game::released`]): the
//! way out of a hide that is not a game's, such as the one macOS keeps while the guest's screen is
//! recorded or shared. The keyboard lost does not, so a player who switches away from a game and
//! clicks back gets the guest's mouse again. On the desktop, where the guest shows its cursor, the
//! pointer stays the absolute one, exact.
//!
//! Two more ways in are this fork's. A press of the right button goes to the guest's own mouse, and
//! as the pointer moves with it held, it drives that mouse at once: a game that turns its camera so
//! may take the cursor off the mouse and leave it in sight, which nothing tells the window, and
//! which only a mouse's motion shows, as the tablet moves the cursor all the same. Where the guest's
//! cursor goes along, the pointer is the window's again ([`Game::begin_probe`]). So do the moves after
//! a tap of Shift, and in a game after Escape and the wheel ([`Game::expects`]). And the person may
//! lock the pointer by hand, whatever the guest's cursor does ([`Game::by_hand`]).
//!
//! A button goes up by the route it went down by: one pressed while the guest's mouse is driven
//! goes down and up through it, one pressed before through the tablet, whenever each comes up
//! ([`Game::release`]), so a button held across either switch is never left down. The wheel's
//! notches go to the guest's mouse while it is driven ([`Game::wheel`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reims_vgpu_vulkan::answer::{Counter, Most};
use reims_vgpu_vulkan::core::platform::os::{Clock as _, MonoTime};
use reims_vgpu_vulkan::counted_warn;
use reims_vgpu_vulkan::os::OsClock;

use crate::beyond::Hold;
use crate::config::PointerMotion;
use crate::shake::Shake;

/// How long the guest's cursor stays hidden on every display it sees, past the hide's first move
/// over the image, which the tablet takes, before the host's pointer drives the guest's mouse
/// ([`Game::begin`]). A hide that outlives a move is a game's: macOS hides the cursor while text
/// is typed until the mouse moves and shows it at the move, about 1 ms after the move that
/// reached the guest (lane ptrswitch, potluck job 75911, an x86-64 26.7.2 guest on an RX
/// 7900 XTX), where a game keeps it hidden. A count from the hide alone takes the first move
/// after typing for a game's: that move is lost to the tablet, and the next goes to the guest's
/// mouse. The settle is past a hide and a show in a row too: WindowServer hides and shows the
/// cursor a dozen times as it starts (lane gamemouse, potluck job 35167), and the cursor
/// going from one display to the next is hidden on the one before it shows on the other.
pub const SETTLE_NS: u64 = 50_000_000;

/// [`SETTLE_NS`] of a hide that began as the person typed ([`Game::typed`]) or shook the pointer
/// ([`Game::swept`]), in which the pointer also has to have moved for as long, in one that a shake
/// began since the shake: longer than the slowest show measured, 646 ms after the
/// first move. That was on an emulated arm64 macOS 27.3 guest, its CPUs running all the while, with
/// the mouse moved slowly, one pixel each 8 ms, with a first step of 60 pixels or without: 79 to
/// 646 ms, over 627 in the median, in 20 tries. Moved in a quick circle at 1,000 reports a second,
/// the guest showed the cursor after 176 ms in the median and 199 at most where nothing locked the
/// pointer. An x86-64 one shows it after about 1 ms ([`SETTLE_NS`]). A lock not meant costs a
/// person the mouse, where a late one costs a game a second of motion, once a hide, and only where
/// a key that types hid the cursor; Escape, which leaves many a game's menu, is none. A nudge and
/// a rest settle nothing, as time the pointer rests does not count ([`MOVE_COUNTS_NS`]).
pub const TYPED_SETTLE_NS: u64 = 1_000_000_000;

/// How long after a key a hide of the cursor is still taken for typing's, and after a shake for the
/// shake's: macOS hides it as the text changes or the pointer turns, which an emulated or loaded
/// guest does late.
const LATE_HIDES_NS: u64 = 2_000_000_000;

/// How soon after a game's lock ended, as the guest showed its cursor, a hide is the game's again
/// whatever keys are held (changed in this fork): a game that shows its cursor for a moment
/// (0.1 to 0.2 s in one player's log) is played with keys that type held down, and waiting
/// [`TYPED_SETTLE_NS`] for it leaves the player a second without its mouse. Short, so that typing
/// in the game's chat, which hides the cursor too, still settles as typing.
const BACK_IN_GAME_NS: u64 = 500_000_000;

/// How far the pointer goes with the right button held, in the window's points, before it drives the
/// guest's mouse ([`Game::begin_probe`], added in this fork): a click stays one.
const PROBE_FROM: f64 = 3.0;

/// How long after a tap of Shift, or another sign of a game's lock ([`Game::expects`]), the pointer's
/// next moves may drive the guest's mouse for it.
const EXPECTED_NS: u64 = 2_000_000_000;

/// How long of moves the guest's cursor is held in place under its mouse before a game is known to be
/// played ([`Game::playing`]).
const PLAYS_NS: u64 = 500_000_000;

/// How long a game is known to be played after its cursor was last held in place.
const PLAYED_NS: u64 = 600_000_000_000;

/// How far a cursor goes that stays where it is, in the window's points: a pixel's rounding.
const STILL_WITHIN: f64 = 2.0;

/// How long the guest's cursor goes along with its mouse before it is taken for the desktop's: a
/// game takes it off the mouse a frame or a few after the press.
const GOES_ALONG_NS: u64 = 300_000_000;

/// How long of moves a cursor stays where it is before it is held there: past the time between two
/// reports of a slow guest.
const STAYS_NS: u64 = 120_000_000;

/// How far from the pointer the guest's cursor is behind it, for the log ([`Watch`]).
const BEHIND: f64 = 24.0;

/// The most of the time between two moves that counts as time the pointer moved: a mouse reports
/// each 8 ms or less while it moves, and a window hears of it once a frame at the least.
const MOVE_COUNTS_NS: u64 = 50_000_000;

/// How long the guest takes nothing while the pointer drives its mouse before the pointer is let
/// go ([`Game::moved`]): 5 s, as long as a desktop waits before it calls a program not responding.
/// A game that hitches for a second, or a few, keeps the pointer: letting go in a hitch puts the
/// player's next click outside the game. What a guest takes is its kernel's to take, at an
/// interrupt, so a game that compiles or loads for longer answers all the while; a guest that has
/// taken nothing for 5 s stands still whole, and holds a pointer the person sees nothing of.
pub const UNANSWERED_NS: u64 = 5_000_000_000;

/// How many times the pointer began to drive a guest's mouse.
static LOCKS: Counter = Counter::new("pointer-locks");

/// The longest it drove one without a break, in nanoseconds.
static LONGEST_LOCK: Most = Most::new("pointer-lock-max-ns");

/// How many times it was let go of a guest that took nothing for [`UNANSWERED_NS`].
const UNANSWERED_CODE: &str = "pointer-lock-unanswered";

/// The first locks of a process, each logged as it begins and ends; the later ones are counted
/// alone, as a game may show and hide its cursor all the time.
const LOCKS_LOGGED: u64 = 200;

/// The locks of the process so far, for [`LOCKS_LOGGED`].
static LOCKS_BEGUN: AtomicU64 = AtomicU64::new(0);

/// The host's pointer held while it drives the guest's mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lock {
    /// Where it was held as it began, in the window's points.
    at: (f64, f64),
    /// When.
    began: MonoTime,
    /// Whether its beginning was logged, and its end is to be ([`LOCKS_LOGGED`]).
    logged: bool,
}

impl Lock {
    /// Begins at `at`, the guest's cursor `how` (hidden, or held still) for `ns` nanoseconds.
    fn begin(at: (f64, f64), how: &str, ns: u64) -> Lock {
        LOCKS.count();
        let nth = LOCKS_BEGUN.fetch_add(1, Ordering::Relaxed);
        let logged = nth < LOCKS_LOGGED;
        if logged {
            log::info!(
                "the pointer drives the guest's mouse, its cursor {how} for {:.0} ms{}",
                ns as f64 / 1e6,
                if nth + 1 == LOCKS_LOGGED {
                    " (the last time logged; the later ones are counted: pointer-locks)"
                } else {
                    ""
                }
            );
        }
        Lock {
            at,
            began: OsClock::new().now_mono(),
            logged,
        }
    }

    /// Ends, for `why`: where the pointer was held.
    fn end(self, why: &str) -> (f64, f64) {
        let took = (OsClock::new().now_mono()).saturating_duration_since(self.began);
        LONGEST_LOCK.told(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX));
        if self.logged {
            log::info!(
                "the pointer let go of the guest's mouse after {:.1} s: {why}",
                took.as_secs_f64()
            );
        }
        self.at
    }
}

/// A stretch of what has macOS hide the cursor by itself: the keys of typing, no two of them
/// further apart than [`LATE_HIDES_NS`], or a shake of the pointer ([`Shake`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stretch {
    /// When it began: the first key, or the turn that made the shake one.
    first: MonoTime,
    /// When the last key or turn was.
    last: MonoTime,
}

impl Stretch {
    /// One that begins at `now`.
    pub(crate) fn new(now: MonoTime) -> Stretch {
        Stretch {
            first: now,
            last: now,
        }
    }

    /// Another key or turn of it, at `now`.
    pub(crate) fn goes_on(&mut self, now: MonoTime) {
        self.last = now;
    }

    /// Whether a hide that has lasted `hidden` nanoseconds at `now` began in it, or within
    /// [`LATE_HIDES_NS`] after it.
    pub(crate) fn hid(&self, hidden: u64, now: MonoTime) -> bool {
        let hidden = Duration::from_nanos(hidden);
        hidden <= now.saturating_duration_since(self.first)
            && now.saturating_duration_since(self.last)
                <= hidden.saturating_add(Duration::from_nanos(LATE_HIDES_NS))
    }
}

/// A hide of the guest's cursor from its first move over the image on ([`Game::begin`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moves {
    /// How long the guest had hidden its cursor at the first move, which the tablet took.
    first: u64,
    /// How long it had at the last.
    last: u64,
    /// How long the pointer has moved since the first, in nanoseconds.
    moved: u64,
    /// Whether the hide began as the person typed or shook the pointer, so may be macOS's own.
    own: bool,
}

impl Moves {
    /// The first move of a hide, `hidden` nanoseconds into it.
    fn first(hidden: u64, own: bool) -> Moves {
        Moves {
            first: hidden,
            last: hidden,
            moved: 0,
            own,
        }
    }

    /// How long the hide settles.
    fn settle(&self) -> u64 {
        if self.own { TYPED_SETTLE_NS } else { SETTLE_NS }
    }

    /// Another move, `hidden` nanoseconds into the hide: whether it has gone on for the settle.
    fn go_on(&mut self, hidden: u64) -> bool {
        let since = hidden.saturating_sub(self.last).min(MOVE_COUNTS_NS);
        (self.last, self.moved) = (hidden, self.moved.saturating_add(since));
        let passed = if self.own {
            self.moved
        } else {
            hidden.saturating_sub(self.first)
        };
        passed >= self.settle()
    }
}

/// The distance between two of the window's points.
fn apart(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// What the guest's cursor did under a stretch of the pointer's moves that locked nothing, for the
/// log ([`Game::watch`], added in this fork): distances alone, in the window's points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Watch {
    /// When the stretch began, and whether a button was held in it.
    began: MonoTime,
    pressed: bool,
    /// The pointer and the cursor at the first move.
    first: ((f64, f64), Option<(f64, f64)>),
    /// The moves, those that found the cursor hidden, those that found it far from the pointer,
    /// and those that found it where it was first.
    moves: u32,
    hidden: u32,
    behind: u32,
    still: u32,
    /// The furthest the pointer and the cursor went from their first places.
    pointer: f64,
    cursor: f64,
}

impl Watch {
    /// How long a stretch is at most, in nanoseconds.
    const LASTS_NS: u64 = 2_000_000_000;

    /// The line of the stretch, where it is one to tell: the pointer went somewhere, and a button
    /// was held, or the cursor was hidden or far from the pointer half of the time.
    fn line(&self, now: MonoTime) -> Option<String> {
        let odd = 2 * (self.hidden + self.behind) >= self.moves;
        (self.pointer >= BEHIND && (self.pressed || odd)).then(|| {
            format!(
                "no lock in {:.0} ms of moves, {}: the pointer went {:.0} points, the guest's cursor \
                 {:.0}; of {} moves it was hidden at {}, far from the pointer at {}, where it began \
                 at {}",
                (now.saturating_duration_since(self.began)).as_secs_f64() * 1e3,
                if self.pressed { "a button held" } else { "no button held" },
                self.pointer,
                self.cursor,
                self.moves,
                self.hidden,
                self.behind,
                self.still,
            )
        })
    }
}

/// The lines of [`Watch`] a process logs at most.
const WATCHED_LOGGED: u64 = 300;

/// The lines of [`Watch`] logged so far.
static WATCHED: AtomicU64 = AtomicU64::new(0);

/// What has the pointer's next moves drive the guest's mouse, to see whether the guest's cursor goes
/// along ([`Game::begin_probe`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Armed {
    /// Where the pointer was, in the window's points.
    from: (f64, f64),
    /// When.
    at: MonoTime,
    /// Whether the right button does, which is held through the guest's mouse, and not a key or the
    /// wheel ([`Game::expects`]).
    button: bool,
}

/// The guest's cursor in sight while the pointer drives the guest's mouse ([`Game::begin_probe`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Probe {
    /// Whether the lock ends as the right button comes up, whose press began it.
    button: bool,
    /// Where the cursor was last, in the window's points, `None` before it was seen.
    at: Option<(f64, f64)>,
    /// Since when it goes along, while it does.
    along: Option<MonoTime>,
    /// How long of moves it has stayed where it is, in nanoseconds, up to `last`.
    stayed: u64,
    last: MonoTime,
}

impl Probe {
    /// Whether the cursor, at `cursor` at `now`, may still be held in place.
    fn holds(&mut self, cursor: Option<(f64, f64)>, now: MonoTime) -> bool {
        let Some(cursor) = cursor else {
            return false;
        };
        let since = now.saturating_duration_since(self.last).as_nanos();
        let since = u64::try_from(since).unwrap_or(u64::MAX).min(MOVE_COUNTS_NS);
        self.last = now;
        let at = *self.at.get_or_insert(cursor);
        if apart(cursor, at) > STILL_WITHIN {
            self.at = Some(cursor);
            self.stayed = 0;
            self.along.get_or_insert(now);
        } else {
            self.stayed = self.stayed.saturating_add(since);
            if self.stayed >= STAYS_NS {
                self.along = None;
            }
        }
        self.along.is_none_or(|along| {
            now.saturating_duration_since(along) < Duration::from_nanos(GOES_ALONG_NS)
        })
    }
}

/// The host's pointer driving the guest's mouse, or not (the module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Game {
    /// The host's pointer held, while it drives the guest's mouse.
    held: Option<Lock>,
    /// The `BUTTON_*` buttons that went down through the guest's mouse and have not come up.
    buttons: u32,
    /// The motion's parts below a count, not sent yet.
    rest: (f64, f64),
    /// The OS refused to lock the host's pointer: no new start until [`Self::end`].
    refused: bool,
    /// The hide's moves over the image ([`Self::begin`]): `None` while the guest shows its cursor,
    /// before the first, and while the pointer drives the guest's mouse.
    moves: Option<Moves>,
    /// The person's last stretch of typing ([`Self::typed`]).
    typing: Option<Stretch>,
    /// The pointer's turns, and the person's last shake of it ([`Self::swept`]).
    shake: Shake,
    /// How long the guest had hidden its cursor when the person pressed the release chord while
    /// the pointer drove the guest's mouse ([`Self::released`]), or when the guest had taken
    /// nothing for [`UNANSWERED_NS`] of it ([`Self::moved`]): the rest of that hide is the
    /// tablet's. `None` once the guest shows its cursor, or its hide reads shorter than it did then
    /// (a later hide). [`Self::end`] leaves it: every show and hide of the guest's reaches [`Self::shown`] (the
    /// window asks at each), so it never outlives its hide.
    released_hide: Option<u64>,
    /// When the guest last showed its cursor while the pointer drove its mouse
    /// ([`BACK_IN_GAME_NS`]).
    shown_at: Option<MonoTime>,
    /// What has the next moves drive the guest's mouse, until they do ([`Self::begin_probe`]).
    armed: Option<Armed>,
    /// Shift is down and no key that types nor button went down since.
    tapping: bool,
    /// When a game last held the guest's cursor in place under its mouse ([`PLAYS_NS`]).
    played: Option<MonoTime>,
    /// The cursor in sight, while the pointer drives the guest's mouse for that.
    probe: Option<Probe>,
    /// The person locked the pointer ([`Self::by_hand`]).
    by_hand: bool,
    /// Since when the person holds a button the tablet has, while they do ([`Self::pressed`]).
    pressed: Option<MonoTime>,
    /// The stretch of moves under way that has locked nothing ([`Self::watch`]).
    watch: Option<Watch>,
}

impl Game {
    /// Not driving the guest's mouse.
    pub fn new() -> Game {
        Game::default()
    }

    /// Whether the host's pointer drives the guest's mouse: the window reports its moves as
    /// motion alone ([`Self::moved`]).
    pub fn is_on(&self) -> bool {
        self.held.is_some()
    }

    /// The buttons held through the guest's mouse.
    pub fn buttons(&self) -> u32 {
        self.buttons
    }

    /// The person pressed a key that types ([`crate::keys::types`]), neither Command nor Control
    /// held, at `now`: a hide of the guest's cursor that begins from here to
    /// [`LATE_HIDES_NS`] after may be typing's.
    pub fn typed(&mut self, now: MonoTime) {
        let late = Duration::from_nanos(LATE_HIDES_NS);
        match &mut self.typing {
            Some(typing) if now.saturating_duration_since(typing.last) <= late => {
                typing.goes_on(now);
            }
            typing => *typing = Some(Stretch::new(now)),
        }
    }

    /// The person holds a button down through the tablet since `since`, or none: a hide that
    /// begins while they do is a game's that turns its camera so, whatever they typed before it
    /// (added in this fork). A game is played with keys that type held down.
    pub(crate) fn pressed(&mut self, since: Option<MonoTime>) {
        self.pressed = since;
    }

    /// The host's pointer moved to `point`, in the window's points, at `now`, the tablet's to take
    /// or not: a hide of the guest's cursor that begins as the person shakes it may be macOS's,
    /// which draws a large one for them to find.
    pub fn swept(&mut self, point: (f64, f64), now: MonoTime) {
        self.shake.moved(point, now);
    }

    /// Whether the host's pointer at `point`, in the window's points, begins to drive the
    /// guest's mouse `motion`, where the window has the keyboard and the pointer is over the image
    /// (the caller's to check): the guest has hidden its cursor on every display and kept it
    /// hidden for [`SETTLE_NS`] past the hide's first move, in which it answered for as long
    /// ([`PointerMotion::settled`]), or for [`TYPED_SETTLE_NS`] of moving where the hide began as
    /// the person typed or, once that is over, shook the pointer; while the pointer drove the guest's mouse in this hide, the person did not
    /// press the release chord, nor did the guest stand still; and the OS did not refuse the lock
    /// since [`Self::end`] last ran. Where it does, the host's pointer is held there
    /// ([`Hold::Raw`]). Where it does not, the move is the window's, as while the guest shows its
    /// cursor: the hide's first move goes to the tablet, and a cursor hidden until the mouse
    /// moves shows at it.
    pub fn begin(&mut self, motion: &dyn PointerMotion, point: (f64, f64)) -> Option<Hold> {
        self.begin_at(motion, point, OsClock::new().now_mono())
    }

    /// [`Self::begin`], at `now`.
    pub(crate) fn begin_at(
        &mut self,
        motion: &dyn PointerMotion,
        point: (f64, f64),
        now: MonoTime,
    ) -> Option<Hold> {
        if self.held.is_some() || self.refused {
            return None;
        }
        let hidden = self.hidden_for(motion)?;
        if self.released_hide.is_some() {
            return None;
        }
        let shaken = self.shake.hid(hidden, now);
        if shaken && self.shake.is_on(now) {
            self.moves = None;
            return None;
        }
        let Some(moves) = &mut self.moves else {
            let back = self.shown_at.is_some_and(|shown| {
                now.saturating_duration_since(shown)
                    <= Duration::from_nanos(hidden.saturating_add(BACK_IN_GAME_NS))
            });
            let pressed = self.pressed.is_some_and(|since| {
                now.saturating_duration_since(since) >= Duration::from_nanos(hidden)
            });
            let expected = self.is_expected(now);
            let typed = !back
                && !pressed
                && !expected
                && self.typing.is_some_and(|typing| typing.hid(hidden, now));
            let moves = Moves::first(hidden, typed || shaken);
            motion.settle(moves.settle());
            self.moves = Some(moves);
            return None;
        };
        if !moves.go_on(hidden) || !motion.settled() {
            return None;
        }
        self.lock(point, "hidden", hidden);
        Some(Hold::Raw)
    }

    /// The right button went down at `point`, in the window's points, the tablet having the pointer:
    /// it goes down through the guest's mouse `motion`, so that the moves with it held are that
    /// mouse's too ([`Self::begin_probe`]; added in this fork). Whether it did: not where the guest
    /// takes no motion.
    pub(crate) fn arm(
        &mut self,
        motion: &dyn PointerMotion,
        bit: u32,
        point: (f64, f64),
        now: MonoTime,
    ) -> bool {
        if self.held.is_some() || self.refused || !motion.moved((0, 0), 0, self.buttons | bit) {
            return false;
        }
        self.buttons |= bit;
        self.armed = Some(Armed {
            from: point,
            at: now,
            button: true,
        });
        self.pressed = Some(now);
        self.tapping = false;
        true
    }

    /// Shift went down (`down`) or up with the pointer at `point` at `now`: a tap of it alone, with no
    /// key that types and no button in between, may switch a game's own lock on or off, as Roblox's
    /// Shift Lock does with the cursor in sight (added in this fork). While a game is known to be
    /// played, whatever else went down.
    pub(crate) fn shift(&mut self, down: bool, point: Option<(f64, f64)>, now: MonoTime) {
        if down {
            self.tapping = true;
        } else if std::mem::take(&mut self.tapping) || self.playing(now) {
            self.expects(point, now);
        }
    }

    /// A key that types or a button went down: a Shift held is no tap ([`Self::shift`]).
    pub(crate) fn no_tap(&mut self) {
        self.tapping = false;
    }

    /// Whether a game held the guest's cursor in place in the last [`PLAYED_NS`]: Escape, which
    /// leaves its menu, and the wheel, which goes into first person, may begin its lock too then.
    pub(crate) fn playing(&self, now: MonoTime) -> bool {
        self.played
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_nanos(PLAYED_NS))
    }

    /// The guest may have begun a lock at `now`, with the pointer at `point`: the next moves tell
    /// ([`Self::begin_probe`]), and a hide of the cursor they find is not typing's. A lock under way
    /// for the right button goes on past the button.
    pub(crate) fn expects(&mut self, point: Option<(f64, f64)>, now: MonoTime) {
        if let Some(probe) = &mut self.probe {
            probe.button = false;
            return;
        }
        if self.armed.is_some_and(|armed| armed.button) || self.held.is_some() {
            return;
        }
        self.armed = point.map(|from| Armed {
            from,
            at: now,
            button: false,
        });
        self.moves = None;
    }

    /// Whether a key or the wheel may have begun a game's lock a moment before `now`
    /// ([`Self::expects`]).
    fn is_expected(&self, now: MonoTime) -> bool {
        self.armed.is_some_and(|armed| {
            !armed.button
                && now.saturating_duration_since(armed.at) < Duration::from_nanos(EXPECTED_NS)
        })
    }

    /// Whether the host's pointer, moved to `point` with the right button held through the guest's
    /// mouse, or a moment after a sign of a game's lock ([`Self::expects`]), begins to drive that
    /// mouse, once for each (added in this fork). A game that took the
    /// cursor off the mouse keeps it in place then, and turns its camera; the desktop's goes along,
    /// and the pointer is the window's again, over it ([`Self::shown`]).
    pub(crate) fn begin_probe(
        &mut self,
        motion: &dyn PointerMotion,
        point: (f64, f64),
        now: MonoTime,
    ) -> Option<Hold> {
        let armed = self.armed?;
        if !armed.button && !self.is_expected(now) {
            self.armed = None;
            return None;
        }
        if self.held.is_some() || self.refused || apart(point, armed.from) < PROBE_FROM {
            return None;
        }
        if motion.hidden_for().is_some() {
            return None;
        }
        self.armed = None;
        let how = if armed.button {
            "in sight, the right button held"
        } else {
            "in sight, after a key or the wheel"
        };
        self.lock(point, how, 0);
        self.probe = Some(Probe {
            button: armed.button,
            at: None,
            along: None,
            stayed: 0,
            last: now,
        });
        Some(Hold::Raw)
    }

    /// The person locks the pointer at `point`, or lets it go again (added in this fork): it drives
    /// the guest's mouse whatever the guest's cursor does, for a game nothing tells the window of,
    /// until they press the keys again, or the release chord, or the window loses the keyboard. A
    /// lock of a game's own becomes theirs.
    pub(crate) fn by_hand(
        &mut self,
        motion: &dyn PointerMotion,
        point: (f64, f64),
    ) -> Option<Hold> {
        if self.by_hand {
            let hold = self.end_for("the person let it go by hand");
            self.released_hide = motion.hidden_for();
            return hold;
        }
        self.by_hand = true;
        self.probe = None;
        if self.held.is_some() {
            return None;
        }
        self.lock(point, "as it is, by the person's hand", 0);
        Some(Hold::Raw)
    }

    /// The last button came up through the guest's mouse, its cursor at `cursor`: a lock that the
    /// right button began ends ([`Self::begin_probe`]), where the guest shows its cursor.
    pub(crate) fn let_up(&mut self, cursor: Option<(f64, f64)>) -> Option<Hold> {
        if self.buttons != 0 {
            return None;
        }
        if self.armed.is_some_and(|armed| armed.button) {
            self.armed = None;
        }
        self.pressed = None;
        self.probe.take_if(|probe| probe.button)?;
        let at = self.held.take()?.end("the right button came up");
        Some(Hold::Unlock(cursor.unwrap_or(at)))
    }

    /// The pointer drives the guest's mouse from `point` on, its cursor `how` for `ns` nanoseconds.
    fn lock(&mut self, point: (f64, f64), how: &str, ns: u64) {
        self.held = Some(Lock::begin(point, how, ns));
        self.rest = (0.0, 0.0);
        self.watch = None;
        self.moves = None;
        self.armed = None;
    }

    /// The pointer moved to `point` and locked nothing, the guest's cursor at `cursor`, `None`
    /// where it is hidden: a stretch of such moves is told in the log once it is over, so a game
    /// that should have had a lock says what its cursor did. The line of one that is over.
    pub(crate) fn watch(
        &mut self,
        point: (f64, f64),
        cursor: Option<(f64, f64)>,
        pressed: bool,
        now: MonoTime,
    ) -> Option<String> {
        let lasts = Duration::from_nanos(Watch::LASTS_NS);
        let over = self.watch.take_if(|watch| {
            watch.pressed != pressed || now.saturating_duration_since(watch.began) >= lasts
        });
        let line = over.and_then(|watch| watch.line(now));
        if let Some(line) = &line
            && WATCHED.fetch_add(1, Ordering::Relaxed) < WATCHED_LOGGED
        {
            log::info!("{line}");
        }
        let watch = self.watch.get_or_insert(Watch {
            began: now,
            pressed,
            first: (point, cursor),
            moves: 0,
            hidden: 0,
            behind: 0,
            still: 0,
            pointer: 0.0,
            cursor: 0.0,
        });
        watch.moves += 1;
        watch.pointer = watch.pointer.max(apart(point, watch.first.0));
        let Some(cursor) = cursor else {
            watch.hidden += 1;
            return line;
        };
        let went = apart(cursor, *watch.first.1.get_or_insert(cursor));
        watch.cursor = watch.cursor.max(went);
        watch.still += u32::from(went <= STILL_WITHIN);
        watch.behind += u32::from(apart(cursor, point) >= BEHIND);
        line
    }

    /// How long the guest has hidden its cursor on every display, `None` while it shows it on
    /// one. The hide's first move, and a hide the person pressed the release chord on, are forgotten where
    /// the guest shows its cursor, or where the hide reads shorter than it did then: a later hide,
    /// the cursor shown between.
    fn hidden_for(&mut self, motion: &dyn PointerMotion) -> Option<u64> {
        let hidden = motion.hidden_for();
        let over = |then: u64| hidden.is_none_or(|now| now < then);
        if self.moves.is_some_and(|moves| over(moves.first)) {
            self.moves = None;
        }
        if self.released_hide.is_some_and(over) {
            self.released_hide = None;
        }
        hidden
    }

    /// The host's pointer moved by `by`, its device's counts: the guest's mouse moves by the whole
    /// counts, the parts below a count kept for the next. Where the guest shows its cursor again,
    /// the pointer is the window's again ([`Self::shown`]), as it is, where it was held, where the
    /// guest has taken nothing for [`UNANSWERED_NS`] while there was motion to take. `None` while
    /// it drives the mouse, or did not.
    pub fn moved(
        &mut self,
        motion: &dyn PointerMotion,
        by: (f64, f64),
        cursor: Option<(f64, f64)>,
    ) -> Option<Hold> {
        self.held?;
        let whole = |rest: &mut f64, by: f64| -> i32 {
            let total = *rest + if by.is_finite() { by } else { 0.0 };
            let counts = total.trunc();
            *rest = total - counts;
            counts.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        };
        let counts = (whole(&mut self.rest.0, by.0), whole(&mut self.rest.1, by.1));
        if counts != (0, 0) {
            motion.moved(counts, 0, self.buttons);
        }
        if motion.unanswered_for() >= UNANSWERED_NS {
            counted_warn!(
                UNANSWERED_CODE,
                "the guest has taken nothing for {} s while the pointer drove its mouse: the \
                 pointer is let go",
                UNANSWERED_NS / 1_000_000_000
            );
            let held = self.held.take()?;
            self.released_hide = motion.hidden_for();
            self.probe = None;
            self.by_hand = false;
            return Some(Hold::Unlock(held.end("the guest stands still")));
        }
        self.shown(motion, cursor)
    }

    /// Whether the guest shows its cursor again: the pointer is then the window's again, the
    /// host's pointer let go at `cursor`, the window's point over the guest's cursor where it
    /// shows on the window's display, else where it was held. `None` while the guest hides it,
    /// or where the pointer did not drive the mouse. The window asks at each show and hide of
    /// the guest's, so a show forgets the hide's first move, and a later hide counts from its own.
    pub fn shown(
        &mut self,
        motion: &dyn PointerMotion,
        cursor: Option<(f64, f64)>,
    ) -> Option<Hold> {
        self.shown_by(motion, cursor, OsClock::new().now_mono())
    }

    /// [`Self::shown`], at `now`. A cursor in sight as the right button's lock began
    /// ([`Self::begin_probe`]) leaves the lock until it goes along with the mouse; where the guest
    /// hides it meanwhile, until the next show. The person's own lock ([`Self::by_hand`]) stays.
    fn shown_by(
        &mut self,
        motion: &dyn PointerMotion,
        cursor: Option<(f64, f64)>,
        now: MonoTime,
    ) -> Option<Hold> {
        let hidden = self.hidden_for(motion);
        if hidden.is_some() {
            self.probe = None;
            return None;
        }
        if self.by_hand {
            return None;
        }
        if self.held.is_some()
            && let Some(probe) = &mut self.probe
        {
            if probe.holds(cursor, now) {
                if probe.stayed >= PLAYS_NS {
                    self.played = Some(now);
                }
                return None;
            }
            self.probe = None;
            let at = (self.held.take()?).end("the guest's cursor goes along with its mouse");
            return Some(Hold::Unlock(cursor.unwrap_or(at)));
        }
        let held = self.held.take()?.end("the guest shows its cursor");
        self.shown_at = Some(now);
        Some(Hold::Unlock(cursor.unwrap_or(held)))
    }

    /// Button `bit` went down: where the pointer drives the guest's mouse, it goes down there.
    /// Whether it did; else it is the tablet's.
    pub fn press(&mut self, motion: Option<&dyn PointerMotion>, bit: u32) -> bool {
        let Some(motion) = motion.filter(|_| self.held.is_some()) else {
            return false;
        };
        if bit != 0 && self.buttons & bit == 0 {
            self.buttons |= bit;
            motion.moved((0, 0), 0, self.buttons);
        }
        true
    }

    /// Button `bit` went up: where it went down through the guest's mouse, it comes up there,
    /// whether or not the pointer still drives it. Whether it did; else it is the tablet's.
    pub fn release(&mut self, motion: Option<&dyn PointerMotion>, bit: u32) -> bool {
        if bit == 0 || self.buttons & bit == 0 {
            return false;
        }
        self.buttons &= !bit;
        if let Some(motion) = motion {
            motion.moved((0, 0), 0, self.buttons);
        }
        true
    }

    /// The wheel turned `notches` up: where the pointer drives the guest's mouse, they go there.
    /// Whether they did.
    pub fn wheel(&mut self, motion: Option<&dyn PointerMotion>, notches: i32) -> bool {
        let Some(motion) = motion.filter(|_| self.held.is_some()) else {
            return false;
        };
        if notches != 0 {
            motion.moved((0, 0), notches, self.buttons);
        }
        true
    }

    /// Every button held through the guest's mouse comes up (the keyboard lost, the window's
    /// end).
    pub fn lift(&mut self, motion: Option<&dyn PointerMotion>) {
        if self.buttons == 0 {
            return;
        }
        self.buttons = 0;
        if let Some(motion) = motion {
            motion.moved((0, 0), 0, 0);
        }
    }

    /// The release chord, the keyboard lost or the window's end: the pointer is the window's
    /// again, the host's pointer let go where it was held, a refused lock may be tried again, and
    /// a hide counts from its next first move. `None` where it did not drive the mouse.
    pub fn end(&mut self) -> Option<Hold> {
        self.end_for("the window lost the keyboard, stands or ends")
    }

    /// [`Self::end`], for `why`.
    fn end_for(&mut self, why: &str) -> Option<Hold> {
        self.refused = false;
        self.moves = None;
        self.armed = None;
        self.tapping = false;
        self.probe = None;
        self.by_hand = false;
        let held = self.held.take()?;
        Some(Hold::Unlock(held.end(why)))
    }

    /// The person pressed the release chord: as [`Self::end`], and where the pointer drove the
    /// guest's `motion`, the rest of that hide is the tablet's, with the keyboard regained or not,
    /// until the guest shows its cursor ([`Self::begin`]).
    pub fn released(&mut self, motion: Option<&dyn PointerMotion>) -> Option<Hold> {
        let hold = self.end_for("the person pressed the release chord")?;
        self.released_hide = motion.and_then(PointerMotion::hidden_for);
        Some(hold)
    }

    /// The person came back to the window from another (changed in this fork): a hide they had
    /// pressed the release chord on may be a game's again, so a player who left the game by the
    /// chord has the guest's mouse as they return, with no menu to open first.
    pub fn returned(&mut self) {
        self.released_hide = None;
    }

    /// The OS refused to lock the host's pointer: the pointer is the window's again, where it
    /// was held, and it does not try again until [`Self::end`].
    pub fn refused(&mut self) -> Option<Hold> {
        let held = self.held.take()?;
        self.probe = None;
        self.by_hand = false;
        self.refused = true;
        Some(Hold::Unlock(held.end("the OS refused the lock")))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32};

    use reims_vgpu_vulkan::answer::counted;
    use reims_vgpu_vulkan::core::sync::Mutex;

    use super::*;
    use crate::config::{GuestScroll, GuestTouch};
    use crate::shake::tests::{circle, sweep};

    /// What a guest's mouse was sent, in order: each motion, wheel and buttons.
    pub(crate) type Sent = Vec<((i32, i32), i32, u32)>;

    /// What a guest's devices that scroll were sent, in order.
    pub(crate) type Scrolled = Vec<GuestScroll>;

    /// Where the fingers on a guest's trackpad were put, in order.
    pub(crate) type Touched = Vec<Vec<GuestTouch>>;

    /// A guest's mouse: how long its cursor is hidden, and what it was sent; whether the guest
    /// stands still, answering nothing, and for how long while it was sent motion; and, where the
    /// guest has devices that scroll, what they were sent, and how often a glide was to end;
    /// and where it has a trackpad, the fingers put on it. A guest that does not stand answers all
    /// the time its cursor is hidden.
    #[derive(Debug, Default)]
    pub(crate) struct Mouse {
        pub(crate) hidden: Mutex<Option<u64>>,
        pub(crate) sent: Mutex<Sent>,
        pub(crate) scrolled: Mutex<Option<Scrolled>>,
        pub(crate) ended: AtomicU32,
        pub(crate) stands: AtomicBool,
        pub(crate) unanswered: AtomicU64,
        /// How often the motion was ended.
        pub(crate) motion_ended: AtomicU32,
        /// The settle asked for: its length, and how long the cursor was hidden then.
        settle: Mutex<Option<(u64, u64)>>,
        pub(crate) touched: Mutex<Option<Touched>>,
        pub(crate) told_touchpad: AtomicU32,
    }

    impl PointerMotion for Mouse {
        fn settle(&self, ns: u64) {
            *self.settle.lock() = (*self.hidden.lock()).map(|hidden| (ns, hidden));
        }
        /// A look that finds the guest standing still starts the count again, as the device counts
        /// next to nothing of the time a guest did not answer in.
        fn settled(&self) -> bool {
            let hidden = *self.hidden.lock();
            let mut settle = self.settle.lock();
            let (Some(now), Some((ns, since))) = (hidden, settle.as_mut()) else {
                return false;
            };
            if self.stands.load(Ordering::Relaxed) {
                *since = now;
            }
            now >= *since + *ns
        }
        fn end(&self) {
            self.motion_ended.fetch_add(1, Ordering::Relaxed);
        }
        fn unanswered_for(&self) -> u64 {
            self.unanswered.load(Ordering::Relaxed)
        }
        fn hidden_for(&self) -> Option<u64> {
            *self.hidden.lock()
        }
        fn moved(&self, by: (i32, i32), wheel: i32, buttons: u32) -> bool {
            self.sent.lock().push((by, wheel, buttons));
            true
        }
        fn scrolled(&self, scroll: GuestScroll) -> bool {
            let mut scrolled = self.scrolled.lock();
            scrolled.as_mut().map(|s| s.push(scroll)).is_some()
        }
        fn end_glide(&self) {
            self.ended.fetch_add(1, Ordering::Relaxed);
        }
        /// The device is not there the first time.
        fn has_touchpad(&self) -> bool {
            self.told_touchpad.fetch_add(1, Ordering::Relaxed) > 0
        }
        fn takes_touches(&self) -> bool {
            self.touched.lock().is_some()
        }
        fn touched(&self, fingers: &[GuestTouch], _: u32) -> bool {
            let mut touched = self.touched.lock();
            touched.as_mut().map(|t| t.push(fingers.to_vec())).is_some()
        }
    }

    impl Mouse {
        pub(crate) fn hide_for(&self, ns: u64) {
            *self.hidden.lock() = Some(ns);
        }
        pub(crate) fn show(&self) {
            *self.hidden.lock() = None;
        }
        pub(crate) fn take(&self) -> Sent {
            std::mem::take(&mut *self.sent.lock())
        }
        /// A mouse whose guest has devices that scroll.
        pub(crate) fn scrolling() -> Mouse {
            let mouse = Mouse::default();
            *mouse.scrolled.lock() = Some(Vec::new());
            mouse
        }
        /// [`Self::scrolling`], its guest with a trackpad too.
        pub(crate) fn with_a_trackpad() -> Mouse {
            let mouse = Mouse::scrolling();
            *mouse.touched.lock() = Some(Vec::new());
            mouse
        }
        pub(crate) fn take_touched(&self) -> Touched {
            self.touched
                .lock()
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default()
        }
        pub(crate) fn take_scrolled(&self) -> Scrolled {
            self.scrolled
                .lock()
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default()
        }
    }

    /// `game` at `point` begins to drive `mouse`: the guest hides its cursor, the hide's first
    /// move is the window's, and the hide outlives it by the settle.
    pub(crate) fn begun(game: &mut Game, mouse: &Mouse, point: (f64, f64)) -> Option<Hold> {
        mouse.hide_for(0);
        assert_eq!(game.begin(mouse, point), None, "the hide's first move");
        mouse.hide_for(SETTLE_NS);
        game.begin(mouse, point)
    }

    /// The host's pointer drives the guest's mouse only once the guest's hide of its cursor
    /// has outlived the hide's first move by the settle: not while it shows it, not at the hide's
    /// first move however long the guest has hidden it, not within the settle past that move, and
    /// not across a show
    #[test]
    fn the_guest_s_mouse_is_driven_once_its_cursor_stays_hidden() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let at = (5.0, 5.0);
        assert_eq!(game.begin(&mouse, at), None, "shown");
        mouse.hide_for(20 * SETTLE_NS);
        assert_eq!(
            game.begin(&mouse, at),
            None,
            "the hide's first move, however long the hide"
        );
        mouse.hide_for(21 * SETTLE_NS - 1);
        assert_eq!(
            game.begin(&mouse, at),
            None,
            "less than the settle past that move"
        );
        mouse.show();
        assert_eq!(
            game.begin(&mouse, at),
            None,
            "shown again: the count starts over"
        );
        mouse.hide_for(30 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), None, "the next hide's first move");
        mouse.hide_for(31 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), Some(Hold::Raw));
        assert!(game.is_on());
        assert_eq!(game.begin(&mouse, (6.0, 6.0)), None, "begun once");
    }

    /// A cursor hidden until the mouse moves, as macOS hides it while text is typed, shows at the
    /// hide's first move, which the window lets through: the guest's mouse is never driven,
    /// however long each hide, and each later hide counts from its own first move, whether the
    /// window saw the show at a move or at the guest's show itself ([`Game::shown`])
    #[test]
    fn a_hide_a_move_ends_drives_nothing() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let at = (5.0, 5.0);
        mouse.hide_for(2_000_000_000);
        assert_eq!(
            game.begin(&mouse, at),
            None,
            "the first move after typing is the window's"
        );
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None, "nothing to let go");
        mouse.hide_for(5_000_000_000);
        assert_eq!(
            game.begin(&mouse, at),
            None,
            "typed again: that hide's first move"
        );
        mouse.show();
        assert_eq!(game.begin(&mouse, at), None, "shown at that move");
        mouse.hide_for(9_000_000_000);
        assert_eq!(game.begin(&mouse, at), None, "typed again");
        assert!(!game.is_on());
        assert_eq!(mouse.take(), vec![]);
    }

    /// A guest that stands still at the hide's first move, and so has yet to show the cursor that
    /// move is to show, has its pointer left alone however long the cursor stays hidden; once it
    /// answers and shows the cursor nothing is driven, and once it answers and keeps it hidden, as
    /// a game does, its mouse is
    #[test]
    fn a_guest_that_stands_still_at_the_first_move_gets_no_lock() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let at = (5.0, 5.0);
        mouse.hide_for(2_000_000_000);
        assert_eq!(game.begin(&mouse, at), None, "the first move after typing");
        mouse.stands.store(true, Ordering::Relaxed);
        for ms in [50, 100, 4_000] {
            mouse.hide_for(2_000_000_000 + ms * 1_000_000);
            assert_eq!(game.begin(&mouse, at), None, "{ms} ms past it, standing");
        }
        // It goes on, and shows the cursor at that move.
        mouse.stands.store(false, Ordering::Relaxed);
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None);
        assert_eq!(game.begin(&mouse, at), None);
        // A game's hide, on a guest that stands a while at its first move too.
        mouse.hide_for(0);
        assert_eq!(game.begin(&mouse, at), None);
        mouse.stands.store(true, Ordering::Relaxed);
        mouse.hide_for(10 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), None, "standing");
        mouse.stands.store(false, Ordering::Relaxed);
        assert_eq!(game.begin(&mouse, at), None, "it has only just gone on");
        mouse.hide_for(11 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), Some(Hold::Raw));
        assert_eq!(mouse.take(), vec![]);
    }

    /// A guest that takes nothing for [`UNANSWERED_NS`] while the pointer drives its mouse has the
    /// pointer let go where it was held, not at a shorter hitch; the rest of that hide is the
    /// tablet's, the guest answering again or not, and the next one drives the mouse again
    #[test]
    fn a_guest_that_stops_answering_has_the_pointer_let_go() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
        mouse.stands.store(true, Ordering::Relaxed);
        for ns in [1_000_000_000, UNANSWERED_NS - 1] {
            mouse.unanswered.store(ns, Ordering::Relaxed);
            assert_eq!(game.moved(&mouse, (1.0, 0.0), None), None, "{ns} ns");
        }
        let let_go = counted(UNANSWERED_CODE);
        mouse.unanswered.store(UNANSWERED_NS, Ordering::Relaxed);
        assert_eq!(
            game.moved(&mouse, (1.0, 0.0), None),
            Some(Hold::Unlock((3.0, 4.0)))
        );
        assert!(!game.is_on());
        assert!(counted(UNANSWERED_CODE) > let_go);
        // The same hide, the guest still standing, then answering.
        mouse.hide_for(200 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None, "a first move");
        mouse.hide_for(300 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None, "standing");
        mouse.stands.store(false, Ordering::Relaxed);
        mouse.unanswered.store(0, Ordering::Relaxed);
        mouse.hide_for(400 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None, "answering");
        mouse.hide_for(500 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None, "long answering");
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None);
        assert_eq!(begun(&mut game, &mouse, (5.0, 5.0)), Some(Hold::Raw));
        assert_eq!(game.moved(&mouse, (1.0, 0.0), None), None);
    }

    /// Each lock is counted, and the longest one's time; a process logs its first
    /// [`LOCKS_LOGGED`] alone
    #[test]
    fn locks_are_counted_and_the_first_logged() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let before = counted("pointer-locks");
        for _ in 0..=LOCKS_LOGGED {
            assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
            mouse.show();
            assert!(game.shown(&mouse, None).is_some());
        }
        assert!(counted("pointer-locks") > before + LOCKS_LOGGED);
        assert!(counted("pointer-lock-max-ns") > 0);
        assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
        assert!(!game.held.unwrap().logged, "past the first");
    }

    /// `mouse`'s guest hides its cursor at `hid` on the clock, and the pointer moves each ms from
    /// `from` ms after it for `ms` ms: how long into the moves the pointer began to drive the
    /// guest's mouse, in ms.
    fn moves_of_a_hide(
        game: &mut Game,
        mouse: &Mouse,
        hid: u64,
        from: u64,
        ms: u64,
    ) -> Option<u64> {
        (0..ms).find(|n| {
            let hidden = (from + n) * 1_000_000;
            mouse.hide_for(hidden);
            let now = MonoTime::from_nanos(hid + hidden);
            game.begin_at(mouse, (5.0, 5.0), now).is_some()
        })
    }

    /// The clock's time of the tests' first key, in ns.
    const KEY: u64 = 100_000_000_000;

    /// A hide that began as the person typed is typing's for as long as an emulated guest takes to
    /// show its cursor into a move, 646 ms at the most measured: a show 700 ms into it leaves the pointer the window's, and
    /// nothing goes to the guest's mouse. A hide no key began, the person typing before it or
    /// after, locks after the settle as ever
    #[test]
    fn a_hide_typing_began_waits_for_longer() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let settle_ms = SETTLE_NS / 1_000_000;
        let ms = |ms: u64| MonoTime::from_nanos(KEY + ms * 1_000_000);
        // Typed for 3 s, the cursor hidden 20 ms into it; then the move, shown at 700 ms.
        for key in 0..30 {
            game.typed(ms(key * 100));
        }
        let hid = KEY + 20_000_000;
        assert_eq!(moves_of_a_hide(&mut game, &mouse, hid, 4_000, 700), None);
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None);
        assert_eq!(mouse.take(), vec![]);
        // Hidden later than a hide of typing's comes: a game's.
        let later = KEY + 2_900_000_000 + LATE_HIDES_NS + 1_000_000;
        let locked = moves_of_a_hide(&mut game, &mouse, later, 0, 1_000);
        assert_eq!(locked, Some(settle_ms), "no key began it");
        mouse.show();
        assert!(game.shown(&mouse, None).is_some());
        // Hidden before the first key of another stretch: a game's, its keys pressed in it.
        let hid = later + 10_000_000_000;
        game.typed(MonoTime::from_nanos(hid + 1_000_000));
        let locked = moves_of_a_hide(&mut game, &mouse, hid, 100, 1_000);
        assert_eq!(locked, Some(settle_ms), "the keys came after it");
    }

    /// A game that hides the cursor at a key drives its mouse once the pointer has moved for
    /// [`TYPED_SETTLE_NS`], and not where it moved a little and rested; one on a guest that does
    /// not answer waits on
    #[test]
    fn a_game_begun_by_a_key_locks_after_the_longer_settle() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let typed_ms = TYPED_SETTLE_NS / 1_000_000;
        let hid = KEY + 30_000_000;
        game.typed(MonoTime::from_nanos(KEY));
        let locked = moves_of_a_hide(&mut game, &mouse, hid, 500, 2_000);
        assert_eq!(locked, Some(typed_ms));
        mouse.show();
        assert!(game.shown(&mouse, None).is_some());
        // A nudge, a rest of 3 s, and a flick of 300 ms: moved for 350 ms, 50 of them the rest's.
        let mut nudged = Game::new();
        nudged.typed(MonoTime::from_nanos(KEY));
        assert_eq!(moves_of_a_hide(&mut nudged, &mouse, hid, 500, 2), None);
        assert_eq!(moves_of_a_hide(&mut nudged, &mouse, hid, 3_500, 300), None);
        assert!(moves_of_a_hide(&mut nudged, &mouse, hid, 3_800, 1_000).is_some());
        // The guest stands still through the longer settle too.
        let mut stood = Game::new();
        stood.typed(MonoTime::from_nanos(KEY));
        mouse.stands.store(true, Ordering::Relaxed);
        assert_eq!(moves_of_a_hide(&mut stood, &mouse, hid, 500, 3_000), None);
    }

    /// `mouse`'s guest hides its cursor at `hid` ms, which the window sees `seen` ms later, as it
    /// does where the guest first has to report the hidden cursor's place (`HIDDEN_PLACES`: an
    /// x86-64 one), and at once elsewhere; the pointer moves along `path` each ms from 0 to `to`
    /// ms: how long after the hide it began to drive the guest's mouse, in ms.
    fn hide_on_a_path(
        game: &mut Game,
        mouse: &Mouse,
        (hid, seen): (u64, u64),
        to: u64,
        path: impl Fn(u64) -> (f64, f64),
    ) -> Option<u64> {
        mouse.show();
        let locked = (0..to).find(|&ms| {
            if ms >= hid + seen {
                mouse.hide_for((ms - hid) * 1_000_000);
            }
            let now = MonoTime::from_nanos(KEY + ms * 1_000_000);
            game.swept(path(ms), now);
            game.begin_at(mouse, path(ms), now).is_some()
        });
        locked.map(|ms| ms - hid)
    }

    /// What macOS hides its cursor for as the person shakes the pointer, to and fro or round, is no
    /// game's for as long as the shake lasts, and while the pointer then goes on until macOS shows
    /// it, whether the window sees the hide at once or later: nothing goes to the guest's mouse
    #[test]
    fn a_hide_in_a_shake_drives_nothing() {
        for seen in [0, 40] {
            for shake in [
                |ms: u64| sweep(ms, 200.0, 100),
                |ms: u64| sweep(ms, 64.0, 190),
                |ms: u64| circle(ms, 100.0, 400),
            ] {
                let mouse = Mouse::default();
                let mut game = Game::new();
                // Shaken for 8 s, hidden from 2 s on, then on one way for the 900 ms in which macOS
                // shows it at the latest.
                let path = |ms: u64| {
                    let (x, y) = shake(ms.min(8_000));
                    (x + ms.saturating_sub(8_000) as f64 / 10.0, y)
                };
                let locked = hide_on_a_path(&mut game, &mouse, (2_000, seen), 8_900, path);
                assert_eq!(locked, None, "seen {seen} ms after");
                mouse.show();
                assert_eq!(game.shown(&mouse, None), None);
                assert_eq!(mouse.take(), vec![]);
            }
        }
    }

    /// A game that hides the cursor in a shake or within 2 s of it drives its mouse once the shake
    /// is over and the pointer has moved for [`TYPED_SETTLE_NS`] since, the player turning it to and
    /// fro meanwhile more slowly than in one
    #[test]
    fn a_game_begun_in_or_after_a_shake_locks_after_the_longer_settle() {
        // Shaken for 2 s, then to and fro with a turn each 400 ms.
        let path = |ms: u64| {
            if ms < 2_000 {
                sweep(ms, 200.0, 100)
            } else {
                sweep(ms - 2_000, 200.0, 400)
            }
        };
        let longer = TYPED_SETTLE_NS / 1_000_000;
        for seen in [0, 40] {
            let mouse = Mouse::default();
            // Hidden 1.5 s into it, 0.5 s before its end, which shows 300 ms after its last turn.
            let locked = hide_on_a_path(&mut Game::new(), &mouse, (1_500, seen), 9_000, path);
            assert!(
                locked.is_some_and(|ms| (500 + longer..900 + longer).contains(&ms)),
                "in a shake, seen {seen} ms after: {locked:?}"
            );
            let locked = hide_on_a_path(&mut Game::new(), &mouse, (3_500, seen), 9_000, path);
            assert_eq!(locked, Some(seen + longer), "after a shake");
            let locked = hide_on_a_path(&mut Game::new(), &mouse, (4_500, seen), 9_000, path);
            assert_eq!(locked, Some(seen + SETTLE_NS / 1_000_000), "long after one");
        }
    }

    /// A hide that began before the pointer was shaken is a game's, and so is one while the pointer
    /// turns slowly, to and fro or round, or trembles: each locks after the settle as ever
    #[test]
    fn a_hide_no_shake_began_locks_after_the_settle() {
        let settle = Some(SETTLE_NS / 1_000_000);
        let mouse = Mouse::default();
        let hides = |hid, path: fn(u64) -> (f64, f64)| {
            hide_on_a_path(&mut Game::new(), &mouse, (hid, 0), 9_000, path)
        };
        assert_eq!(hides(300, |ms| sweep(ms, 200.0, 100)), settle, "before");
        assert_eq!(hides(5_000, |ms| sweep(ms, 200.0, 310)), settle, "slowly");
        assert_eq!(hides(5_000, |ms| circle(ms, 200.0, 1_300)), settle, "round");
        assert_eq!(
            hides(5_000, |ms| (20.0 + (ms / 4 % 2) as f64 * 7.0, 25.0)),
            settle,
            "trembling"
        );
        // Shaken from the hide on, and the pointer first moved 1 ms after it.
        let shaken_after = hides(1, |ms| sweep(ms, 200.0, 60));
        assert_eq!(shaken_after, settle);
    }

    /// A hide that reads shorter than it did at the hide's first move is a later hide, the
    /// cursor shown between where the window did not see it: the count starts over at that move
    #[test]
    fn a_new_hide_starts_the_count_over() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let at = (5.0, 5.0);
        mouse.hide_for(20 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), None, "a hide's first move");
        mouse.hide_for(SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), None, "a later hide's first move");
        mouse.hide_for(2 * SETTLE_NS - 1);
        assert_eq!(game.begin(&mouse, at), None, "within the settle past it");
        mouse.hide_for(2 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, at), Some(Hold::Raw));
    }

    /// Each move goes to the guest's mouse in whole counts, the parts below one carried on, and
    /// the guest's show of its cursor gives the pointer back over its cursor, or where it was held
    #[test]
    fn moves_go_to_the_guest_s_mouse_until_it_shows_its_cursor() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(begun(&mut game, &mouse, (5.0, 6.0)), Some(Hold::Raw));
        assert_eq!(game.moved(&mouse, (2.5, -1.25), Some((9.0, 9.0))), None);
        assert_eq!(game.moved(&mouse, (0.75, -0.75), None), None);
        assert_eq!(game.moved(&mouse, (0.25, 0.0), None), None);
        assert_eq!(mouse.take(), vec![((2, -1), 0, 0), ((1, -1), 0, 0)]);
        mouse.show();
        assert_eq!(
            game.moved(&mouse, (1.0, 0.0), Some((40.0, 30.0))),
            Some(Hold::Unlock((40.0, 30.0))),
            "let go over the guest's cursor"
        );
        assert!(!game.is_on());
        assert_eq!(
            mouse.take(),
            vec![((1, 0), 0, 0)],
            "the move before the show goes"
        );
        assert_eq!(game.moved(&mouse, (1.0, 0.0), None), None, "not driven now");
        assert_eq!(mouse.take(), vec![]);
        // Shown elsewhere: let go where it was held.
        assert_eq!(begun(&mut game, &mouse, (7.0, 8.0)), Some(Hold::Raw));
        mouse.show();
        assert_eq!(game.shown(&mouse, None), Some(Hold::Unlock((7.0, 8.0))));
    }

    /// A button goes up by the route it went down by, whichever way the pointer switched while it
    /// was held: one pressed through the tablet comes up there while the guest's mouse is driven,
    /// and one pressed through the guest's mouse comes up there once the pointer is the window's
    /// again
    #[test]
    fn a_button_comes_up_by_the_route_it_went_down_by() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        // Pressed through the tablet, before: not the mouse's, then or after the switch.
        assert!(!game.press(Some(&mouse), 2));
        assert_eq!(begun(&mut game, &mouse, (0.0, 0.0)), Some(Hold::Raw));
        assert!(!game.release(Some(&mouse), 2), "the tablet's to lift");
        // Pressed through the mouse, released after the switch back: the mouse's.
        assert!(game.press(Some(&mouse), 1));
        mouse.show();
        assert!(game.shown(&mouse, None).is_some());
        assert!(!game.press(Some(&mouse), 4), "pressed now: the tablet's");
        assert!(game.release(Some(&mouse), 1), "the mouse's to lift");
        assert!(!game.release(Some(&mouse), 1), "once");
        assert_eq!(mouse.take(), vec![((0, 0), 0, 1), ((0, 0), 0, 0)]);
    }

    /// The wheel goes to the guest's mouse while it is driven, with the buttons held there
    #[test]
    fn the_wheel_goes_to_the_driven_mouse() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert!(!game.wheel(Some(&mouse), 1), "not driven");
        assert_eq!(begun(&mut game, &mouse, (0.0, 0.0)), Some(Hold::Raw));
        game.press(Some(&mouse), 1);
        assert!(game.wheel(Some(&mouse), -2));
        assert_eq!(mouse.take(), vec![((0, 0), 0, 1), ((0, 0), -2, 1)]);
    }

    /// The end (the release chord, the keyboard lost, the window's end) lets the host's pointer go
    /// where it was held, and a refused lock is tried again only after an end, a hide counted from
    /// its next first move; the keyboard lost lifts the mouse's buttons
    #[test]
    fn the_end_and_a_refused_lock_give_the_pointer_back_where_held() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
        game.press(Some(&mouse), 1);
        game.lift(Some(&mouse));
        assert_eq!(game.end(), Some(Hold::Unlock((3.0, 4.0))));
        assert_eq!(game.end(), None);
        assert_eq!(mouse.take(), vec![((0, 0), 0, 1), ((0, 0), 0, 0)]);
        assert_eq!(begun(&mut game, &mouse, (1.0, 1.0)), Some(Hold::Raw));
        assert_eq!(game.refused(), Some(Hold::Unlock((1.0, 1.0))));
        mouse.hide_for(10 * SETTLE_NS);
        assert_eq!(
            game.begin(&mouse, (1.0, 1.0)),
            None,
            "refused until the end"
        );
        assert_eq!(game.end(), None);
        // Ended: the hide counts from its next first move.
        mouse.hide_for(0);
        assert_eq!(
            game.begin(&mouse, (1.0, 1.0)),
            None,
            "the hide's first move"
        );
        assert_eq!(game.end(), None);
        mouse.hide_for(SETTLE_NS);
        assert_eq!(game.begin(&mouse, (1.0, 1.0)), None, "the next first move");
        assert_eq!(begun(&mut game, &mouse, (1.0, 1.0)), Some(Hold::Raw));
    }

    /// The release chord while the pointer drives the guest's mouse leaves the rest of that hide to
    /// the tablet, however long it goes on and however often the window regains the keyboard, as a
    /// recorded or shared screen keeps the cursor hidden; once the guest shows its cursor the next
    /// hide is a game's again, as is a later hide whose show went unseen. The other ends (the
    /// keyboard lost, the window's end) leave the hide a game's
    #[test]
    fn the_person_s_release_leaves_the_rest_of_that_hide_to_the_tablet() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
        mouse.hide_for(2 * SETTLE_NS);
        assert_eq!(game.released(Some(&mouse)), Some(Hold::Unlock((3.0, 4.0))));
        // With the keyboard again, each time's moves past the settle stay the tablet's.
        for first in [3, 300] {
            for (n, at) in [(first, (5.0, 5.0)), (first + 20, (6.0, 5.0))] {
                mouse.hide_for(n * SETTLE_NS);
                assert_eq!(game.begin(&mouse, at), None, "{n} settles into the hide");
            }
            assert_eq!(game.end(), None, "the keyboard lost");
        }
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None);
        assert_eq!(
            begun(&mut game, &mouse, (5.0, 5.0)),
            Some(Hold::Raw),
            "the next hide"
        );

        mouse.hide_for(30 * SETTLE_NS);
        assert_eq!(game.released(Some(&mouse)), Some(Hold::Unlock((5.0, 5.0))));
        assert_eq!(
            begun(&mut game, &mouse, (6.0, 6.0)),
            Some(Hold::Raw),
            "a later hide, its show unseen"
        );

        // The keyboard lost: the same hide, with the keyboard again, is a game's.
        mouse.hide_for(40 * SETTLE_NS);
        assert_eq!(game.end(), Some(Hold::Unlock((6.0, 6.0))));
        mouse.hide_for(41 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (7.0, 7.0)), None, "the next first move");
        mouse.hide_for(42 * SETTLE_NS);
        assert_eq!(
            game.begin(&mouse, (7.0, 7.0)),
            Some(Hold::Raw),
            "the keyboard lost leaves the hide a game's"
        );
    }

    /// A game that shows its cursor for a moment as the person holds a key that types has the
    /// pointer back after the short settle; a hide that typing began later, as in the game's chat,
    /// settles as typing's
    #[test]
    fn a_game_s_cursor_shown_for_a_moment_costs_no_second() {
        const MS: u64 = 1_000_000;
        for (hid, driven) in [(200, true), (400, true), (600, false), (1500, false)] {
            let mouse = Mouse::default();
            let mut game = Game::new();
            assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
            mouse.show();
            assert!(game.shown(&mouse, None).is_some());
            let shown = KEY;
            game.shown_at = Some(MonoTime::from_nanos(shown));
            game.typed(MonoTime::from_nanos(shown + (hid - 100) * MS));
            let moves = moves_of_a_hide(&mut game, &mouse, shown + hid * MS, 0, 200);
            assert_eq!(moves.is_some(), driven, "hidden {hid} ms after the show");
        }
    }

    /// The person back at the window: a hide they pressed the release chord on is a game's again
    #[test]
    fn coming_back_to_the_window_takes_a_released_hide_back() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(begun(&mut game, &mouse, (3.0, 4.0)), Some(Hold::Raw));
        mouse.hide_for(2 * SETTLE_NS);
        assert!(game.released(Some(&mouse)).is_some());
        mouse.hide_for(3 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None);
        game.returned();
        assert_eq!(game.begin(&mouse, (5.0, 5.0)), None, "the first move");
        mouse.hide_for(4 * SETTLE_NS);
        assert_eq!(game.begin(&mouse, (6.0, 5.0)), Some(Hold::Raw));
    }

    /// The right button's lock: the cursor `cursor` ms into it, each 8 ms: when it ended.
    fn probed(game: &mut Game, mouse: &Mouse, cursor: impl Fn(u64) -> f64) -> Option<u64> {
        let at = |ms: u64| MonoTime::from_nanos(KEY + ms * 1_000_000);
        assert!(game.arm(mouse, 2, (100.0, 100.0), at(0)));
        assert_eq!(
            game.begin_probe(mouse, (101.0, 100.0), at(0)),
            None,
            "a click"
        );
        assert_eq!(
            game.begin_probe(mouse, (104.0, 100.0), at(0)),
            Some(Hold::Raw)
        );
        (0..250)
            .map(|n| n * 8)
            .find(|&ms| (game.shown_by(mouse, Some((100.0 + cursor(ms), 100.0)), at(ms))).is_some())
    }

    /// With the right button held the pointer drives the guest's mouse at once, and goes on where
    /// the cursor stays, though it went along for a few frames first; it is the window's again
    /// where the cursor goes along, once a press, and as the button comes up
    #[test]
    fn the_right_button_s_moves_lock_where_the_cursor_stays() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(probed(&mut game, &mouse, |_| 0.0), None, "it stays");
        assert_eq!(game.moved(&mouse, (7.0, 0.0), Some((100.0, 100.0))), None);
        assert_eq!(mouse.take(), vec![((0, 0), 0, 2), ((7, 0), 0, 2)]);
        assert!(game.release(Some(&mouse), 2));
        let up = game.let_up(Some((100.0, 100.0)));
        assert_eq!(up, Some(Hold::Unlock((100.0, 100.0))));

        assert_eq!(
            probed(&mut game, &mouse, |ms| ms.min(100) as f64),
            None,
            "a late game"
        );
        assert!(game.release(Some(&mouse), 2) && game.let_up(None).is_some());

        let along = probed(&mut game, &mouse, |ms| ms as f64);
        assert!(
            along.is_some_and(|ms| (300..340).contains(&ms)),
            "{along:?}"
        );
        let now = MonoTime::from_nanos(KEY + 1_000_000_000);
        assert_eq!(
            game.begin_probe(&mouse, (300.0, 100.0), now),
            None,
            "once a press"
        );
        assert!(game.release(Some(&mouse), 2));
        assert_eq!(game.let_up(None), None, "no lock to end");
    }

    /// A tap of Shift alone has the next moves try the guest's mouse: a lock the cursor stays under
    /// outlives the right button, and ends once the cursor goes along, as after the next tap. Shift
    /// for a capital does not, nor a move long after; in a game any Shift does, and the pointer's
    /// hide then is no typing's
    #[test]
    fn a_tap_of_shift_tries_a_lock() {
        const MS: u64 = 1_000_000;
        let at = |ms: u64| MonoTime::from_nanos(KEY + ms * MS);
        let mouse = Mouse::default();
        let mut game = Game::new();
        let from = Some((100.0, 100.0));
        let tap = |game: &mut Game, ms: u64| {
            game.shift(true, from, at(ms));
            game.shift(false, from, at(ms + 80));
        };
        let to = (110.0, 100.0);

        game.shift(true, from, at(0));
        game.no_tap();
        game.shift(false, from, at(80));
        assert_eq!(game.begin_probe(&mouse, to, at(100)), None, "a capital");
        tap(&mut game, 0);
        assert_eq!(game.begin_probe(&mouse, to, at(2100)), None, "long after");

        tap(&mut game, 3000);
        assert_eq!(game.begin_probe(&mouse, to, at(3100)), Some(Hold::Raw));
        let shown = |game: &mut Game, x: f64, ms| game.shown_by(&mouse, Some((x, 100.0)), at(ms));
        for n in 0..100 {
            assert_eq!(shown(&mut game, 100.0, 3100 + n * 8), None, "it stays");
        }
        assert!(game.playing(at(4000)));
        // The right button in it, down and up.
        assert!(game.press(Some(&mouse), 2) && game.release(Some(&mouse), 2));
        assert_eq!(game.let_up(from), None, "the lock is not the button's");
        // Switched off: the cursor goes along.
        let end =
            (0..100).find(|n| shown(&mut game, 100.0 + *n as f64 * 4.0, 4000 + n * 8).is_some());
        assert!(end.is_some_and(|n| n < 45), "{end:?}");

        game.shift(true, from, at(6000));
        game.no_tap();
        game.typed(at(6020));
        game.shift(false, from, at(6080));
        let moves = moves_of_a_hide(&mut game, &mouse, KEY + 6100 * MS, 5, 200);
        assert!(moves.is_some_and(|ms| ms < 100), "in a game: {moves:?}");
    }

    /// Shift tapped while the right button turns the camera: the lock goes on past the button
    #[test]
    fn a_tap_of_shift_in_a_right_drag_keeps_its_lock() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        assert_eq!(probed(&mut game, &mouse, |_| 0.0), None);
        let now = MonoTime::from_nanos(KEY + 2_100_000_000);
        game.shift(true, None, now);
        game.shift(false, None, now);
        assert!(game.release(Some(&mouse), 2));
        assert_eq!(game.let_up(None), None);
        assert!(game.is_on());
    }

    /// The person's own lock holds whatever the guest's cursor does, until they let it go, press
    /// the release chord or leave the window
    #[test]
    fn a_lock_by_hand_stays_until_the_person_ends_it() {
        let mouse = Mouse::default();
        let mut game = Game::new();
        let at = (5.0, 5.0);
        assert_eq!(game.by_hand(&mouse, at), Some(Hold::Raw));
        assert_eq!(game.moved(&mouse, (900.0, 0.0), Some((50.0, 5.0))), None);
        mouse.hide_for(1);
        assert_eq!(game.shown(&mouse, None), None);
        mouse.show();
        assert_eq!(game.shown(&mouse, Some((60.0, 5.0))), None, "a menu");
        assert_eq!(game.by_hand(&mouse, at), Some(Hold::Unlock(at)));
        assert_eq!(game.by_hand(&mouse, at), Some(Hold::Raw));
        assert_eq!(game.released(Some(&mouse)), Some(Hold::Unlock(at)));
        assert_eq!(game.by_hand(&mouse, at), Some(Hold::Raw));
        assert_eq!(game.end(), Some(Hold::Unlock(at)));

        // A game's own lock becomes the person's.
        assert_eq!(begun(&mut game, &mouse, at), Some(Hold::Raw));
        assert_eq!(game.by_hand(&mouse, at), None);
        mouse.show();
        assert_eq!(game.shown(&mouse, None), None);
        assert!(game.by_hand(&mouse, at).is_some());
    }

    /// A hide that begins with a button held is a game's at once, though the person types; one
    /// from before the press is typing's
    #[test]
    fn a_hide_under_a_held_button_is_not_typing_s() {
        const MS: u64 = 1_000_000;
        for (pressed, driven) in [(Some(100), true), (Some(300), false), (None, false)] {
            let mouse = Mouse::default();
            let mut game = Game::new();
            game.typed(MonoTime::from_nanos(KEY + 50 * MS));
            game.pressed(pressed.map(|ms| MonoTime::from_nanos(KEY + ms * MS)));
            let moves = moves_of_a_hide(&mut game, &mouse, KEY + 200 * MS, 110, 300);
            assert_eq!(moves.is_some(), driven, "pressed at {pressed:?}");
        }
    }

    /// Moves that lock nothing are told once over: with a button held always, else where the
    /// cursor did not follow
    #[test]
    fn moves_that_lock_nothing_say_what_the_cursor_did() {
        let told = |pressed: bool, cursor: &dyn Fn((f64, f64)) -> Option<(f64, f64)>| {
            let mut game = Game::new();
            for n in 0..20u32 {
                let point = (f64::from(n) * 10.0, 0.0);
                let now = MonoTime::from_nanos(KEY + u64::from(n) * 8_000_000);
                assert_eq!(game.watch(point, cursor(point), pressed, now), None);
            }
            let now = MonoTime::from_nanos(KEY + 160_000_000);
            game.watch((0.0, 0.0), None, !pressed, now)
        };
        assert_eq!(told(false, &Some), None, "it follows");
        assert_eq!(
            told(true, &Some).unwrap(),
            "no lock in 160 ms of moves, a button held: the pointer went 190 points, the guest's \
             cursor 190; of 20 moves it was hidden at 0, far from the pointer at 0, where it began \
             at 1"
        );
        let hidden = told(false, &|_| None).unwrap();
        assert!(hidden.contains("hidden at 20"), "{hidden}");
        let still = told(false, &|_| Some((0.0, 0.0))).unwrap();
        assert!(
            still.contains("far from the pointer at 17, where it began at 20"),
            "{still}"
        );
    }
}
