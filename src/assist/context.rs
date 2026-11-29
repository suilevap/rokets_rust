//! A tap on a thing that is both damageable and grabbable: shoot it or take
//! it? And the safety rule for shooting an explosive.
//!
//! New in the port. A car with a gun and a magnet meets the red box
//! (`DamagableBox`: a blast of 5 units that hurts everything it reaches, the
//! shooter included) and may mean either: carry it to a place where it is
//! useful, or blow it up under the enemies. [`choose`] decides from the
//! situation, as plain numbers, so an AI player can ask the same question
//! the finger's tap does:
//!
//! 1. **Within the magnet's reach** ([`NEAR`], nothing in the way): [`Choice::Grab`].
//! 2. Farther, and at least one enemy is inside the blast while the car is
//!    outside it, with a margin ([`SAFE_MARGIN`]): [`Choice::Lock`], shoot it.
//! 3. Farther and nothing says which: [`Choice::Ask`]. A tap grabs (the job
//!    waits for the car to come near); a second tap on the thing (a double
//!    tap) is the confirmation to shoot it.
//!
//! [`holds_fire`] is the safety rule that stands whatever the choice was: the
//! assist never fires at an explosive while its own car is within the blast
//! (plus the car's size and the margin).

use bevy::math::Vec2;

pub use crate::gadget::handling::NEAR;

/// The car keeps this far outside the blast's edge (its range plus the car's
/// radius) before the assist shoots, world units.
pub const SAFE_MARGIN: f32 = 1.0;
/// Fire resumes only this much farther out than it was held at, so that the
/// trigger does not flicker at the edge, world units.
pub const RESUME_GAP: f32 = 0.5;

/// What a tap on a damageable, grabbable thing means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Take it with the magnet.
    Grab,
    /// Shoot it.
    Lock,
    /// Unclear: a single tap grabs, a double tap shoots.
    Ask,
}

/// How far from the thing the car must keep to shoot it: the blast's range,
/// the car's radius and [`SAFE_MARGIN`].
pub fn safe_distance(blast: f32, own_radius: f32) -> f32 {
    blast + own_radius + SAFE_MARGIN
}

/// Whether the assist holds fire at `thing` from `own`, a car of `own_radius`:
/// it is an explosive (`blast`: its range) and the car is within
/// [`safe_distance`] of it ([`RESUME_GAP`] more while `was` holding). A thing
/// that does not explode is never a danger.
pub fn holds_fire(was: bool, own: Vec2, own_radius: f32, thing: Vec2, blast: Option<f32>) -> bool {
    let Some(blast) = blast else {
        return false;
    };
    own.distance(thing) < safe_distance(blast, own_radius) + if was { RESUME_GAP } else { 0.0 }
}

/// Shoot, take or ask: see the module. `in_sight`: no wall between the car
/// and the thing. `blast`: the thing's blast range, if it explodes.
/// `enemies`: each live enemy's middle and radius (the caller leaves out
/// those a wall shelters from the blast).
pub fn choose(
    own: Vec2,
    own_radius: f32,
    thing: Vec2,
    in_sight: bool,
    blast: Option<f32>,
    enemies: impl IntoIterator<Item = (Vec2, f32)>,
) -> Choice {
    if in_sight && own.distance(thing) < NEAR {
        return Choice::Grab;
    }
    let caught = blast.is_some_and(|range| enemies.into_iter().any(|(at, radius)| at.distance(thing) < range + radius));
    if caught && !holds_fire(false, own, own_radius, thing, blast) {
        Choice::Lock
    } else {
        Choice::Ask
    }
}
