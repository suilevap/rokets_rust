//! The player's car in the brain: its blackboard, the marker that tells it
//! from an AI car, and the manual-stick mask.
//!
//! New in the port (`docs/plans/AI_COMPOSITION.md`, step 3; C# had no such
//! thing: the player's `PlayerCarControl` was never a behaviour-tree
//! control). While the Smart scheme is on ([`crate::assist::sync_assist`])
//! the `LocalPlayer` car has an [`AiBlackboard`], filled by the same gather
//! as every AI car's, and the marker [`PlayerBrain`], and (step 5) a tree,
//! [`trees::player_ai`](super::trees::player_ai): `ExecuteOrders` over the
//! order trees, with no autonomy of its own. The player's `GoTo` is an order
//! of its (`assist::goto`), carried out by the tree, and so are its grab and
//! drop (`assist::magnet`: [`GrabByHand`](super::nodes::GrabByHand),
//! [`DropByHand`](super::nodes::DropByHand)) and its boost (`assist::boost`:
//! [`BoostByHand`](super::nodes::BoostByHand), a side order that runs beside the
//! first) and, since step 6, its aim and trigger: the fire reflex
//! ([`FireReflex`](super::nodes::FireReflex)), a lane of the tree that runs every
//! step whatever the orders do, at the target the assist chose. The assist writes
//! no intent now. With no order and no gun the tree fails and writes nothing: the
//! intent is the devices'.
//!
//! # The marker
//!
//! A blackboard is not a sign of an AI car any more, so every place that took
//! it for one has to tell the player's car apart. [`PlayerBrain`] is the
//! one marker for that: `Without<PlayerBrain>` where the car must stay out
//! (`ai::carry_out`, `AIAdjustment`, `SetPath`, `GrabCargoOrder`'s
//! `ActionOnGrab`, the support AI's friend minds) and `With<PlayerBrain>`
//! for the player's own systems below. See `ARCHITECTURE.md` for the audit.
//!
//! # What the player's blackboard has that an AI car's has not
//!
//! [`PlayerView`], in [`AiBlackboard::player`]:
//!
//! - [`Manual`]: what a device holds this frame, the stick and the gadget's
//!   button. The devices write the intent afresh every frame, and the
//!   assist writes over it after them, so it is noted between the two
//!   ([`note_manual_input`], in the assist's chain). It is the same test as
//!   `GoTo` made for itself (`intent.move_dir != 0`) and the magnet job
//!   (`intent.gadget`), taken once.
//! - the lock and the soft target of the [`Assist`] (copied in every step by
//!   [`gather_player`]), and the target they come to ([`AimTarget`]: where it
//!   is, how fast it goes, how big, how far its blast reaches) with the gun
//!   ([`GunView`]), the two toggles and whether anyone drives the car: what the
//!   fire reflex reads;
//! - the energy store's level and whether the gun is overloaded, which the
//!   fire policy (a pause while the gun cannot pay) reads;
//! - what the reflex keeps from step to step ([`ReflexState`]: the energy
//!   pause, the blast hold, the pulse timer) and the aim, lean and trigger it
//!   wrote last, for [`hold_brain_stick`];
//! - the accelerator's `ready` and `active` ([`BoostView`]), which the boost
//!   reads.
//!
//! The gadget's state is the [`magnet`](AiBlackboard::magnet) every car
//! has.
//!
//! # The manual-stick mask
//!
//! The stick is not an order but a mask: while a device pushes it,
//!
//! - what the brain would write to the car's movement is dropped
//!   ([`masked`] with [`Channel::Movement`]; [`write_orders`]), the stick the
//!   car's tree clears at the end of an action included;
//! - the player's orders that drive end with
//!   [`OrderOutcome::Cancelled`](super::OrderOutcome::Cancelled) ([`masks_movement`], [`cancel_on_manual`]);
//! - aiming and firing go on.
//!
//! A device holding the gadget's button wins over the brain's gadget writes
//! ([`Channel::Gadget`]): the cargo orders' own manual test is
//! [`Manual::gadget`] (they stand still under a hand), and the brain's gadget
//! cancel is dropped too. The player's orders that drive are the `Move` and
//! `PressButton` ones ([`OrderKind::drives`]); a stick does not end the cargo
//! orders, the player drives the car into reach while they wait.
//! A car that is dead or [`Inactive`] is written nothing at all.
//!
//! The mask applies to the brain's writes only. The player's orders that drive
//! also end when the car is dead or nobody drives it ([`NoInput`]): all of
//! the player's orders, `Cancelled` too, so a drive is not taken up again
//! after a respawn.
//!
//! A cancelled first order makes the tree think at once
//! ([`AiBlackboard::interrupt_orders`]), which drops the order's subtree, and
//! lets go of the magnet's button if the order held it, as a replaced order
//! does ([`order_queue::cancel_orders`](super::order_queue), shared with
//! `CancelOrders`). Not ported (nothing to port; the rule is new): the
//! cancelled order does not stop what a block of the tree was doing, but the
//! block is dropped and the next write is the hand's.
//!
//! # The trigger's owner
//!
//! The devices write the trigger afresh every frame; the brain, in the fixed
//! step, raises it (the fire reflex's [`Orders::held`], the AI's `fire`, a
//! thinking pass's `Fire!`) and lowers what it raised itself: the step after one
//! that held it ([`PlayerView::held_fire`], [`Flags::fire_held`]) in which it
//! does not hold it again and no hand holds it ([`Manual::fire`], noted by
//! [`note_manual_input`] before anything is put back). So a trigger a hand holds
//! is never let go, a trigger the brain held does not outlive its target in a
//! frame with several steps, and the devices' per-frame reset stays the release
//! at the end of a frame (the old rule: "the devices and the assist own its
//! release"; the assist no longer writes). The accurate pull
//! ([`PlayerIntent::fire_accurate`]) is a pulse the gun takes, never lowered here.
//!
//! # The stick between steps
//!
//! The devices (`PreUpdate`) write the stick afresh every frame, the assist
//! writes after them, and the tree runs in `FixedUpdate`, after both, for as
//! many steps as the frame holds (none, or several). An AI car's stick stays
//! as its last step left it; the player's would be zero in the frames the
//! devices wrote last. [`hold_brain_stick`] (the assist chain, after
//! [`note_manual_input`], so the hand is told from the brain first) puts the
//! stick the brain drove with ([`PlayerView::held`], noted by
//! [`carry_out_player`]) back unless a hand is on the stick, so the `Update`
//! systems that read it and the next step's gather (`MoveBase`'s stuck check
//! reads the car's own stick) see what an AI car's would. Written afresh by
//! every step the order drives; once nothing drives, [`carry_out_player`]
//! lets the held stick go. The gun's are put back the same way: the aim, the
//! camera's lean and the trigger the reflex wrote ([`PlayerView::held_aim`],
//! `held_look`, `held_fire`), so that nothing between two steps sees them
//! flicker; when the reflex has none to write any more (its target is gone) the
//! devices' own aim and lean ([`PlayerView::device_aim`]) are back.

use avian2d::prelude::{Collider, LinearVelocity, Position};
use bevy::prelude::*;
use flatbt_bevy::prelude::BehaviorSystems;

use super::order_queue::cancel_orders;
use super::{AiBlackboard, GadgetButton, Order, OrderEnded, OrderKind, OrderQueue, OrderResumed, OrderSource, OrderSystems, Orders};
use crate::actions::Inactive;
use crate::assist::{Assist, HurtableThing, thing_radius};
use crate::car::CarRadius;
use crate::car::control::Team;
use crate::controls::{IntentSystems, NoInput, PlayerIntent};
use crate::explosion::{Explosive, Health};
use crate::gadget::GadgetSystems;
use crate::gadget::accelerator::Accelerator;
use crate::weapon::model::{Kind, Options};
use crate::weapon::{PlayerEnergy, Weapon};

/// Marks the player's car while it has a blackboard (the Smart scheme is
/// on). Everything that takes a blackboard for an AI car's leaves the cars
/// with this out.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct PlayerBrain;

/// What the player's devices hold this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    /// A device pushes the stick (a key, a gamepad stick, a finger).
    pub stick: bool,
    /// A device holds the gadget's button.
    pub gadget: bool,
    /// A device holds the trigger (a key, a button, the fire zone): the fire
    /// reflex does not lower it ([`write_orders`]).
    pub fire: bool,
}

/// What of the car's intent a write of the brain is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// The stick (`move_dir`).
    Movement,
    /// Where the gun aims.
    Aim,
    /// The trigger.
    Fire,
    /// The gadget's button, where it aims, its cancel.
    Gadget,
}

/// The rule of the mask in one place: whether a write of the brain to
/// `channel` is dropped while the devices hold `manual`. Movement goes to a
/// hand on the stick, the gadget to a hand on its button; aiming and firing
/// are never masked.
pub fn masked(manual: Manual, channel: Channel) -> bool {
    match channel {
        Channel::Movement => manual.stick,
        Channel::Gadget => manual.gadget,
        Channel::Aim | Channel::Fire => false,
    }
}

/// Whether a manual stick ends an order of this kind: the orders that drive
/// ([`OrderKind::drives`]) are masked like any other write to the movement;
/// `manual` is [`Manual::stick`].
pub fn masks_movement(manual: bool, kind: OrderKind) -> bool {
    kind.drives() && masked(Manual { stick: manual, ..Manual::default() }, Channel::Movement)
}

/// What only the player's blackboard fills.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerView {
    /// The devices, as [`note_manual_input`] saw them this frame.
    pub manual: Manual,
    /// The assist's lock ([`Assist::lock`]).
    pub lock: Option<Entity>,
    /// The assist's soft target ([`Assist::soft`]).
    pub soft: Option<Entity>,
    /// The energy store; `None` with no gun or accelerator to pay for.
    pub energy: Option<EnergyView>,
    /// The stick the brain drove the car with in the last fixed step (zero
    /// when it wrote none): [`hold_brain_stick`] puts it back in the
    /// frames the devices have zeroed it.
    pub held: Vec2,
    /// The gadget's button as the brain held it in the last fixed step (`None`:
    /// it did not hold it): [`hold_brain_stick`] puts the button, its aim and
    /// the camera's look back in the frames the devices have let them go.
    pub held_gadget: Option<HeldButton>,
    /// The brain's hand is on the gadget's button: its cargo order or its
    /// boost held it or let go of it in the last fixed step (what the cargo
    /// ring shows).
    pub hand: bool,
    /// The accelerator, if the car has one: what the boost reads of it.
    pub boost: Option<BoostView>,
    /// The car's gun, if it has one: what the fire reflex aims and fires with.
    pub gun: Option<GunView>,
    /// What the assist's lock, else its soft target, is as the world has it
    /// now: `None` with no target, or one that has gone.
    pub target: Option<AimTarget>,
    /// `Settings::auto_aim` ([`Assist::auto_aim`]).
    pub auto_aim: bool,
    /// `Settings::auto_fire` ([`Assist::auto_fire`]).
    pub auto_fire: bool,
    /// Nobody drives the car ([`NoInput`]): the fire reflex gives no help.
    pub off: bool,
    /// What the fire reflex keeps between steps ([`ReflexState`]).
    pub reflex: ReflexState,
    /// The aim the brain wrote in the last fixed step (`None`: it wrote none):
    /// [`hold_brain_stick`] puts it back in the frames the devices have zeroed
    /// it.
    pub held_aim: Option<Vec2>,
    /// The camera's lean the brain wrote in the last fixed step.
    pub held_look: Option<Vec2>,
    /// The brain held the trigger in the last fixed step: it is the brain's to
    /// lower ([`write_orders`]), and [`hold_brain_stick`] puts it back.
    pub held_fire: bool,
    /// The aim the devices wrote this frame, noted by [`note_manual_input`] before
    /// [`hold_brain_stick`] puts the brain's over it: what the aim goes back to
    /// when the brain has none to write any more.
    pub device_aim: Vec2,
    /// The camera's lean the devices wrote this frame, the same.
    pub device_look: Vec2,
}

/// The car's gun as the fire reflex needs it ([`Weapon`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GunView {
    /// The gun's pivot, what the aim is taken from (`Weapon::at`).
    pub at: Vec2,
    pub kind: Kind,
    /// The gun's numbers: the range, the bullets' speed, the energy a shot
    /// costs.
    pub options: Options,
}

/// What the car aims at, as the world has it ([`Assist::target`]): an enemy car
/// or a damageable thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimTarget {
    pub entity: Entity,
    pub pos: Vec2,
    /// What leads the aim for a gun whose bullets fly.
    pub vel: Vec2,
    /// Half the width of a thing, a car's radius: what the pointing test is
    /// asked about.
    pub radius: f32,
    /// The range of its blast, for an explosive thing ([`Explosive`]).
    pub blast: Option<f32>,
}

/// What the fire reflex keeps from one step to the next (it was
/// `Assist::{dry, too_close, pulse}`): the hysteresis of the energy pause and of
/// the blast hold, and the time to the next accurate-shot pulse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReflexState {
    /// Auto-fire is paused for want of energy.
    pub dry: bool,
    /// Fire at the target is held: the car is within an explosive's blast
    /// (the lock ring dims).
    pub too_close: bool,
    /// Seconds to the next accurate-shot pulse.
    pub pulse: f32,
}

/// The gadget's button held by the brain: where it aims, if it aims at all (the
/// magnet does, the accelerator's boost does not).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldButton {
    /// A way, length 0..1 of the reach (`Orders::gadget_dir`).
    pub aim: Option<Vec2>,
}

/// What the accelerator says (`Accelerator::ready`, `active`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoostView {
    /// The energy is whole: the boost would be a full one.
    pub ready: bool,
    /// The gadget has worked for this hold.
    pub active: bool,
}

/// What the store says ([`PlayerEnergy`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyView {
    /// How full it is, 0 to 1.
    pub level: f32,
    /// A shot that could not be paid overloaded it: it is locked until it
    /// is over half.
    pub overloaded: bool,
}

/// The brain's flags the write needs, as the blackboard hands them over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// The trigger pulled in a thinking pass.
    pub pulled: bool,
    /// An action ended and cleared the stick.
    pub stick_cleared: bool,
    /// The gadget is to be cancelled (an action ended badly, or a cargo
    /// order was dropped while the button was held).
    pub gadget_cancel: bool,
    /// The brain held the trigger in the step before ([`PlayerView::held_fire`]):
    /// it lowers it now unless it holds it again or a hand does.
    pub fire_held: bool,
}

/// What a brain writes into the intent of the car a hand also drives: the
/// car's `orders` of this step, less what `manual` masks. Pure; the AI cars'
/// `carry_out` is the same where nothing is masked, but it owns the trigger
/// (it lets it go), where here a trigger the brain does not pull is left to
/// the devices: the brain raises it, and lowers only what it raised itself
/// (`flags.fire_held`) and no hand holds (`manual.fire`).
pub fn write_orders(intent: &mut PlayerIntent, orders: &Orders, manual: Manual, flags: Flags) {
    let mut written = *intent;
    let raised = orders.trigger() || flags.pulled;
    if raised {
        written.fire = true;
    }
    if orders.pulls_accurate() || flags.pulled {
        written.fire_accurate = true;
    }
    // The trigger the brain put down in the step before is the brain's to
    // lower; a pulse (`fire_accurate`) is the gun's to take.
    if !raised && flags.fire_held && !manual.fire {
        written.fire = false;
    }
    if let Some(aim) = orders.aim_dir {
        written.aim_dir = aim;
    }
    if !masked(manual, Channel::Movement) {
        match orders.move_dir {
            Some(m) => written.move_dir = m,
            None if flags.stick_cleared => written.move_dir = Vec2::ZERO,
            None => {}
        }
    }
    if !masked(manual, Channel::Gadget) && (flags.gadget_cancel || orders.gadget.is_some() || orders.gadget_dir.is_some()) {
        // The gadget's end clears the stick (`Control.ClearAxis`): not one a
        // hand is pushing.
        let stick = written.move_dir;
        orders.write_gadget(&mut written, flags.gadget_cancel);
        // The camera leans the way the held magnet aims (`GadgetControl` set
        // the weapon axis to it while held).
        if orders.gadget == Some(GadgetButton::Hold)
            && !flags.gadget_cancel
            && let Some(dir) = orders.gadget_dir
        {
            written.look = dir;
        }
        // Not the stick of a hand, and not the one the brain drives with this
        // step either (a boost beside a drive: the gadget's end is no end of
        // the drive).
        if masked(manual, Channel::Movement) || orders.move_dir.is_some() {
            written.move_dir = stick;
        }
    }
    // The camera leans to the target the gun aims at, unless the gadget's
    // button is down (the gadget's aim is what it looks along).
    if let Some(look) = orders.look
        && !written.gadget
    {
        written.look = look;
    }
    if written != *intent {
        *intent = written;
    }
}

/// In the assist's chain, before it writes anything: what the devices hold
/// this frame, noted on the player's blackboard. The assist's own jobs
/// overwrite the intent after this, so the fixed step could not tell a hand
/// from them otherwise.
pub fn note_manual_input(mut cars: Query<(&PlayerIntent, &mut AiBlackboard), With<PlayerBrain>>) {
    for (intent, mut brain) in &mut cars {
        let manual = Manual { stick: intent.move_dir != Vec2::ZERO, gadget: intent.gadget, fire: intent.fire };
        if brain.player.manual != manual || brain.player.device_aim != intent.aim_dir || brain.player.device_look != intent.look {
            // Nothing the tree reacts to.
            let view = &mut brain.bypass_change_detection().player;
            (view.manual, view.device_aim, view.device_look) = (manual, intent.aim_dir, intent.look);
        }
    }
}

/// Copies what the player's blackboard has of the assist, the energy store, the
/// accelerator and the gun into it, after the gather: the lock and soft target
/// as the world has them now (the fire reflex's target), the gun, the toggles,
/// whether anyone drives. What the brain itself notes (the manual input, the
/// held stick, button and aim, the reflex's state) is kept as it was.
#[allow(clippy::type_complexity)]
pub fn gather_player(
    mut brains: Query<(&mut AiBlackboard, Option<&Assist>, Option<&PlayerEnergy>, Option<&Accelerator>, Option<&Weapon>, Has<NoInput>), With<PlayerBrain>>,
    cars: Query<(&Position, &CarRadius, Option<&LinearVelocity>), With<Team>>,
    things: Query<(&Position, Option<&Collider>, Option<&LinearVelocity>, Option<&Explosive>), HurtableThing>,
) {
    for (mut brain, assist, energy, accelerator, weapon, off) in &mut brains {
        let target = assist.and_then(Assist::target).and_then(|entity| {
            cars.get(entity)
                .ok()
                .map(|(at, radius, vel)| AimTarget { entity, pos: at.0, vel: vel.map_or(Vec2::ZERO, |v| v.0), radius: radius.0, blast: None })
                .or_else(|| {
                    // A damageable thing: led by its speed if it moves.
                    things.get(entity).ok().map(|(at, collider, vel, explosive)| AimTarget {
                        entity,
                        pos: at.0,
                        vel: vel.map_or(Vec2::ZERO, |v| v.0),
                        radius: thing_radius(collider),
                        blast: explosive.map(|e| e.blast.range),
                    })
                })
        });
        let view = PlayerView {
            lock: assist.and_then(|a| a.lock),
            soft: assist.and_then(|a| a.soft),
            energy: energy.map(|e| EnergyView { level: e.0.current, overloaded: e.0.overloaded }),
            boost: accelerator.map(|a| BoostView { ready: a.ready(), active: a.active() }),
            gun: weapon.map(|w| GunView { at: w.at, kind: w.kind, options: w.options }),
            target,
            auto_aim: assist.is_some_and(|a| a.auto_aim),
            auto_fire: assist.is_some_and(|a| a.auto_fire),
            off,
            ..brain.player
        };
        if brain.player != view {
            brain.bypass_change_detection().player = view;
        }
    }
}

/// While a hand is on the stick the player's orders that drive end
/// `Cancelled` (`masks_movement`), and so do they when the car
/// is dead or nobody drives it ([`NoInput`]): those the player gave, whichever
/// place they have in the queue. The map's orders to the car are left (they
/// are masked in the write like everything else). When the order that was
/// first goes, the tree is told to think at once, and a cargo order lets go
/// of the magnet's button; an order that was suspended and is first now is
/// resumed ([`cancel_orders`]).
#[allow(clippy::type_complexity)]
pub fn cancel_on_manual(
    mut cars: Query<(Entity, &mut OrderQueue, &mut AiBlackboard, &Health, Has<NoInput>), With<PlayerBrain>>,
    mut ended: MessageWriter<OrderEnded>,
    mut resumed: MessageWriter<OrderResumed>,
) {
    for (car, mut queue, mut brain, health, off) in &mut cars {
        let stick = brain.player.manual.stick;
        let undriven = health.hp <= 0 || off;
        if !stick && !undriven {
            continue;
        }
        let doomed = |o: &Order| o.source == OrderSource::Player && (undriven || masks_movement(stick, o.kind));
        if !queue.iter().any(&doomed) {
            continue;
        }
        let brain = brain.bypass_change_detection();
        cancel_orders(car, &mut queue, Some(&mut *brain), doomed, &mut ended, &mut resumed);
        brain.order_queue = queue.clone();
    }
}

/// `ai::carry_out`, for the player's car: what its brain wrote ([`Orders`],
/// the blackboard's flags) goes into the intent through [`write_orders`].
/// With no order the tree has no orders and nothing is written: the intent is
/// the devices' and the assist's. What it drove the stick with is kept for
/// [`hold_brain_stick`].
#[allow(clippy::type_complexity)]
pub fn carry_out_player(mut cars: Query<(&mut PlayerIntent, Option<&Orders>, &Health, Has<Inactive>, &mut AiBlackboard), With<PlayerBrain>>) {
    for (mut intent, orders, health, inactive, mut brain) in &mut cars {
        let live = health.hp > 0 && !inactive;
        let brain = brain.bypass_change_detection();
        // The flags are the brain's for this step whatever happens to them.
        let pulled = brain.take_trigger();
        let stick_cleared = brain.take_stick_cleared();
        let drives = orders.is_some_and(|o| o.move_dir.is_some()) && !masked(brain.player.manual, Channel::Movement);
        let held = if live && drives { orders.and_then(|o| o.move_dir).unwrap_or(Vec2::ZERO) } else { Vec2::ZERO };
        let was = brain.player.held;
        if was != held {
            brain.player.held = held;
        }
        // The stick put back for the brain ([`hold_brain_stick`]) is let go
        // once it drives no more (its order ended, was cancelled, the car
        // died), not left for the frame: not a hand's, which is another stick.
        if was != Vec2::ZERO && held == Vec2::ZERO && intent.move_dir == was {
            intent.move_dir = Vec2::ZERO;
        }
        if !live {
            if brain.player.held_gadget.is_some() {
                brain.player.held_gadget = None;
            }
            if brain.player.hand {
                brain.player.hand = false;
            }
            // Nothing is held for a car that is dead or off, and what
            // [`hold_brain_stick`] put back for it is the devices' again.
            let view = brain.player;
            let mut written = *intent;
            if view.held_aim.is_some_and(|aim| written.aim_dir == aim) {
                written.aim_dir = view.device_aim;
            }
            if view.held_look.is_some_and(|look| written.look == look) {
                written.look = view.device_look;
            }
            if view.held_fire && !view.manual.fire {
                written.fire = false;
            }
            if written != *intent {
                *intent = written;
            }
            (brain.player.held_aim, brain.player.held_look, brain.player.held_fire) = (None, None, false);
            continue;
        }
        let gadget_cancel = brain.take_gadget_cancel() || brain.take_gadget_release(intent.gadget);
        let flags = Flags { pulled, stick_cleared, gadget_cancel, fire_held: brain.player.held_fire };
        let orders = orders.copied().unwrap_or_default();
        let mut written = *intent;
        write_orders(&mut written, &orders, brain.player.manual, flags);
        // The aim and the lean [`hold_brain_stick`] put back and the brain does
        // not write now (its target is gone) are the devices' again.
        let view = brain.player;
        if let Some(aim) = view.held_aim
            && orders.aim_dir.is_none()
            && written.aim_dir == aim
        {
            written.aim_dir = view.device_aim;
        }
        if let Some(look) = view.held_look
            && (orders.look.is_none() || written.gadget)
            && written.look == look
        {
            written.look = view.device_look;
        }
        // Not through `DerefMut` unless something changed.
        if written != *intent {
            *intent = written;
        }
        // The aim, the camera's lean and the trigger the brain holds now (for
        // [`hold_brain_stick`], and the trigger's release): the lean not under
        // a held gadget, as the write has it.
        let (held_aim, held_look) = (orders.aim_dir, orders.look.filter(|_| !written.gadget));
        let held_fire = orders.trigger() || pulled;
        if brain.player.held_aim != held_aim {
            brain.player.held_aim = held_aim;
        }
        if brain.player.held_look != held_look {
            brain.player.held_look = held_look;
        }
        if brain.player.held_fire != held_fire {
            debug!(target: "tilerider::assist", "assist: trigger {}", if held_fire { "down" } else { "up" });
            brain.player.held_fire = held_fire;
        }
        // Whether the brain holds the gadget's button now, and where it aims
        // (for [`hold_brain_stick`]), and whether its hand is on it at all.
        let writes = !masked(brain.player.manual, Channel::Gadget) && !flags.gadget_cancel;
        let held_gadget = (writes && orders.gadget == Some(GadgetButton::Hold)).then_some(HeldButton { aim: orders.gadget_dir });
        let hand = writes && orders.gadget.is_some();
        if brain.player.held_gadget != held_gadget {
            brain.player.held_gadget = held_gadget;
        }
        if brain.player.hand != hand {
            brain.player.hand = hand;
        }
    }
}

/// In the assist's chain, right after [`note_manual_input`]: the devices write
/// the stick afresh each frame (zero with no hand on it), and the brain
/// writes it in the fixed step, which a frame may not run and which comes
/// after the frame's `Update` systems that read it (the engine's sound, the
/// speed trail). So with no hand on the stick the stick the brain drove with
/// is put back, as an AI car's stays between its steps; and the next step's
/// gather sees it as the car's own stick (`MoveBase`'s stuck check reads it).
/// The brain writes it again every step it drives, so it holds only until the
/// next one; with no order it is zero.
///
/// The gadget's button is the same: the devices let it go every frame, so
/// with no hand on it the button the brain holds (its cargo order, aiming
/// the magnet) is put back with its aim and the camera's look, to be seen by
/// whatever reads the intent in a frame with no fixed step. The brain
/// writes it again every step; a hand on the button is the hand's.
pub fn hold_brain_stick(mut cars: Query<(&mut PlayerIntent, &AiBlackboard), With<PlayerBrain>>) {
    for (mut intent, brain) in &mut cars {
        let view = brain.player;
        if view.held != Vec2::ZERO && !view.manual.stick && intent.move_dir != view.held {
            intent.move_dir = view.held;
        }
        if let Some(held) = view.held_gadget
            && !view.manual.gadget
        {
            match held.aim {
                Some(dir) => {
                    if !intent.gadget || intent.gadget_dir != Some(dir) || intent.gadget_at.is_some() || intent.look != dir {
                        intent.gadget = true;
                        intent.gadget_dir = Some(dir);
                        intent.gadget_at = None;
                        intent.look = dir;
                    }
                }
                // A button with no aim (the accelerator's): only the button.
                None if !intent.gadget => intent.gadget = true,
                None => {}
            }
        }
        // The gun: the aim the fire reflex wrote is never a hand's to take
        // (the devices zero it each frame), the camera leans along it unless
        // the gadget's button is down, and the trigger it held stays held, a
        // hand's own trigger being the hand's.
        if let Some(aim) = view.held_aim
            && intent.aim_dir != aim
        {
            intent.aim_dir = aim;
        }
        if let Some(look) = view.held_look
            && !intent.gadget
            && intent.look != look
        {
            intent.look = look;
        }
        if view.held_fire && !view.manual.fire && !intent.fire {
            intent.fire = true;
        }
    }
}

/// The player's brain's systems, to order against.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlayerBrainSystems;

/// The fixed-step systems of the player's brain. [`note_manual_input`]
/// belongs to the assist's chain in `PreUpdate`.
pub struct PlayerBrainPlugin;

impl Plugin for PlayerBrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                // After the orders sent are applied, before the tree's copy
                // of the queue is made into the gather's.
                cancel_on_manual.after(OrderSystems).before(super::gather_blackboards),
                gather_player.after(super::gather_blackboards).before(BehaviorSystems),
                // The gadget reads the intent written this step.
                carry_out_player.in_set(IntentSystems).after(BehaviorSystems).before(GadgetSystems),
            )
                .in_set(PlayerBrainSystems),
        );
    }
}
