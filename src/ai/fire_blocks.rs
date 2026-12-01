//! Shared blocks for acquiring a target, aiming and firing, with a
//! [`FirePolicy`] for what differs between the cars that use them.
//!
//! New in the port (step 4 of `docs/plans/AI_COMPOSITION.md`; the C# game
//! had the enemies' `FireToTarget` and `FindNearestEnemy` and, in
//! `BaseComplexWeapon`, the player's aim help, but nothing shared). The
//! enemies' fire nodes (`ai/nodes/actions.rs`) and the Smart player's
//! `assist_drive` (now the brain's [`FireReflex`](super::nodes::FireReflex), step
//! 6) both did the same few things with plain
//! numbers: pick the nearest of some candidates, point the gun at where the
//! target will be, ask whether the gun is on it, decide the trigger. They are
//! written once here as pure functions over positions, velocities, radii,
//! the gun's [`Options`] and [`FireRange`], and sight as a `bool`, so neither
//! side needs the world and a test calls them directly; the player's fire
//! reflex ([`super::nodes::reflex`], step 6) is the second caller.
//!
//! # What is shared
//!
//! - [`nearest_by`] and [`acquire`]: the nearest candidate by a key (the
//!   first of equals), keeping a previous choice that still qualifies.
//!   The enemies pick by `|dx| + |dy|`, the assist by distance.
//! - [`lead_secs`] and [`aim_direction`]: where the gun is turned, at the
//!   target as it will be some seconds from now ([`Lead`]).
//! - [`in_reach`] and [`pointing`]: the target is near enough and in sight,
//!   and the gun, as it points now, is on it (`TargetInFireRange`, the radius
//!   scaled by the policy's `accuracy`).
//! - [`energy_paused`], [`blast_held`]: the player's safety rules, which a
//!   policy may switch off.
//! - [`pull`]: the trigger from all of the above, with the accurate-shot
//!   pulses of the guns that fire only on an accurate pull.
//!
//! # What is not shared
//!
//! Choosing the target stays with each side, as the rules only look alike:
//! `FindNearestEnemy` (the hit-back target first, a kept target only while it
//! is within `ScanDistance` and seen, else any *other* enemy, none found
//! leaves the old one) and the assist's lock (a tap, kept up to twice the
//! gun's range, over cars and damageable things) and soft target (on the
//! screen, in range, kept while it qualifies). Each side's own gate stays too:
//! the enemies' nodes start, go on and end by sight and by the target's
//! life, and carry the trigger as [`crate::ai::orders::Orders`]; the player's
//! reflex gates by the Hammer, `NoInput`, the toggles. The enemies' accuracy
//! (`FireAccuracy`, a map's `AIAdjustment`) is data of the car and enters as
//! the policy's `accuracy`.

use bevy::math::Vec2;

use crate::assist::{context, energy};
use crate::weapon::model::{Energy, FireRange, Kind, Options, closer_by_chebyshev};

/// Seconds between the accurate-shot pulses of a Railgun-like gun; its own
/// reload decides how often it really fires.
pub const PULSE_SECS: f32 = 0.3;

/// How far ahead of the target the gun is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// At the target where it is now.
    None,
    /// At where it will be this many seconds from now (the enemies'
    /// `predictSec`, which may be negative).
    Seconds(f32),
    /// At where a bullet that flies at the gun's `bullet_speed` meets it (no
    /// lead for a gun whose bullets arrive at once).
    BulletSpeed,
}

/// What differs between the cars that aim and fire with these blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirePolicy {
    /// Turn the gun on the target (the player's `Settings::auto_aim`).
    pub aim: bool,
    /// Pull the trigger at the target (`Settings::auto_fire`).
    pub fire: bool,
    /// How far ahead of the target the gun is turned.
    pub lead: Lead,
    /// The target must be near enough ([`closer_by_chebyshev`] of the gun's
    /// range) and in sight ([`in_reach`]). Off for the enemies: their nodes
    /// start and go on by their own sight.
    pub check_reach: bool,
    /// Scales the target's radius in [`pointing`] (`FireAccuracy`: more than
    /// 1 fires at things further off the line).
    pub accuracy: f32,
    /// A gun with no barrel to aim (a coil, a bite) fires with no pointing
    /// test ([`pointing`]); otherwise every gun must be in its fire range.
    pub barrel_only: bool,
    /// Seconds between the accurate-shot pulses of the guns that fire only on
    /// an accurate pull ([`fires_on_pulse`]); `None`: none (the enemies'
    /// `carry_out` raises the accurate pull with the trigger).
    pub pulse: Option<f32>,
    /// Pause while the gun cannot pay for a shot ([`energy_paused`]).
    pub energy_pause: bool,
    /// Hold fire at an explosive while the car is in its blast
    /// ([`blast_held`]).
    pub blast_safety: bool,
}

impl FirePolicy {
    /// The enemies' (`FireToTarget(predict)`): lead by seconds, the car's
    /// `FireAccuracy`, the fire range tested for every gun, and none of the
    /// player's rules.
    pub fn enemy(predict: f32, accuracy: f32) -> FirePolicy {
        FirePolicy {
            aim: true,
            fire: true,
            lead: Lead::Seconds(predict),
            check_reach: false,
            accuracy,
            barrel_only: false,
            pulse: None,
            energy_pause: false,
            blast_safety: false,
        }
    }

    /// The Smart player's assist: lead by the bullets' speed, reach and sight
    /// checked, pointing asked of guns with a barrel, pulses, the energy
    /// pause and the blast safety on. `aim` and `fire` are the player's
    /// toggles.
    pub fn assist(aim: bool, fire: bool) -> FirePolicy {
        FirePolicy {
            aim,
            fire,
            lead: Lead::BulletSpeed,
            check_reach: true,
            accuracy: 1.0,
            barrel_only: true,
            pulse: Some(PULSE_SECS),
            energy_pause: true,
            blast_safety: true,
        }
    }

    /// Whether a target is wanted at all (one of the two toggles).
    pub fn wants_target(&self) -> bool {
        self.aim || self.fire
    }
}

/// Whether a gun fires only on an accurate pull (`FireType.ShootAccurate`).
pub fn fires_on_pulse(kind: Kind) -> bool {
    matches!(kind, Kind::Railgun | Kind::Rocket | Kind::Shotgun)
}

/// `EntitiesHelper.GetBest`: the candidate with the least `key`, the first of
/// equals; keys that are not below `f32::MAX` (or are NaN) never win.
pub fn nearest_by<T>(candidates: impl IntoIterator<Item = T>, key: impl Fn(&T) -> f32) -> Option<T> {
    let mut best: Option<(f32, T)> = None;
    for candidate in candidates {
        let k = key(&candidate);
        if k < best.as_ref().map_or(f32::MAX, |b| b.0) {
            best = Some((k, candidate));
        }
    }
    best.map(|b| b.1)
}

/// A target with no flicker: the `kept` one (the previous choice, already
/// checked to still qualify) if there is one, else the `candidates` (those
/// that qualify, with their middles) nearest to `from`. Not asked for the
/// candidates while there is a kept one.
pub fn acquire<T>(kept: Option<T>, candidates: impl FnOnce() -> Vec<(T, Vec2)>, from: Vec2) -> Option<T> {
    kept.or_else(|| nearest_by(candidates(), |c| c.1.distance_squared(from)).map(|c| c.0))
}

/// The seconds ahead of a target at `target` the gun at `from` is turned,
/// by the [`Lead`]; `bullet_speed` is the gun's (0: arrive at once).
pub fn lead_secs(lead: Lead, from: Vec2, target: Vec2, bullet_speed: f32) -> f32 {
    match lead {
        Lead::None => 0.0,
        Lead::Seconds(s) => s,
        Lead::BulletSpeed if bullet_speed <= 0.0 => 0.0,
        Lead::BulletSpeed => from.distance(target) / bullet_speed,
    }
}

/// Where to aim to hit a target that moves at `vel`, from `from`, with
/// bullets that fly at `speed` (0: they arrive at once, no lead).
pub fn lead_point(from: Vec2, target: Vec2, vel: Vec2, speed: f32) -> Vec2 {
    if speed <= 0.0 {
        return target;
    }
    target + vel * (from.distance(target) / speed)
}

/// The unit direction from `from` to where the target will be (`GetSimplePredictionPosition`
/// through `SafeNormalize`): zero when they coincide.
pub fn aim_direction(lead: Lead, from: Vec2, target: Vec2, vel: Vec2, bullet_speed: f32) -> Vec2 {
    (target + vel * lead_secs(lead, from, target, bullet_speed) - from).normalize_or_zero()
}

/// The target at `target` is within the gun's `range` of `from` on both axes
/// and no wall is between (`blocked` is asked only when it is near enough).
/// Always so under a policy that does not `check_reach`.
pub fn in_reach(policy: &FirePolicy, from: Vec2, target: Vec2, range: f32, blocked: impl FnOnce() -> bool) -> bool {
    !policy.check_reach || (closer_by_chebyshev(from, target, range) && !blocked())
}

/// The gun, as it points now, is on the target: within its fire range
/// (`TargetInFireRange`), the radius scaled by the policy's `accuracy`. A
/// gun with no barrel (`has_barrel` false) under `barrel_only` has nothing to
/// point.
pub fn pointing(policy: &FirePolicy, has_barrel: bool, range: &FireRange, target: Vec2, radius: f32) -> bool {
    (policy.barrel_only && !has_barrel) || range.contains(target, radius * policy.accuracy)
}

/// Whether auto-fire is paused for want of energy ([`energy::dry`]): never
/// under a policy with no `energy_pause`.
pub fn energy_paused(policy: &FirePolicy, was: bool, stored: Option<&Energy>, options: &Options, kind: Kind) -> bool {
    policy.energy_pause && energy::dry(was, stored, options, fires_on_pulse(kind))
}

/// Whether fire at an explosive thing is held for the car's safety
/// ([`context::holds_fire`]): never under a policy with no `blast_safety`.
pub fn blast_held(policy: &FirePolicy, was: bool, own: Vec2, own_radius: f32, thing: Vec2, blast: Option<f32>) -> bool {
    policy.blast_safety && context::holds_fire(was, own, own_radius, thing, blast)
}

/// What the trigger was asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// [`in_reach`] (true where the policy does not check it).
    pub in_reach: bool,
    /// [`pointing`].
    pub pointing: bool,
    /// [`energy_paused`].
    pub dry: bool,
    /// [`blast_held`].
    pub held: bool,
}

/// The trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pull {
    pub fire: bool,
    /// An accurate pull (`ShootAccurate`): this step's pulse.
    pub accurate: bool,
}

/// The trigger from the facts: held while the policy fires and the target is
/// in reach, the gun on it, the energy there and the car clear of the blast;
/// for a gun that fires only on an accurate pull (`pulse_gun`, [`fires_on_pulse`]) and a
/// policy with a `pulse`, an accurate pull every `pulse` seconds. `pulse_left`
/// is the time to the next one: counted down while firing, 0 otherwise (the
/// first pull is at once).
pub fn pull(policy: &FirePolicy, pulse_gun: bool, pulse_left: &mut f32, dt: f32, facts: Facts) -> Pull {
    let mut out = Pull::default();
    if policy.fire && facts.in_reach && facts.pointing && !facts.dry && !facts.held {
        out.fire = true;
        if let Some(period) = policy.pulse
            && pulse_gun
        {
            *pulse_left -= dt;
            if *pulse_left <= 0.0 {
                out.accurate = true;
                *pulse_left = period;
            }
        }
    } else {
        *pulse_left = 0.0;
    }
    out
}
