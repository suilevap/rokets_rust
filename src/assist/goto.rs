//! The Smart scheme's `GoTo`, as the assist sees it: the order it gives and
//! the rings it shows. The driving is not here.
//!
//! New in the port. `GoTo` was once a job of the assist (`Assist::goto`,
//! stepped every frame by `assist_goto`, writing the stick); since
//! `docs/plans/AI_COMPOSITION.md`, step 5, it is an order of the player's,
//! [`OrderKind::Move`] with [`OrderSource::Player`] and [`OrderMode::Replace`]
//! (a tap replaces the last one, `Superseded`), that the player's brain
//! carries out ([`player_ai`](crate::ai::trees::player_ai):
//! [`GoToPoint`](crate::ai::nodes::GoToPoint)). Where each of the job's
//! documented extras lives now:
//!
//! | Extra | Where |
//! |---|---|
//! | a path from the navigation, steered as `MoveBase` | `GoToPoint`: [`plan_path`](crate::ai::nodes::plan_path), [`follow_stick`](crate::ai::nodes::follow_stick) |
//! | a straight line where the graph has no way (or there is none) and no wall is in it | `GoToPoint`: [`plan_drive`](crate::ai::nodes::plan_drive); `MoveToPoint` (the map's order) refuses there |
//! | a point with no way, or one a closed door blocks, is refused | `GoToPoint` does not start, the order ends `Failed`, the blackboard notes the point; [`note_refusal`] makes the red ring |
//! | the red ring, [`REFUSED_SECS`] fading | [`note_refusal`] and [`Assist::refused`](super::Assist), drawn by `view` |
//! | the blue ring at the point while going | [`going_to`]: the player's `Move` order in the car's queue, drawn by `view` |
//! | re-plan every 3 s, a failed re-plan keeps the path; stuck twice running gives up | `GoToPoint`'s [`step`](crate::ai::nodes::step) |
//! | arrival within the car's radius; the stick let go | `GoToPoint` (`min_dist` 0 where the map's order has 1), its `complete` |
//! | the 30 s time-out | `GoToPoint`; the order ends `TimedOut` |
//! | any manual stick ends it | the mask of the player's brain: the order is `Cancelled` (`ai::player::cancel_on_manual`) |
//! | a dead car, or one nobody drives, drops it | the same system: `Cancelled` |
//! | a new `GoTo` replaces the one in hand; `CancelGoTo` | `OrderMode::Replace` (`Superseded`); [`cancel_orders`] (`CancelOrders`, the player's source only, `Cancelled`) |
//! | `--goto X,Y` | unchanged: it sends `PlayerCommand::GoTo` as a double tap does |

use bevy::prelude::*;

use super::Assist;
use crate::ai::{AiBlackboard, OrderGiver, OrderKind, OrderMode, OrderQueue, OrderSource, PlayerBrain};
use crate::content::actions::defs::OrderType;
use crate::controls::LocalPlayer;

/// How long the red ring of a refused point stays, s.
pub const REFUSED_SECS: f32 = 0.8;

/// The player's drive to `at`: a `Move` order that takes the place of the
/// player's last order. `RemoveOnTry`: a try that fails (no way, stuck, out of
/// time) is the end of it, never tried again.
pub fn give_order(orders: &mut OrderGiver, car: Entity, at: Vec2) {
    orders.give_as(car, OrderKind::Move { to: at }, OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Replace);
}

/// `CancelGoTo`: the player's orders withdrawn (`Cancelled`).
pub fn cancel_orders(orders: &mut OrderGiver, car: Entity) {
    orders.cancel(car, OrderSource::Player);
}

/// Where the car is going by its player's `Move` order, if it has one: what
/// the blue ring shows and what a tap on the own car gives up.
pub fn going_to(queue: &OrderQueue) -> Option<Vec2> {
    queue.iter().find_map(|o| match o.kind {
        OrderKind::Move { to } if o.source == OrderSource::Player => Some(to),
        _ => None,
    })
}

/// Takes the point the player's brain refused (no way there: the order ended
/// `Failed` at its start) onto [`Assist::refused`], and lets the red ring fade.
/// In the assist's chain, after the commands (a new `GoTo` clears it).
#[allow(clippy::type_complexity)]
pub fn note_refusal(time: Res<Time>, mut players: Query<(&mut Assist, Option<&mut AiBlackboard>), (With<LocalPlayer>, With<PlayerBrain>)>) {
    let dt = time.delta_secs();
    for (mut assist, brain) in &mut players {
        if let Some((_, left)) = assist.refused.as_mut() {
            *left -= dt;
            if *left <= 0.0 {
                assist.refused = None;
            }
        }
        if let Some(mut brain) = brain
            && let Some(at) = brain.bypass_change_detection().take_refused()
        {
            debug!("assist: go to {at:?} refused");
            assist.refused = Some((at, REFUSED_SECS));
        }
    }
}
