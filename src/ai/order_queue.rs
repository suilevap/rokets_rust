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
//!   `OrderRemoveCondition`), who gave it ([`OrderSource`]) and its
//!   [`OrderId`]) or [`ClearOrders`] (`AIClearOrders`). They are one enum,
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
//!   control with none) and `Gone` (the car despawned with the order queued,
//!   or was not there when it was given).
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
//! Timing is as it was: a new order does not make the tree think at once
//! (the plan's risk; it matters when a tree is running something else, as a
//! player's tap will), the tree sees it at its next thought, up to
//! [`THINK_PERIOD`](super::blackboard::THINK_PERIOD) later, or at once when
//! nothing runs.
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

use super::blackboard::AiBlackboard;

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

/// Who gave an order. The map's scripts are the only source that exists;
/// the others are named for what `docs/plans/AI_COMPOSITION.md` plans (the
/// priorities between them are its step 2).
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
}

impl OrderKind {
    /// The entity the order is about (the cargo, the button): what the
    /// gather keeps an eye on for the tree.
    pub fn subject(&self) -> Option<Entity> {
        match *self {
            OrderKind::Move { .. } => None,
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
    queue: VecDeque<Order>,
}

impl OrderQueue {
    /// `EnqueueOrder`: the order goes last.
    pub fn enqueue(&mut self, id: OrderId, kind: OrderKind, removal: OrderType, source: OrderSource) {
        self.queue.push_back(Order { kind, removal, id, source });
    }

    /// `PeekOrder`: the order to carry out, if any.
    pub fn peek(&self) -> Option<&Order> {
        self.queue.front()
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
        let id = self.queue.front()?.id;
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
        if drop { self.queue.remove(at) } else { None }
    }

    /// `Clear`: every order forgotten, and given back.
    pub fn clear(&mut self) -> Vec<Order> {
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

/// Gives `order` to a car: queued last on its [`OrderQueue`]. The car may
/// have no tree yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GiveOrder {
    pub car: Entity,
    pub order: OrderKind,
    /// When the order is dropped.
    pub removal: OrderType,
    pub source: OrderSource,
    /// Taken from [`OrderIds`] by the sender.
    pub id: OrderId,
}

/// `AIClearOrders`: every order of `car` forgotten (each ends `Cleared`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearOrders {
    pub car: Entity,
}

/// The message orders are sent by: one stream so that what a sender wrote in
/// order is applied in order.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum OrderCommand {
    Give(GiveOrder),
    Clear(ClearOrders),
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
}

/// The answer to a [`GiveOrder`]: order `id` of `car` has left its queue,
/// once for each order (see the module's doc for when).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderEnded {
    pub car: Entity,
    pub id: OrderId,
    pub outcome: OrderOutcome,
}

/// What a system needs to give orders: the ids and the messages.
#[derive(SystemParam)]
pub struct OrderGiver<'w> {
    ids: ResMut<'w, OrderIds>,
    commands: MessageWriter<'w, OrderCommand>,
}

impl OrderGiver<'_> {
    /// Gives `order` to `car`; the id to look for in [`OrderEnded`].
    pub fn give(&mut self, car: Entity, order: OrderKind, removal: OrderType, source: OrderSource) -> OrderId {
        let id = self.ids.allocate();
        self.commands.write(GiveOrder { car, order, removal, source, id }.into());
        id
    }

    /// Has every order of `car` forgotten.
    pub fn clear(&mut self, car: Entity) {
        self.commands.write(ClearOrders { car }.into());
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

/// The orders API and the map actions that use it.
pub struct OrdersPlugin;

impl Plugin for OrdersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OrderIds>()
            .add_message::<OrderCommand>()
            .add_message::<OrderEnded>()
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
                    apply_orders.before(super::gather_blackboards),
                    finish_orders.after(BehaviorSystems),
                ),
            );
    }
}

/// Applies what was sent since the last step to the cars' queues, and gives
/// each blackboard the copy of its queue the tree reads.
#[allow(clippy::type_complexity)]
fn apply_orders(
    mut incoming: MessageReader<OrderCommand>,
    mut ended: MessageWriter<OrderEnded>,
    mut cars: Query<(Option<&mut OrderQueue>, Option<&mut AiBlackboard>), Or<(With<OrderQueue>, With<AiBlackboard>)>>,
    mut commands: Commands,
    mut fresh: Local<HashMap<Entity, OrderQueue>>,
) {
    let cleared = |car: Entity, orders: Vec<Order>| orders.into_iter().map(move |o| OrderEnded { car, id: o.id, outcome: OrderOutcome::Cleared });
    for command in incoming.read() {
        match *command {
            OrderCommand::Give(give) => {
                debug!("orders: {:?} given {:?} {:?}", give.car, give.id, give.order);
                if let Ok((Some(mut queue), _)) = cars.get_mut(give.car) {
                    queue.enqueue(give.id, give.order, give.removal, give.source);
                } else if commands.get_entity(give.car).is_ok() {
                    // A car with no queue yet: it is made below.
                    fresh.entry(give.car).or_default().enqueue(give.id, give.order, give.removal, give.source);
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
/// way, and each one dropped is told to whoever gave it.
fn finish_orders(mut cars: Query<(Entity, &mut OrderQueue, &mut AiBlackboard)>, mut ended: MessageWriter<OrderEnded>) {
    for (car, mut queue, mut blackboard) in &mut cars {
        if !blackboard.has_order_ends() {
            continue;
        }
        for (id, ok) in blackboard.bypass_change_detection().take_order_ends() {
            if let Some(order) = queue.end_order(id, ok) {
                let outcome = if ok { OrderOutcome::Done } else { OrderOutcome::Failed };
                debug!("orders: {car:?} ended {:?} {outcome:?}", order.id);
                ended.write(OrderEnded { car, id: order.id, outcome });
            }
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
    mut brains: Query<&mut AiBlackboard>,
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
