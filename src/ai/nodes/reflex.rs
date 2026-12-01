//! `FireReflex`: the Smart player's aim and trigger, the reflex that runs
//! every step beside the order lanes of the player's tree.
//!
//! New in the port (`docs/plans/AI_COMPOSITION.md`, step 6; the C# game had only
//! the player's aim help, [`crate::weapon::aim_help`]). It is what was left of
//! the assist's `assist_drive` once the orders had moved out (goto, grab and drop,
//! boost): turn the gun on the assist's target, hold the trigger while the gun
//! is on it, with the accurate-shot pulses, the energy pause and the blast
//! safety. The blocks are the shared ones of [`crate::ai::fire_blocks`] under
//! [`FirePolicy::assist`]; the choice of the target (a tap's lock, the soft
//! target) stays the assist's ([`crate::assist::choose_target`]) and arrives on
//! the blackboard ([`PlayerView::target`]).
//!
//! It is an action that never ends while the car has a gun, ticked every step
//! by [`Alongside`](super::Alongside)'s reflex lane whatever the orders do, so
//! it runs during a drive, a grab or a boost and under a manual stick: aim and
//! fire are never masked ([`masked`](crate::ai::player::masked)). It writes
//! [`Orders::aim_dir`], [`Orders::look`], [`Orders::held`] and
//! [`Orders::accurate`], which [`carry_out_player`](crate::ai::player::carry_out_player)
//! puts into the intent; what it keeps from step to step (the hysteresis of the
//! energy pause and the blast hold, the pulse timer) is
//! [`PlayerView::reflex`], where the lock ring reads it.
//!
//! # Where each branch of `assist_drive` went
//!
//! | Branch of the old system | Where |
//! |---|---|
//! | dead car: nothing | `carry_out_player` and the tree's `Skip` (the gather skips a dead or inactive car); the assist's [`choose_target`](crate::assist::choose_target) skips it too |
//! | the lock holds while it lives, of another team (a car) or alive (a thing), within twice the gun's range; else cleared | the assist: `choose_target` |
//! | no lock: the soft target (kept while it qualifies, else the nearest that is an enemy, visible for auto aim, on the screen, in range, in sight), none when neither toggle is on | the assist: `choose_target` (it needs the camera) |
//! | the Hammer and the Zombie's bite work by themselves, and a car nobody drives takes no help: nothing more is done (the energy and blast state are left as they were) | [`step`]: `off` (`PlayerView::off`, [`NoInput`](crate::controls::NoInput)) or `GunView::kind.auto_fire()` returns at once |
//! | out of energy: auto-fire pauses, with a resume level; `Assist::dry` | [`step`]: [`fire_blocks::energy_paused`] with [`ReflexState::dry`] (the energy store as [`EnergyView`](crate::ai::player::EnergyView)) |
//! | never shoot an explosive while the car is in its blast; `Assist::too_close` | [`step`]: [`fire_blocks::blast_held`] with [`ReflexState::too_close`] (the target's `blast` is on [`AimTarget`]); the ring reads it |
//! | the target no longer there (it was only an entity): the pulse timer is reset, nothing is written | [`step`]: `target` is `None`; the aim and the camera's lean are left to the devices |
//! | aim at where the target will be (led by the bullets' speed), from the gun's pivot, unless auto aim is off or the target is on the gun | [`step`]: [`fire_blocks::aim_direction`] into [`Orders::aim_dir`] (not written for a zero direction) |
//! | the camera looks that way unless the gadget's button is down: `reach(target - car)` | [`Orders::look`], dropped by [`write_orders`](crate::ai::player::write_orders) when the button is down |
//! | the trigger: auto fire on, target in the gun's range and in sight, the gun pointing at it (a gun with no barrel needs no pointing), no pause, no hold | [`step`]: [`fire_blocks::in_reach`], [`pointing`](fire_blocks::pointing), [`fire_blocks::pull`] into [`Orders::held`] |
//! | the accurate-shot pulse of the Railgun, rockets and Shotgun: at once, then every 0.3 s while firing | [`step`]: [`fire_blocks::pull`] with [`ReflexState::pulse`], into [`Orders::accurate`] (counted in fixed steps, not frames) |
//! | the intent written every frame, after the devices | the fixed step (`carry_out_player`); [`hold_brain_stick`](crate::ai::player::hold_brain_stick) puts the aim, the lean and the trigger back in the frames with no step |
//! | the trigger raised, never lowered: the devices let it go each frame | the brain lowers what it raised itself unless a hand holds it ([`write_orders`](crate::ai::player::write_orders), `Flags::fire_held`) |

use bevy::prelude::*;
use flatbt::BtAction;

use crate::ai::blackboard::AiBlackboard;
use crate::ai::fire_blocks::{self, Facts, FirePolicy};
use crate::ai::orders::Orders;
use crate::ai::player::{AimTarget, EnergyView, GunView, ReflexState};
use crate::controls::reach;
use crate::weapon::model::{Energy, FireRange};

/// What the reflex looks at in a step.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// The car's middle, what the camera leans from and reach is measured from.
    pub pos: Vec2,
    /// The car's radius.
    pub radius: f32,
    pub gun: GunView,
    /// The numbers `TargetInFireRange` reads, as the gun points now.
    pub fire_range: FireRange,
    pub target: Option<AimTarget>,
    pub energy: Option<EnergyView>,
    /// `Settings::auto_aim` and `auto_fire`.
    pub auto_aim: bool,
    pub auto_fire: bool,
    /// Nobody drives the car.
    pub off: bool,
    /// The length of the step, s.
    pub dt: f32,
}

/// The store the energy pause reads, from what the blackboard has of it.
fn store(energy: EnergyView) -> Energy {
    let mut store = Energy::default();
    store.current = energy.level;
    store.overloaded = energy.overloaded;
    store
}

/// One step of the reflex: the aim, the camera's lean and the trigger for this
/// step, from the scene; `state` is what it keeps. `blocked` says whether a wall
/// is between two points (asked only when the target is near enough).
pub fn step(state: &mut ReflexState, scene: &Scene, blocked: impl FnOnce(Vec2, Vec2) -> bool) -> Orders {
    let gun = scene.gun;
    // The Hammer works by itself, and a car nobody drives takes no help.
    if scene.off || gun.kind.auto_fire() {
        return Orders::default();
    }
    let policy = FirePolicy::assist(scene.auto_aim, scene.auto_fire);
    let (from, range) = (scene.pos, gun.options.range);
    // Out of energy, firing would only click (and overload the store).
    let dry = fire_blocks::energy_paused(&policy, state.dry, scene.energy.map(store).as_ref(), &gun.options, gun.kind);
    if state.dry != dry {
        debug!(target: "tilerider::assist", "assist: auto-fire {}", if dry { "paused, out of energy" } else { "resumed" });
        state.dry = dry;
    }
    // Never shoot an explosive while the car is in its blast.
    let close = scene
        .target
        .is_some_and(|t| fire_blocks::blast_held(&policy, state.too_close, from, scene.radius, t.pos, t.blast));
    if state.too_close != close {
        debug!(target: "tilerider::assist", "assist: {} fire, too close to the blast", if close { "holding" } else { "resuming" });
        state.too_close = close;
    }
    let Some(foe) = scene.target else {
        state.pulse = 0.0;
        return Orders::default();
    };
    let mut orders = Orders::default();
    if policy.aim {
        let aim = fire_blocks::aim_direction(policy.lead, gun.at, foe.pos, foe.vel, gun.options.bullet_speed);
        if aim != Vec2::ZERO {
            orders.aim_dir = Some(aim);
            orders.look = Some(reach(foe.pos - from));
        }
    }
    let facts = Facts {
        in_reach: fire_blocks::in_reach(&policy, from, foe.pos, range, || blocked(from, foe.pos)),
        // A gun with a barrel must point at the target; a coil or a wave has none.
        pointing: fire_blocks::pointing(&policy, gun.kind.is_complex(), &scene.fire_range, foe.pos, foe.radius),
        dry,
        held: close,
    };
    let pull = fire_blocks::pull(&policy, fire_blocks::fires_on_pulse(gun.kind), &mut state.pulse, scene.dt, facts);
    orders.held = pull.fire;
    orders.accurate = pull.accurate;
    orders
}

/// `FireReflex`: [`step`] over the player's blackboard, every step while the
/// car has a gun.
#[derive(Clone, Copy, Debug, Default)]
pub struct FireReflex;

impl BtAction<AiBlackboard, Orders> for FireReflex {
    type State = ();

    fn start(&self, bb: &mut AiBlackboard, _: ()) -> Option<()> {
        bb.player.gun.is_some().then_some(())
    }

    fn is_in_progress(&self, _: &(), bb: &AiBlackboard, _: ()) -> bool {
        bb.player.gun.is_some()
    }

    fn tick(&self, _: &mut (), bb: &mut AiBlackboard, _: ()) -> Orders {
        let (Some(gun), Some(range)) = (bb.player.gun, bb.gun.map(|g| g.range)) else {
            return Orders::default();
        };
        let view = bb.player;
        let scene = Scene {
            pos: bb.pos,
            radius: bb.radius,
            gun,
            fire_range: range,
            target: view.target,
            energy: view.energy,
            auto_aim: view.auto_aim,
            auto_fire: view.auto_fire,
            off: view.off,
            dt: bb.step,
        };
        let mut state = view.reflex;
        let orders = step(&mut state, &scene, |a, b| bb.line_collides(a, b));
        if state != view.reflex {
            bb.player.reflex = state;
        }
        orders
    }

    /// The gun is gone: a car with none has nothing to do.
    fn complete(&self, _: &mut (), _: &mut AiBlackboard, _: ()) -> bool {
        true
    }
}
