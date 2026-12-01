//! `BoostByHand`: the player's boost, the accelerator's button held until the
//! gadget has worked, as the Smart scheme's side order.
//!
//! New in the port (C# had the pad's gadget button only). It was a job of the
//! assist (`assist::boost`, `Assist::boost`, stepped every frame by
//! `assist_boost`); since `docs/plans/AI_COMPOSITION.md`, step 5c, it is
//! [`OrderKind::Boost`], a **side order** of the player's
//! ([`OrderKind::alongside`](crate::ai::OrderKind::alongside): carried out
//! beside the first order, never in its place) that the player's tree runs in
//! its side lane ([`Alongside`](super::Alongside), [`player_ai`](crate::ai::trees::player_ai)).
//! The assist gives it (`assist::boost`).
//!
//! A boost is the button held until [`Accelerator::active`] shows the gadget
//! has worked (it works once the button has been held for
//! [`CHARGE`](crate::gadget::accelerator::CHARGE) s), then let go. The time is
//! the gadget's own, read off it, not copied here.
//!
//! - **Not ready**: a boost whose gadget is not ready ([`Accelerator::ready`]:
//!   the energy bar is whole) when it is to start does nothing at all (a press
//!   that is not ready only fizzles for a quarter of the boost and pings):
//!   [`Finish::NotReady`], the order `Failed`, nothing written. Only the first
//!   step asks: once the button is down the gadget's own `ready` turns false
//!   when it works.
//! - **A device wins**: when a device holds the gadget button
//!   ([`PlayerView::manual`](crate::ai::PlayerView)) the job is dropped and
//!   nothing is written ([`Finish::Gone`]); a boost the player pressed himself
//!   is not repeated.
//! - A job that does not see the gadget work within [`HOLD_MAX`] s lets go and
//!   cancels it ([`Finish::Failed`]; it never happens with the real gadget,
//!   which works in `CHARGE` s).
//!
//! How the order ends: [`Finish::Done`] is the order `Done`, the rest `Failed`
//! (the player's orders are `RemoveOnTry`). An order that cannot start (the car
//! has no accelerator) fails at once.
//!
//! [`step`] is a pure function of a [`Scene`] and the job, so it is tested with
//! no world; [`BoostByHand`] reads the scene off the blackboard and returns the
//! button as [`Orders`] (`gadget`), and asks for the gadget's cancel from the
//! blackboard. It writes no stick, no aim and no look: the car goes on driving
//! (the accelerator ignores the aim), whoever drives it.
//!
//! [`Accelerator::active`]: crate::gadget::accelerator::Accelerator::active
//! [`Accelerator::ready`]: crate::gadget::accelerator::Accelerator::ready
//! [`OrderKind::Boost`]: crate::ai::OrderKind::Boost

use flatbt::BtAction;

use crate::ai::blackboard::AiBlackboard;
use crate::ai::orders::{GadgetButton, Orders};
use crate::gadget::accelerator::CHARGE;

/// The longest the button is held waiting for the gadget to work, s: the
/// charge and half a second for slow steps.
pub const HOLD_MAX: f32 = CHARGE + 0.5;

/// A boost in hand: the button is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Boosting {
    /// Seconds the button has been held.
    held: f32,
}

/// What a boost reads of the car each step.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// The gadget's energy is whole.
    pub ready: bool,
    /// The gadget has worked for this hold.
    pub active: bool,
    /// A device holds the gadget button itself.
    pub manual: bool,
    pub dt: f32,
}

/// How a boost ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    /// The gadget worked and the button is up.
    Done,
    /// A device took the button, or the car lost its gadget.
    Gone,
    /// The energy was not whole when it was to start.
    NotReady,
    /// Held for [`HOLD_MAX`] s without the gadget working.
    Failed,
}

/// What a boost does this step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// `Some(true)` the button is held, `Some(false)` it is let go; `None`
    /// the brain does not touch it.
    pub hold: Option<bool>,
    /// The gadget is cancelled (a hold that did not work).
    pub cancel: bool,
    pub finished: Option<Finish>,
}

/// One step of a boost.
pub fn step(h: &mut Boosting, s: &Scene) -> Step {
    if s.manual {
        return Step { finished: Some(Finish::Gone), ..Step::default() };
    }
    if s.active {
        return Step { hold: Some(false), finished: Some(Finish::Done), ..Step::default() };
    }
    if h.held == 0.0 && !s.ready {
        return Step { finished: Some(Finish::NotReady), ..Step::default() };
    }
    h.held += s.dt.max(f32::EPSILON);
    if h.held > HOLD_MAX {
        return Step { hold: Some(false), cancel: true, finished: Some(Finish::Failed) };
    }
    Step { hold: Some(true), ..Step::default() }
}

/// The action's invocation: the job, and how it ended once it has.
#[derive(Clone, Copy, Debug)]
pub struct Boost {
    job: Boosting,
    finished: Option<Finish>,
}

/// The player's `Boost` side order: hold the accelerator's button until the
/// gadget has worked, then let go. See the module.
#[derive(Clone, Copy, Debug, Default)]
pub struct BoostByHand;

impl BtAction<AiBlackboard, Orders> for BoostByHand {
    type State = Boost;

    fn start(&self, bb: &mut AiBlackboard, _: ()) -> Option<Boost> {
        // The car's accelerator: without one the order fails at once.
        bb.player.boost?;
        Some(Boost { job: Boosting::default(), finished: None })
    }

    fn is_in_progress(&self, boost: &Boost, _: &AiBlackboard, _: ()) -> bool {
        boost.finished.is_none()
    }

    fn tick(&self, boost: &mut Boost, bb: &mut AiBlackboard, _: ()) -> Orders {
        // The car lost its gadget: the job is over, nothing to cancel.
        let Some(view) = bb.player.boost else {
            boost.finished = Some(Finish::Gone);
            return Orders::default();
        };
        let scene = Scene { ready: view.ready, active: view.active, manual: bb.player.manual.gadget, dt: bb.step };
        let out = step(&mut boost.job, &scene);
        if out.cancel {
            bb.cancel_gadget();
        }
        boost.finished = out.finished;
        let gadget = out.hold.map(|held| if held { GadgetButton::Hold } else { GadgetButton::Release });
        Orders { gadget, ..Orders::default() }
    }

    fn complete(&self, boost: &mut Boost, _: &mut AiBlackboard, _: ()) -> bool {
        boost.finished == Some(Finish::Done)
    }
}
