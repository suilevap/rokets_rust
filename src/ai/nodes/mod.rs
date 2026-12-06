//! The shared nodes of the behaviour trees: `BTLib`'s generic ones and the
//! game's (`BTActions/*`), as `flatbt` nodes over the [`AiBlackboard`](super::blackboard::AiBlackboard).
//!
//! Each names its C# origin; the trees are put together from them in
//! [`super::trees`] (`BTActionFactory`). A node never changes the world: an
//! action's `tick` returns the [`Orders`](super::bt::Orders) it writes, and
//! the control applies them. What a node may change is the blackboard, as in C#: the
//! target, the timer.
//!
//! | Node | C# |
//! |---|---|
//! | [`timer`], [`time_limit`] ([`ThinkTimer`]), [`while_target_alive`] | `BTActionFactory.Timer` and `LeaderAlive` (`BTLib.DecoratorCondtion`, `While`), `BTActions/WhileTargetAlive` |
//! | [`act`] | an action named after its type (C#'s thinking pass started it without ticking it; not kept) |
//! | [`all`] | `BTLib.ParallelAllActionNode` (`All`) |
//! | [`optional`] | `BTLib.OptionalActionNode` (`bt.Optional`) |
//! | [`FindNearestEnemy`] | `BTActions/FindNearestEnemy` |
//! | [`FireToTarget`] | `BTActions/FireToTarget` |
//! | [`SimpleFollowByTarget`] | `BTActions/SimpleFollowByTarget` |
//! | [`MoveTowardsTargetNoPath`] | `BTActions/MoveTowardsTargetNoPath` |
//! | [`GoToPoint`] | (new) `MoveToPoint` for the player's `Move` order, with a time limit, re-plans and a straight line where the graph has no way: `PlayerCarControlPath`'s idea |
//! | [`MoveBase`], [`MoveToPoint`], [`FollowBy`], [`MoveToRandomVisiblePosition`] | `BTActions/MoveBase`, `MoveToPoint`, `FollowBy`, `MoveToRandomVisiblePosition`: drive along a [`NavPath`](crate::map::nav::NavPath) |
//! | [`AimToTarget`] | `BTActions/AimToTarget` (in `FireToTarget.cs`) |
//! | [`Stop`] | `BTActionFactory.StopAction` |
//! | [`MoveInInitDirection`] | `BTActionFactory.MoveInOneDirectionAi`'s action |
//! | [`TryFireToAnyone`] | `BTActions/TryFireToAnyone` |
//! | [`TriggerMapAction`] | `BTActions/TriggerMapAction` |
//! | [`Sleep`] | `BTActionFactory.Sleep2Sec` |
//! | [`Runaway`] | the `Runaway` action of `BTActionFactory.FollowPathAiSafe` |
//! | [`Idle`] | `BTBuilder.Idle` |
//! | [`Scanning`] | the `Scanning` action of `BTActionFactory.SimpleScanning` |
//! | [`Flocking`] | `BTActions/Flocking` |
//! | [`FindNearestLeader`] | `BTActions/FindNearestLeader` |
//! | [`Power`], [`FireNow`], [`AlertFriends`] | the `Power`, `Fire!` and `Uii` actions of `BTActionFactory.ZombieFlocking` |
//! | [`ExecuteOrders`] | `BTActions/ExecuteOrders` (a `BTLib.DynamicNode` over `OrdersManager`) |
//! | [`GrabByChainGadget`], [`DropByChainGadget`] | `BTActions/GrabByChainGadget`, `DropByChainGadget`: work the magnet |
//! | [`Alongside`] | (new) the first order's tree and, beside it, the side lane's (the player's boost) and the reflex lane's (the player's fire), ticked every step ([`alongside`]) |
//! | [`FireReflex`] | (new) the player's aim and trigger at the assist's target, every step beside the orders, with the shared fire blocks under `FirePolicy::assist` ([`reflex`]) |
//! | [`BoostByHand`] | (new) the player's `Boost` side order: the accelerator's button held until the gadget has worked, a device's hand winning ([`boost`]) |
//! | [`GrabByHand`], [`DropByHand`] | (new) the player's `GrabCargo` and `MoveCargo` orders: the same button rules with a wait for the player to drive in reach, a time-out and a manual hand that wins ([`hand`]) |
//!
//! The rest of `BTActions/` (`FindAngleNearestEnemy`,
//! `GetTargetFromVariables`, …)
//! comes with the trees that use it (`docs/BACKLOG.md` lists which).

mod actions;
pub mod alongside;
pub mod boost;
mod cargo;
mod condition;
mod execute_orders;
mod flocking;
mod go_to;
pub mod hand;
mod optional;
mod parallel;
mod path;
mod act;
pub mod reflex;

pub use actions::{
    AimToTarget, FireToTarget, Idle, MoveInInitDirection, MoveTowardsTargetNoPath, Runaway, Scanning, SimpleFollowByTarget,
    TriggerMapAction, TryFireToAnyone, find_nearest_enemy, get_target_from_variables, sleep, stop_moving,
};
pub use flocking::{FlockState, Flocking, Power, TargetFn, alert_friends, find_nearest_leader, fire_now};
pub use cargo::{DropByChainGadget, Dropping, GrabByChainGadget, Grabbing, HOLD_MAX, HOLD_MIN, NEAR, executing_cargo, executing_drop};
pub use execute_orders::{ExecuteOrders, OrderState, execute_orders};
pub use condition::{Condition, ThinkTimer, TimerState, WhileTargetAlive, has_live_target, never, time_limit, timer, while_target_alive};
pub use optional::{Optional, optional, optional_required};
pub use parallel::{All, all};
pub use path::{
    FollowBy, MoveBase, MoveParams, MoveToPoint, MoveToRandomVisiblePosition, PositionFn, arrived, follow_stick, go_to_position, plan_path, room_for,
    to_go_world,
};
pub use go_to::{Driving, Finish, GoToPoint, Going, REPLAN_SECS, STUCK_DIST, STUCK_SECS, Scene, Step, TIMEOUT_SECS, plan_drive, step};
pub use act::act;
pub use alongside::{Alongside, alongside};
pub use boost::BoostByHand;
pub use reflex::FireReflex;
pub use hand::{DropByHand, GrabByHand};
