//! The Smart scheme's hand on the magnet: taps on boxes and ground, the grab
//! and drop as orders of the player's (`OrderKind::GrabCargo`, `MoveCargo`,
//! `Player`, `Replace`) that the player's brain carries out over several
//! steps (`ai::nodes::hand`), the wait for the car to come in reach, and what
//! ends them (`docs/plans/AI_COMPOSITION.md`, step 5b).
//!
//! The job's rules are tested as plain numbers (`hand::step`, against a
//! simulated magnet that answers the intent as `gadget::use_magnets` does, as
//! `tests/ai_cargo.rs` has it). The rest is the real chain, as in
//! `tests/assist_goto.rs`: `sync_assist` gives the car its brain and tree, the
//! assist's commands give the orders, and `apply_orders`, the gather, the
//! `player_ai` tree, `carry_out_player` and `finish_orders` carry them out
//! over a car that moves as its stick says and a magnet that links what is
//! released over a cargo it has found (the real `Magnet`, linked through
//! `ApplyGadget`); only the devices (what a hand pushes) are the test's.

use std::time::Duration;

use avian2d::prelude::*;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::{BehaviorPlugin, BehaviorSystems};
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::nodes::hand::{Aim, DROP_SLACK, Finish, Handling, Job, PENDING_SECS, Phase, RELEASE_SECS, Scene, Spot, step};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::player::{PlayerBrainPlugin, PlayerBrainSystems, cancel_on_manual};
use tilerider::ai::trees::player_ai;
use tilerider::ai::{
    AiBlackboard, GiveOrder, MagnetState, Order, OrderCommand, OrderEnded, OrderId, OrderIds, OrderKind, OrderMode, OrderOutcome, OrderQueue,
    OrderResumed, OrderSource, OrderSuspended, OrderSystems, gather_blackboards, gather_things, tick_mode,
};
use tilerider::assist::magnet::{CargoOrder, cargo_order};
use tilerider::assist::tap::{Pick, tap_pick};
use tilerider::assist::{Assist, AssistPlugin, AssistSystems, Commanded, PlayerCommand, Tapped};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, NoInput, PlayerIntent};
use tilerider::explosion::{Explosion, Health};
use tilerider::game::LoadedMap;
use tilerider::gadget::apply::{ApplyGadget, apply_to_magnets};
use tilerider::gadget::handling::{HOLD_MAX, HOLD_MIN, NEAR};
use tilerider::gadget::{CHARGE, Linkable, Magnet, REACH};
use tilerider::map::grid::MapGrid;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::sound::PlaySound;
use tilerider::units::CellSize;
use tilerider::weapon::Weapon;
use tilerider::weapon::model::{Kind, MINIGUN};
use rand::SeedableRng;
use rand::rngs::SmallRng;

const DT: f32 = 1.0 / 60.0;
/// How fast the dragged cargo follows the aim, units a second.
const DRAG_SPEED: f32 = 4.0;
/// How fast a full stick drives the car, units a second.
const SPEED: f32 = 6.0;

fn id(n: u32) -> Entity {
    Entity::from_raw_u32(n).expect("an entity")
}

const CARGO: u32 = 11;

fn drop_job(at: Vec2) -> Job {
    Job::Drop { at, radius: DROP_SLACK }
}

// ---- the tap's pick (plain numbers) ----

#[test]
fn a_tap_points_at_the_nearest_enemy_or_thing_and_the_gun_wins_a_tie() {
    let enemies = [(id(1), Vec2::new(5.0, 0.0))];
    let things = [(id(2), Vec2::new(3.0, 0.0)), (id(3), Vec2::new(20.0, 0.0))];
    assert_eq!(tap_pick(enemies, things, Vec2::new(3.2, 0.0), 1.5), Pick::Thing(id(2)));
    assert_eq!(tap_pick(enemies, things, Vec2::new(4.8, 0.0), 1.5), Pick::Enemy(id(1)));
    assert_eq!(tap_pick(enemies, things, Vec2::new(4.0, 0.0), 1.5), Pick::Enemy(id(1)), "equally near: the enemy");
    assert_eq!(tap_pick(enemies, things, Vec2::new(10.0, 0.0), 1.5), Pick::None);
    assert_eq!(tap_pick([], [], Vec2::ZERO, 1.5), Pick::None);
}

// ---- a job against a simulated magnet (plain numbers) ----

/// The car, the cargo and the magnet answering the intent the job writes.
struct Sim {
    job: Handling,
    car: Vec2,
    cargo: Vec2,
    towing: bool,
    /// The magnet can find the cargo (it is in the ray).
    finds: bool,
    /// Something else is what the magnet finds.
    finds_other: bool,
    gone: bool,
    wall: bool,
    manual: bool,
    time: f32,
    // the magnet
    held: f32,
    active: bool,
    dragging: bool,
    candidate: bool,
    // what the job wrote
    button: bool,
    aim: Vec2,
    cancels: usize,
    released_at: Vec<f32>,
    held_since: Option<f32>,
    ended: Option<Finish>,
}

impl Sim {
    fn new(job: Job, car: Vec2, cargo: Vec2) -> Sim {
        Sim {
            job: Handling::new(job),
            car,
            cargo,
            towing: false,
            finds: true,
            finds_other: false,
            gone: false,
            wall: false,
            manual: false,
            time: 0.0,
            held: 0.0,
            active: false,
            dragging: false,
            candidate: false,
            button: false,
            aim: Vec2::ZERO,
            cancels: 0,
            released_at: Vec::new(),
            held_since: None,
            ended: None,
        }
    }

    fn tick(&mut self) {
        self.time += DT;
        if self.ended.is_some() {
            return;
        }
        let spot = Spot { pos: self.cargo, radius: 0.5 };
        let scene = Scene {
            from: self.car,
            towing: self.towing.then_some(id(CARGO)),
            candidate: if self.candidate {
                Some(if self.finds_other { id(99) } else { id(CARGO) })
            } else {
                None
            },
            cargo: match self.job.job {
                Job::Grab(_) => (!self.gone).then_some(spot),
                Job::Drop { .. } => (self.towing && !self.gone).then_some(spot),
            },
            in_sight: !self.wall,
            manual: self.manual,
            dt: DT,
        };
        let out = step(&mut self.job, &scene);
        if let Some(hold) = out.hold {
            self.button = hold;
        }
        match out.aim {
            Some(Aim::Dir(d)) => self.aim = self.car + d * REACH,
            Some(Aim::At(p)) => self.aim = p,
            None => {}
        }
        if out.cancel {
            self.cancels += 1;
            self.button = false;
            self.towing = false;
            self.held = 0.0;
            self.active = false;
            self.dragging = false;
            self.candidate = false;
            self.held_since = None;
        }
        if out.finished.is_some() {
            self.ended = out.finished;
        }
        self.work_the_magnet();
    }

    /// `gadget::use_magnets`, the part the intent reaches.
    fn work_the_magnet(&mut self) {
        if self.manual {
            return;
        }
        if self.button {
            self.held += DT;
            if self.held < CHARGE {
                return;
            }
            if !self.active {
                self.active = true;
                self.dragging = self.towing;
                self.held_since.get_or_insert(self.time);
            }
            if self.dragging {
                let to = (self.aim.clamp_length_max(f32::MAX) - self.cargo).clamp_length_max(DRAG_SPEED * DT);
                self.cargo += to;
            } else {
                let to = self.cargo - self.car;
                self.candidate = (self.finds || self.finds_other) && !self.gone && to.length() <= REACH;
            }
        } else {
            if self.held >= CHARGE && self.active {
                self.towing = self.candidate && !self.dragging && !self.gone;
                self.released_at.push(self.time);
            }
            self.held = 0.0;
            self.active = false;
            self.dragging = false;
            self.candidate = false;
            self.held_since = None;
        }
    }

    fn run(&mut self, secs: f32) {
        for _ in 0..(secs / DT).ceil() as usize {
            self.tick();
        }
    }
}

#[test]
fn a_grab_in_reach_holds_the_button_a_second_then_lets_go_and_has_the_cargo() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(5.0, 0.0));
    sim.run(0.1);
    assert!(sim.button, "the button is down at once");
    assert!(sim.aim.distance(Vec2::new(REACH, 0.0)) < 1e-4, "aimed a unit way at the cargo: {:?}", sim.aim);
    sim.run(3.0);
    assert_eq!(sim.ended, Some(Finish::Done));
    assert!(sim.towing);
    assert_eq!(sim.released_at.len(), 1, "let go once");
    assert!(sim.released_at[0] >= HOLD_MIN, "held at least {HOLD_MIN} s, let go at {}", sim.released_at[0]);
    assert_eq!(sim.cancels, 0);
}

#[test]
fn a_grab_out_of_reach_waits_for_the_car_to_come_and_then_goes() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(NEAR + 3.0, 0.0));
    sim.run(2.0);
    assert!(!sim.button && sim.ended.is_none(), "pending, the button untouched");
    assert_eq!(sim.job.phase, Phase::Waiting);
    // The player drives in range.
    sim.car = Vec2::new(4.0, 0.0);
    sim.run(3.0);
    assert_eq!(sim.ended, Some(Finish::Done));
    assert!(sim.towing);
}

#[test]
fn a_request_out_of_reach_times_out() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(30.0, 0.0));
    sim.run(PENDING_SECS - 0.5);
    assert_eq!(sim.ended, None);
    sim.run(1.0);
    assert_eq!(sim.ended, Some(Finish::TimedOut));
    assert!(!sim.button);
    assert_eq!(sim.cancels, 0, "nothing was held, nothing to cancel");
}

#[test]
fn a_wall_between_keeps_a_grab_pending() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(4.0, 0.0));
    sim.wall = true;
    sim.run(3.0);
    assert!(!sim.button && sim.ended.is_none());
    sim.wall = false;
    sim.run(3.0);
    assert_eq!(sim.ended, Some(Finish::Done));
}

#[test]
fn a_magnet_that_finds_nothing_is_held_five_seconds_then_cancelled() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(4.0, 0.0));
    sim.finds = false;
    sim.run(HOLD_MAX - 0.5);
    assert!(sim.button && sim.ended.is_none());
    sim.run(1.0);
    assert_eq!(sim.ended, Some(Finish::Failed));
    assert_eq!(sim.cancels, 1);
    assert!(!sim.button);
}

#[test]
fn a_grab_does_not_let_go_at_something_else_in_the_way() {
    // The AI lets go at any candidate; the hand waits for the cargo.
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(4.0, 0.0));
    sim.finds = false;
    sim.finds_other = true;
    sim.run(HOLD_MAX - 0.5);
    assert!(sim.button, "still holding");
    assert!(!sim.towing);
    sim.run(1.0);
    assert_eq!(sim.ended, Some(Finish::Failed));
}

#[test]
fn a_cargo_that_vanishes_while_held_cancels_the_gadget() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(4.0, 0.0));
    sim.finds = false;
    sim.run(0.5);
    assert!(sim.button);
    sim.gone = true;
    sim.run(0.1);
    assert_eq!(sim.ended, Some(Finish::Gone));
    assert_eq!(sim.cancels, 1);
}

#[test]
fn a_hand_on_the_button_is_left_alone() {
    let mut sim = Sim::new(Job::Grab(id(CARGO)), Vec2::ZERO, Vec2::new(4.0, 0.0));
    sim.manual = true;
    sim.run(2.0);
    assert!(!sim.button && sim.ended.is_none() && sim.cancels == 0, "the hand wrote nothing");
    // The player grabbed it by hand: the job is done.
    sim.towing = true;
    sim.run(0.1);
    assert_eq!(sim.ended, Some(Finish::Done));
}

#[test]
fn a_drop_drags_the_cargo_over_the_point_and_lets_it_go_there() {
    let point = Vec2::new(6.0, 2.0);
    let mut sim = Sim::new(drop_job(point), Vec2::ZERO, Vec2::new(1.0, 0.0));
    sim.towing = true;
    sim.run(0.1);
    assert!(sim.button);
    assert_eq!(sim.aim, point, "the drag aims at the point itself");
    sim.run(8.0);
    assert_eq!(sim.ended, Some(Finish::Done));
    assert!(!sim.towing, "dropped");
    assert!(sim.cargo.distance(point) < 0.5 + DROP_SLACK, "dropped near the point, at {:?}", sim.cargo);
    assert!(sim.released_at[0] >= HOLD_MIN);
    assert_eq!(sim.cancels, 0);
}

#[test]
fn a_drop_point_out_of_reach_waits_then_times_out() {
    let mut sim = Sim::new(drop_job(Vec2::new(30.0, 0.0)), Vec2::ZERO, Vec2::new(1.0, 0.0));
    sim.towing = true;
    sim.run(3.0);
    assert!(!sim.button && sim.ended.is_none(), "the cargo is not touched");
    sim.run(PENDING_SECS);
    assert_eq!(sim.ended, Some(Finish::TimedOut));
    assert!(sim.towing, "what is on the rope stays");
}

#[test]
fn a_drop_holds_five_seconds_at_most_if_the_cargo_cannot_get_there() {
    let mut sim = Sim::new(drop_job(Vec2::new(6.0, 0.0)), Vec2::ZERO, Vec2::new(1.0, 0.0));
    sim.towing = true;
    // The cargo is stuck.
    for _ in 0..(HOLD_MAX / DT) as usize + 5 {
        sim.cargo = Vec2::new(1.0, 0.0);
        sim.tick();
    }
    assert!(!sim.towing, "let go after at most {HOLD_MAX} s");
    assert_eq!(sim.job.phase, Phase::Releasing);
}

#[test]
fn a_rope_that_breaks_during_a_drop_ends_it() {
    let mut sim = Sim::new(drop_job(Vec2::new(6.0, 0.0)), Vec2::ZERO, Vec2::new(1.0, 0.0));
    sim.towing = true;
    sim.run(0.5);
    sim.towing = false;
    sim.run(0.1);
    assert_eq!(sim.ended, Some(Finish::Gone));
    assert_eq!(sim.cancels, 1);
}

#[test]
fn a_drop_within_the_orders_own_radius_of_the_point_lets_go_there() {
    // The order's radius (the AI's `R`) is on top of the cargo's own.
    let point = Vec2::new(6.0, 0.0);
    let near = Vec2::new(6.0 - 0.5 - 2.9, 0.0);
    let mut wide = Sim::new(Job::Drop { at: point, radius: 3.0 }, Vec2::ZERO, near);
    let mut narrow = Sim::new(Job::Drop { at: point, radius: 1.0 }, Vec2::ZERO, near);
    for sim in [&mut wide, &mut narrow] {
        sim.towing = true;
        // The cargo is stuck where it is.
        for _ in 0..((HOLD_MIN + 0.3) / DT) as usize {
            sim.cargo = near;
            sim.tick();
        }
    }
    assert!(!wide.towing, "within 3 of the point: let go after the first second");
    assert!(narrow.towing, "not within 1: still dragging");
}

#[test]
fn a_release_the_magnet_never_shows_fails_after_a_moment() {
    let mut h = Handling::new(Job::Grab(id(CARGO)));
    let scene = |candidate| Scene {
        from: Vec2::ZERO,
        towing: None,
        candidate,
        cargo: Some(Spot { pos: Vec2::new(4.0, 0.0), radius: 0.5 }),
        in_sight: true,
        manual: false,
        dt: 0.25,
    };
    // Held for a second with the cargo found, then let go.
    let mut last = step(&mut h, &scene(Some(id(CARGO))));
    for _ in 0..4 {
        last = step(&mut h, &scene(Some(id(CARGO))));
    }
    assert_eq!(h.phase, Phase::Releasing);
    assert_eq!(last.hold, Some(false));
    let mut ended = None;
    for _ in 0..((RELEASE_SECS / 0.25) as usize + 2) {
        ended = step(&mut h, &scene(None)).finished.or(ended);
    }
    assert_eq!(ended, Some(Finish::Failed));
}

#[test]
fn a_hand_on_the_button_freezes_the_job_but_a_job_done_is_still_noticed() {
    // The pending clock does not run under a hand.
    let mut h = Handling::new(Job::Grab(id(CARGO)));
    let far = |manual| Scene {
        from: Vec2::ZERO,
        towing: None,
        candidate: None,
        cargo: Some(Spot { pos: Vec2::new(30.0, 0.0), radius: 0.5 }),
        in_sight: true,
        manual,
        dt: 1.0,
    };
    for _ in 0..(PENDING_SECS as usize + 5) {
        assert_eq!(step(&mut h, &far(true)), Default::default());
    }
    assert_eq!(step(&mut h, &far(false)).finished, None, "the clock starts again from where it was");
}

// ---- the hand in an app: the real chain, a magnet that answers ----

/// What a hand pushes this frame (nothing, unless a test says).
#[derive(Resource, Default)]
struct Pushed {
    stick: Vec2,
    /// A device holds the gadget's button, aiming at this point.
    gadget: Option<Vec2>,
}

/// Every `OrderEnded` the game wrote, kept (a message lives two frames).
#[derive(Resource, Default)]
struct Outcomes(Vec<(OrderId, OrderOutcome)>);

/// The steps run, for the time of a release.
#[derive(Resource, Default)]
struct Clock(f32);

/// The magnet's button, as `gadget::use_magnets` answers it for what the
/// real `Magnet` does not do here: the button held past its charge shoots it
/// out, a ray along the aim finds a cargo, letting go links it (through
/// `ApplyGadget`, the real `Magnet`'s own link), holding again drags it,
/// letting go drops it, a cancel lets it go.
#[derive(Component, Default)]
struct Hook {
    held: f32,
    active: bool,
    dragging: bool,
    found: Option<Entity>,
    /// How many times the gadget was cancelled.
    cancels: usize,
    /// When the button was let go over something found or dragged.
    released_at: Vec<f32>,
}

/// A frame as the devices leave it: the stick and the gadget's button are
/// what a hand pushes.
fn devices(pushed: Res<Pushed>, mut cars: Query<&mut PlayerIntent, With<LocalPlayer>>) {
    for mut intent in &mut cars {
        intent.move_dir = pushed.stick;
        intent.gadget = pushed.gadget.is_some();
        intent.gadget_at = pushed.gadget;
        intent.gadget_dir = None;
        intent.look = Vec2::ZERO;
        // No hand on the gun.
        intent.fire = false;
        intent.aim_dir = Vec2::ZERO;
    }
}

/// The car drives as its stick says.
fn physics(mut cars: Query<(&PlayerIntent, &mut LinearVelocity), With<LocalPlayer>>) {
    for (intent, mut velocity) in &mut cars {
        velocity.0 = intent.move_dir * SPEED;
    }
}

fn keep_outcomes(mut ended: MessageReader<OrderEnded>, mut kept: ResMut<Outcomes>) {
    kept.0.extend(ended.read().map(|e| (e.id, e.outcome)));
}

fn tick_clock(mut clock: ResMut<Clock>) {
    clock.0 += DT;
}

/// The magnet's part of the fixed step, after the brain wrote the intent.
#[allow(clippy::type_complexity)]
fn work_the_magnet(
    clock: Res<Clock>,
    mut cars: Query<(Entity, &mut PlayerIntent, &mut Hook, &Position, &Magnet)>,
    mut crates: Query<(Entity, &mut Position, &Collider), (With<Linkable>, Without<Hook>)>,
    mut apply: MessageWriter<ApplyGadget>,
) {
    for (car, mut intent, mut hook, pos, magnet) in &mut cars {
        let at = pos.0;
        if std::mem::take(&mut intent.gadget_cancel) {
            hook.cancels += 1;
            if magnet.towing().is_some() {
                // Another application lets go of what is on the rope.
                apply.write(ApplyGadget { car, at: at + Vec2::X });
            }
            *hook = Hook { cancels: hook.cancels, released_at: std::mem::take(&mut hook.released_at), ..Hook::default() };
            continue;
        }
        if intent.gadget {
            hook.held += DT;
            if hook.held < CHARGE {
                continue;
            }
            if !hook.active {
                hook.active = true;
                hook.dragging = magnet.towing().is_some();
            }
            let aim = intent.gadget_at.or(intent.gadget_dir.map(|d| at + d * REACH)).unwrap_or(at + Vec2::X * REACH);
            let target = at + (aim - at).clamp_length_max(REACH);
            if hook.dragging {
                // The car stands while it drags.
                intent.move_dir = Vec2::ZERO;
                if let Some(cargo) = magnet.towing()
                    && let Ok((_, mut at, _)) = crates.get_mut(cargo)
                {
                    let to = (target - at.0).clamp_length_max(DRAG_SPEED * DT);
                    at.0 += to;
                }
            } else {
                let ray = (target - at).normalize_or_zero();
                hook.found = crates
                    .iter()
                    .filter(|(e, c, _)| Some(*e) != magnet.towing() && {
                        let to = c.0 - at;
                        to.length() <= REACH && ray.dot(to) > 0.0 && ray.perp_dot(to).abs() <= 0.5
                    })
                    .map(|(e, ..)| e)
                    .next();
            }
        } else {
            if hook.held >= CHARGE && hook.active {
                hook.released_at.push(clock.0);
                if hook.dragging {
                    apply.write(ApplyGadget { car, at: at + Vec2::X });
                } else if let Some(found) = hook.found
                    && let Ok((_, c, _)) = crates.get(found)
                {
                    apply.write(ApplyGadget { car, at: c.0 });
                }
            }
            hook.held = 0.0;
            hook.active = false;
            hook.dragging = false;
            hook.found = None;
        }
    }
}

/// What the magnet would grab, as the blackboard sees it (the real `Magnet`
/// has no ray cast in this app).
fn show_found(mut cars: Query<(&Hook, &mut AiBlackboard)>) {
    for (hook, mut bb) in &mut cars {
        let bb = bb.bypass_change_detection();
        if let Some(m) = bb.magnet.as_mut() {
            *m = MagnetState { candidate: hook.found, ..*m };
        }
    }
}

fn smart_settings() -> Settings {
    let mut s = Settings::default();
    s.control_scheme = ControlScheme::Smart;
    s
}

/// A Smart app on a bare map, with a magnet that answers.
fn smart_app() -> App {
    let bare = MapData::parse(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap></Asset></XnaContent>"#,
    )
    .unwrap();
    let grid = MapGrid::build(&bare, None);
    let light = tilerider::light::bake::LightMap::bake(&bare, &grid, &tilerider::light::raster::Mask::from_alpha(1, 1, &[255; 4]), &[]);
    let actions = bare.actions.clone();
    let loaded = LoadedMap { data: bare, grid, light, cell: CellSize::from_map_scale(64.0), cars: default(), list: default(), sprites: default() };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        PhysicsPlugins::default(),
        ActionsPlugin,
        OrdersPlugin,
        AssistPlugin,
        PlayerBrainPlugin,
        BehaviorPlugin::for_tree(player_ai).in_schedule(FixedUpdate).tick_mode(tick_mode),
    ))
    .insert_resource(Gravity(Vec2::ZERO))
    .insert_resource(Time::<Fixed>::from_hz(60.0))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
    .add_message::<ApplyGadget>()
    .add_message::<PlaySound>()
    .add_message::<Explosion>()
    .init_resource::<Variables>()
    .insert_resource(CurrentActions(actions))
    .insert_resource(loaded)
    .insert_resource(smart_settings())
    .insert_resource(Pushed::default())
    .insert_resource(Outcomes::default())
    .insert_resource(Clock::default())
    .add_systems(PreUpdate, devices.before(AssistSystems))
    .add_systems(Last, keep_outcomes)
    .add_systems(
        FixedUpdate,
        (
            (tick_clock, physics).chain().before(BehaviorSystems),
            gather_blackboards.after(OrderSystems).after(cancel_on_manual).before(BehaviorSystems),
            gather_things.after(gather_blackboards).before(BehaviorSystems),
            show_found.after(gather_things).before(BehaviorSystems),
            work_the_magnet.after(PlayerBrainSystems),
            apply_to_magnets.after(work_the_magnet),
        ),
    );
    app.finish();
    app.cleanup();
    app.update();
    app
}

/// The player's car at the origin with a magnet (and a body, for the rope's
/// ray).
fn player(app: &mut App, magnet: bool) -> Entity {
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            RigidBody::Kinematic,
            Collider::rectangle(1.0, 1.0),
            Position(Vec2::ZERO),
            LinearVelocity::default(),
            Rotation::default(),
            Team(0),
            Health::full(100),
            AutoAimVisible(true),
            CarRadius(1.0),
        ))
        .id();
    if magnet {
        app.world_mut().entity_mut(car).insert((Magnet::new(Vec2::ZERO), Hook::default()));
    }
    // The brain and its tree come with the assist.
    app.update();
    car
}

fn crate_at(app: &mut App, at: Vec2) -> Entity {
    app.world_mut().spawn((RigidBody::Kinematic, Collider::rectangle(1.0, 1.0), Position(at), Linkable)).id()
}

fn enemy_at(app: &mut App, at: Vec2, linkable: bool) -> Entity {
    let e = app.world_mut().spawn((Team(1), Position(at), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id();
    if linkable {
        app.world_mut().entity_mut(e).insert(Linkable);
    }
    e
}

fn command(app: &mut App, car: Entity, command: PlayerCommand) {
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command });
}

fn tap(app: &mut App, at: Vec2) -> Vec<PlayerCommand> {
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground: at });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().map(|c| c.command).collect()
}

fn run(app: &mut App, secs: f32) {
    for _ in 0..(secs / DT).round() as usize {
        app.update();
    }
}

/// Runs until the car's queue is empty, at most `secs`; whether it did.
fn until_empty(app: &mut App, car: Entity, secs: f32) -> bool {
    for _ in 0..(secs / DT).round() as usize {
        if orders(app, car).is_empty() {
            return true;
        }
        app.update();
    }
    orders(app, car).is_empty()
}

fn intent(app: &App, car: Entity) -> PlayerIntent {
    *app.world().get::<PlayerIntent>(car).unwrap()
}

fn pos(app: &App, car: Entity) -> Vec2 {
    app.world().get::<Position>(car).unwrap().0
}

fn hook(app: &App, car: Entity) -> (usize, usize) {
    let h = app.world().get::<Hook>(car).unwrap();
    (h.cancels, h.released_at.len())
}

fn towing(app: &App, car: Entity) -> Option<Entity> {
    app.world().get::<Magnet>(car).unwrap().towing()
}

/// The orders the car holds, first to last.
fn orders(app: &App, car: Entity) -> Vec<Order> {
    app.world().get::<OrderQueue>(car).map_or(vec![], |q| q.iter().copied().collect())
}

/// The car's cargo order, as the ring shows it.
fn job(app: &App, car: Entity) -> Option<CargoOrder> {
    app.world().get::<OrderQueue>(car).and_then(cargo_order)
}

/// The id of the one order the car holds.
fn the_order(app: &App, car: Entity) -> OrderId {
    let held = orders(app, car);
    assert_eq!(held.len(), 1, "{held:?}");
    held[0].id
}

/// What ended since the last call.
fn outcomes(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    std::mem::take(&mut app.world_mut().resource_mut::<Outcomes>().0)
}

/// Whether the brain's hand is on the magnet's button (what the ring shows).
fn hand(app: &App, car: Entity) -> bool {
    app.world().get::<AiBlackboard>(car).unwrap().player.hand
}

/// Ties the crate to the car's rope (the map action's way in).
fn tow(app: &mut App, car: Entity, cargo: Entity) {
    for _ in 0..3 {
        app.update();
    }
    let at = app.world().get::<Position>(cargo).unwrap().0;
    app.world_mut().write_message(ApplyGadget { car, at });
    app.update();
    assert_eq!(towing(app, car), Some(cargo), "the rope has it");
}

#[test]
fn a_tap_on_a_box_is_a_grab_order_and_the_brain_takes_over_the_button() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(4.0, 0.0));
    let sent = tap(&mut app, Vec2::new(4.5, 0.5));
    assert!(sent.contains(&PlayerCommand::Grab(cargo)), "{sent:?}");
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].kind, OrderKind::GrabCargo { cargo });
    assert_eq!((held[0].source, held[0].removal), (OrderSource::Player, OrderType::RemoveOnTry), "one current order, a try is the end of it");
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(cargo)));
    for _ in 0..5 {
        app.update();
    }
    let i = intent(&app, car);
    assert!(i.gadget, "the button is held");
    let d = i.gadget_dir.expect("aimed");
    assert!(d.distance(Vec2::X) < 1e-4, "straight at the box: {d:?}");
    assert!(hand(&app, car), "the ring shows the hand on the button");
}

#[test]
fn a_grab_in_reach_ends_done_with_the_cargo_on_the_rope_after_a_second_at_least() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(4.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    app.update();
    let order = the_order(&app, car);
    let start = app.world().resource::<Clock>().0;
    assert!(until_empty(&mut app, car, 5.0), "the order ends");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)]);
    assert_eq!(towing(&app, car), Some(cargo));
    let (cancels, released) = hook(&app, car);
    assert_eq!((cancels, released), (0, 1), "never cancelled, let go once");
    let at = app.world().get::<Hook>(car).unwrap().released_at[0];
    assert!(at - start >= HOLD_MIN - 2.0 * DT, "held {HOLD_MIN} s at least: {}", at - start);
    // Nothing more is written once it is done, and the rope is left alone.
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget && towing(&app, car) == Some(cargo));
    assert!(!hand(&app, car));
    assert_eq!(hook(&app, car).0, 0);
}

#[test]
fn a_grab_out_of_reach_waits_while_the_player_drives_in_and_a_drive_does_not_end_it() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(NEAR + 4.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, 1.0);
    assert!(!intent(&app, car).gadget, "pending: the button is not touched");
    assert!(!hand(&app, car), "the ring is faint");
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(cargo)));
    // The player drives: the stick is theirs, and the order is not a drive.
    app.world_mut().resource_mut::<Pushed>().stick = Vec2::X;
    run(&mut app, 1.0);
    assert!(pos(&app, car).x > 2.0, "the car drove: {:?}", pos(&app, car));
    assert_eq!(intent(&app, car).move_dir, Vec2::X, "the hand's stick, untouched");
    assert!(outcomes(&mut app).is_empty(), "a hand on the stick is no end to a grab");
    app.world_mut().resource_mut::<Pushed>().stick = Vec2::ZERO;
    assert!(until_empty(&mut app, car, 6.0));
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)]);
    assert_eq!(towing(&app, car), Some(cargo));
}

#[test]
fn a_cargo_order_never_drives_the_car() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(NEAR + 4.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 3.0);
    assert_eq!(pos(&app, car), Vec2::ZERO, "pending, the car stands");
    assert_eq!(intent(&app, car).move_dir, Vec2::ZERO);
}

#[test]
fn a_tap_on_an_enemy_still_locks_even_where_the_magnet_could_take_it() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let foe = enemy_at(&mut app, Vec2::new(4.0, 0.0), true);
    let sent = tap(&mut app, Vec2::new(4.0, 0.2));
    assert_eq!(sent, [PlayerCommand::LockTarget(foe)]);
    assert_eq!(app.world().get::<Assist>(car).unwrap().lock, Some(foe));
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_dead_enemys_wreck_can_be_grabbed() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let wreck = enemy_at(&mut app, Vec2::new(4.0, 0.0), true);
    app.world_mut().get_mut::<Health>(wreck).unwrap().hp = 0;
    assert_eq!(tap(&mut app, Vec2::new(4.0, 0.0)), [PlayerCommand::Grab(wreck)]);
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(wreck)));
}

#[test]
fn without_a_magnet_a_box_is_just_ground() {
    let mut app = smart_app();
    let car = player(&mut app, false);
    crate_at(&mut app, Vec2::new(4.0, 0.0));
    assert_eq!(tap(&mut app, Vec2::new(4.0, 0.0)), [PlayerCommand::ClearTarget]);
    assert!(orders(&app, car).is_empty());
}

#[test]
fn empty_ground_clears_the_lock_and_gives_up_a_pending_grab() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let far = crate_at(&mut app, Vec2::new(20.0, 0.0));
    tap(&mut app, Vec2::new(20.0, 0.0));
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(far)), "out of reach: pending");
    let order = the_order(&app, car);
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget, "the button is not touched while waiting");
    assert_eq!(tap(&mut app, Vec2::new(0.0, 10.0)), [PlayerCommand::ClearTarget, PlayerCommand::CancelCargo]);
    assert_eq!(job(&app, car), None);
    assert!(orders(&app, car).is_empty());
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert_eq!(hook(&app, car).0, 0, "nothing was held, nothing to cancel");
}

#[test]
fn a_pending_grab_times_out_and_the_ring_goes() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let far = crate_at(&mut app, Vec2::new(20.0, 0.0));
    tap(&mut app, Vec2::new(20.0, 0.0));
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(far)));
    let order = the_order(&app, car);
    run(&mut app, PENDING_SECS - 1.0);
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(far)), "still pending");
    assert!(outcomes(&mut app).is_empty());
    run(&mut app, 2.0);
    assert_eq!(job(&app, car), None, "given up");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::TimedOut)]);
    assert_eq!(hook(&app, car).0, 0, "the button was never held: nothing to cancel");
    assert!(!intent(&app, car).gadget);
}

#[test]
fn a_tap_on_the_ground_while_towing_is_a_drop_order_there_and_the_brain_aims_at_it() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    tow(&mut app, car, cargo);
    let point = Vec2::new(0.0, 5.0);
    assert_eq!(tap(&mut app, point), [PlayerCommand::DropAt(point)]);
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].kind, OrderKind::MoveCargo { cargo, to: point, radius: DROP_SLACK, drop_at: Some(point) });
    assert_eq!((held[0].source, held[0].removal), (OrderSource::Player, OrderType::RemoveOnTry));
    assert_eq!(job(&app, car), Some(CargoOrder::Drop(point)));
    for _ in 0..5 {
        app.update();
    }
    let i = intent(&app, car);
    assert!(i.gadget);
    // The aim is the point, as a part of the reach.
    let aim = pos(&app, car) + i.gadget_dir.expect("aimed") * REACH;
    assert!(aim.distance(point) < 1e-3, "aimed at {aim:?}");
    // A tap on another box (or the cargo) while towing is a drop too, and an
    // enemy still locks.
    let other = crate_at(&mut app, Vec2::new(-4.0, 0.0));
    let sent = tap(&mut app, Vec2::new(-4.0, 0.0));
    assert_eq!(sent, [PlayerCommand::DropAt(Vec2::new(-4.0, 0.0))], "not a grab of {other:?}");
    let foe = enemy_at(&mut app, Vec2::new(0.0, -6.0), false);
    assert_eq!(tap(&mut app, Vec2::new(0.0, -6.0)), [PlayerCommand::LockTarget(foe)]);
}

#[test]
fn a_drop_drags_the_cargo_over_the_point_lets_it_go_there_and_ends_done() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    tow(&mut app, car, cargo);
    let point = Vec2::new(0.0, 5.0);
    command(&mut app, car, PlayerCommand::DropAt(point));
    app.update();
    let order = the_order(&app, car);
    assert!(until_empty(&mut app, car, 15.0), "the order ends");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)]);
    assert_eq!(towing(&app, car), None, "dropped");
    let at = app.world().get::<Position>(cargo).unwrap().0;
    assert!(at.distance(point) < 0.5 + DROP_SLACK + 0.1, "dropped near the point, at {at:?}");
    assert_eq!(hook(&app, car).0, 0, "never cancelled");
}

#[test]
fn a_drop_point_out_of_reach_waits_for_the_player_then_times_out_leaving_the_rope() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    tow(&mut app, car, cargo);
    command(&mut app, car, PlayerCommand::DropAt(Vec2::new(40.0, 0.0)));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, 3.0);
    assert!(!intent(&app, car).gadget, "the cargo is not touched");
    run(&mut app, PENDING_SECS);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::TimedOut)]);
    assert_eq!(towing(&app, car), Some(cargo), "what is on the rope stays");
}

#[test]
fn commands_that_make_no_sense_are_ignored() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let bare = player(&mut app, false);
    app.world_mut().entity_mut(bare).remove::<(Collider, RigidBody)>();
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    let plain = app.world_mut().spawn(Position(Vec2::new(1.0, 1.0))).id();
    let send = |app: &mut App, car, command| {
        app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command });
        app.update();
    };
    send(&mut app, car, PlayerCommand::DropAt(Vec2::X));
    assert!(orders(&app, car).is_empty(), "nothing to drop");
    send(&mut app, car, PlayerCommand::Grab(plain));
    assert!(orders(&app, car).is_empty(), "the magnet cannot take it");
    send(&mut app, bare, PlayerCommand::Grab(cargo));
    assert!(orders(&app, bare).is_empty(), "no magnet");
    send(&mut app, car, PlayerCommand::Grab(car));
    assert!(orders(&app, car).is_empty(), "not itself");
    send(&mut app, car, PlayerCommand::Grab(cargo));
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(cargo)));
    // Towing: no new grab.
    assert!(until_empty(&mut app, car, 6.0));
    assert_eq!(towing(&app, car), Some(cargo), "the grab took it");
    let second = crate_at(&mut app, Vec2::new(0.0, 4.0));
    send(&mut app, car, PlayerCommand::Grab(second));
    assert!(orders(&app, car).is_empty(), "something is on the rope already");
}

#[test]
fn a_dead_car_is_sent_no_grab_or_drop() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    app.world_mut().get_mut::<Health>(car).unwrap().hp = 0;
    command(&mut app, car, PlayerCommand::Grab(cargo));
    app.update();
    assert!(orders(&app, car).is_empty());
}

#[test]
fn giving_up_a_held_grab_lets_go_of_the_button_and_cancels_the_gadget() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget && hand(&app, car), "the button is held");
    let order = the_order(&app, car);
    command(&mut app, car, PlayerCommand::CancelCargo);
    app.update();
    assert!(!intent(&app, car).gadget, "the button is up");
    assert_eq!(hook(&app, car).0, 1, "the gadget was cancelled: what it held goes");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert!(orders(&app, car).is_empty());
    // And it stays so.
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget && towing(&app, car).is_none());
    assert!(!hand(&app, car));
}

#[test]
fn a_new_order_replaces_the_one_in_hand_cancelling_a_held_button_first() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let first = crate_at(&mut app, Vec2::new(0.0, 4.0));
    let second = crate_at(&mut app, Vec2::new(0.0, -4.0));
    command(&mut app, car, PlayerCommand::Grab(first));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget);
    let one = the_order(&app, car);
    command(&mut app, car, PlayerCommand::Grab(second));
    app.update();
    assert_eq!(outcomes(&mut app), [(one, OrderOutcome::Superseded)]);
    assert_eq!(hook(&app, car).0, 1, "the old grab's button was cancelled");
    let two = the_order(&app, car);
    assert_ne!(one, two);
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(second)));
    // The new one starts afresh: its button is held, aimed at the other box.
    run(&mut app, 0.5);
    let i = intent(&app, car);
    assert!(i.gadget && i.gadget_dir.is_some_and(|d| d.distance(Vec2::NEG_Y) < 1e-4), "{i:?}");
}

#[test]
fn a_replaced_pending_grab_has_no_button_to_cancel() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let far = crate_at(&mut app, Vec2::new(20.0, 0.0));
    let near = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(far));
    run(&mut app, 0.5);
    let one = the_order(&app, car);
    command(&mut app, car, PlayerCommand::Grab(near));
    app.update();
    assert_eq!(outcomes(&mut app), [(one, OrderOutcome::Superseded)]);
    assert_eq!(hook(&app, car).0, 0);
}

#[test]
fn a_goto_replaces_a_cargo_order_and_lets_go_of_the_button_only_if_it_held_it() {
    // Held: the button is let go (the cargo being dragged goes).
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget);
    let grab = the_order(&app, car);
    command(&mut app, car, PlayerCommand::GoTo(Vec2::new(10.0, 0.0)));
    app.update();
    assert_eq!(outcomes(&mut app), [(grab, OrderOutcome::Superseded)]);
    assert_eq!(hook(&app, car).0, 1, "a held button is cancelled");
    assert!(!intent(&app, car).gadget);

    // Not held (a drop waiting for the car to come near): the rope is left alone.
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    tow(&mut app, car, cargo);
    command(&mut app, car, PlayerCommand::DropAt(Vec2::new(40.0, 0.0)));
    run(&mut app, 0.5);
    let drop = the_order(&app, car);
    command(&mut app, car, PlayerCommand::GoTo(Vec2::new(10.0, 0.0)));
    run(&mut app, 0.2);
    assert_eq!(outcomes(&mut app), [(drop, OrderOutcome::Superseded)]);
    assert_eq!(hook(&app, car).0, 0, "nothing was held: no cancel");
    assert_eq!(towing(&app, car), Some(cargo), "the cargo is still on the rope");
}

#[test]
fn a_cargo_order_replaces_a_goto_and_the_car_stops() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::GoTo(Vec2::new(20.0, 0.0)));
    run(&mut app, 0.5);
    assert!(intent(&app, car).move_dir != Vec2::ZERO, "driving");
    let go = the_order(&app, car);
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.3);
    assert_eq!(outcomes(&mut app), [(go, OrderOutcome::Superseded)]);
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(cargo)));
}

#[test]
fn a_cargo_that_is_gone_while_the_button_is_held_fails_the_order_and_cancels_the_gadget() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget);
    let order = the_order(&app, car);
    app.world_mut().entity_mut(cargo).despawn();
    run(&mut app, 0.2);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Failed)]);
    assert_eq!(hook(&app, car).0, 1, "the gadget was cancelled");
    assert!(!intent(&app, car).gadget && orders(&app, car).is_empty());
}

#[test]
fn a_grab_of_a_cargo_that_is_gone_before_it_starts_fails_at_once() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    app.world_mut().entity_mut(cargo).despawn();
    // An order that names a cargo that is not there (a sender's stale id).
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::Give(GiveOrder {
        car,
        order: OrderKind::GrabCargo { cargo },
        removal: OrderType::RemoveOnTry,
        source: OrderSource::Player,
        id,
        mode: OrderMode::Replace,
    }));
    app.update();
    assert_eq!(outcomes(&mut app), [(id, OrderOutcome::Failed)]);
    assert!(orders(&app, car).is_empty());
    assert_eq!(hook(&app, car).0, 0, "no button was held");
}

#[test]
fn a_resumed_cargo_order_reads_the_magnet_and_fails_cleanly_if_its_cargo_is_gone() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    // A map's grab, which the player's own drive goes before.
    let ids = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::Give(GiveOrder {
        car,
        order: OrderKind::GrabCargo { cargo },
        removal: OrderType::RemoveOnTry,
        source: OrderSource::Map,
        id: ids,
        mode: OrderMode::Queue,
    }));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget, "a map's grab is carried out by the same hand");
    command(&mut app, car, PlayerCommand::GoTo(Vec2::new(10.0, 0.0)));
    app.update();
    assert_eq!(hook(&app, car).0, 1, "the grab held the button and it is let go");
    assert!(orders(&app, car).iter().any(|o| o.id == ids), "the map's order is kept, suspended");
    let suspended: Vec<_> = app.world_mut().resource_mut::<Messages<OrderSuspended>>().drain().map(|s| s.id).collect();
    assert_eq!(suspended, [ids]);
    // Its cargo goes while it waits; the player's drive is given up.
    app.world_mut().entity_mut(cargo).despawn();
    command(&mut app, car, PlayerCommand::CancelGoTo);
    app.update();
    let resumed: Vec<_> = app.world_mut().resource_mut::<Messages<OrderResumed>>().drain().map(|s| s.id).collect();
    assert_eq!(resumed, [ids]);
    run(&mut app, 0.2);
    assert!(outcomes(&mut app).contains(&(ids, OrderOutcome::Failed)), "it fails cleanly: its cargo is gone, and a try is the end of it");
    assert!(orders(&app, car).is_empty());
    assert_eq!(hook(&app, car).0, 1, "no second cancel: no button was held");
}

#[test]
fn a_manual_gadget_press_is_not_fought() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    // A device holds the button, aiming its own way.
    app.world_mut().resource_mut::<Pushed>().gadget = Some(Vec2::new(-5.0, 0.0));
    for _ in 0..30 {
        app.update();
        let i = intent(&app, car);
        assert!(i.gadget, "the hand holds it");
        assert_eq!(i.gadget_at, Some(Vec2::new(-5.0, 0.0)), "the manual aim stands");
        assert_eq!(i.gadget_dir, None);
    }
    assert!(!hand(&app, car), "the brain's hand is off");
    assert_eq!(job(&app, car), Some(CargoOrder::Grab(cargo)), "the order waits");
    assert_eq!(hook(&app, car).0, 0);
    // The hand lets go: the brain goes on.
    app.world_mut().resource_mut::<Pushed>().gadget = None;
    run(&mut app, 0.5);
    let i = intent(&app, car);
    assert!(i.gadget && i.gadget_at.is_none(), "{i:?}");
}

#[test]
fn replacing_an_order_does_not_cancel_a_hand_that_holds_the_button() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(20.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.3);
    app.world_mut().resource_mut::<Pushed>().gadget = Some(Vec2::new(-5.0, 0.0));
    run(&mut app, 0.3);
    command(&mut app, car, PlayerCommand::CancelCargo);
    run(&mut app, 0.2);
    assert!(intent(&app, car).gadget, "the hand's button stands");
    assert_eq!(hook(&app, car).0, 0, "its grab is not cancelled");
}

#[test]
fn a_car_nobody_drives_has_its_cargo_order_cancelled() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    assert!(intent(&app, car).gadget);
    let order = the_order(&app, car);
    app.world_mut().entity_mut(car).insert(NoInput);
    app.update();
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert!(!intent(&app, car).gadget, "the button is let go");
    run(&mut app, 0.3);
    assert!(!intent(&app, car).gadget);
}

#[test]
fn a_car_that_dies_with_the_button_held_has_its_order_cancelled() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    let order = the_order(&app, car);
    app.world_mut().get_mut::<Health>(car).unwrap().hp = 0;
    app.update();
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
}

#[test]
fn a_car_that_loses_its_magnet_while_the_order_runs_fails_it() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.5);
    let order = the_order(&app, car);
    app.world_mut().entity_mut(car).remove::<Magnet>();
    run(&mut app, 0.2);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Failed)]);
}

#[test]
fn the_brains_gadget_and_aim_stay_in_frames_with_no_fixed_step() {
    let mut app = smart_app();
    // Two frames to a fixed step: the devices let the button go in between.
    app.insert_resource(Time::<Fixed>::from_hz(30.0));
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(0.0, 4.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    for _ in 0..6 {
        app.update();
    }
    for frame in 0..20 {
        app.update();
        let i = intent(&app, car);
        assert!(i.gadget, "frame {frame}: {i:?}");
        assert!(i.gadget_dir.is_some_and(|d| d.distance(Vec2::Y) < 1e-4), "frame {frame}: {i:?}");
        assert!(i.look.distance(Vec2::Y) < 1e-4, "the camera leans along it: {i:?}");
    }
}

#[test]
fn the_classic_scheme_has_no_assist_so_taps_and_magnets_are_untouched() {
    let mut app = smart_app();
    app.insert_resource(Settings::default());
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            RigidBody::Kinematic,
            Collider::rectangle(1.0, 1.0),
            Position(Vec2::ZERO),
            Team(0),
            Health::full(100),
            CarRadius(1.0),
            Magnet::new(Vec2::ZERO),
        ))
        .id();
    crate_at(&mut app, Vec2::new(3.0, 0.0));
    app.update();
    assert!(app.world().get::<Assist>(car).is_none());
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground: Vec2::new(3.0, 0.0) });
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget);
    assert!(app.world().get::<Assist>(car).is_none());
    assert!(app.world().get::<AiBlackboard>(car).is_none());
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_double_tap_while_towing_is_a_drop_twice_and_never_a_drive() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let cargo = crate_at(&mut app, Vec2::new(3.0, 0.0));
    tow(&mut app, car, cargo);
    let point = Vec2::new(0.0, 5.0);
    assert_eq!(tap(&mut app, point), [PlayerCommand::DropAt(point)]);
    assert_eq!(tap(&mut app, point), [PlayerCommand::DropAt(point)], "the second tap, a frame later: no GoTo");
    assert!(
        app.world().get::<OrderQueue>(car).is_none_or(|q| tilerider::assist::goto::going_to(q).is_none()),
        "no drive was ordered"
    );
    // The second drop replaced the first, which had not held the button yet.
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert!(matches!(held[0].kind, OrderKind::MoveCargo { .. }));
}

#[test]
fn the_cargo_ring_follows_the_players_cargo_order_only() {
    let mut queue = OrderQueue::default();
    assert_eq!(cargo_order(&queue), None);
    queue.enqueue(OrderId(1), OrderKind::GrabCargo { cargo: id(5) }, OrderType::RemoveOnSuccess, OrderSource::Map);
    queue.enqueue(OrderId(2), OrderKind::Move { to: Vec2::X }, OrderType::RemoveOnTry, OrderSource::Player);
    assert_eq!(cargo_order(&queue), None, "a map's grab and a drive are no cargo order of the player's");
    let mut queue = OrderQueue::default();
    queue.enqueue(OrderId(3), OrderKind::GrabCargo { cargo: id(5) }, OrderType::RemoveOnTry, OrderSource::Player);
    assert_eq!(cargo_order(&queue), Some(CargoOrder::Grab(id(5))));
    let mut queue = OrderQueue::default();
    let to = Vec2::new(1.0, 2.0);
    queue.enqueue(OrderId(4), OrderKind::MoveCargo { cargo: id(5), to, radius: 1.0, drop_at: None }, OrderType::RemoveOnTry, OrderSource::Player);
    assert_eq!(cargo_order(&queue), Some(CargoOrder::Drop(to)), "the point is `drop_at`, else the place");
}

#[test]
fn the_fire_reflex_aims_and_fires_while_the_brain_holds_the_magnets_button() {
    // Step 6: the gun is the brain's too, a lane of its own beside the order's:
    // the magnet's button and its aim are the grab's, the gun's aim and trigger
    // the reflex's, the camera leans along the gadget.
    let mut app = smart_app();
    let car = player(&mut app, true);
    let gun = Weapon::new(Kind::Minigun, MINIGUN, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1));
    app.world_mut().entity_mut(car).insert(gun);
    app.world_mut().get_mut::<Weapon>(car).unwrap().direction = std::f32::consts::FRAC_PI_2;
    let foe = enemy_at(&mut app, Vec2::new(0.0, 12.0), false);
    let cargo = crate_at(&mut app, Vec2::new(4.0, 0.0));
    command(&mut app, car, PlayerCommand::LockTarget(foe));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    for frame in 0..10 {
        app.update();
        let i = intent(&app, car);
        if frame < 2 {
            continue;
        }
        assert!(i.gadget && i.gadget_dir.is_some_and(|d| d.distance(Vec2::X) < 1e-4), "frame {frame}: the grab holds the button: {i:?}");
        assert!(i.aim_dir.distance(Vec2::Y) < 1e-4, "frame {frame}: the gun is on the enemy: {i:?}");
        assert!(i.fire, "frame {frame}: and fires");
        assert!(i.look.distance(Vec2::X) < 1e-4, "frame {frame}: the camera follows the gadget, not the target: {i:?}");
    }
    assert!(hand(&app, car) && job(&app, car) == Some(CargoOrder::Grab(cargo)), "the grab goes on");
}
