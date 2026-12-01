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
//! first); the Smart scheme's other jobs (aim and fire) still write the intent
//! themselves ([`crate::assist`]) until they move over too. With no order the tree fails
//! and writes nothing: the intent is the devices' and the assist's.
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
//!   [`gather_player`]), what the shared block that acquires targets will
//!   start from;
//! - the energy store's level and whether the gun is overloaded, which the
//!   fire policy (a pause while the gun cannot pay) reads;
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
//! The mask applies to the brain's writes only. What the assist writes
//! (`assist_drive`, the jobs) is as it was. The player's orders that drive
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
//! lets the held stick go.

use bevy::prelude::*;
use flatbt_bevy::prelude::BehaviorSystems;

use super::order_queue::cancel_orders;
use super::{AiBlackboard, GadgetButton, Order, OrderEnded, OrderKind, OrderQueue, OrderResumed, OrderSource, OrderSystems, Orders};
use crate::actions::Inactive;
use crate::assist::Assist;
use crate::controls::{IntentSystems, NoInput, PlayerIntent};
use crate::explosion::Health;
use crate::gadget::GadgetSystems;
use crate::gadget::accelerator::Accelerator;
use crate::weapon::PlayerEnergy;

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
    kind.drives() && masked(Manual { stick: manual, gadget: false }, Channel::Movement)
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
}

/// What a brain writes into the intent of the car a hand also drives: the
/// car's `orders` of this step, less what `manual` masks. Pure; the AI cars'
/// `carry_out` is the same where nothing is masked, but it owns the trigger
/// (it lets it go), where here a trigger the brain does not pull is left to
/// the devices and the assist: fire is only ever raised.
pub fn write_orders(intent: &mut PlayerIntent, orders: &Orders, manual: Manual, flags: Flags) {
    let mut written = *intent;
    if orders.fire || flags.pulled {
        written.fire = true;
        written.fire_accurate = true;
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
        let manual = Manual { stick: intent.move_dir != Vec2::ZERO, gadget: intent.gadget };
        if brain.player.manual != manual {
            // Nothing the tree reacts to.
            brain.bypass_change_detection().player.manual = manual;
        }
    }
}

/// Copies what the player's blackboard has of the assist, the energy store and
/// the accelerator into it, after the gather.
#[allow(clippy::type_complexity)]
pub fn gather_player(mut cars: Query<(&mut AiBlackboard, Option<&Assist>, Option<&PlayerEnergy>, Option<&Accelerator>), With<PlayerBrain>>) {
    for (mut brain, assist, energy, accelerator) in &mut cars {
        let view = PlayerView {
            manual: brain.player.manual,
            lock: assist.and_then(|a| a.lock),
            soft: assist.and_then(|a| a.soft),
            energy: energy.map(|e| EnergyView { level: e.0.current, overloaded: e.0.overloaded }),
            held: brain.player.held,
            held_gadget: brain.player.held_gadget,
            hand: brain.player.hand,
            boost: accelerator.map(|a| BoostView { ready: a.ready(), active: a.active() }),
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
            continue;
        }
        let gadget_cancel = brain.take_gadget_cancel() || brain.take_gadget_release(intent.gadget);
        let flags = Flags { pulled, stick_cleared, gadget_cancel };
        let orders = orders.copied().unwrap_or_default();
        let mut written = *intent;
        write_orders(&mut written, &orders, brain.player.manual, flags);
        // Not through `DerefMut` unless something changed.
        if written != *intent {
            *intent = written;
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
