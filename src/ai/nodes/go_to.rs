//! `GoToPoint`: the player's `Move` order, a `MoveToPoint` with the extras
//! the Smart scheme's double tap has always had.
//!
//! New in the port. C# had an unported ancestor, `PlayerCarControlPath`
//! (2013, commented out of `PlayersManager`): while the mouse button (or a
//! touch) was *held*, the car followed the cursor along a path from the
//! navigation (`AIPathCarControl.FollowToPosition`, a new path every second).
//! The intent is the same, a point on the ground the car drives to by
//! itself; here it is an order of the player's ([`OrderKind::Move`] given
//! with [`OrderSource::Player`]) that the player's brain carries out
//! (`docs/plans/AI_COMPOSITION.md`, step 5), where it was a job of the
//! assist (`assist::goto`, gone).
//!
//! The map's `MoveOrder` is carried out by [`MoveToPoint`](super::MoveToPoint)
//! and stays so; this is the player's tree's action for the same order
//! ([`trees::player_ai`](crate::ai::trees::player_ai)). It plans a path with
//! the navigation ([`plan_path`], the AI's `GoToPosition`) and steers it as
//! the AI's `MoveBase` does ([`follow_stick`]: the carrot ahead of the car,
//! the stick at it), and it has what a hand-driven car in a fight needs and
//! the map's order does not:
//!
//! - **Plan.** No path, or one a closed door blocks, is refused: the action
//!   does not start, the order ends `Failed` and the blackboard notes the
//!   point ([`AiBlackboard::refuse`]) for the assist's red ring. With no
//!   navigation graph or no way in it, the car drives straight if no wall is
//!   in the way (`MoveToPoint` refuses there).
//! - **Re-plan** every [`REPLAN_SECS`] from where the car is (a failed
//!   re-plan keeps the old path; a car in a fight is knocked off its line);
//!   a car that has moved less than [`STUCK_DIST`] in [`STUCK_SECS`] is
//!   re-planned, and one that does so twice running gives up
//!   ([`Finish::Stuck`], the order `Failed`). `MoveToPoint` never re-plans and
//!   gives up on the first miss of its own 2 s check.
//! - **Arrival**: the car's middle within its radius of the point, or the
//!   carrot at the end of the path with the car within its radius of it
//!   ([`arrived`], `MoveBase.PathComplete`, `min_dist` 0 where the map's order
//!   has 1); the stick is let go and the car coasts. C# stopped within 1 unit.
//! - **Time out** after [`TIMEOUT_SECS`]: the order ends
//!   [`OrderOutcome::TimedOut`](crate::ai::OrderOutcome).
//!
//! What the order does not do here is end on a manual stick: that is the
//! mask of the player's brain ([`crate::ai::player`]), which cancels the
//! order, `Cancelled`.
//!
//! Not ported (not in C# at all): none of `AIPathCarControl`'s path extension
//! for a moving point (`FollowBy`): the point stands still. Differences from
//! the AI's `MoveBase`: the stuck check, the re-plan and the arrival radius
//! above; the first path is made when the action starts, as `MoveToPoint`'s.
//!
//! [`step`] is a pure function of a [`Going`] and a [`Scene`] with the
//! planner passed in, so it is tested with no world; [`GoToPoint`] reads the
//! scene off the blackboard.

use bevy::math::Vec2;
use flatbt::BtAction;

use crate::ai::blackboard::AiBlackboard;
use crate::ai::navigation::Navigation;
use crate::ai::order_queue::OrderKind;
use crate::ai::orders::Orders;
use crate::map::nav::NavPath;

use super::path::{arrived, follow_stick, plan_path, room_for};

/// A drive that has not arrived by then is given up, s.
pub const TIMEOUT_SECS: f32 = 30.0;
/// The path is made again from the car's place this often, s.
pub const REPLAN_SECS: f32 = 3.0;
/// A stuck check looks back this far, s ...
pub const STUCK_SECS: f32 = 2.0;
/// ... and the car has not moved this much (the AI's own measure).
pub const STUCK_DIST: f32 = 0.5;
/// `MoveBase`'s `min_dist` for the drive: arrived is within the car's radius.
const MIN_DIST: f32 = 0.0;

/// A drive to a point, and how far it has got.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    /// Where to, world.
    pub target: Vec2,
    path: Option<NavPath>,
    /// Seconds since the drive began, since the path was made, and since the
    /// last stuck check; where the car was at that check.
    elapsed: f32,
    since_plan: f32,
    since_check: f32,
    check_pos: Vec2,
    /// Stuck checks that found the car not moving, running.
    stuck: u8,
}

impl Going {
    pub fn new(target: Vec2) -> Going {
        Going { target, path: None, elapsed: 0.0, since_plan: 0.0, since_check: 0.0, check_pos: Vec2::ZERO, stuck: 0 }
    }

    /// The path being followed, if one is made yet.
    pub fn path(&self) -> Option<&NavPath> {
        self.path.as_ref()
    }

    /// The path made at the start, from `from`.
    fn planned(&mut self, path: NavPath, from: Vec2) {
        self.path = Some(path);
        self.since_plan = 0.0;
        self.since_check = 0.0;
        self.check_pos = from;
    }
}

/// What a drive reads of the car each step.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    pub pos: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub dt: f32,
}

/// How a drive ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Arrived,
    /// No path to the point (or one a closed door blocks): refused.
    NoPath,
    /// The car did not get anywhere, twice running.
    Stuck,
    TimedOut,
}

/// What a drive does this step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// The stick to write; `None`: the drive does not touch it.
    pub stick: Option<Vec2>,
    pub finished: Option<Finish>,
}

fn done(finish: Finish) -> Step {
    Step { stick: None, finished: Some(finish) }
}

/// One step of a drive. `plan` makes a path from one point to another, or
/// `None` where there is none.
pub fn step(h: &mut Going, s: &Scene, plan: &mut dyn FnMut(Vec2, Vec2) -> Option<NavPath>) -> Step {
    h.elapsed += s.dt;
    if h.elapsed > TIMEOUT_SECS {
        return done(Finish::TimedOut);
    }
    if arrived(h.path.as_ref(), s.pos, h.target, s.radius, MIN_DIST) {
        return done(Finish::Arrived);
    }
    if h.path.is_none() {
        let Some(path) = plan(s.pos, h.target) else {
            return done(Finish::NoPath);
        };
        h.planned(path, s.pos);
    } else {
        h.since_plan += s.dt;
        h.since_check += s.dt;
        let mut replan = h.since_plan >= REPLAN_SECS;
        if h.since_check >= STUCK_SECS {
            if s.pos.distance(h.check_pos) < STUCK_DIST {
                h.stuck += 1;
                if h.stuck >= 2 {
                    return done(Finish::Stuck);
                }
                replan = true;
            } else {
                h.stuck = 0;
            }
            h.since_check = 0.0;
            h.check_pos = s.pos;
        }
        if replan {
            // A failed re-plan keeps the path in hand.
            if let Some(path) = plan(s.pos, h.target) {
                h.path = Some(path);
            }
            h.since_plan = 0.0;
        }
    }
    let path = h.path.as_mut().expect("planned above");
    Step { stick: Some(follow_stick(path, s.pos, s.velocity, s.dt, 1.0)), finished: None }
}

/// The player's way to a point: the navigation's path, and where the graph
/// has no way (or there is no graph) a straight line if no wall is in it. A
/// path a closed door blocks is no way.
pub fn plan_drive(nav: Option<&Navigation>, blocked: &dyn Fn(Vec2, Vec2) -> bool, from: Vec2, to: Vec2, room: f32) -> Option<NavPath> {
    match plan_path(nav, from, to, room) {
        Ok(path) => Some(path),
        Err(None) if !blocked(from, to) => Some(NavPath::new(vec![from, to], false)),
        Err(_) => None,
    }
}

/// `MoveToPoint` for the player's order: where it goes is the point of the
/// order being carried out ([`AiBlackboard::executing`]); see the module's
/// doc for what it adds.
#[derive(Clone, Copy, Debug, Default)]
pub struct GoToPoint;

/// [`GoToPoint`]'s invocation: the drive, and how it ended once it has.
#[derive(Clone, Debug)]
pub struct Driving {
    going: Going,
    finished: Option<Finish>,
}

impl BtAction<AiBlackboard, Orders> for GoToPoint {
    type State = Driving;

    fn start(&self, bb: &mut AiBlackboard, _: ()) -> Option<Driving> {
        let Some(OrderKind::Move { to }) = bb.executing.map(|order| order.kind) else {
            return None;
        };
        let mut going = Going::new(to);
        // A point under the car needs no path: the first step arrives.
        if !arrived(None, bb.pos, to, bb.radius, MIN_DIST) {
            let blocked = |a: Vec2, b: Vec2| bb.line_collides(a, b);
            let Some(path) = plan_drive(bb.nav.as_ref(), &blocked, bb.pos, to, room_for(bb.radius)) else {
                bb.refuse(to);
                return None;
            };
            going.planned(path, bb.pos);
        }
        bb.target_position = to;
        Some(Driving { going, finished: None })
    }

    fn is_in_progress(&self, state: &Driving, _: &AiBlackboard, _: ()) -> bool {
        state.finished.is_none()
    }

    fn tick(&self, state: &mut Driving, bb: &mut AiBlackboard, _: ()) -> Orders {
        let scene = Scene { pos: bb.pos, velocity: bb.velocity, radius: bb.radius, dt: bb.step };
        let out = {
            let blocked = |a: Vec2, b: Vec2| bb.line_collides(a, b);
            let nav = bb.nav.as_ref();
            let room = room_for(bb.radius);
            step(&mut state.going, &scene, &mut |from, to| plan_drive(nav, &blocked, from, to, room))
        };
        state.finished = out.finished;
        let room = room_for(bb.radius);
        let stick = out.stick.map(|stick| match bb.nav.as_ref() {
            Some(nav) => nav.steer_off_hazards(stick, bb.pos, bb.velocity, room),
            None => stick,
        });
        Orders { move_dir: stick, ..Orders::default() }
    }

    fn complete(&self, state: &mut Driving, bb: &mut AiBlackboard, _: ()) -> bool {
        // The stick is let go whatever ended it (`MoveBase.Complete`).
        bb.clear_stick();
        if state.finished == Some(Finish::TimedOut) {
            bb.time_out();
        }
        state.finished == Some(Finish::Arrived)
    }
}
