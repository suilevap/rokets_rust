//! Looking ahead through a car's handling (`car::predict`) and keeping off
//! bombs with it (`ai::avoid`).

use bevy::math::Vec2;
use tilerider::ai::avoid::{avoid, outlook};
use tilerider::car::MAX_ANGULAR_VELOCITY;
use tilerider::car::drive::{DriveParams, DriveState};
use tilerider::car::predict::{CarModel, Pose, simulate};
use tilerider::map::nav::Hazard;
use tilerider::units::px;

/// The buggy (`SandBuggy`, scale 0.65) on a map of friction 1.
fn buggy() -> CarModel {
    let (length, width, mass) = (2.03f32, 1.46f32, 2.97);
    CarModel {
        params: DriveParams {
            acceleration_force: px(2048.0),
            max_speed: px(1500.0) * 0.5 * 0.6,
            rotation_acceleration: 0.02,
            mass,
            radius: length / 2.0,
            map_friction: 1.0,
        },
        drive: DriveState::default(),
        mass,
        inertia: mass * (length * length + width * width) / 12.0,
        linear_damping: 0.95,
        angular_damping: 9.0,
        max_angular_velocity: MAX_ANGULAR_VELOCITY,
    }
}

/// Driving right at `speed`.
fn going_right(speed: f32) -> Pose {
    Pose { pos: Vec2::ZERO, angle: 0.0, velocity: Vec2::new(speed, 0.0), angular_velocity: 0.0 }
}

fn open(_: Vec2, _: Vec2) -> bool {
    false
}

#[test]
fn a_car_pushed_ahead_goes_ahead_and_one_let_go_slows() {
    let model = buggy();
    let end = simulate(&model, Pose::default(), Vec2::X, 60, |_, _| true);
    assert!(end.pos.x > 1.0 && end.pos.y.abs() < 0.2, "{end:?}");
    assert!(end.velocity.x > 2.0, "{end:?}");
    let coasting = simulate(&model, going_right(8.0), Vec2::ZERO, 30, |_, _| true);
    assert!(coasting.velocity.x < 8.0, "{coasting:?}");
}

#[test]
fn a_held_stick_is_run_step_by_step_and_can_stop_early() {
    let mut seen = 0;
    simulate(&buggy(), Pose::default(), Vec2::X, 20, |i, _| {
        seen = i + 1;
        i < 9
    });
    assert_eq!(seen, 10);
}

#[test]
fn with_no_bomb_near_the_path_stick_is_kept() {
    let model = buggy();
    let far = [Hazard { at: Vec2::new(-30.0, 0.0), radius: 0.4 }];
    assert_eq!(avoid(&model, going_right(8.0), Vec2::X, &far, 1.73, &open), Vec2::X);
    assert_eq!(avoid(&model, going_right(8.0), Vec2::X, &[], 1.73, &open), Vec2::X);
}

#[test]
fn a_car_heading_for_a_bomb_takes_a_stick_that_misses_it() {
    let model = buggy();
    let start = going_right(8.0);
    let bomb = [Hazard { at: Vec2::new(7.0, 0.3), radius: 0.4 }];
    let straight = outlook(&model, start, Vec2::X, &bomb, 1.73, &open);
    assert!(straight.hit_at.is_some(), "straight on hits it: {straight:?}");
    let stick = avoid(&model, start, Vec2::X, &bomb, 1.73, &open);
    assert_ne!(stick, Vec2::X);
    let chosen = outlook(&model, start, stick, &bomb, 1.73, &open);
    assert!(chosen.hit_at.is_none(), "{stick:?}: {chosen:?}");
}

#[test]
fn a_wall_counts_as_a_hit() {
    let model = buggy();
    let wall_ahead = |a: Vec2, b: Vec2| a.x < 3.0 && b.x >= 3.0;
    let bomb = [Hazard { at: Vec2::new(30.0, 0.0), radius: 0.4 }];
    let o = outlook(&model, going_right(8.0), Vec2::X, &bomb, 1.73, &wall_ahead);
    assert!(o.hit_at.is_some(), "{o:?}");
}
