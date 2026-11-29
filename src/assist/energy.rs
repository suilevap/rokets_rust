//! Auto-fire that minds the energy.
//!
//! New in the port. The player's shots draw on [`Energy`]
//! ([`crate::weapon::PlayerEnergy`]): a pull without enough overloads the
//! store (a click, `Missfire`) and locks the gun until it is back over half.
//! A finger cannot watch the bar, so the assist does: it stops holding the
//! trigger when the next shot would not be paid for, and takes it up again
//! when the bar has refilled to a level that is worth a burst. Only the
//! assist's own firing is paused; the player's manual fire is untouched.
//!
//! The two levels (a hysteresis, so the trigger does not flicker as the bar
//! hovers at the edge: while paused nothing is spent, so the bar only rises):
//!
//! - **pause** when the gun is overloaded or the bar holds less than one
//!   shot ([`Options::energy`], at most a whole bar);
//! - **resume** when the gun is not overloaded and the bar holds
//!   [`resume_level`]: one shot for a gun that fires on an accurate pull
//!   (Railgun, Rocket, Shotgun: [`super::fires_on_pulse`]), else a burst
//!   (the trigger pull's bullets, between [`MIN_BURST`] and [`MAX_BURST`] of
//!   the bar).

use crate::weapon::model::{Energy, MAX_ENERGY, Options};

/// A gun that fires in bursts resumes with at least this much of the bar,
/// so the cheap Laser or Minigun does not start again for a single step.
pub const MIN_BURST: f32 = 0.25;
/// ... and at most this much (the store's own cooldown level), so a gun whose
/// whole pull would drain the bar does not wait for a full one.
pub const MAX_BURST: f32 = 0.5;

/// The energy one shot costs, at most the whole bar.
pub fn shot_cost(options: &Options) -> f32 {
    options.energy.min(MAX_ENERGY)
}

/// The bar level at which a paused auto-fire starts again.
pub fn resume_level(options: &Options, pulse: bool) -> f32 {
    let one = shot_cost(options);
    if pulse {
        one
    } else {
        (one * options.bullets as f32).clamp(MIN_BURST.max(one), MAX_BURST.max(one))
    }
}

/// Whether auto-fire is paused for want of energy, given whether it was
/// paused `before`. With no energy store (`None`: a gun that spends nothing)
/// never.
pub fn dry(before: bool, energy: Option<&Energy>, options: &Options, pulse: bool) -> bool {
    let Some(energy) = energy else {
        return false;
    };
    if before {
        energy.overloaded || energy.current < resume_level(options, pulse)
    } else {
        energy.overloaded || energy.current < shot_cost(options)
    }
}
