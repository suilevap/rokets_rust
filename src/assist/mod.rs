//! Smart controls' brain: commands in, a car's intent out.
//!
//! New in the port (the C# game had only the player's aim help,
//! [`crate::weapon::aim_help`]). The one-finger *Smart* scheme
//! ([`crate::settings::ControlScheme`]) is built as three layers, so that
//! an AI player can later take the finger's place and pass levels by itself:
//!
//! 1. **Input to commands.** A device says what it wants as
//!    [`PlayerCommand`]s (high level: lock this enemy, let it go; later
//!    grab this box, drop it there, boost, go there), sent as
//!    [`Commanded`] messages. The touch screen and the mouse
//!    ([`crate::controls`]) only report a [`Tapped`] ground point; here
//!    [`resolve_taps`] turns it into a command by what stands there. Nothing
//!    below this layer knows about fingers.
//! 2. **The assist.** The [`Assist`] component on the player's car holds
//!    what the commands left: the target lock, and what is pending. Every
//!    frame [`assist_drive`] turns that state, plus whatever the manual
//!    stick already wrote, into the car's
//!    [`PlayerIntent`](crate::controls::PlayerIntent): the aim, the
//!    trigger, the accurate-shot pulses. It reads only the world and the
//!    car, never an input device, so a test or an AI drives it by writing
//!    [`Commanded`] messages (`tests/assist.rs` does).
//! 3. **An AI player** (not built) emits the same [`Commanded`] messages
//!    instead of a finger, from what it sees of the level.
//!
//! The car drives and fires from the intent as always, so none of the
//! weapons, the gadget or the enemies' controls changed.
//!
//! # What the assist does
//!
//! - **Lock.** [`PlayerCommand::LockTarget`] locks an enemy car (alive,
//!   of another team) or a damageable thing ([`HurtableThing`]: the red
//!   box, anything with health or an explosion that bullets can hit);
//!   the lock stays until the target dies or leaves the map, goes further than twice the gun's range (a lock is a thing to
//!   drive towards, so it outlives the aim help's view and sight), or
//!   [`PlayerCommand::ClearTarget`].
//! - **Soft target** (enemy cars only: boxes and explosives are never shot
//!   unprompted, as a puzzle may need them whole). With no lock the nearest enemy that the aim help
//!   would take, as far as sight goes (alive, visible for auto aim, on the
//!   screen, within the gun's range, in sight) is the target, and the one
//!   chosen stays until it stops qualifying (no flicker between two nearly
//!   as near).
//! - **Auto-aim** ([`Assist::auto_aim`]): the aim points at the target, led
//!   by its speed for guns whose bullets fly (the Plasma gun); the camera
//!   looks that way as it does for a mouse.
//! - **Auto-fire** ([`Assist::auto_fire`]): the trigger is held while the
//!   target is in range and in sight and the gun points at it (the
//!   enemies' `TargetInFireRange`); a gun that fires only on an accurate
//!   pull (Railgun, rockets, Shotgun) gets a pulse every
//!   [`PULSE_SECS`] (the gun's own reload spaces the shots). Guns with no
//!   barrel to aim (the Tesla, the Zombie) fire when the target is in range
//!   and in sight. The Hammer works by itself: left alone.
//! - **Shooting things** ([`context`]): a car with a gun and a magnet that
//!   taps a thing that is both damageable and grabbable grabs it within the
//!   magnet's reach, shoots it when an enemy stands in its blast and the car
//!   does not, and otherwise grabs on a tap and shoots on a double tap. The
//!   assist never fires at an explosive while its own car is within the blast.
//! - **Energy** ([`energy`]): auto-fire pauses while the gun cannot pay
//!   for a shot (or is overloaded) and resumes once the bar holds a burst
//!   (one shot for the pulse guns); the aim stays on the target meanwhile.
//! - Aim help ([`crate::weapon::aim_help`]) still leans the aim a quarter
//!   of the way back to its own candidate; with the aim already on a target
//!   it only helps.
//!
//! The lead, the reach, the pointing test, the pulses, the energy pause and the
//! blast hold are the shared blocks of [`crate::ai::fire_blocks`] under the
//! player's [`FirePolicy::assist`]; the enemies' fire nodes call the same with
//! theirs (`docs/plans/AI_COMPOSITION.md`, step 4). The lock, the soft target's
//! rule and the gates stay here.
//!
//! Without [`Assist`] (the Classic scheme) none of this runs and the
//! controls behave as before. [`sync_assist`] adds it to, or takes it from,
//! the player's car as the settings say.
//!
//! - **Magnet** ([`magnet`]): [`PlayerCommand::Grab`] and
//!   [`PlayerCommand::DropAt`] give the car an order, a `GrabCargo` or
//!   `MoveCargo` of the player's that replaces the one in hand, which the
//!   player's brain carries out ([`crate::ai::nodes::GrabByHand`],
//!   [`crate::ai::nodes::DropByHand`]): the gadget's button and aim over
//!   several steps, with the enemies' own timings
//!   ([`crate::gadget::handling`]); out of reach it waits, shown by its
//!   marker, for the player to drive in range. [`PlayerCommand::CancelCargo`]
//!   withdraws it.
//!
//! - **Accelerator** ([`boost`]): [`PlayerCommand::Boost`] gives the car a
//!   `Boost` order of the player's, a side order carried out beside the
//!   first (never in its place) by the player's brain
//!   ([`crate::ai::nodes::BoostByHand`]): it holds the gadget's button until
//!   the gadget has worked (its own charge time), then lets go. Refused unless
//!   the energy is whole.
//!
//! - **Go to** ([`goto`]): [`PlayerCommand::GoTo`] gives the car an order, a
//!   `Move` of the player's that replaces the one in hand, which the
//!   player's brain carries out ([`crate::ai::nodes::GoToPoint`]: a path from
//!   the navigation, steered as the AI does, writing the intent's
//!   `move_dir`); any manual drive input cancels it. The Smart scheme's
//!   *double tap* on bare ground (nothing on the rope) is `ClearTarget`, as
//!   the first tap already was, and `GoTo` ([`tap::is_double_tap`]; gated by
//!   `Settings::tap_to_go`, which only the finger's reading of the taps
//!   looks at: an AI player sends `GoTo` as it likes).
//!
//! # Not built yet
//!
//! The AI player: see `docs/plans/SMART_CONTROLS.md`.

pub mod boost;
pub mod context;
pub mod energy;
pub mod goto;
pub mod magnet;
pub mod tap;
pub mod view;

use avian2d::prelude::{Collider, LinearVelocity, Position, Sensor};
use bevy::prelude::*;

use crate::ai::fire_blocks::{self, FirePolicy};
use crate::ai::player::{hold_brain_stick, note_manual_input};
use crate::ai::trees::player_ai;
use crate::ai::{AiBlackboard, OrderCommand, OrderGiver, OrderIds, OrderQueue, PlayerBrain};
use flatbt_bevy::prelude::{Behavior, BehaviorCommands};
use crate::car::CarRadius;
use crate::car::control::{AutoAimVisible, Team};
use crate::controls::{DeviceSystems, LocalPlayer, NoInput, PlayerIntent, reach};
use crate::explosion::{Explosive, Health};
use crate::gadget::accelerator::Accelerator;
use crate::gadget::{Linkable, Magnet};
use crate::render::camera::MainCamera;
use crate::settings::{ControlScheme, Settings};
use crate::weapon::aim_help::in_view;
use crate::weapon::model::{Kind, closer_by_chebyshev};
use crate::weapon::{IgnoresWeapons, PlayerEnergy, Weapon};

pub use crate::ai::fire_blocks::{PULSE_SECS, fires_on_pulse, lead_point};
/// A lock outlives the gun's range by this factor.
pub const LOCK_RANGE_FACTOR: f32 = 2.0;

/// What a player (a finger, a test, later an AI) asks of a car, at the
/// level of intentions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerCommand {
    /// Aim and fire at this until told otherwise: an enemy car (alive, of
    /// another team) or a damageable thing ([`HurtableThing`], e.g. a red
    /// box). Ignored for anything dead, gone or else.
    LockTarget(Entity),
    /// Let the lock go.
    ClearTarget,
    /// Take this thing (a box, a car, a moving gear: whatever is
    /// [`Linkable`]) on the magnet's rope: drive the gadget's button until
    /// it is linked. Pending while the thing is out of reach. Ignored
    /// without a magnet, while something else is on the rope, or for a thing
    /// the magnet cannot take, and for a dead car. An order of the player's
    /// ([`magnet`]): it replaces the one in hand (a drive, a drop).
    Grab(Entity),
    /// Let the cargo on the rope go over this point (world). Pending while
    /// the point is out of reach. Ignored with nothing on the rope. An order
    /// of the player's that replaces the one in hand.
    DropAt(Vec2),
    /// Give up the grab or drop in hand (what is on the rope stays): the
    /// player's orders are withdrawn.
    CancelCargo,
    /// Use the accelerator: hold its button until it works, then let go.
    /// Ignored without an accelerator, or while its energy is not whole
    /// (a press then only fizzles).
    Boost,
    /// Drive to this point (world) along a path from the navigation, until
    /// there, or until a manual drive input, a refusal (no way) or a
    /// time-out ([`goto`]): an order of the player's, carried out by the
    /// player's brain, that replaces the one in hand. Ignored for a dead car.
    GoTo(Vec2),
    /// Give up the drive in hand (the player's orders are withdrawn).
    CancelGoTo,
}

/// A [`PlayerCommand`] for a car (the one with an [`Assist`]).
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct Commanded {
    pub car: Entity,
    pub command: PlayerCommand,
}

/// A tap (a touch that was lifted at once, or a mouse click, in the Smart
/// scheme) on this point of the ground, world. The devices write it;
/// [`resolve_taps`] decides what it means.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct Tapped {
    pub ground: Vec2,
}

/// The assist on a car: its target lock and what it does with it.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct Assist {
    /// The enemy car or damageable thing the player locked.
    pub lock: Option<Entity>,
    /// The enemy picked for the player while nothing is locked.
    pub soft: Option<Entity>,
    /// Turn the gun on the target (`Settings::auto_aim`).
    pub auto_aim: bool,
    /// Fire at the target (`Settings::auto_fire`).
    pub auto_fire: bool,
    /// A `GoTo` that was refused (no way there): the point and the seconds
    /// its red marker has left ([`goto`]).
    pub refused: Option<(Vec2, f32)>,
    /// Fire at the locked explosive is held: the car is within its blast
    /// ([`context::holds_fire`]).
    pub too_close: bool,
    /// Auto-fire is paused for want of energy ([`energy`]).
    pub dry: bool,
    /// Seconds to the next accurate-shot pulse.
    pulse: f32,
}

impl Default for Assist {
    fn default() -> Self {
        Assist { lock: None, soft: None, auto_aim: true, auto_fire: true, refused: None, too_close: false, dry: false, pulse: 0.0 }
    }
}

impl Assist {
    /// What the car shoots at: the lock, else the soft target.
    pub fn target(&self) -> Option<Entity> {
        self.lock.or(self.soft)
    }
}

/// The assist's systems, to order against.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssistSystems;

/// The assist, without what draws it ([`view::AssistViewPlugin`]).
pub struct AssistPlugin;

impl Plugin for AssistPlugin {
    fn build(&self, app: &mut App) {
        // `GoTo` is an order: the API's resource and message are needed even
        // where the orders are not carried out (`OrdersPlugin` adds them too).
        app.init_resource::<OrderIds>().add_message::<OrderCommand>().add_message::<Tapped>().add_message::<Commanded>().add_systems(
            PreUpdate,
            (
                sync_assist,
                note_manual_input,
                hold_brain_stick,
                resolve_taps,
                apply_commands,
                goto::note_refusal,
                assist_drive,
            )
                .chain()
                .in_set(AssistSystems)
                .after(DeviceSystems)
                .after(bevy::input::InputSystems),
        );
    }
}

/// What a bullet can hurt that is no car (cars are told apart by their
/// [`Team`]): a thing with health or an [`Explosive`] that bullets do not
/// fly through (not a sensor such as a bomb, not a low box). In the campaign
/// maps that is the red `DamagableBox` (`EntityType::DamagableBox`: an
/// `Explosive` with a hit fuse; no map thing has [`Health`] but cars). The
/// same test as the weapons' own (`weapon::Hurt` and `PassedByBullets`).
pub type HurtableThing = (Or<(With<Health>, With<Explosive>)>, Without<Team>, Without<Sensor>, Without<IgnoresWeapons>);

/// Whether the gun can be pointed at a target by the assist: the Hammer
/// and the Zombie's bite work by themselves, so a lock on them is pointless.
pub fn aimable(gun: &Weapon) -> bool {
    !matches!(gun.kind, Kind::Hammer | Kind::Zombie)
}

/// Whether a thing's [`Health`] (if any) is not spent.
fn thing_alive(health: Option<&Health>) -> bool {
    health.is_none_or(|h| h.hp > 0)
}

/// An enemy car as the assist sees it.
#[derive(Clone, Copy, Debug)]
struct Foe {
    pos: Vec2,
    vel: Vec2,
    radius: f32,
}

type CarItem<'a> = (Entity, &'a Team, &'a Position, &'a AutoAimVisible, &'a CarRadius, &'a Health, Option<&'a LinearVelocity>);
type Cars<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Team, &'static Position, &'static AutoAimVisible, &'static CarRadius, &'static Health, Option<&'static LinearVelocity>),
>;

/// Whether a car is one `team` may lock or aim at.
fn is_enemy(team: &Team, other: &Team, health: &Health) -> bool {
    other.0 != team.0 && health.hp > 0
}

/// Adds the [`Assist`] to the player's car in the Smart scheme and takes
/// it away otherwise; keeps its two options as the settings have them.
/// Without [`Settings`] the scheme is Classic.
///
/// The car also has a brain while the scheme is Smart: [`PlayerBrain`], an
/// [`AiBlackboard`] (`docs/plans/AI_COMPOSITION.md`, step 3) and the tree that
/// carries out its orders ([`player_ai`], step 5), gone with the scheme (its
/// orders `Cleared`). A car that had them and is not the player's
/// any more (a hand-over) loses them too.
#[allow(clippy::type_complexity)]
pub fn sync_assist(
    mut commands: Commands,
    settings: Option<Res<Settings>>,
    mut players: Query<(Entity, Option<&mut Assist>, Has<PlayerBrain>), With<LocalPlayer>>,
    former: Query<Entity, (With<PlayerBrain>, Without<LocalPlayer>)>,
) {
    let smart = settings.as_ref().is_some_and(|s| s.control_scheme.in_effect() == ControlScheme::Smart);
    for (car, assist, brain) in &mut players {
        match (assist, smart) {
            (None, true) => {
                commands.entity(car).insert(assist_from(settings.as_deref()));
            }
            (Some(_), false) => {
                commands.entity(car).remove::<Assist>();
            }
            (Some(mut assist), true) => {
                let wanted = assist_from(settings.as_deref());
                if assist.auto_aim != wanted.auto_aim {
                    assist.auto_aim = wanted.auto_aim;
                }
                if assist.auto_fire != wanted.auto_fire {
                    assist.auto_fire = wanted.auto_fire;
                }
            }
            (None, false) => {}
        }
        match (brain, smart) {
            (false, true) => {
                commands.entity(car).insert((PlayerBrain, AiBlackboard::new(car.to_bits()), Behavior::for_tree(player_ai)));
            }
            (true, false) => drop_brain(&mut commands, car),
            _ => {}
        }
    }
    for car in &former {
        drop_brain(&mut commands, car);
    }
}

/// The player's car without its brain: the marker, the blackboard, the tree
/// and the orders it was given.
fn drop_brain(commands: &mut Commands, car: Entity) {
    commands.entity(car).remove::<(PlayerBrain, AiBlackboard)>().stop_behavior(player_ai).queue(crate::ai::order_queue::forget_orders);
}

fn assist_from(settings: Option<&Settings>) -> Assist {
    settings.map_or_else(Assist::default, |s| Assist { auto_aim: s.auto_aim, auto_fire: s.auto_fire, ..Assist::default() })
}

/// Layer 1: a tap on the ground is a command by what stands there. The
/// nearest of what is within [`tap::TAP_PICK_RADIUS`] of it wins
/// ([`tap::tap_pick`]; an enemy before a thing of the same distance):
///
/// - an enemy (alive, of another team, visible): `LockTarget`. A live enemy
///   car is never grabbed by a tap, even where the magnet could take it:
///   the finger on a car in a fight means the gun;
/// - with a magnet, a [`Linkable`] thing that is no enemy (a box, an ally, a
///   wreck): `Grab`, unless something is on the rope already (that is a
///   drop, below);
/// - the player's own car, when it is the nearest thing within
///   [`tap::own_car_reach`] of the tap: `Boost` with an accelerator; with a
///   magnet and a grab or drop pending (the player's cargo order in the
///   queue), `CancelCargo` (what is on the rope stays; there is no way to
///   drop it at the car); otherwise nothing (the lock stays);
/// - otherwise empty ground: with something on the rope `DropAt` the tap;
///   with none the lock is cleared (`ClearTarget`), and a grab still
///   pending is given up (`CancelCargo`). A tap on a box or the cargo itself
///   while towing is a drop at the tap too.
///
/// **Double tap** ([`tap::is_double_tap`]: within 0.4 s and 1 unit of the
/// last): the first tap has already acted (cheap and responsive: it cleared
/// the lock), so the second adds only a `GoTo` the tap, and only where the
/// first was *plain ground* too: nothing under the finger, not the own car,
/// nothing on the rope. A double tap on an enemy, a box or the own car means
/// that tap twice (harmless: the lock, the grab and the cargo job are
/// replaced by the same, a second boost is refused as one is in hand, or as the energy is spent),
/// and with something towed it is a drop twice, never a drive (a `GoTo` with
/// cargo on the rope, a drop's job pending, would fight the magnet). A third
/// tap starts afresh. Off with `Settings::tap_to_go`. A tap on the own car
/// that would do nothing else (no accelerator, no job pending) gives up a
/// drive in hand (`CancelGoTo`).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn resolve_taps(
    mut taps: MessageReader<Tapped>,
    mut commands: MessageWriter<Commanded>,
    time: Res<Time<Real>>,
    settings: Option<Res<Settings>>,
    mut last_tap: Local<Option<tap::LastTap>>,
    mut last_ask: Local<Option<(Entity, f32)>>,
    players: Query<
        (Entity, &Team, Option<&Magnet>, Has<Accelerator>, Option<&Position>, Option<&CarRadius>, Option<&Weapon>, Option<&OrderQueue>),
        (With<LocalPlayer>, With<Assist>),
    >,
    cars: Cars,
    linkable: Query<(Entity, &Position, Option<&Team>, Option<&Health>), With<Linkable>>,
    hurtable: Query<(Entity, &Position, Option<&Health>, Option<&Explosive>), HurtableThing>,
    terrain: Option<Res<crate::ai::SharedTerrain>>,
) {
    let go_enabled = settings.as_ref().is_none_or(|s| s.tap_to_go);
    for tap in taps.read() {
        let now = time.elapsed_secs();
        let double = go_enabled && tap::is_double_tap(*last_tap, tap.ground, now);
        // Whether this tap was plain ground, to be the first of a double.
        let mut plain = false;
        for (car, team, magnet, accelerator, own, radius, gun, orders) in &players {
            let towing = magnet.is_some_and(|m| m.towing().is_some());
            let enemies = cars
                .iter()
                .filter(|(_, other, _, visible, _, health, _)| is_enemy(team, other, health) && visible.0)
                .map(|(entity, _, at, ..)| (entity, at.0));
            // A gun to aim: damageable things are targets (they join the
            // enemies; the lock is the gun's). A thing the magnet could take
            // as well is shot, taken or asked about ([`context::choose`]),
            // for a car with both. Otherwise a damageable thing is no target.
            let aims = gun.is_some_and(aimable);
            let both = aims && magnet.is_some();
            let blocked = |a: Vec2, b: Vec2| terrain.as_ref().is_some_and(|t| t.0.line_collides(a, b));
            let (own_at, own_radius) = (own.map_or(Vec2::ZERO, |p| p.0), radius.map_or(0.0, |r| r.0));
            let foes: Vec<(Vec2, f32)> = if both {
                cars.iter()
                    .filter(|c| is_enemy(team, c.1, c.5))
                    .map(|c| (c.2.0, c.4.0))
                    .collect()
            } else {
                Vec::new()
            };
            let mut shot: Vec<(Entity, Vec2)> = Vec::new();
            let mut taken: Vec<(Entity, Vec2)> = Vec::new();
            // Things that take a second tap to be shot.
            let mut ask: Vec<Entity> = Vec::new();
            for (entity, at, health, explosive) in &hurtable {
                if !aims || !thing_alive(health) {
                    continue;
                }
                if both && linkable.contains(entity) {
                    let blast = explosive.map(|e| e.blast.range);
                    let sheltered = |p: Vec2| blocked(at.0, p);
                    let caught = foes.iter().copied().filter(|(p, _)| !sheltered(*p));
                    match context::choose(own_at, own_radius, at.0, !blocked(own_at, at.0), blast, caught) {
                        context::Choice::Lock => shot.push((entity, at.0)),
                        context::Choice::Grab => taken.push((entity, at.0)),
                        context::Choice::Ask => {
                            taken.push((entity, at.0));
                            ask.push(entity);
                        }
                    }
                } else {
                    shot.push((entity, at.0));
                }
            }
            let enemies: Vec<(Entity, Vec2)> = enemies.chain(shot).collect();
            // What the magnet could take, leaving out the player's own car,
            // every live car of another team and what the gun shoots at
            // instead (a damageable thing, with a gun to aim: a plain box,
            // one that cannot be damaged, is the magnet's).
            let things: Vec<(Entity, Vec2)> = linkable
                .iter()
                .filter(|(entity, _, other, health)| {
                    magnet.is_some()
                        && *entity != car
                        && !other.zip(*health).is_some_and(|(o, h)| is_enemy(team, o, h))
                        && !(aims && hurtable.contains(*entity))
                })
                .map(|(entity, at, ..)| (entity, at.0))
                .chain(taken)
                .collect();
            let pick = tap::tap_pick(enemies.iter().copied(), things.iter().copied(), tap.ground, tap::TAP_PICK_RADIUS);
            let mut write = |command| {
                commands.write(Commanded { car, command });
            };
            // The player's own car, when it is the nearest thing under the
            // finger (strictly: an enemy or a box as near still wins).
            let pick_at = match pick {
                tap::Pick::Enemy(e) => enemies.iter().find(|c| c.0 == e).map(|c| c.1),
                tap::Pick::Thing(t) => things.iter().find(|c| c.0 == t).map(|c| c.1),
                tap::Pick::None => None,
            };
            if let Some(own) = own
                && own.0.distance(tap.ground) <= tap::own_car_reach(radius.map_or(0.0, |r| r.0))
                && pick_at.is_none_or(|at| own.0.distance_squared(tap.ground) < at.distance_squared(tap.ground))
            {
                if accelerator {
                    write(PlayerCommand::Boost);
                } else if magnet.is_some() && orders.is_some_and(|q| magnet::cargo_order(q).is_some()) {
                    write(PlayerCommand::CancelCargo);
                } else if orders.is_some_and(|q| goto::going_to(q).is_some()) {
                    write(PlayerCommand::CancelGoTo);
                }
                continue;
            }
            match pick {
                tap::Pick::Enemy(enemy) => write(PlayerCommand::LockTarget(enemy)),
                // The second tap on a thing the first one grabbed, unclear
                // whether to shoot or take: shoot (and give the grab up).
                tap::Pick::Thing(thing)
                    if ask.contains(&thing) && last_ask.is_some_and(|(t, at)| t == thing && now - at <= tap::DOUBLE_TAP_SECS) =>
                {
                    write(PlayerCommand::CancelCargo);
                    write(PlayerCommand::LockTarget(thing));
                    *last_ask = None;
                }
                _ if towing => write(PlayerCommand::DropAt(tap.ground)),
                tap::Pick::Thing(thing) => {
                    write(PlayerCommand::Grab(thing));
                    *last_ask = ask.contains(&thing).then_some((thing, now));
                }
                tap::Pick::None => {
                    write(PlayerCommand::ClearTarget);
                    if orders.is_some_and(|q| magnet::cargo_order(q).is_some()) {
                        write(PlayerCommand::CancelCargo);
                    }
                    if double {
                        write(PlayerCommand::GoTo(tap.ground));
                    }
                    plain = true;
                }
            }
        }
        // A double tap is used up; a plain tap may begin one.
        *last_tap = (plain && !double && go_enabled).then_some(tap::LastTap { ground: tap.ground, at: now });
    }
}

/// Carries out the commands on the cars' assists.
#[allow(clippy::type_complexity)]
pub fn apply_commands(
    mut commands: MessageReader<Commanded>,
    mut assists: Query<(&mut Assist, &Team, Option<&Magnet>, Option<&Accelerator>, &Health, Option<&OrderQueue>)>,
    cars: Query<(&Team, &Health)>,
    linkable: Query<(), With<Linkable>>,
    hurtable: Query<Option<&Health>, HurtableThing>,
    mut orders: OrderGiver,
) {
    for Commanded { car, command } in commands.read() {
        let Ok((mut assist, team, magnet, accelerator, own_health, queue)) = assists.get_mut(*car) else {
            continue;
        };
        match *command {
            PlayerCommand::LockTarget(enemy) => {
                if cars.get(enemy).is_ok_and(|(other, health)| is_enemy(team, other, health))
                    || hurtable.get(enemy).is_ok_and(thing_alive)
                {
                    debug!("assist: locked {enemy:?}");
                    assist.lock = Some(enemy);
                }
            }
            PlayerCommand::ClearTarget => assist.lock = None,
            PlayerCommand::Grab(thing) => {
                if let Some(m) = magnet
                    && m.towing().is_none()
                    && thing != *car
                    && linkable.contains(thing)
                    && own_health.hp > 0
                {
                    debug!("assist: grab {thing:?}");
                    magnet::give_grab(&mut orders, *car, thing);
                }
            }
            PlayerCommand::DropAt(at) => {
                if let Some(cargo) = magnet.and_then(|m| m.towing())
                    && own_health.hp > 0
                {
                    debug!("assist: drop at {at:?}");
                    magnet::give_drop(&mut orders, *car, cargo, at);
                }
            }
            PlayerCommand::CancelCargo => magnet::cancel_orders(&mut orders, *car),
            PlayerCommand::GoTo(at) => {
                if own_health.hp > 0 {
                    debug!("assist: go to {at:?}");
                    goto::give_order(&mut orders, *car, at);
                    assist.refused = None;
                }
            }
            PlayerCommand::CancelGoTo => goto::cancel_orders(&mut orders, *car),
            PlayerCommand::Boost => {
                if accelerator.is_some_and(Accelerator::ready) && !queue.is_some_and(boost::boosting) && own_health.hp > 0 {
                    debug!("assist: boost");
                    boost::give_order(&mut orders, *car);
                }
            }
        }
    }
}

/// The half-width of a thing the gun is aimed at, from its collider.
pub fn thing_radius(collider: Option<&Collider>) -> f32 {
    collider.map_or(0.5, |c| c.shape_scaled().compute_local_aabb().half_extents().max_element())
}

/// Layer 2: the assist's state and the stick's intent become the car's
/// aim and trigger.
#[allow(clippy::type_complexity)]
pub fn assist_drive(
    time: Res<Time>,
    terrain: Option<Res<crate::ai::SharedTerrain>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut players: Query<(&mut Assist, &mut PlayerIntent, &Weapon, &Position, &Team, &Health, Has<NoInput>, Option<&PlayerEnergy>, Option<&CarRadius>), With<LocalPlayer>>,
    cars: Cars,
    things: Query<(&Position, Option<&Collider>, Option<&LinearVelocity>, Option<&Health>, Option<&Explosive>), HurtableThing>,
) {
    let dt = time.delta_secs();
    let camera = cameras.single().ok();
    let blocked = |a: Vec2, b: Vec2| terrain.as_ref().is_some_and(|t| t.0.line_collides(a, b));
    let foe_of = |entity: Entity| {
        cars.get(entity)
            .ok()
            .map(|(_, _, at, _, radius, _, vel)| Foe { pos: at.0, vel: vel.map_or(Vec2::ZERO, |v| v.0), radius: radius.0 })
            .or_else(|| {
                // A damageable thing: led by its speed if it moves.
                things.get(entity).ok().map(|(at, collider, vel, ..)| Foe {
                    pos: at.0,
                    vel: vel.map_or(Vec2::ZERO, |v| v.0),
                    radius: thing_radius(collider),
                })
            })
    };
    for (mut assist, mut intent, gun, position, team, health, off, stored, own_radius) in &mut players {
        if health.hp <= 0 {
            continue;
        }
        let (from, range) = (position.0, gun.options.range);
        // The lock holds while its car or thing lives and is not far away.
        if let Some(lock) = assist.lock {
            let near = |at: Vec2| closer_by_chebyshev(from, at, range * LOCK_RANGE_FACTOR);
            let held = cars.get(lock).is_ok_and(|(_, other, at, _, _, health, _)| is_enemy(team, other, health) && near(at.0))
                || things.get(lock).is_ok_and(|(at, _, _, health, _)| thing_alive(health) && near(at.0));
            if !held {
                assist.lock = None;
            }
        }
        // With no lock, what the aim help would take, near and in sight.
        let policy = FirePolicy::assist(assist.auto_aim, assist.auto_fire);
        let soft = if assist.lock.is_some() || !policy.wants_target() {
            None
        } else {
            let wanted = |car: &CarItem| {
                let (_, other, at, visible, radius, health, _) = *car;
                is_enemy(team, other, health)
                    && visible.0
                    && camera.is_none_or(|(c, t)| in_view(c, t, at.0, radius.0))
                    && closer_by_chebyshev(from, at.0, range)
                    && !blocked(from, at.0)
            };
            let kept = assist.soft.and_then(|e| cars.get(e).ok()).filter(wanted).map(|c| c.0);
            fire_blocks::acquire(kept, || cars.iter().filter(wanted).map(|c| (c.0, c.2.0)).collect(), from)
        };
        if assist.soft != soft {
            debug!("assist: soft target {:?} -> {:?}", assist.soft, soft);
            assist.soft = soft;
        }
        // The Hammer works by itself, and a car nobody drives takes no help.
        if off || gun.kind.auto_fire() {
            continue;
        }
        // Out of energy, firing would only click (and overload the store).
        let dry = fire_blocks::energy_paused(&policy, assist.dry, stored.map(|e| &e.0), &gun.options, gun.kind);
        if assist.dry != dry {
            debug!("assist: auto-fire {}", if dry { "paused, out of energy" } else { "resumed" });
            assist.dry = dry;
        }
        // Never shoot an explosive while the car is in its blast.
        let close = assist.target().is_some_and(|t| {
            things.get(t).is_ok_and(|(at, _, _, _, explosive)| {
                fire_blocks::blast_held(&policy, assist.too_close, from, own_radius.map_or(0.0, |r| r.0), at.0, explosive.map(|e| e.blast.range))
            })
        });
        if assist.too_close != close {
            debug!("assist: {} fire, too close to the blast", if close { "holding" } else { "resuming" });
            assist.too_close = close;
        }
        let Some(foe) = assist.target().and_then(foe_of) else {
            assist.pulse = 0.0;
            continue;
        };
        debug!("assist: target {:?} at {:?}, gun at {:?}, aim_help={}", assist.target(), foe.pos, gun.at, assist.auto_aim);
        if policy.aim {
            let aim = fire_blocks::aim_direction(policy.lead, gun.at, foe.pos, foe.vel, gun.options.bullet_speed);
            if aim != Vec2::ZERO {
                intent.aim_dir = aim;
                if !intent.gadget {
                    intent.look = reach(foe.pos - from);
                }
            }
        }
        let facts = fire_blocks::Facts {
            in_reach: fire_blocks::in_reach(&policy, from, foe.pos, range, || blocked(from, foe.pos)),
            // A gun with a barrel must point at the target; a coil or a wave
            // has none.
            pointing: fire_blocks::pointing(&policy, gun.kind.is_complex(), &gun.fire_range(), foe.pos, foe.radius),
            dry,
            held: close,
        };
        let pull = fire_blocks::pull(&policy, fires_on_pulse(gun.kind), &mut assist.pulse, dt, facts);
        if pull.fire {
            intent.fire = true;
        }
        if pull.accurate {
            intent.fire_accurate = true;
        }
    }
}
