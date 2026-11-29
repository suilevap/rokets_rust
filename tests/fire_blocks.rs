//! The shared blocks for acquiring a target, aiming and firing
//! (`ai::fire_blocks`): each policy field on and off, the lead, the reach,
//! the pointing, the hysteresis of the energy pause and of the blast hold.

use bevy::math::Vec2;
use tilerider::ai::fire_blocks::{
    Facts, FirePolicy, Lead, PULSE_SECS, acquire, aim_direction, blast_held, energy_paused, fires_on_pulse, in_reach, lead_point, lead_secs,
    nearest_by, pointing, pull,
};
use tilerider::weapon::model::{Energy, FireRange, Kind, MINIGUN, RAILGUN};

const DT: f32 = 1.0 / 60.0;

fn all_clear() -> Facts {
    Facts { in_reach: true, pointing: true, dry: false, held: false }
}

fn range_east(dispersion: f32) -> FireRange {
    FireRange { from: Vec2::ZERO, direction: 0.0, range: 10.0, dispersion }
}

fn energy_at(current: f32, overloaded: bool) -> Energy {
    let mut e = Energy::default();
    e.current = current;
    e.overloaded = overloaded;
    e
}

#[test]
fn the_two_policies() {
    let enemy = FirePolicy::enemy(0.2, 1.5);
    assert_eq!(enemy.lead, Lead::Seconds(0.2));
    assert_eq!(enemy.accuracy, 1.5);
    assert!(enemy.aim && enemy.fire);
    assert!(!enemy.check_reach && !enemy.barrel_only && !enemy.energy_pause && !enemy.blast_safety);
    assert_eq!(enemy.pulse, None);

    let player = FirePolicy::assist(true, false);
    assert_eq!(player.lead, Lead::BulletSpeed);
    assert_eq!(player.accuracy, 1.0);
    assert!(player.aim && !player.fire);
    assert!(player.check_reach && player.barrel_only && player.energy_pause && player.blast_safety);
    assert_eq!(player.pulse, Some(PULSE_SECS));
    assert!(player.wants_target());
    assert!(!FirePolicy::assist(false, false).wants_target());
}

#[test]
fn nearest_takes_the_first_of_equals_and_ignores_unorderable_keys() {
    let items = [("a", 3.0), ("b", 1.0), ("c", 1.0), ("d", 2.0)];
    assert_eq!(nearest_by(items, |i| i.1).map(|i| i.0), Some("b"));
    assert_eq!(nearest_by(Vec::<(i32, f32)>::new(), |i| i.1), None);
    assert_eq!(nearest_by([1, 2], |_| f32::NAN), None);
}

#[test]
fn acquire_keeps_the_kept_one_and_does_not_look_for_others() {
    let from = Vec2::ZERO;
    let far_and_near = || vec![(1, Vec2::new(9.0, 0.0)), (2, Vec2::new(3.0, 0.0))];
    assert_eq!(acquire(Some(1), || panic!("asked for candidates"), from), Some(1));
    assert_eq!(acquire(None, far_and_near, from), Some(2));
    assert_eq!(acquire::<i32>(None, Vec::new, from), None);
}

#[test]
fn the_lead_by_seconds_by_bullets_or_none() {
    let (from, target, vel) = (Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 4.0));
    assert_eq!(lead_secs(Lead::None, from, target, 20.0), 0.0);
    assert_eq!(lead_secs(Lead::Seconds(-0.5), from, target, 20.0), -0.5);
    assert_eq!(lead_secs(Lead::BulletSpeed, from, target, 20.0), 0.5);
    assert_eq!(lead_secs(Lead::BulletSpeed, from, target, 0.0), 0.0);

    // None: straight at the target.
    assert_eq!(aim_direction(Lead::None, from, target, vel, 20.0), Vec2::X);
    // Bullets: at where the target is 0.5 s on, the same point `lead_point` gives.
    let led = aim_direction(Lead::BulletSpeed, from, target, vel, 20.0);
    assert_eq!(led, (lead_point(from, target, vel, 20.0) - from).normalize_or_zero());
    assert!(led.y > 0.0);
    // A gun whose bullets arrive at once is not led.
    assert_eq!(aim_direction(Lead::BulletSpeed, from, target, vel, 0.0), Vec2::X);
    // Seconds ahead, whatever the gun.
    let ahead = aim_direction(Lead::Seconds(1.0), from, target, vel, 0.0);
    assert_eq!(ahead, Vec2::new(10.0, 4.0).normalize());
    // A target on the gun has no direction.
    assert_eq!(aim_direction(Lead::None, target, target, Vec2::ZERO, 0.0), Vec2::ZERO);
}

#[test]
fn reach_is_a_square_of_the_range_and_open_sight_when_checked() {
    let player = FirePolicy::assist(true, true);
    let enemy = FirePolicy::enemy(0.0, 1.0);
    let from = Vec2::ZERO;
    assert!(in_reach(&player, from, Vec2::new(9.9, 9.9), 10.0, || false));
    assert!(!in_reach(&player, from, Vec2::new(10.1, 0.0), 10.0, || false));
    assert!(!in_reach(&player, from, Vec2::new(3.0, 0.0), 10.0, || true), "a wall between");
    // Not asked about the wall when too far already.
    assert!(!in_reach(&player, from, Vec2::new(30.0, 0.0), 10.0, || panic!("raycast for a far target")));
    // The enemies' policy does not check: sight is their node's.
    assert!(in_reach(&enemy, from, Vec2::new(300.0, 0.0), 10.0, || true));
}

#[test]
fn pointing_scales_the_radius_by_accuracy_and_skips_guns_with_no_barrel() {
    let narrow = range_east(0.1);
    let target = Vec2::new(8.0, 1.0);
    let mut policy = FirePolicy::assist(true, true);
    // 1 unit off the line at 8: the angle is ~0.124; a radius of 0.5 covers ~0.06 more.
    assert!(!pointing(&policy, true, &narrow, target, 0.1));
    assert!(pointing(&policy, true, &narrow, target, 0.5));
    // A bigger accuracy fires at things further off the line.
    policy.accuracy = 5.0;
    assert!(pointing(&policy, true, &narrow, target, 0.1));
    policy.accuracy = 1.0;
    // A gun with no barrel has nothing to point under `barrel_only`...
    assert!(pointing(&policy, false, &narrow, target, 0.1));
    // ... and is asked like any other without it.
    policy.barrel_only = false;
    assert!(!pointing(&policy, false, &narrow, target, 0.1));
    // The range counts too.
    assert!(!pointing(&policy, true, &range_east(7.0), Vec2::new(11.0, 0.0), 0.1));
}

#[test]
fn the_trigger_needs_every_fact_and_the_policy_to_fire() {
    let policy = FirePolicy::assist(true, true);
    let mut left = 0.0;
    assert!(pull(&policy, false, &mut left, DT, all_clear()).fire);
    for off in [
        Facts { in_reach: false, ..all_clear() },
        Facts { pointing: false, ..all_clear() },
        Facts { dry: true, ..all_clear() },
        Facts { held: true, ..all_clear() },
    ] {
        assert!(!pull(&policy, false, &mut left, DT, off).fire, "{off:?}");
    }
    // The player's toggle.
    let no_fire = FirePolicy::assist(true, false);
    assert!(!pull(&no_fire, false, &mut left, DT, all_clear()).fire);
}

#[test]
fn pulses_come_every_period_for_pulse_guns_only_and_start_afresh() {
    let policy = FirePolicy::assist(true, true);
    assert!(fires_on_pulse(Kind::Railgun) && !fires_on_pulse(Kind::Minigun));
    let mut left = 0.0;
    // The first pull is at once, then one every PULSE_SECS.
    assert!(pull(&policy, true, &mut left, DT, all_clear()).accurate);
    assert_eq!(left, PULSE_SECS);
    let mut pulses = 0;
    for _ in 0..60 {
        if pull(&policy, true, &mut left, DT, all_clear()).accurate {
            pulses += 1;
        }
    }
    assert_eq!(pulses, 3, "three pulses in a second");
    // Letting go resets the clock: the next pull is at once.
    assert!(!pull(&policy, true, &mut left, DT, Facts { pointing: false, ..all_clear() }).fire);
    assert_eq!(left, 0.0);
    assert!(pull(&policy, true, &mut left, DT, all_clear()).accurate);
    // A gun that does not fire on a pulse never gets one, and its clock is untouched.
    let mut left = 0.0;
    let out = pull(&policy, false, &mut left, DT, all_clear());
    assert!(out.fire && !out.accurate);
    assert_eq!(left, 0.0);
    // A policy with no pulse never gets one.
    let enemy = FirePolicy::enemy(0.0, 1.0);
    let out = pull(&enemy, true, &mut 0.0, DT, all_clear());
    assert!(out.fire && !out.accurate);
}

#[test]
fn the_energy_pause_has_a_hysteresis_and_is_off_for_enemies() {
    let policy = FirePolicy::assist(true, true);
    let enemy = FirePolicy::enemy(0.0, 1.0);
    let opts = MINIGUN;
    let low = energy_at(0.0, false);
    // Not paused with no store.
    assert!(!energy_paused(&policy, false, None, &opts, Kind::Minigun));
    // Paused when the bar cannot pay a shot; an enemy is not.
    assert!(energy_paused(&policy, false, Some(&low), &opts, Kind::Minigun));
    assert!(!energy_paused(&enemy, false, Some(&low), &opts, Kind::Minigun));
    // Overloaded: paused whatever the level.
    assert!(energy_paused(&policy, false, Some(&energy_at(1.0, true)), &opts, Kind::Minigun));
    // Hysteresis: just over one shot keeps going, but a pause waits for the burst level.
    let one_shot = energy_at(opts.energy.min(1.0) + 0.001, false);
    let burst = tilerider::assist::energy::resume_level(&opts, false);
    assert!(burst > one_shot.current, "a burst needs more than one shot");
    assert!(!energy_paused(&policy, false, Some(&one_shot), &opts, Kind::Minigun));
    assert!(energy_paused(&policy, true, Some(&one_shot), &opts, Kind::Minigun));
    assert!(!energy_paused(&policy, true, Some(&energy_at(burst, false)), &opts, Kind::Minigun));
    // A pulse gun resumes at one shot.
    let rail = RAILGUN;
    let one = energy_at(rail.energy.min(1.0), false);
    assert!(!energy_paused(&policy, true, Some(&one), &rail, Kind::Railgun));
}

#[test]
fn the_blast_hold_has_a_resume_gap_and_is_off_for_enemies() {
    let policy = FirePolicy::assist(true, true);
    let enemy = FirePolicy::enemy(0.0, 1.0);
    let thing = Vec2::ZERO;
    // Safe distance: blast 5 + radius 0.5 + margin 1 = 6.5.
    let at = |d: f32| Vec2::new(d, 0.0);
    assert!(blast_held(&policy, false, at(6.0), 0.5, thing, Some(5.0)));
    assert!(!blast_held(&policy, false, at(7.0), 0.5, thing, Some(5.0)));
    // Holding, it resumes only half a unit farther out.
    assert!(blast_held(&policy, true, at(6.8), 0.5, thing, Some(5.0)));
    assert!(!blast_held(&policy, true, at(7.1), 0.5, thing, Some(5.0)));
    // A thing that does not explode is no danger.
    assert!(!blast_held(&policy, false, at(1.0), 0.5, thing, None));
    // An enemy does not mind.
    assert!(!blast_held(&enemy, false, at(1.0), 0.5, thing, Some(5.0)));
}
