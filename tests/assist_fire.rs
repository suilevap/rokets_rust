//! The Smart player's gun as a reflex of the brain (`docs/plans/AI_COMPOSITION.md`,
//! step 6): `FireReflex` aims and fires at the target the assist chose, every
//! fixed step, beside the order lanes, writing through `carry_out_player`.
//!
//! The pure step first (over a `Scene`), then the real chain in an app
//! (`common/smart.rs`): frames with no fixed step, several steps in a frame, a
//! hand on the trigger or the stick, the trigger's owner. The reflex beside a
//! go-to, a grab and a boost is in `assist_goto.rs`, `assist_magnet.rs` and
//! `assist_boost.rs`.

use bevy::math::Vec2;
use bevy::prelude::*;
use tilerider::ai::nodes::reflex::{Scene, step};
use tilerider::ai::player::{AimTarget, EnergyView, GunView, ReflexState};
use tilerider::ai::Orders;
use tilerider::assist::PlayerCommand;
use tilerider::explosion::Health;
use tilerider::weapon::model::{FireRange, HAMMER, Kind, MINIGUN, RAILGUN};

#[path = "common/smart.rs"]
mod smart;
use smart::{DT, Hands, app, brain, car_at, command, intent, player, point, run, smart_app, weapon};
use tilerider::settings::ControlScheme;

fn id(n: u32) -> Entity {
    Entity::from_raw_u32(n).expect("an entity")
}

// ---- the step (plain numbers) ----

fn scene(target: Option<Vec2>) -> Scene {
    let options = MINIGUN;
    Scene {
        pos: Vec2::ZERO,
        radius: 1.0,
        gun: GunView { at: Vec2::ZERO, kind: Kind::Minigun, options },
        // The gun points east.
        fire_range: FireRange { from: Vec2::ZERO, direction: 0.0, range: options.range, dispersion: options.dispersion },
        target: target.map(|pos| AimTarget { entity: id(1), pos, vel: Vec2::ZERO, radius: 1.0, blast: None }),
        energy: None,
        auto_aim: true,
        auto_fire: true,
        off: false,
        dt: DT,
    }
}

fn never(_: Vec2, _: Vec2) -> bool {
    false
}

#[test]
fn with_no_target_nothing_is_written_and_the_pulse_starts_afresh() {
    let mut state = ReflexState { pulse: 0.2, ..default() };
    assert_eq!(step(&mut state, &scene(None), never), Orders::default());
    assert_eq!(state.pulse, 0.0);
}

#[test]
fn a_target_in_line_is_aimed_at_with_the_camera_and_fired_at() {
    let mut state = ReflexState::default();
    let orders = step(&mut state, &scene(Some(Vec2::new(10.0, 0.0))), never);
    assert!(orders.aim_dir.is_some_and(|a| (a - Vec2::X).length() < 1e-6));
    assert!(orders.look.is_some_and(|l| l.x > 0.0 && l.length() <= 1.0));
    assert!(orders.held && !orders.accurate && !orders.fire, "the trigger held, no accurate pull: a Minigun's");
}

#[test]
fn a_target_the_gun_is_not_on_is_aimed_at_and_not_fired_at() {
    let mut state = ReflexState::default();
    let orders = step(&mut state, &scene(Some(Vec2::new(0.0, 10.0))), never);
    assert!(orders.aim_dir.is_some_and(|a| (a - Vec2::Y).length() < 1e-6));
    assert!(!orders.held);
}

#[test]
fn the_toggles_switch_the_aim_and_the_trigger_apart() {
    let mut state = ReflexState::default();
    let mut s = scene(Some(Vec2::new(10.0, 0.0)));
    s.auto_aim = false;
    let orders = step(&mut state, &s, never);
    assert_eq!((orders.aim_dir, orders.look, orders.held), (None, None, true), "no aim, the trigger still");
    s.auto_aim = true;
    s.auto_fire = false;
    let orders = step(&mut state, &s, never);
    assert!(orders.aim_dir.is_some() && !orders.held);
}

#[test]
fn a_target_on_the_gun_has_no_direction_to_aim() {
    let mut state = ReflexState::default();
    let orders = step(&mut state, &scene(Some(Vec2::ZERO)), never);
    assert_eq!((orders.aim_dir, orders.look), (None, None));
}

#[test]
fn a_wall_is_asked_for_only_when_the_target_is_in_range() {
    let mut state = ReflexState::default();
    // In range, a wall: no shot.
    let orders = step(&mut state, &scene(Some(Vec2::new(10.0, 0.0))), |_, _| true);
    assert!(!orders.held && orders.aim_dir.is_some(), "aimed, not fired");
    // Out of range: the wall is not even asked.
    let orders = step(&mut state, &scene(Some(Vec2::new(40.0, 0.0))), |_, _| panic!("asked for the wall"));
    assert!(!orders.held);
}

#[test]
fn the_hammer_and_a_car_nobody_drives_are_left_alone_and_keep_their_state() {
    let mut state = ReflexState { dry: true, too_close: true, pulse: 0.1 };
    let mut hammer = scene(Some(Vec2::new(10.0, 0.0)));
    hammer.gun = GunView { kind: Kind::Hammer, options: HAMMER, ..hammer.gun };
    assert_eq!(step(&mut state, &hammer, never), Orders::default());
    let mut off = scene(Some(Vec2::new(10.0, 0.0)));
    off.off = true;
    assert_eq!(step(&mut state, &off, never), Orders::default());
    assert_eq!(state, ReflexState { dry: true, too_close: true, pulse: 0.1 }, "as the old system left them");
}

#[test]
fn an_empty_store_pauses_the_trigger_until_it_holds_a_burst() {
    let mut state = ReflexState::default();
    let mut s = scene(Some(Vec2::new(10.0, 0.0)));
    s.energy = Some(EnergyView { level: 0.0, overloaded: false });
    let orders = step(&mut state, &s, never);
    assert!(state.dry && !orders.held && orders.aim_dir.is_some(), "paused, the aim stays");
    // Enough for one shot but not to resume: still paused (the hysteresis).
    let (cost, resume) = (tilerider::assist::energy::shot_cost(&MINIGUN), tilerider::assist::energy::resume_level(&MINIGUN, false));
    s.energy = Some(EnergyView { level: (cost + resume) / 2.0, overloaded: false });
    assert!(!step(&mut state, &s, never).held && state.dry);
    s.energy = Some(EnergyView { level: resume, overloaded: false });
    assert!(step(&mut state, &s, never).held && !state.dry);
    // The pause is judged with no target too.
    s.target = None;
    s.energy = Some(EnergyView { level: 0.0, overloaded: false });
    step(&mut state, &s, never);
    assert!(state.dry);
}

#[test]
fn an_explosive_target_is_not_fired_at_from_inside_its_blast() {
    let mut state = ReflexState::default();
    let mut s = scene(Some(Vec2::new(6.0, 0.0)));
    s.target.as_mut().unwrap().blast = Some(5.0);
    let orders = step(&mut state, &s, never);
    assert!(state.too_close && !orders.held && orders.aim_dir.is_some(), "6 off, 5 + 1 + 1 clear needed: held, aimed");
    s.target.as_mut().unwrap().pos = Vec2::new(10.0, 0.0);
    assert!(step(&mut state, &s, never).held && !state.too_close, "clear");
    // A target that is gone lets the hold go.
    state.too_close = true;
    s.target = None;
    step(&mut state, &s, never);
    assert!(!state.too_close);
}

#[test]
fn a_pulse_gun_pulses_at_once_then_on_the_beat_and_a_minigun_never() {
    let mut s = scene(Some(Vec2::new(10.0, 0.0)));
    s.gun = GunView { kind: Kind::Railgun, options: RAILGUN, ..s.gun };
    s.fire_range.dispersion = 0.0;
    let mut state = ReflexState::default();
    let pulses: Vec<usize> = (0..60).filter(|_| step(&mut state, &s, never).accurate).collect();
    // At once, then every PULSE_SECS: 60 steps of 1/60 s are three pulses and a bit.
    assert!((3..=4).contains(&pulses.len()), "{pulses:?}");
    let mut minigun = ReflexState::default();
    let plain = scene(Some(Vec2::new(10.0, 0.0)));
    assert!((0..60).all(|_| !step(&mut minigun, &plain, never).accurate));
}

// ---- the real chain: frames with no fixed step, several steps in a frame ----

/// An app with the player and a locked enemy straight ahead north, the gun
/// pointing at it; `hz` is the fixed step.
fn locked(hz: f64, kind: Kind) -> (App, Entity, Entity) {
    let mut app = app(ControlScheme::Smart, hz);
    let car = player(&mut app, Some(weapon(kind, if kind == Kind::Railgun { RAILGUN } else { MINIGUN })));
    let enemy = car_at(&mut app, 1, Vec2::new(0.0, 10.0));
    command(&mut app, car, PlayerCommand::LockTarget(enemy));
    point(&mut app, car, std::f32::consts::FRAC_PI_2);
    (app, car, enemy)
}

#[test]
fn at_30_hz_the_aim_the_camera_and_the_trigger_do_not_flicker_in_the_frames_between_steps() {
    // A frame is 1/60 s: every other frame has no fixed step, and the devices
    // zero the aim, the lean and the trigger at the start of each.
    let (mut app, car, _) = locked(30.0, Kind::Minigun);
    for _ in 0..4 {
        app.update();
    }
    let mut steps = 0;
    for frame in 0..40 {
        let before = seen_len(&app);
        app.update();
        steps += seen_len(&app) - before;
        let i = intent(&app, car);
        assert!((i.aim_dir - Vec2::Y).length() < 1e-4, "frame {frame}: aim {:?}", i.aim_dir);
        assert!(i.look.y > 0.5, "frame {frame}: the camera leans along it: {:?}", i.look);
        assert!(i.fire, "frame {frame}: the trigger");
    }
    assert!((19..=21).contains(&steps), "half the frames have a step: {steps}");
}

fn seen_len(app: &App) -> usize {
    app.world().resource::<smart::Gun>().0.len()
}

#[test]
fn at_30_hz_the_gun_sees_the_same_in_every_step_as_at_60() {
    let at = |hz: f64| {
        let (mut app, _, _) = locked(hz, Kind::Minigun);
        run(&mut app, 60)
    };
    for hz in [30.0, 60.0] {
        let log = at(hz);
        assert!(!log.is_empty() && log.iter().all(|s| s.fire && (s.aim - Vec2::Y).length() < 1e-4), "{hz} Hz: {log:?}");
    }
}

#[test]
fn at_30_hz_the_pulse_beat_is_counted_in_fixed_steps() {
    let (mut app, _, _) = locked(30.0, Kind::Railgun);
    let log = run(&mut app, 180);
    let pulses: Vec<usize> = log.iter().enumerate().filter(|(_, s)| s.accurate).map(|(i, _)| i).collect();
    // Three seconds, a pulse every 0.3 s (nine steps), the first at once.
    assert!((9..=11).contains(&pulses.len()), "{pulses:?}");
    assert!(pulses.windows(2).all(|w| (8..=10).contains(&(w[1] - w[0]))), "{pulses:?}");
}

#[test]
fn the_brain_lowers_the_trigger_it_raised_in_the_step_the_target_goes_even_with_two_steps_to_a_frame() {
    // 120 Hz: two fixed steps in each frame; the trigger put back at the start
    // of the frame (for the frames with no step) must not outlive the target.
    let (mut app, car, enemy) = locked(120.0, Kind::Minigun);
    let log = run(&mut app, 6);
    assert!(log.len() >= 10 && log.iter().all(|s| s.fire), "firing: {log:?}");
    app.world_mut().get_mut::<Health>(enemy).unwrap().hp = 0;
    let log = run(&mut app, 1);
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|s| !s.fire), "the dead target is not fired at in the next step: {log:?}");
    assert!(!intent(&app, car).fire);
}

#[test]
fn a_hand_on_the_trigger_is_never_lowered() {
    let (mut app, car, enemy) = locked(60.0, Kind::Minigun);
    run(&mut app, 3);
    app.world_mut().resource_mut::<Hands>().fire = true;
    app.world_mut().get_mut::<Health>(enemy).unwrap().hp = 0;
    let log = run(&mut app, 5);
    assert!(log.iter().all(|s| s.fire), "the player's own trigger stays: {log:?}");
    assert!(intent(&app, car).fire);
    // And let go, it is let go.
    app.world_mut().resource_mut::<Hands>().fire = false;
    assert!(run(&mut app, 3).iter().all(|s| !s.fire));
}

#[test]
fn the_aim_of_the_brain_wins_over_a_hands_and_is_not_masked_by_the_stick() {
    let (mut app, car, _) = locked(60.0, Kind::Minigun);
    *app.world_mut().resource_mut::<Hands>() = Hands { stick: Vec2::new(1.0, 0.0), aim: Vec2::X, ..default() };
    let log = run(&mut app, 5);
    assert!(log.iter().all(|s| (s.aim - Vec2::Y).length() < 1e-4 && s.fire), "aim and fire go on under the stick: {log:?}");
    assert_eq!(intent(&app, car).move_dir, Vec2::X, "and the stick is the hand's");
}

#[test]
fn a_target_that_is_gone_leaves_the_aim_to_the_devices() {
    let (mut app, _, enemy) = locked(60.0, Kind::Minigun);
    run(&mut app, 3);
    app.world_mut().despawn(enemy);
    app.world_mut().resource_mut::<Hands>().aim = Vec2::X;
    let log = run(&mut app, 3);
    assert!(log.iter().all(|s| s.aim == Vec2::X && !s.fire), "{log:?}");
}

#[test]
fn the_camera_does_not_lean_to_the_target_while_the_gadget_button_is_down() {
    let (mut app, car, _) = locked(60.0, Kind::Minigun);
    app.world_mut().resource_mut::<Hands>().gadget = true;
    run(&mut app, 3);
    let i = intent(&app, car);
    assert_eq!(i.look, Vec2::ZERO, "the gadget's aim is what the camera looks along");
    assert!((i.aim_dir - Vec2::Y).length() < 1e-4 && i.fire, "the gun goes on");
}

#[test]
fn a_dead_car_writes_nothing_and_a_car_with_no_gun_has_no_reflex() {
    let (mut app, car, _) = locked(60.0, Kind::Minigun);
    run(&mut app, 3);
    app.world_mut().get_mut::<Health>(car).unwrap().hp = 0;
    let log = run(&mut app, 3);
    assert!(log.iter().all(|s| !s.fire && s.aim == Vec2::ZERO), "{log:?}");

    let mut app = smart_app();
    let car = player(&mut app, None);
    let _enemy = car_at(&mut app, 1, Vec2::new(0.0, 5.0));
    run(&mut app, 3);
    assert_eq!(intent(&app, car), Default::default());
    assert!(app.world().get::<Orders>(car).is_none(), "nothing to do: no orders written");
    assert!(brain(&app, car).player.gun.is_none());
}
