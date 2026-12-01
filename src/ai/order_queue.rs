//! The orders a car carries out: the orders API ([`GiveOrder`],
//! [`OrderEnded`]), the [`OrderQueue`] on the car, and the map actions that
//! give and take orders (`MoveOrder`, `AIClearOrders`).
//!
//! C# origin: `OrdersManager` (2013, "Implement Ai Orders"), the order
//! actions of `ActionRunner` (`MoveOrderRun`, `AIClearOrdersRun`), and
//! `OrderAction.OrderRemoveCondition` (December 2013: "Order actions have
//! OrderRemoveCondition"; `AIClearOrders` came in January 2014 with the map
//! 2WeeksAgo). A map scripts a friend (the truck of Escort, the buggies of
//! Assembly and FinalCredits) by queueing what it is to do; the car's tree
//! carries out the first order ([`super::nodes::ExecuteOrders`], `ExecuteOrders`)
//! and, as the order's `OrderRemoveCondition` says, drops it when it has
//! tried it (`RemoveOnTry`), when it has done it (`RemoveOnSuccess`, the
//! default: an order that fails is tried again), or never (`Infinite`).
//!
//! - `MoveOrder(item, position)`: go to a point of the map (cells, y down,
//!   turned into the world as everything else on the map:
//!   `Position * MapManager.CellSize`). `ItemId` 0 is the car that set the
//!   action off (`GetId`), as for every action with an item.
//! - `MoveCargoOrder(item, cargo, position, r, dropPosition)`: tow `cargo`
//!   with the magnet to within `r` cells of `position`, and drop it (at
//!   `dropPosition` if one is given, else where the AI finds a place:
//!   [`trees::carrier`](super::trees::carrier)). `Position` and
//!   `DropPosition` are cells, `R` a length in cells
//!   (`LevelPositionToWorld`, `LevelLengthToWorld`); a `DropPosition` of
//!   exactly `0 0` is "none". Not queued when the car or the cargo is not
//!   there.
//! - `GrabCargoOrder(item, cargo, actionOnGrab)`: take `cargo` on the magnet
//!   ([`trees::grab_cargo`](super::trees::grab_cargo)); `ActionOnGrab`, when
//!   there is one, becomes the car's `MapActionOnTirgger` *at once* (not
//!   when the order's turn comes), and the grab runs it.
//! - `PressButtonOrder(item, button)`: drive onto the button, stand there
//!   for its time and check it is pressed
//!   ([`trees::press_button`](super::trees::press_button)). Not queued when
//!   the car or the button is not there.
//! - `AIClearOrders(item)`: forget every order. What the car was doing for
//!   the first is not stopped: it drives on until its tree next thinks, and
//!   then stops giving orders (the stick stays where it was, as C#'s did).
//!
//! # The Orders API
//!
//! Orders come from any source through one message and are answered by
//! another (`docs/plans/AI_COMPOSITION.md`): the map's actions below are
//! one sender, a player's tap, an AI player's planner or an LLM later ones
//! ([`OrderSource`]).
//!
//! - [`OrderCommand`] is the message senders write: [`GiveOrder`] (`car`,
//!   what ([`OrderKind`]), when it is dropped ([`OrderType`], C#'s
//!   `OrderRemoveCondition`), who gave it ([`OrderSource`]), its
//!   [`OrderId`] and how it is queued ([`OrderMode`])) or [`ClearOrders`]
//!   (`AIClearOrders`). They are one enum,
//!   not two messages, because a clear and a give in the same step (a map
//!   sequence: forget, then go there) must be applied in the order they were
//!   sent. The id is the sender's: it takes one from the [`OrderIds`]
//!   resource, so it knows what to look for in a later [`OrderEnded`]
//!   ([`OrderGiver`] does both).
//! - [`OrderEnded`] (`car`, `id`, [`OrderOutcome`]) is the answer, written
//!   once for each order, when it leaves its queue and never for an attempt
//!   that leaves it queued: `Done` (the car did it: a `RemoveOnSuccess` order
//!   that succeeded, or a `RemoveOnTry` one that did), `Failed` (a
//!   `RemoveOnTry` order dropped after a try that failed; a `RemoveOnSuccess`
//!   order that fails stays and is tried again at the next think, with no
//!   message for the attempt, and an `Infinite` one is only ever `Cleared`),
//!   `Cleared` (by [`ClearOrders`], or by `SetControl`, which starts the new
//!   control with none), `Gone` (the car despawned with the order queued,
//!   or was not there when it was given), `Superseded` (dropped by a later
//!   [`OrderMode::Replace`] of the same source), `Cancelled` (the player
//!   took the stick, the car died, or the source withdrew its orders with
//!   [`CancelOrders`]: see [`player`](super::player)) and `TimedOut` (the
//!   player's `Move` ran out of its 30 s).
//!
//! # Side orders
//!
//! One kind of order does not go in the line of the others: the player's
//! `Boost` ([`OrderKind::alongside`]; `docs/plans/AI_COMPOSITION.md`, step 5c).
//! It is a few steps' work on the gadget's button, and the car goes on
//! driving meanwhile, so it must not take the place of a drive or a grab. The
//! queue keeps it with the rest ([`OrderQueue::iter`], ended and cleared by id
//! as any order) but it is a lane of its own: [`OrderQueue::peek`], the order
//! to carry out, never returns it ([`OrderQueue::peek_alongside`] does), so
//! giving one suspends, supersedes and interrupts nothing, a `Replace` drops
//! only the source's other side orders (and a `Replace` of an ordinary order
//! leaves the side ones), [`CancelOrders`] leaves them, and the player's tree
//! carries it out beside the first order ([`Alongside`](super::nodes::Alongside)).
//! The source and mode a side order is given with are still the plain ones
//! (`Player`, `Queue`).
//!
//! # Priorities and preemption
//!
//! The queue is kept ordered by [`OrderSource::priority`] (`Planner` <
//! `Map` < `Llm` < `Player`), the higher first, first come first served
//! within one. [`OrderMode::Queue`] puts an order after the orders of its own
//! priority and above (with the map's orders only, last: the old queue), so
//! a map's orders behave as they did. [`OrderMode::Replace`] first drops the
//! orders of its own source (each `Superseded`): a source that has one
//! current order, the player's taps, gives its orders so.
//!
//! When a given order goes before the first one (the order being carried out,
//! or about to be) that one is **suspended**: it stays queued, its removal rule
//! is not applied and no `OrderEnded` is sent, but [`OrderSuspended`] is
//! (`car`, `id`). The tree carries out the new first order, and when the
//! suspended one is first again (the orders before it ended or were
//! dropped) [`OrderResumed`] is sent and its subtree starts from scratch,
//! planned from where the car is. A suspended order that is cleared or
//! superseded ends as those say.
//!
//! The two ways the tree finds out are in the blackboard
//! ([`AiBlackboard::interrupt_orders`]): `OrderQueue::give` says whether the
//! first order was displaced (suspended, or superseded by a `Replace`) or the
//! mode was `Replace`, and `apply_orders` then notes it on the car's
//! blackboard. The next gather makes the tree think at once (instead of up
//! to [`THINK_PERIOD`](super::blackboard::THINK_PERIOD) later) and marks the
//! tick, so that [`ExecuteOrders`](super::nodes::ExecuteOrders), which finds
//! its order is no longer first, drops it (its subtree, and the magnet's
//! button if a cargo order held it) and starts the first one in the same
//! pass: see that node for the abort. Only a displaced first order or a
//! `Replace` does this; a map's orders think when they always did, and
//! [`ClearOrders`] clears every order of every source, as before, without
//! interrupting the tree. A clear of one source only (an LLM withdrawing its
//! orders, say) is not there: nothing needs it yet, and it would be another
//! variant of [`OrderCommand`].
//!
//! Both messages are read in `FixedUpdate` (the map's actions write them in
//! the fixed step too); a sender in `Update` should know that Bevy keeps a
//! message for two frames only, as for every message the fixed step reads.
//!
//! Orders and outcomes are not `serde` types: [`OrderKind`] holds
//! `Entity`s, which Bevy serialises only with a feature this crate does not
//! use. An outer API (a socket, an LLM) will translate entities to map ids
//! at its edge.
//!
//! ## Where the queue lives, and how the tree sees it
//!
//! The authoritative [`OrderQueue`] is a component of the car, so an order
//! given before the car has a tree (and so a blackboard), or while it has
//! another, is kept. The tree is a pure function of its
//! [`AiBlackboard`], which holds a **copy** of the queue
//! ([`AiBlackboard::order_queue`]) and records the orders it ended
//! ([`AiBlackboard::end_order`]: id and whether it succeeded). Every fixed
//! step, around the tick:
//!
//! 1. `apply_orders` (before the gather; the map's actions, which run at
//!    the end of the step, are applied at the start of the next) applies the
//!    messages to the component, and copies it into the blackboard when they
//!    differ;
//! 2. the tree thinks and may end the first order, on its copy, as the C#
//!    `OrdersManager` was ended;
//! 3. `finish_orders` (after the tick) replays each recorded end on the
//!    component by id ([`OrderQueue::end_order`]: the same
//!    `OrderRemoveCondition` rules) and writes [`OrderEnded`] for what it
//!    dropped.
//!
//! So the copy and the component agree between steps, a clear or a give
//! reaches the tree exactly when it did when the actions put it on the
//! blackboard (the step after the action), and the tree and its nodes stay as they were. Another
//! way, handing the component to the tick next to the blackboard, would
//! need flatbt-bevy's tick to take more than the blackboard as context.
//!
//! An order is not handed to a car that is not a car: the map's actions
//! need the target to have a [`Team`] (every car has one). A car with no tree
//! now keeps the orders it is given (C# lost them: `Control as
//! AIBTBaseControl`), and carries them out if it later gets a tree
//! without `SetControl` (none does in the port: `SetControl` starts a new
//! control with none, as `AIBTBaseControl.Init` made a new blackboard, so the
//! component goes with the old control and its orders are `Cleared`). No map
//! changes by this: every order a map gives goes to a car that has a tree
//! at that moment, or is lost to the next `SetControl` as before (the maps
//! that give orders are 2WeeksAgo, AiPathTest, Assembly, Escort, Escort2,
//! FinalCredits, Friend, JunkYard, Race, Teleport, TheCity, UnderPressure and
//! `Parts/Part_ReleaseButton`; in Escort, Assembly and JunkYard the target
//! is given another control between orders).
//!
//! The cargo and the button are kept as the entities the ids named when the
//! order was given (C# held the objects), whatever becomes of them: one that
//! is gone by the order's turn is `Removed` to the tree, which fails.
//!
//! Timing is as it was for the map's orders: a new order does not make the
//! tree think at once, the tree sees it at its next thought, up to
//! [`THINK_PERIOD`](super::blackboard::THINK_PERIOD) later, or at once when
//! nothing runs. Only a preempting order or a `Replace` forces the think (see
//! Priorities).
//!
//! Not ported: `MoveOrder`'s `DEBUG` build, which went by
//! `CustomAi.SmartMoveToPos` (an experiment of 2017 that first opens a
//! door in the way by its button or a box on it); the release build's
//! `MoveToPoint("MoveOrder", …)` is what the game shipped with.
//! `AttackTargetOrder` (no map uses it: `CreateAttackTargetBehaviour`) is
//! logged as an action type not ported. An order given to a car whose tree
//! the port does not have yet (`SupportAi*` is ported; `Ai`, `GuardAi`, …
//! are not) is kept but never carried out, as C#'s tree (not the orders') was
//! missing there. `GrabCargoOrder`'s `ActionOnGrab` is set only on a car that
//! has a blackboard; on one with none C# dropped it (no `Control`
//! to put it on) and so does the port, though the order itself is kept.

use std::collections::{HashMap, VecDeque};

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::system::SystemParam;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use flatbt_bevy::prelude::BehaviorSystems;

use crate::actions::{AddMapAction, MapIds, Run};
use crate::car::control::Team;
use crate::content::actions::defs::{AIClearOrders, GrabCargoOrder, MoveCargoOrder, MoveOrder, OrderType, PressButtonOrder};
use crate::content::xna::XVec2;
use crate::game::LoadedMap;

use super::blackboard::{AiBlackboard, OrderEnd};
use super::player::PlayerBrain;

/// Names an order for the whole game: unique, and increasing in the order
/// the ids were taken ([`OrderIds`]). A sender keeps it to recognise the
/// [`OrderEnded`] of what it gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId(pub u64);

/// The ids of the game's orders: [`OrderIds::allocate`] gives one each time.
#[derive(Resource, Debug, Default)]
pub struct OrderIds {
    last: u64,
}

impl OrderIds {
    /// A new id, greater than every earlier one.
    pub fn allocate(&mut self) -> OrderId {
        self.last += 1;
        OrderId(self.last)
    }
}

/// Who gave an order. The map's scripts are the only source that gives
/// orders so far; the others are named for what `docs/plans/AI_COMPOSITION.md`
/// plans. The source decides the order's [`priority`](Self::priority).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OrderSource {
    /// The map's actions (`MoveOrder`, …).
    Map,
    /// The player's taps (the Smart scheme's GoTo, grab, boost).
    Player,
    /// An AI player's own planner.
    Planner,
    /// An LLM on top.
    Llm,
}

impl OrderSource {
    /// How much an order of this source counts, low to high: `Planner` (an AI
    /// player's own goals, which anything overrides), `Map` (a script's
    /// orders), `Llm`, `Player` (what the player taps goes before all). An
    /// order goes before every queued order of a lower priority and after
    /// those of its own and higher ([`OrderQueue`]); when that puts it before
    /// the order being carried out, that one is suspended.
    pub fn priority(self) -> u8 {
        match self {
            OrderSource::Planner => 0,
            OrderSource::Map => 1,
            OrderSource::Llm => 2,
            OrderSource::Player => 3,
        }
    }
}

/// How a [`GiveOrder`] goes into the queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrderMode {
    /// After the orders of its own priority and above, before the lower ones
    /// (`OrdersManager.EnqueueOrder`, with only the map's orders: last).
    #[default]
    Queue,
    /// The orders of the same source still queued are dropped first, each
    /// told [`OrderOutcome::Superseded`]: that source has one current order.
    /// A player's tap is given so. The tree thinks at once (see the module's
    /// doc), also when there was nothing to drop.
    Replace,
}

/// What an order asks (`OrdersManager.Order.Node`, the tree the order action
/// built).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OrderKind {
    /// `MoveOrder`: `MoveToPoint` to this world point.
    Move { to: Vec2 },
    /// `MoveCargoOrder`: `CreateCarrierBehaviour`: tow `cargo` to within
    /// `radius` of `to` and drop it, at `drop_at` if there is one.
    MoveCargo { cargo: Entity, to: Vec2, radius: f32, drop_at: Option<Vec2> },
    /// `GrabCargoOrder`: `CreateGrabCargoBehaviour`.
    GrabCargo { cargo: Entity },
    /// `PressButtonOrder`: `CreatePressButtonBehaviour`.
    PressButton { button: Entity },
    /// (New) the player's boost: hold the accelerator's button until the
    /// gadget has worked. A **side order** ([`alongside`](Self::alongside)): it
    /// is carried out beside the first order and never takes its place.
    Boost,
}

impl OrderKind {
    /// Whether carrying the order out can hold the magnet's button (the
    /// cargo orders).
    pub fn holds_gadget(&self) -> bool {
        matches!(self, OrderKind::MoveCargo { .. } | OrderKind::GrabCargo { .. })
    }

    /// Whether this is a **side order**: one that is carried out *beside* the
    /// car's first order, in a lane of its own, not in its place. The queue's
    /// first order ([`OrderQueue::peek`]) is never one, so a side order never
    /// suspends, supersedes or interrupts the order in hand and is never
    /// suspended by one: the boost is a few steps' work on the gadget's button
    /// and must not drop a drive (`docs/plans/AI_COMPOSITION.md`, step 5c).
    /// The player's tree runs the side lane ([`Alongside`](super::nodes::Alongside));
    /// no other tree does, so a side order given to another car is never
    /// carried out.
    pub fn alongside(&self) -> bool {
        matches!(self, OrderKind::Boost)
    }

    /// Whether the player's brain, carrying the order out, drives the car
    /// (writes its stick): `Move` and `PressButton` (it drives onto the
    /// button). The cargo orders work the magnet only: the player drives the
    /// car to the cargo or the drop point and the hand waits for it
    /// ([`GrabByHand`](super::nodes::GrabByHand),
    /// [`DropByHand`](super::nodes::DropByHand)); the AI's trees for the same
    /// orders drive, but they are not the player's. A player's manual stick
    /// ends the orders that drive
    /// ([`masks_movement`](super::player::masks_movement)).
    pub fn drives(&self) -> bool {
        matches!(self, OrderKind::Move { .. } | OrderKind::PressButton { .. })
    }

    /// The entity the order is about (the cargo, the button): what the
    /// gather keeps an eye on for the tree.
    pub fn subject(&self) -> Option<Entity> {
        match *self {
            OrderKind::Move { .. } | OrderKind::Boost => None,
            OrderKind::MoveCargo { cargo, .. } | OrderKind::GrabCargo { cargo } => Some(cargo),
            OrderKind::PressButton { button } => Some(button),
        }
    }
}

/// One order in the queue (`OrdersManager.Order`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub kind: OrderKind,
    /// `CompletionType`: when the order is dropped.
    pub removal: OrderType,
    /// Tells this order from every other (C# compared the tree node it
    /// held).
    pub id: OrderId,
    pub source: OrderSource,
}

/// `OrdersManager`: the orders a car's tree carries out, first in first out.
/// A component of the car; the blackboard holds a copy for the tree (see the
/// module's doc).
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(on_remove = report_gone)]
pub struct OrderQueue {
    /// Ordered by [`OrderSource::priority`], high first, first come first
    /// within one. The side orders ([`OrderKind::alongside`]) are in it too,
    /// but [`peek`](Self::peek) skips them: they are a lane of their own.
    queue: VecDeque<Order>,
    /// The orders that were first, were displaced by a higher one and still
    /// wait: [`OrderResumed`] is told when one is first again.
    suspended: Vec<OrderId>,
}

/// What [`OrderQueue::give`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    /// The orders [`OrderMode::Replace`] dropped, to be told
    /// [`OrderOutcome::Superseded`].
    pub superseded: Vec<Order>,
    /// The order that was first and now waits behind the new one.
    pub suspended: Option<OrderId>,
    /// Whether the car's tree is to drop what it is doing and think at once:
    /// the first order was displaced (suspended or superseded), or the mode
    /// was `Replace`.
    pub interrupts: bool,
}

impl OrderQueue {
    /// `EnqueueOrder`: the order goes after those of its own priority and
    /// above, before the lower ones (last, with only one source). No
    /// preemption is noted: [`give`](Self::give) does that.
    pub fn enqueue(&mut self, id: OrderId, kind: OrderKind, removal: OrderType, source: OrderSource) {
        self.insert(Order { kind, removal, id, source });
    }

    fn insert(&mut self, order: Order) {
        let at = self.queue.iter().position(|o| o.source.priority() < order.source.priority()).unwrap_or(self.queue.len());
        self.queue.insert(at, order);
    }

    /// Gives `order` as `mode` says, and reports what that did to the order
    /// carried out (the first): it is **suspended** when the new order goes
    /// before it (it stays queued and is not ended), or **superseded** when
    /// `Replace` dropped it.
    pub fn give(&mut self, order: Order, mode: OrderMode) -> Given {
        let before = self.peek().map(|o| o.id);
        let side = order.kind.alongside();
        // A side order is no business of the order in hand: a `Replace` of one
        // drops the source's side orders only, and never interrupts the tree.
        let mut given = Given { interrupts: mode == OrderMode::Replace && !side, ..Given::default() };
        if mode == OrderMode::Replace {
            let all: Vec<Order> = self.queue.drain(..).collect();
            let (gone, kept): (Vec<Order>, Vec<Order>) =
                all.into_iter().partition(|o| o.source == order.source && o.kind.alongside() == side);
            self.queue = kept.into();
            given.superseded = gone;
            self.suspended.retain(|id| self.queue.iter().any(|o| o.id == *id));
        }
        self.insert(order);
        if let Some(before) = before
            && self.peek().map(|o| o.id) != Some(before)
        {
            given.interrupts = true;
            if self.queue.iter().any(|o| o.id == before) {
                given.suspended = Some(before);
                if !self.suspended.contains(&before) {
                    self.suspended.push(before);
                }
            }
        }
        given
    }

    /// Whether `id` was displaced from the first place and has not been first
    /// since.
    pub fn is_suspended(&self, id: OrderId) -> bool {
        self.suspended.contains(&id)
    }

    /// The first order, if it is one that was suspended: it is no longer, and
    /// is returned (it is resumed).
    pub fn take_resumed(&mut self) -> Option<OrderId> {
        let first = self.peek()?.id;
        let at = self.suspended.iter().position(|id| *id == first)?;
        Some(self.suspended.remove(at))
    }

    /// `PeekOrder`: the order to carry out, if any. A side order
    /// ([`OrderKind::alongside`]) is never it: [`peek_alongside`](Self::peek_alongside).
    pub fn peek(&self) -> Option<&Order> {
        self.queue.iter().find(|o| !o.kind.alongside())
    }

    /// The side order to carry out beside [`peek`](Self::peek)'s, if any: the
    /// first of the side lane.
    pub fn peek_alongside(&self) -> Option<&Order> {
        self.queue.iter().find(|o| o.kind.alongside())
    }

    /// Whether the queue holds the order called `id`.
    pub fn contains(&self, id: OrderId) -> bool {
        self.queue.iter().any(|o| o.id == id)
    }

    /// Every order, first to last.
    pub fn iter(&self) -> impl Iterator<Item = &Order> {
        self.queue.iter()
    }

    /// `EndOrder`: the first order has ended, `ok` or not; it is dropped if
    /// its `OrderRemoveCondition` says so (`RemoveOnTry` always,
    /// `RemoveOnSuccess` when `ok`, `Infinite` never) and returned then.
    /// Nothing with no order.
    pub fn end(&mut self, ok: bool) -> Option<Order> {
        let id = self.peek()?.id;
        self.end_order(id, ok)
    }

    /// [`end`](Self::end) for the order called `id`, wherever it is queued
    /// (`None` for none such).
    pub fn end_order(&mut self, id: OrderId, ok: bool) -> Option<Order> {
        let at = self.queue.iter().position(|o| o.id == id)?;
        let drop = match self.queue[at].removal {
            OrderType::RemoveOnTry => true,
            OrderType::RemoveOnSuccess => ok,
            OrderType::Infinite => false,
        };
        if drop {
            self.suspended.retain(|s| *s != id);
            self.queue.remove(at)
        } else {
            None
        }
    }

    /// The order called `id` taken off the queue whatever its removal rule
    /// says (`None` for none such): it is not done and will not be tried
    /// again.
    pub fn cancel(&mut self, id: OrderId) -> Option<Order> {
        let at = self.queue.iter().position(|o| o.id == id)?;
        self.suspended.retain(|s| *s != id);
        self.queue.remove(at)
    }

    /// `Clear`: every order forgotten, and given back.
    pub fn clear(&mut self) -> Vec<Order> {
        self.suspended.clear();
        self.queue.drain(..).collect()
    }

    /// How many orders wait.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Gives `order` to a car: put on its [`OrderQueue`] as `mode` says (by
/// default after the orders of its own priority and above). The car may have
/// no tree yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GiveOrder {
    pub car: Entity,
    pub order: OrderKind,
    /// When the order is dropped.
    pub removal: OrderType,
    pub source: OrderSource,
    /// Taken from [`OrderIds`] by the sender.
    pub id: OrderId,
    pub mode: OrderMode,
}

impl GiveOrder {
    /// The order as the queue holds it.
    fn order(&self) -> Order {
        Order { kind: self.order, removal: self.removal, id: self.id, source: self.source }
    }
}

/// `AIClearOrders`: every order of `car` forgotten (each ends `Cleared`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearOrders {
    pub car: Entity,
}

/// Every order of `source` that `car` still holds is withdrawn (each ends
/// [`OrderOutcome::Cancelled`]); the other sources' orders stay, and so do the
/// source's side orders ([`OrderKind::alongside`]: a boost in hand is not the
/// drive or the grab being given up). The tree
/// drops what it was doing for them and thinks at once, and an order that
/// was suspended and is first now resumes. The player's `CancelGoTo` is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelOrders {
    pub car: Entity,
    pub source: OrderSource,
}

/// The message orders are sent by: one stream so that what a sender wrote in
/// order is applied in order.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum OrderCommand {
    Give(GiveOrder),
    Clear(ClearOrders),
    Cancel(CancelOrders),
}

impl From<CancelOrders> for OrderCommand {
    fn from(cancel: CancelOrders) -> Self {
        OrderCommand::Cancel(cancel)
    }
}

impl From<GiveOrder> for OrderCommand {
    fn from(give: GiveOrder) -> Self {
        OrderCommand::Give(give)
    }
}

impl From<ClearOrders> for OrderCommand {
    fn from(clear: ClearOrders) -> Self {
        OrderCommand::Clear(clear)
    }
}

/// How an order left its queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderOutcome {
    /// The car did it.
    Done,
    /// The car tried and failed, and the order is dropped on a try.
    Failed,
    /// Cleared by [`ClearOrders`], or by `SetControl`.
    Cleared,
    /// The car is gone.
    Gone,
    /// Dropped by a later [`OrderMode::Replace`] of the same source.
    Superseded,
    /// Withdrawn by its source ([`CancelOrders`]), or the player steered by
    /// hand: an order of theirs that drives (see [`OrderKind::drives`]) ended
    /// with it (`ai::player`), as it does when the car dies or nobody drives
    /// it any more.
    Cancelled,
    /// The order's own time limit ran out (the player's `Move` gives up
    /// after 30 s: [`GoToPoint`](super::nodes::GoToPoint)). It ends as a
    /// failed try does: dropped by `RemoveOnTry`, kept by the other rules.
    TimedOut,
}

/// The answer to a [`GiveOrder`]: order `id` of `car` has left its queue,
/// once for each order (see the module's doc for when).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderEnded {
    pub car: Entity,
    pub id: OrderId,
    pub outcome: OrderOutcome,
}

/// Order `id` of `car` was the first and waits now: a higher order goes
/// before it. It stays queued, is not ended, and starts from scratch when it
/// is first again ([`OrderResumed`]).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderSuspended {
    pub car: Entity,
    pub id: OrderId,
}

/// Order `id` of `car`, which was suspended, is the first again (the orders
/// before it ended or were dropped); the tree carries it out afresh.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderResumed {
    pub car: Entity,
    pub id: OrderId,
}

/// What a system needs to give orders: the ids and the messages.
#[derive(SystemParam)]
pub struct OrderGiver<'w> {
    ids: ResMut<'w, OrderIds>,
    commands: MessageWriter<'w, OrderCommand>,
}

impl OrderGiver<'_> {
    /// Gives `order` to `car`, queued ([`OrderMode::Queue`]); the id to look
    /// for in [`OrderEnded`].
    pub fn give(&mut self, car: Entity, order: OrderKind, removal: OrderType, source: OrderSource) -> OrderId {
        self.give_as(car, order, removal, source, OrderMode::Queue)
    }

    /// [`give`](Self::give) with a mode.
    pub fn give_as(&mut self, car: Entity, order: OrderKind, removal: OrderType, source: OrderSource, mode: OrderMode) -> OrderId {
        let id = self.ids.allocate();
        self.commands.write(GiveOrder { car, order, removal, source, id, mode }.into());
        id
    }

    /// Has every order of `car` forgotten.
    pub fn clear(&mut self, car: Entity) {
        self.commands.write(ClearOrders { car }.into());
    }

    /// Has the orders `source` gave `car` withdrawn ([`CancelOrders`]).
    pub fn cancel(&mut self, car: Entity, source: OrderSource) {
        self.commands.write(CancelOrders { car, source }.into());
    }
}

/// The orders a car's queue still holds when it goes with its entity: `Gone`.
fn report_gone(mut world: DeferredWorld, context: HookContext) {
    let car = context.entity;
    let Some(queue) = world.get::<OrderQueue>(car) else {
        return;
    };
    let ended: Vec<OrderEnded> = queue.iter().map(|o| OrderEnded { car, id: o.id, outcome: OrderOutcome::Gone }).collect();
    if !ended.is_empty() {
        world.write_message_batch(ended);
    }
}

/// A car's orders gone for a new control (`SetControl`): the component
/// removed, each order `Cleared`.
pub fn forget_orders(mut car: EntityWorldMut) {
    let id = car.id();
    let Some(mut queue) = car.get_mut::<OrderQueue>() else {
        return;
    };
    let orders = queue.clear();
    car.remove::<OrderQueue>();
    if !orders.is_empty() {
        car.world_scope(|world| {
            world.write_message_batch(orders.iter().map(|o| OrderEnded { car: id, id: o.id, outcome: OrderOutcome::Cleared }));
        });
    }
}

/// Where the orders sent are applied to the cars' queues
/// (`FixedUpdate`, before the gather). Something that works on the cars'
/// blackboards in the same step goes after it.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrderSystems;

/// The orders API and the map actions that use it.
pub struct OrdersPlugin;

impl Plugin for OrdersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OrderIds>()
            .add_message::<OrderCommand>()
            .add_message::<OrderEnded>()
            .add_message::<OrderSuspended>()
            .add_message::<OrderResumed>()
            .add_map_action::<MoveOrder, _>(move_order)
            .add_map_action::<MoveCargoOrder, _>(move_cargo_order)
            .add_map_action::<GrabCargoOrder, _>(grab_cargo_order)
            .add_map_action::<PressButtonOrder, _>(press_button_order)
            .add_map_action::<AIClearOrders, _>(clear_orders)
            .add_systems(
                FixedUpdate,
                (
                    // Not `.after(ActionSystems)`: the actions run after the
                    // trees in the step (the weapons, the blasts and then the
                    // actions follow the intent the trees write), so what they
                    // send is applied at the start of the next step, where the
                    // trees used to find it on their blackboards.
                    apply_orders.in_set(OrderSystems).before(super::gather_blackboards),
                    finish_orders.after(BehaviorSystems),
                ),
            );
    }
}

/// What a give did to the queue it went into: the messages it owes, and
/// whether the tree is to be interrupted.
fn told_of_give(car: Entity, id: OrderId, given: &Given, ended: &mut MessageWriter<OrderEnded>, suspended: &mut MessageWriter<OrderSuspended>) {
    for order in &given.superseded {
        debug!("orders: {car:?} {:?} superseded by {id:?}", order.id);
        ended.write(OrderEnded { car, id: order.id, outcome: OrderOutcome::Superseded });
    }
    if let Some(suspended_id) = given.suspended {
        debug!("orders: {car:?} {suspended_id:?} suspended by {id:?}");
        suspended.write(OrderSuspended { car, id: suspended_id });
    }
}

/// Takes the orders `doomed` picks off `queue`, each ended
/// [`OrderOutcome::Cancelled`] whatever its removal rule says. If the first
/// went, the tree (`brain`) is told to think at once and a cargo order lets
/// go of the magnet's button, as for a replaced order; an order that was
/// suspended and is first now is [`OrderResumed`]. Says whether any went.
/// Shared by [`CancelOrders`] and the player's manual stick
/// (`ai::player::cancel_on_manual`).
pub(super) fn cancel_orders(
    car: Entity,
    queue: &mut OrderQueue,
    brain: Option<&mut AiBlackboard>,
    doomed: impl Fn(&Order) -> bool,
    ended: &mut MessageWriter<OrderEnded>,
    resumed: &mut MessageWriter<OrderResumed>,
) -> bool {
    let first = queue.peek().map(|o| o.id);
    let gone: Vec<Order> = queue.iter().filter(|o| doomed(o)).copied().collect();
    if gone.is_empty() {
        return false;
    }
    for order in &gone {
        if queue.cancel(order.id).is_some() {
            debug!("orders: {car:?} cancelled {:?}", order.id);
            ended.write(OrderEnded { car, id: order.id, outcome: OrderOutcome::Cancelled });
        }
    }
    if let Some(first) = gone.iter().find(|o| Some(o.id) == first)
        && let Some(brain) = brain
    {
        brain.interrupt_orders();
        if first.kind.holds_gadget() {
            brain.release_gadget();
        }
    }
    if queue.peek().is_some_and(|first| queue.is_suspended(first.id))
        && let Some(id) = queue.take_resumed()
    {
        resumed.write(OrderResumed { car, id });
    }
    true
}

/// Applies what was sent since the last step to the cars' queues, and gives
/// each blackboard the copy of its queue the tree reads. An order that
/// displaces the first one (or a `Replace`) also tells the blackboard to
/// drop what the tree is doing and think at once
/// ([`AiBlackboard::interrupt_orders`]).
#[allow(clippy::type_complexity)]
fn apply_orders(
    mut incoming: MessageReader<OrderCommand>,
    mut ended: MessageWriter<OrderEnded>,
    mut suspended: MessageWriter<OrderSuspended>,
    mut resumed: MessageWriter<OrderResumed>,
    mut cars: Query<(Option<&mut OrderQueue>, Option<&mut AiBlackboard>), Or<(With<OrderQueue>, With<AiBlackboard>)>>,
    mut commands: Commands,
    mut fresh: Local<HashMap<Entity, OrderQueue>>,
) {
    let cleared = |car: Entity, orders: Vec<Order>| orders.into_iter().map(move |o| OrderEnded { car, id: o.id, outcome: OrderOutcome::Cleared });
    for command in incoming.read() {
        match *command {
            OrderCommand::Give(give) => {
                debug!("orders: {:?} given {:?} {:?}", give.car, give.id, give.order);
                if let Ok((Some(mut queue), brain)) = cars.get_mut(give.car) {
                    let given = queue.give(give.order(), give.mode);
                    told_of_give(give.car, give.id, &given, &mut ended, &mut suspended);
                    if given.interrupts
                        && let Some(mut brain) = brain
                    {
                        brain.bypass_change_detection().interrupt_orders();
                    }
                } else if commands.get_entity(give.car).is_ok() {
                    // A car with no queue yet: it is made below.
                    let given = fresh.entry(give.car).or_default().give(give.order(), give.mode);
                    told_of_give(give.car, give.id, &given, &mut ended, &mut suspended);
                    if given.interrupts
                        && let Ok((_, Some(mut brain))) = cars.get_mut(give.car)
                    {
                        brain.bypass_change_detection().interrupt_orders();
                    }
                } else {
                    ended.write(OrderEnded { car: give.car, id: give.id, outcome: OrderOutcome::Gone });
                }
            }
            OrderCommand::Clear(ClearOrders { car }) => {
                if let Ok((Some(mut queue), _)) = cars.get_mut(car) {
                    ended.write_batch(cleared(car, queue.clear()));
                }
                if let Some(queue) = fresh.get_mut(&car) {
                    ended.write_batch(cleared(car, queue.clear()));
                }
            }
            OrderCommand::Cancel(CancelOrders { car, source }) => {
                if let Ok((Some(mut queue), mut brain)) = cars.get_mut(car) {
                    let brain = brain.as_mut().map(|b| b.bypass_change_detection());
                    cancel_orders(car, &mut queue, brain, |o| o.source == source && !o.kind.alongside(), &mut ended, &mut resumed);
                }
                if let Some(queue) = fresh.get_mut(&car) {
                    cancel_orders(car, queue, None, |o| o.source == source && !o.kind.alongside(), &mut ended, &mut resumed);
                }
            }
        }
    }
    for (car, queue) in fresh.drain() {
        if queue.is_empty() {
            continue;
        }
        if let Ok((_, Some(mut blackboard))) = cars.get_mut(car) {
            blackboard.order_queue = queue.clone();
        }
        commands.entity(car).try_insert(queue);
    }
    for (queue, blackboard) in &mut cars {
        if let (Some(queue), Some(mut blackboard)) = (queue, blackboard)
            && blackboard.order_queue != *queue
        {
            blackboard.order_queue = queue.clone();
        }
    }
}

/// After the trees: the orders they ended are ended on the queue the same
/// way, and each one dropped is told to whoever gave it. An order that was
/// suspended and is the first now is told [`OrderResumed`].
fn finish_orders(
    mut cars: Query<(Entity, &mut OrderQueue, &mut AiBlackboard)>,
    mut ended: MessageWriter<OrderEnded>,
    mut resumed: MessageWriter<OrderResumed>,
) {
    for (car, mut queue, mut blackboard) in &mut cars {
        if !blackboard.has_order_ends() {
            continue;
        }
        for (id, end) in blackboard.bypass_change_detection().take_order_ends() {
            if let Some(order) = queue.end_order(id, end.ok()) {
                let outcome = match end {
                    OrderEnd::Done => OrderOutcome::Done,
                    OrderEnd::Failed => OrderOutcome::Failed,
                    OrderEnd::TimedOut => OrderOutcome::TimedOut,
                };
                debug!("orders: {car:?} ended {:?} {outcome:?}", order.id);
                ended.write(OrderEnded { car, id: order.id, outcome });
            }
        }
        if queue.peek().is_some_and(|first| queue.is_suspended(first.id))
            && let Some(id) = queue.take_resumed()
        {
            debug!("orders: {car:?} resumed {id:?}");
            resumed.write(OrderResumed { car, id });
        }
    }
}

/// `ActionRunner.MoveOrderRun`: a `MoveToPoint` to the order's position for
/// the car's tree.
fn move_order(In(run): In<Run<MoveOrder>>, ids: MapIds, map: Res<LoadedMap>, cars: Query<(), With<Team>>, mut orders: OrderGiver) -> bool {
    if let Some(car) = ids.entity(run.target(run.data.item_id))
        && cars.contains(car)
    {
        let to = map.world(run.data.position.x, run.data.position.y);
        orders.give(car, OrderKind::Move { to }, run.data.order_remove_condition, OrderSource::Map);
    }
    true
}

/// `ActionRunner.MoveCargoOrderRun`: the carrier behaviour for the car's
/// tree, when the car and the cargo are there.
fn move_cargo_order(
    In(run): In<Run<MoveCargoOrder>>,
    ids: MapIds,
    map: Res<LoadedMap>,
    cars: Query<(), With<Team>>,
    mut orders: OrderGiver,
) -> bool {
    let (car, cargo) = (ids.entity(run.target(run.data.item_id)), ids.entity(run.target(run.data.cargo_item_id)));
    if let (Some(car), Some(cargo)) = (car, cargo)
        && cars.contains(car)
    {
        let data = &run.data;
        let kind = OrderKind::MoveCargo {
            cargo,
            to: map.world(data.position.x, data.position.y),
            // `LevelLengthToWorld`.
            radius: data.r * map.cell.0,
            drop_at: (data.drop_position != XVec2::ZERO).then(|| map.world(data.drop_position.x, data.drop_position.y)),
        };
        orders.give(car, kind, data.order_remove_condition, OrderSource::Map);
    }
    true
}

/// `ActionRunner.GrabCargoOrderRun`: the grab behaviour, and `ActionOnGrab`
/// as the car's `MapActionOnTirgger` straight away (on a car with a
/// blackboard, as C#'s control was the one to hold it).
fn grab_cargo_order(
    In(run): In<Run<GrabCargoOrder>>,
    ids: MapIds,
    cars: Query<(), With<Team>>,
    mut brains: Query<&mut AiBlackboard, Without<PlayerBrain>>,
    mut orders: OrderGiver,
) -> bool {
    let (car, cargo) = (ids.entity(run.target(run.data.item_id)), ids.entity(run.target(run.data.cargo_item_id)));
    if let (Some(car), Some(cargo)) = (car, cargo)
        && cars.contains(car)
    {
        orders.give(car, OrderKind::GrabCargo { cargo }, run.data.order_remove_condition, OrderSource::Map);
        if let Some(action) = &run.data.action_on_grab
            && let Ok(mut blackboard) = brains.get_mut(car)
        {
            blackboard.map_action_on_trigger = Some(action.clone());
        }
    }
    true
}

/// `ActionRunner.PressButtonOrderRun`: the button is named by its own id
/// (`GetEntity(action.ButtonId)`: no actor to stand for 0).
fn press_button_order(In(run): In<Run<PressButtonOrder>>, ids: MapIds, cars: Query<(), With<Team>>, mut orders: OrderGiver) -> bool {
    let (car, button) = (ids.entity(run.target(run.data.item_id)), ids.entity(Some(run.data.button_id)));
    if let (Some(car), Some(button)) = (car, button)
        && cars.contains(car)
    {
        orders.give(car, OrderKind::PressButton { button }, run.data.order_remove_condition, OrderSource::Map);
    }
    true
}

/// `ActionRunner.AIClearOrdersRun`.
fn clear_orders(In(run): In<Run<AIClearOrders>>, ids: MapIds, mut orders: OrderGiver) -> bool {
    if let Some(car) = ids.entity(run.target(run.data.item_id)) {
        orders.clear(car);
    }
    true
}
