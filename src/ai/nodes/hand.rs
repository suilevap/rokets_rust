//! `GrabByHand` and `DropByHand`: the player's grab and drop, the magnet
//! orders of the Smart scheme, with the extras of a hand-driven car.
//!
//! New in the port (C# had no such scheme), built on the enemies' rules: the
//! button's timings and the conditions to let go are
//! [`crate::gadget::handling`], the same functions
//! [`GrabByChainGadget`](super::GrabByChainGadget) and
//! [`DropByChainGadget`](super::DropByChainGadget) use. They were a job of the assist
//! (`assist::magnet`, `Assist::cargo`, stepped every frame by
//! `assist_cargo`); since `docs/plans/AI_COMPOSITION.md`, step 5b, they are
//! the actions the player's brain ([`player_ai`](crate::ai::trees::player_ai))
//! runs for the player's cargo orders: [`OrderKind::GrabCargo`] ([`GrabByHand`])
//! and [`OrderKind::MoveCargo`] ([`DropByHand`]), given with
//! [`OrderSource::Player`](crate::ai::OrderSource) by the assist
//! (`assist::magnet`). The map's [`GrabByChainGadget`](super::GrabByChainGadget) and
//! [`DropByChainGadget`](super::DropByChainGadget) stay as they were, for the AI's cars (their trees are
//! not touched): they drive the car to the cargo and the drop point by
//! themselves; the player's hand does not, the player drives.
//!
//! A job ([`Handling`]) goes through three phases:
//!
//! - **Waiting**: the target is out of reach (further than
//!   [`NEAR`] or behind a wall). The request stays pending for
//!   [`PENDING_SECS`] while the player drives (the stick is never touched),
//!   and its marker stays on, so the player sees what the car will take.
//! - **Holding**: the magnet's button is held, aimed at the cargo (a unit way,
//!   as the AI aims) or at the drop point. A grab lets go when the magnet has
//!   the *cargo itself* in its sights and the first second is over (the AI
//!   lets go at any candidate); a drop when the towed cargo lies within its
//!   radius plus the order's of the point ([`DROP_SLACK`] for the player's),
//!   or after [`HOLD_MAX`] s.
//! - **Releasing**: the button is up, for the magnet to see it in a fixed step;
//!   the job ends when the magnet shows the cargo linked (grab) or nothing on
//!   the rope (drop), or fails after [`RELEASE_SECS`].
//!
//! A job ends [`Finish::Done`], [`Finish::Gone`] (the cargo or the rope is
//! gone), [`Finish::TimedOut`] or [`Finish::Failed`]; the last two, and a
//! cargo lost while the button is held, cancel the gadget. While a device
//! holds the gadget button itself the action leaves it alone (the manual hand
//! wins: [`PlayerView::manual`](crate::ai::PlayerView)) and only notices when the job is done.
//!
//! How the order ends: [`Finish::Done`] is the order `Done`,
//! [`Finish::TimedOut`] `TimedOut` and the rest `Failed`
//! ([`AiBlackboard::time_out`]; the player's orders are `RemoveOnTry`). An
//! order that cannot start (no magnet, no such cargo, nothing towed, or not the
//! cargo the order names) fails at once: a cargo order started, or resumed
//! after a higher one, reads the magnet and the cargo afresh.
//!
//! [`step`] is a pure function of a [`Scene`] and the job, so it is tested
//! with no world; [`GrabByHand`] and [`DropByHand`] read the scene off the
//! blackboard and return the button and the aim as [`Orders`]
//! (`gadget`, `gadget_dir`), and ask for the gadget's cancel from the
//! blackboard.
//!
//! Not ported (not in C# at all): driving to the cargo by itself; the stick
//! keeps driving, the magnet's own rule that a dragged cargo stands the car
//! (`gadget::use_magnets`) holds. Not written: the gun's aim (`aim_dir`), the
//! assist's (the AI's cargo actions turn the gun along the magnet's aim).

use bevy::math::Vec2;
use bevy::prelude::Entity;
use flatbt::BtAction;

use crate::ai::blackboard::AiBlackboard;
use crate::ai::order_queue::OrderKind;
use crate::ai::orders::{GadgetButton, Orders};
use crate::gadget::REACH;
use crate::gadget::handling::{HOLD_MAX, NEAR, closer_than, drop_holds, grab_holds};

/// A request that cannot be carried out yet waits this long, s.
pub const PENDING_SECS: f32 = 10.0;
/// After the button is let go the magnet must show the result within this, s.
pub const RELEASE_SECS: f32 = 0.5;
/// A dropped cargo counts as on its point when its middle is within its own
/// radius plus this of it (the AI's order radius `R`): the radius of the
/// player's drop order.
pub const DROP_SLACK: f32 = 0.75;

/// What the hand was asked to do with the magnet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// Take this thing on the rope.
    Grab(Entity),
    /// Let the towed cargo go over this point (world), when its middle is
    /// within its own radius plus `radius` of it.
    Drop { at: Vec2, radius: f32 },
}

/// Where a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    Holding,
    Releasing,
}

/// A job and how far it has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handling {
    pub job: Job,
    pub phase: Phase,
    /// Seconds in the phase.
    since: f32,
    /// Seconds spent waiting, all in all.
    waited: f32,
}

impl Handling {
    pub fn new(job: Job) -> Handling {
        Handling { job, phase: Phase::Waiting, since: 0.0, waited: 0.0 }
    }

    /// Whether the magnet's button is in the hand (held or just let go), so
    /// that dropping the job must cancel it.
    pub fn engaged(&self) -> bool {
        self.phase != Phase::Waiting
    }
}

/// A thing as the job sees it: where it is and how big.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub pos: Vec2,
    pub radius: f32,
}

/// What a job reads of the world each step.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// The car.
    pub from: Vec2,
    /// What is on the rope (`Magnet::towing`).
    pub towing: Option<Entity>,
    /// What the magnet would grab if let go now (`Magnet::candidate`).
    pub candidate: Option<Entity>,
    /// For a grab the thing to grab; for a drop what is towed. `None`: not
    /// there (gone, or nothing towed).
    pub cargo: Option<Spot>,
    /// No wall between the car and the target (the cargo or the point).
    pub in_sight: bool,
    /// A device holds the gadget button itself.
    pub manual: bool,
    pub dt: f32,
}

/// Where the gadget aims.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// A way, length 0..1 of the reach (`PlayerIntent::gadget_dir`).
    Dir(Vec2),
    /// A world point (`PlayerIntent::gadget_at`).
    At(Vec2),
}

/// How a job ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Done,
    /// The cargo, or the rope, was lost.
    Gone,
    /// Out of reach for [`PENDING_SECS`].
    TimedOut,
    /// Held or let go in vain.
    Failed,
}

/// What a job does this step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// `Some(true)` the button is held, `Some(false)` it is up and the hand
    /// has it; `None` the hand does not touch it.
    pub hold: Option<bool>,
    pub aim: Option<Aim>,
    /// The gadget is cancelled (what it holds goes, nothing is linked).
    pub cancel: bool,
    pub finished: Option<Finish>,
}

impl Step {
    fn end(finish: Finish, cancel: bool) -> Step {
        Step { hold: cancel.then_some(false), aim: None, cancel, finished: Some(finish) }
    }
}

/// One step of a job.
pub fn step(h: &mut Handling, s: &Scene) -> Step {
    match h.job {
        Job::Grab(cargo) => step_grab(h, s, cargo),
        Job::Drop { at, radius } => step_drop(h, s, at, radius),
    }
}

fn step_grab(h: &mut Handling, s: &Scene, cargo: Entity) -> Step {
    if s.towing == Some(cargo) {
        return Step { finished: Some(Finish::Done), ..Step::default() };
    }
    let Some(spot) = s.cargo else {
        return Step::end(Finish::Gone, h.engaged());
    };
    if s.manual {
        return Step::default();
    }
    let aim = Some(Aim::Dir((spot.pos - s.from).normalize_or_zero()));
    if h.phase == Phase::Waiting {
        h.waited += s.dt;
        if h.waited > PENDING_SECS {
            return Step::end(Finish::TimedOut, false);
        }
        if s.towing.is_none() && closer_than(spot.pos, s.from, NEAR) && s.in_sight {
            h.phase = Phase::Holding;
            h.since = 0.0;
        } else {
            return Step::default();
        }
    }
    h.since += s.dt;
    match h.phase {
        Phase::Holding => {
            if h.since >= HOLD_MAX {
                return Step::end(Finish::Failed, true);
            }
            if !closer_than(spot.pos, s.from, REACH) {
                // Out of reach again: let go of nothing, wait for the player.
                h.phase = Phase::Waiting;
                return Step { hold: Some(false), cancel: true, ..Step::default() };
            }
            if grab_holds(s.candidate == Some(cargo), h.since) {
                Step { hold: Some(true), aim, ..Step::default() }
            } else {
                h.phase = Phase::Releasing;
                h.since = 0.0;
                Step { hold: Some(false), aim, ..Step::default() }
            }
        }
        _ => {
            if h.since > RELEASE_SECS {
                return Step::end(Finish::Failed, true);
            }
            Step { hold: Some(false), aim, ..Step::default() }
        }
    }
}

fn step_drop(h: &mut Handling, s: &Scene, at: Vec2, radius: f32) -> Step {
    let Some(spot) = s.cargo else {
        // Nothing on the rope: let go where it was is a success.
        return if h.phase == Phase::Releasing {
            Step { finished: Some(Finish::Done), ..Step::default() }
        } else {
            Step::end(Finish::Gone, h.engaged())
        };
    };
    if s.manual {
        return Step::default();
    }
    let aim = Some(Aim::At(at));
    if h.phase == Phase::Waiting {
        h.waited += s.dt;
        if h.waited > PENDING_SECS {
            return Step::end(Finish::TimedOut, false);
        }
        if closer_than(at, s.from, NEAR) && s.in_sight {
            h.phase = Phase::Holding;
            h.since = 0.0;
        } else {
            return Step::default();
        }
    }
    h.since += s.dt;
    match h.phase {
        Phase::Holding => {
            // The car stands while it drags, so the point does not leave
            // the reach: the button is held until the cargo is over it, or
            // for as long as the AI holds it at most.
            if drop_holds(closer_than(at, spot.pos, spot.radius + radius), h.since) {
                Step { hold: Some(true), aim, ..Step::default() }
            } else {
                h.phase = Phase::Releasing;
                h.since = 0.0;
                Step { hold: Some(false), aim, ..Step::default() }
            }
        }
        _ => {
            if h.since > RELEASE_SECS {
                return Step::end(Finish::Failed, true);
            }
            Step { hold: Some(false), aim, ..Step::default() }
        }
    }
}

/// `to_go_world` for the gadget's aim at a world point: a part of the reach
/// when nearer, a unit way when further (`use_magnets` clamps it to the reach
/// either way).
fn aim_at(from: Vec2, point: Vec2) -> Vec2 {
    super::to_go_world(from, point, REACH)
}

/// What a step writes, as the act of a tree: the button and the aim. The
/// cancel is asked of the blackboard by the caller.
fn act_of(out: &Step, from: Vec2) -> Orders {
    let gadget = out.hold.map(|held| if held { GadgetButton::Hold } else { GadgetButton::Release });
    let gadget_dir = out.aim.map(|aim| match aim {
        Aim::Dir(d) => d,
        Aim::At(p) => aim_at(from, p),
    });
    Orders { gadget, gadget_dir, ..Orders::default() }
}

/// The action's invocation: the job, and how it ended once it has.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    handling: Handling,
    /// The cargo the order names (what a drop reads off the rope).
    cargo: Entity,
    finished: Option<Finish>,
}

impl Hand {
    /// Where the job is.
    pub fn phase(&self) -> Phase {
        self.handling.phase
    }
}

/// A thing of the blackboard as the job sees it.
fn spot_of(bb: &AiBlackboard, entity: Entity) -> Option<Spot> {
    bb.thing(entity).map(|t| Spot { pos: t.pos, radius: t.radius })
}

/// One tick of a job: the scene off the blackboard, the step, the gadget's
/// cancel asked for, the act.
fn tick_hand(hand: &mut Hand, bb: &mut AiBlackboard) -> Orders {
    // No magnet (the car lost its gadget): the job is over, nothing to cancel.
    let Some(magnet) = bb.magnet else {
        hand.finished = Some(Finish::Gone);
        return Orders::default();
    };
    let from = bb.pos;
    let (cargo, target) = match hand.handling.job {
        Job::Grab(e) => (spot_of(bb, e), spot_of(bb, e).map(|s| s.pos)),
        Job::Drop { at, .. } => (magnet.towing.filter(|t| *t == hand.cargo).and_then(|t| spot_of(bb, t)), Some(at)),
    };
    let scene = Scene {
        from,
        towing: magnet.towing,
        candidate: magnet.candidate,
        cargo,
        in_sight: target.is_none_or(|t| !bb.line_collides(from, t)),
        manual: bb.player.manual.gadget,
        dt: bb.step,
    };
    let out = step(&mut hand.handling, &scene);
    if out.cancel {
        bb.cancel_gadget();
    }
    hand.finished = out.finished;
    act_of(&out, from)
}

/// How the order ends from how the job did.
fn complete_hand(hand: &Hand, bb: &mut AiBlackboard) -> bool {
    match hand.finished {
        Some(Finish::Done) => true,
        Some(Finish::TimedOut) => {
            bb.time_out();
            false
        }
        _ => false,
    }
}

/// The player's `GrabCargo` order: shoot the magnet at the cargo and take it,
/// once the player has driven in reach. See the module.
#[derive(Clone, Copy, Debug, Default)]
pub struct GrabByHand;

impl BtAction<AiBlackboard, Orders> for GrabByHand {
    type State = Hand;

    fn start(&self, bb: &mut AiBlackboard, _: ()) -> Option<Hand> {
        let OrderKind::GrabCargo { cargo } = bb.executing?.kind else {
            return None;
        };
        // A magnet, and a cargo that is there now.
        bb.magnet?;
        bb.thing(cargo)?;
        Some(Hand { handling: Handling::new(Job::Grab(cargo)), cargo, finished: None })
    }

    fn is_in_progress(&self, hand: &Hand, _: &AiBlackboard, _: ()) -> bool {
        hand.finished.is_none()
    }

    fn tick(&self, hand: &mut Hand, bb: &mut AiBlackboard, _: ()) -> Orders {
        tick_hand(hand, bb)
    }

    fn complete(&self, hand: &mut Hand, bb: &mut AiBlackboard, _: ()) -> bool {
        complete_hand(hand, bb)
    }
}

/// The player's `MoveCargo` order: hold the towed cargo over the point and
/// let it go there, once the player has driven in reach of the point. The
/// order's `radius` is how near its middle must be (on top of its own).
#[derive(Clone, Copy, Debug, Default)]
pub struct DropByHand;

impl BtAction<AiBlackboard, Orders> for DropByHand {
    type State = Hand;

    fn start(&self, bb: &mut AiBlackboard, _: ()) -> Option<Hand> {
        let OrderKind::MoveCargo { cargo, to, radius, drop_at } = bb.executing?.kind else {
            return None;
        };
        // The cargo the order names must be what is on the rope now.
        (bb.magnet?.towing == Some(cargo) && bb.thing(cargo).is_some()).then_some(Hand {
            handling: Handling::new(Job::Drop { at: drop_at.unwrap_or(to), radius }),
            cargo,
            finished: None,
        })
    }

    fn is_in_progress(&self, hand: &Hand, _: &AiBlackboard, _: ()) -> bool {
        hand.finished.is_none()
    }

    fn tick(&self, hand: &mut Hand, bb: &mut AiBlackboard, _: ()) -> Orders {
        tick_hand(hand, bb)
    }

    fn complete(&self, hand: &mut Hand, bb: &mut AiBlackboard, _: ()) -> bool {
        complete_hand(hand, bb)
    }
}
