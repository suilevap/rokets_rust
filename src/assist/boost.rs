//! The Smart scheme's hand on the accelerator, as the assist sees it: the order
//! it gives (`Boost`) and what it asks of the queue. The work on the gadget's
//! button is not here.
//!
//! New in the port (C# had the pad's gadget button only). The boost was once a
//! job of the assist (`Assist::boost`, stepped every frame by `assist_boost`,
//! writing the gadget's button into the intent); since
//! `docs/plans/AI_COMPOSITION.md`, step 5c, it is an order of the player's,
//! [`OrderKind::Boost`], that the player's brain carries out
//! ([`player_ai`](crate::ai::trees::player_ai):
//! [`BoostByHand`](crate::ai::nodes::BoostByHand)).
//!
//! **Not in the player's line.** The player has one current order (a tap's
//! `GoTo`, grab or drop `Replace`s the last), but a boost is a quarter of a
//! second on the gadget's button while the car goes on driving, so it must
//! neither take the drive's place nor be dropped by the next tap. It is a
//! **side order** ([`OrderKind::alongside`]): given with the plain
//! [`OrderSource::Player`] and [`OrderMode::Queue`](crate::ai::OrderMode), kept in a lane of its own
//! in the car's queue and carried out beside the first order
//! ([`Alongside`](crate::ai::nodes::Alongside)); it suspends, supersedes and
//! interrupts nothing, and a `Replace` of an ordinary order and
//! `CancelOrders` leave it. What ends it is its own work, a device taking the
//! button, `ClearOrders`, or the car dying or going unused.
//!
//! The rules of the button (the accelerator's own charge time, the refusal,
//! the device that wins, the longest hold) are
//! [`ai::nodes::boost`](crate::ai::nodes::boost). Where each of the job's
//! documented extras lives now:
//!
//! | Extra | Where |
//! |---|---|
//! | the button held until [`Accelerator::active`](crate::gadget::accelerator::Accelerator::active) shows the gadget has worked, then let go; the time is the gadget's own | `boost::step`, [`BoostByHand`](crate::ai::nodes::BoostByHand): `Orders::gadget`, written by `carry_out_player`; the accelerator's state is `PlayerView::boost` |
//! | refused without a ready accelerator (the energy bar whole): the tap does nothing at all | at the command, as before: `apply_commands` gives no order unless [`Accelerator::ready`](crate::gadget::accelerator::Accelerator::ready); and `boost::step`'s `NotReady`, the order `Failed`, if it is not ready when the order starts (the first step only) |
//! | a second boost while one is in hand is refused (the tap of a double tap is not repeated) | `apply_commands`: no order while [`boosting`] holds one |
//! | a device holding the gadget button wins: the job is dropped, nothing written | `boost::step`'s `Gone` (`PlayerView::manual.gadget`), the order `Failed`; and the gadget channel of the mask ([`masked`](crate::ai::player::masked)) drops the brain's writes under a hand |
//! | a hold the gadget does not answer within [`HOLD_MAX`] lets go and cancels it | `boost::step`'s `Failed`: `hold` up and the gadget's cancel, the order `Failed` |
//! | a car without an accelerator, a dead car or one nobody drives drops the job | no accelerator: `BoostByHand` fails at its start (`Failed`), or ends `Gone` if the car loses it while the order runs; a dead car or one nobody drives has the player's orders `Cancelled` (`ai::player::cancel_on_manual`), and the tree lets go of the button |
//! | the green ring on the own car while the job is in hand | [`boosting`]: the player's `Boost` in the car's queue, drawn by `view` |
//! | the car keeps driving (the accelerator ignores the aim; no stick, aim or look is written) | a side order: it never replaces the drive, and writes the gadget's button only; a gadget's end does not clear the stick the brain drives with (`ai::player::write_orders`) |
//! | `--boost-now` | unchanged: it sends `PlayerCommand::Boost` as a tap on the own car does |
//!
//! What changed for the player, and why, is in the plan's step 5c section.

use bevy::prelude::*;

use crate::ai::{OrderGiver, OrderId, OrderKind, OrderQueue, OrderSource};
use crate::content::actions::defs::OrderType;

pub use crate::ai::nodes::boost::HOLD_MAX;

/// The player's boost: a `Boost` side order, `RemoveOnTry` (a try that fails
/// is the end of it, never tried again). It is queued, not `Replace`d: it
/// takes the place of nothing.
pub fn give_order(orders: &mut OrderGiver, car: Entity) -> OrderId {
    orders.give(car, OrderKind::Boost, OrderType::RemoveOnTry, OrderSource::Player)
}

/// Whether the player has a boost in hand: what the ring on the own car shows
/// and what a second tap is refused for.
pub fn boosting(queue: &OrderQueue) -> bool {
    queue.iter().any(|o| o.kind == OrderKind::Boost && o.source == OrderSource::Player)
}
