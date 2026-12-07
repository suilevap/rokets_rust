//! Local avoidance of hazards: of the sticks a car could hold next, the one
//! that keeps it off the bombs while getting on with its path, judged by
//! running the car's own driving model ahead ([`crate::car::predict`]).
//!
//! New in the port. The path ([`crate::map::nav::NavGraph::get_path_for`])
//! already goes round bombs, but a car does not follow it exactly: the buggy
//! slides and turns slowly at speed, and it came off its path into bombs it
//! was meant to pass. This is a dynamic window in the robotics sense: while a
//! bomb is within reach, each candidate stick (the path's own, turned either
//! way, shortened, and none, which brakes) is held for [`HORIZON_STEPS`] of
//! the car's model; one whose car would touch a bomb or a wall is the worst,
//! the sooner the worse; of the rest, the one that goes furthest the path's
//! way, less a cost for coming inside a bomb's clearance, wins. The path's
//! stick is kept whenever its own run keeps the clearance, so with no bomb
//! near the car drives as before.
//!
//! The model knows nothing of other cars, so a bomb another car sets off
//! near this one is only kept off by the clearance; rams are not foreseen.

use bevy::math::Vec2;

use crate::car::predict::{CarModel, Pose, simulate};
use crate::map::nav::Hazard;

/// How far ahead a stick is tried: 0.8 s of 60 Hz steps.
pub const HORIZON_STEPS: usize = 48;
/// Every how many steps the run is checked against bombs and walls.
const CHECK_EVERY: usize = 3;
/// The turns of the path's stick tried, radians.
const TURNS: [f32; 7] = [0.0, 0.35, -0.35, 0.8, -0.8, 1.4, -1.4];
/// The lengths tried, as parts of the path's stick.
const LENGTHS: [f32; 2] = [1.0, 0.5];
/// How much of the car's longer half reaches a bomb: its corners (the
/// buggy's half-diagonal is 1.24 times its half-length).
const CORNER_REACH: f32 = 1.25;
/// The cost of a unit inside a bomb's clearance, against a unit of way made.
const INTRUSION_COST: f32 = 10.0;

/// What holding a stick would come to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outlook {
    /// The step at which the car would touch a bomb or a wall, if it would.
    pub hit_at: Option<usize>,
    /// How far inside a bomb's clearance it would come at most (0 if never).
    pub intrusion: f32,
    /// Where it would be at the end.
    pub end: Pose,
}

impl Outlook {
    /// Neither touches anything nor comes inside a clearance.
    pub fn is_clear(&self) -> bool {
        self.hit_at.is_none() && self.intrusion <= 0.0
    }
}

/// Holds `stick` for [`HORIZON_STEPS`] from `start`.
pub fn outlook(model: &CarModel, start: Pose, stick: Vec2, hazards: &[Hazard], room: f32, blocked: &dyn Fn(Vec2, Vec2) -> bool) -> Outlook {
    let touch = model.params.radius * CORNER_REACH;
    let mut hit_at = None;
    let mut intrusion = 0.0f32;
    let mut last = start.pos;
    let end = simulate(model, start, stick, HORIZON_STEPS, |i, pose| {
        if (i + 1) % CHECK_EVERY != 0 {
            return true;
        }
        for h in hazards {
            let d = h.at.distance(pose.pos);
            if d < h.radius + touch {
                hit_at = Some(i);
                return false;
            }
            intrusion = intrusion.max(h.clearance(room) - d);
        }
        if blocked(last, pose.pos) {
            hit_at = Some(i);
            return false;
        }
        last = pose.pos;
        true
    });
    Outlook { hit_at, intrusion, end }
}

/// The stick to hold instead of `preferred` (the path's), keeping off
/// `hazards`; `preferred` itself when no bomb is within reach or its own run
/// keeps the clearance.
pub fn avoid(model: &CarModel, start: Pose, preferred: Vec2, hazards: &[Hazard], room: f32, blocked: &dyn Fn(Vec2, Vec2) -> bool) -> Vec2 {
    let length = preferred.length();
    if length == 0.0 {
        return preferred;
    }
    // Only the bombs the car could reach within the horizon.
    let reach = start.velocity.length() * HORIZON_STEPS as f32 / 60.0 + model.params.radius * 2.0;
    let near: Vec<Hazard> = hazards.iter().copied().filter(|h| h.at.distance(start.pos) < reach + h.clearance(room)).collect();
    if near.is_empty() {
        return preferred;
    }
    let mine = outlook(model, start, preferred, &near, room, blocked);
    if mine.is_clear() {
        return preferred;
    }
    let way = preferred / length;
    let score = |o: &Outlook| match o.hit_at {
        // Later is better; any hit is worse than none.
        Some(i) => -1.0e4 + i as f32,
        None => (o.end.pos - start.pos).dot(way) - o.intrusion.max(0.0) * INTRUSION_COST,
    };
    let mut best = (preferred, score(&mine));
    let candidates = LENGTHS
        .iter()
        .flat_map(|&k| TURNS.iter().map(move |&turn| Vec2::from_angle(turn).rotate(way) * length * k))
        .skip(1)
        .chain(std::iter::once(Vec2::ZERO));
    for stick in candidates {
        let s = score(&outlook(model, start, stick, &near, room, blocked));
        if s > best.1 {
            best = (stick, s);
        }
    }
    best.0
}
