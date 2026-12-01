//! The Smart scheme's hand on the magnet, as the assist sees it: the orders it
//! gives (`Grab`, `DropAt`, `CancelCargo`) and the ring it shows. The work on
//! the gadget's button is not here.
//!
//! New in the port (C# had no such scheme), built on the enemies' rules. The
//! grab and drop were once a job of the assist (`Assist::cargo`, stepped every
//! frame by `assist_cargo`, writing the gadget's button into the intent); since
//! `docs/plans/AI_COMPOSITION.md`, step 5b, they are orders of the player's,
//! that the player's brain carries out
//! ([`player_ai`](crate::ai::trees::player_ai)):
//!
//! - `Grab(thing)` is [`OrderKind::GrabCargo`] (the thing), carried out by
//!   [`GrabByHand`](crate::ai::nodes::GrabByHand);
//! - `DropAt(point)` is [`OrderKind::MoveCargo`] of what is on the rope, to the
//!   point, `radius` [`DROP_SLACK`] (the AI's `R`) and `drop_at` the point,
//!   carried out by [`DropByHand`](crate::ai::nodes::DropByHand);
//! - both are given with [`OrderSource::Player`], [`OrderMode::Replace`] (the
//!   player's one current order: a new tap, `GoTo` or grab replaces it,
//!   `Superseded`) and `RemoveOnTry` (a try that fails, times out or is
//!   over is the end of it, never tried again);
//! - `CancelCargo` withdraws the player's orders ([`cancel_orders`]: each
//!   `Cancelled`), which lets go of the magnet's button if the order held it.
//!
//! The button's rules (the pending wait, the release window, the cargo
//! itself as the candidate, the manual hand) are
//! [`ai::nodes::hand`](crate::ai::nodes::hand). Where each of the job's
//! documented extras lives now:
//!
//! | Extra | Where |
//! |---|---|
//! | a request out of reach (further than [`NEAR`](crate::gadget::handling::NEAR) or behind a wall) waits for the player to drive in, the stick never touched | `hand::step`'s `Waiting`; the order stays queued, the cargo ring fainter |
//! | the wait ends after [`PENDING_SECS`](crate::ai::nodes::hand::PENDING_SECS) | `hand::step`; the order ends `TimedOut` (`OrderOutcome::TimedOut`, as `GoTo`'s), nothing to cancel |
//! | the button held, aimed at the cargo (a unit way) or the point (a part of the reach when nearer) | [`GrabByHand`](crate::ai::nodes::GrabByHand), [`DropByHand`](crate::ai::nodes::DropByHand): `Orders::gadget` and `gadget_dir`, written by `carry_out_player` |
//! | a grab lets go at the cargo itself in the sights (not any candidate) after [`HOLD_MIN`](crate::gadget::handling::HOLD_MIN); fails after [`HOLD_MAX`](crate::gadget::handling::HOLD_MAX) with the gadget cancelled | `hand::step` |
//! | a drop lets go with the cargo within its radius plus [`DROP_SLACK`] of the point, or after `HOLD_MAX` | `hand::step`; the order's `radius` |
//! | the release window: the button up for the magnet to see in a fixed step, [`RELEASE_SECS`](crate::ai::nodes::hand::RELEASE_SECS); done when the cargo is linked (grab) or the rope is empty (drop), else failed with the gadget cancelled | `hand::step`; `Done` or `Failed` |
//! | the cargo or the rope lost: `Gone`, the gadget cancelled while the button is held | `hand::step`; the order ends `Failed`; a cargo that is not there when the order starts fails it at once |
//! | out of reach again while holding: wait again, the gadget cancelled | `hand::step` |
//! | a hand on the gadget's button wins: the job stands still, only a done or lost cargo is noticed | `hand::step` (`PlayerView::manual.gadget`) and the gadget channel of the mask ([`masked`](crate::ai::player::masked)): the brain's writes and its cancel are dropped under a hand |
//! | a new job replaces the old; a button in the hand is cancelled first | `OrderMode::Replace` (`Superseded`) and the drop of the displaced cargo order: `release_gadget`, a cancel if the car holds the button now |
//! | `CancelCargo`, the cancel of a pending or held job | [`cancel_orders`] (`CancelOrders`, the player's source only, `Cancelled`); the same release |
//! | a dead car, one nobody drives, a car with no magnet drops it | `ai::player::cancel_on_manual` (`Cancelled`, for every order of the player's); a car that loses its magnet while the order runs ends it `Failed` |
//! | the green ring on the thing or at the point, fainter while waiting | [`cargo_order`]: the player's cargo order in the car's queue, and [`PlayerView::hand`](crate::ai::PlayerView) for the button; drawn by `view` |
//! | the camera leans the way the held magnet aims | `ai::player::write_orders` (`look`) and `hold_brain_stick` |
//!
//! What changed for the player, and why, is in the plan's step 5b section.
//! Not ported (not in C# at all): driving to the cargo by itself; the stick keeps
//! driving, the magnet's own rule that a dragged cargo stands the car
//! (`gadget::use_magnets`) holds.

use bevy::prelude::*;

use crate::ai::{OrderGiver, OrderId, OrderKind, OrderMode, OrderQueue, OrderSource};
use crate::content::actions::defs::OrderType;

pub use crate::ai::nodes::hand::DROP_SLACK;

/// What the player's cargo order is: the grab of a thing or the drop at a
/// point ([`cargo_order`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CargoOrder {
    /// Take this thing on the rope.
    Grab(Entity),
    /// Let the towed cargo go over this point (world).
    Drop(Vec2),
}

/// The player's grab of `cargo`: a `GrabCargo` order that takes the place of
/// the player's last order.
pub fn give_grab(orders: &mut OrderGiver, car: Entity, cargo: Entity) -> OrderId {
    orders.give_as(car, OrderKind::GrabCargo { cargo }, OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Replace)
}

/// The player's drop of `cargo`, which is on the rope, at `at`: a `MoveCargo`
/// order, within [`DROP_SLACK`] of the point, that takes the place of the
/// player's last order.
pub fn give_drop(orders: &mut OrderGiver, car: Entity, cargo: Entity, at: Vec2) -> OrderId {
    let order = OrderKind::MoveCargo { cargo, to: at, radius: DROP_SLACK, drop_at: Some(at) };
    orders.give_as(car, order, OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Replace)
}

/// `CancelCargo`: the player's orders withdrawn (`Cancelled`). The player has
/// one current order, so this is the grab or drop in hand, or whatever else
/// the player had given.
pub fn cancel_orders(orders: &mut OrderGiver, car: Entity) {
    orders.cancel(car, OrderSource::Player);
}

/// The grab or drop the player has in hand, if any: what the cargo ring shows
/// and what a tap on the own car or on bare ground gives up.
pub fn cargo_order(queue: &OrderQueue) -> Option<CargoOrder> {
    queue.iter().find_map(|o| match o.kind {
        OrderKind::GrabCargo { cargo } if o.source == OrderSource::Player => Some(CargoOrder::Grab(cargo)),
        OrderKind::MoveCargo { to, drop_at, .. } if o.source == OrderSource::Player => Some(CargoOrder::Drop(drop_at.unwrap_or(to))),
        _ => None,
    })
}
