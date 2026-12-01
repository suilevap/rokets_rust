//! `Alongside`: a node that carries out the car's first order and, beside it,
//! the car's side order (`OrderKind::alongside`) and a reflex that runs every
//! step.
//!
//! New in the port (`docs/plans/AI_COMPOSITION.md`, step 5c; C# had one order
//! at a time). The player's boost is a few steps' work on the gadget's button
//! while the car goes on driving, so it cannot be the first order: the queue
//! keeps it in a lane of its own ([`OrderQueue::peek_alongside`](crate::ai::OrderQueue))
//! and this node runs the two lanes together, the main one with the
//! [`ExecuteOrders`](super::ExecuteOrders) it is given, the side one with its
//! own child, each keeping its state:
//!
//! - **main**: run as the root of the player's tree was: resumed while it
//!   runs, entered afresh (`Evaluate`) when it is not running (it has no
//!   order, or its order ended); nothing about it changes.
//! - **side**: the first side order of the queue starts the child (the order is
//!   not `executing`: that is the main lane's), which is ticked every step
//!   while it runs; when it ends the order ends (`Done` when it succeeded,
//!   `Failed` otherwise: [`AiBlackboard::end_alongside`]), and a new one starts
//!   at the next step. A side order that is no longer in the queue
//!   (`ClearOrders`, the car dying, a side lane cancelled by its own source)
//!   drops the child at once, and the gadget's button is let go
//!   ([`AiBlackboard::release_gadget`]: cancelled if the car holds it).
//! - **reflex** (step 6): a child with no order behind it, entered afresh
//!   whenever it is not running and ticked every step it runs, whatever the
//!   orders do or the tree is told (the player's fire: aim and trigger are never
//!   masked). It does not end an order and no order ends it; it stops when it
//!   ends itself (the car has no gun).
//! - **what it does**: running while a lane runs; the acts of the lanes are
//!   written together (`Orders::then`: the main lane's, then the reflex's, then
//!   the side one on top: the side lane writes the gadget, the main one the
//!   stick, the reflex the aim and the trigger). With none running it gives the
//!   main lane's result, so a car with no orders and no gun fails as before.
//!
//! Not changed: the main lane's interruption (`order_interrupted`) and the
//! cancel of the main lane's orders; a side order sets neither.

use flatbt::inspect::{Inspector, NodeInfo};
use flatbt::{BtNode, Entry, NodeResult};

use crate::ai::blackboard::AiBlackboard;
use crate::ai::order_queue::OrderId;
use crate::ai::orders::Orders;

/// `Alongside`: `main`, the side lane's `side` and the `reflex`.
pub struct Alongside<Main, Side, Reflex> {
    main: Main,
    side: Side,
    reflex: Reflex,
}

/// [`Alongside`] of `main` (the first order's tree), `side` (the side
/// order's) and `reflex` (ticked every step).
pub fn alongside<Main, Side, Reflex>(main: Main, side: Side, reflex: Reflex) -> Alongside<Main, Side, Reflex> {
    Alongside { main, side, reflex }
}

/// One invocation: each lane's state while it runs, the side order's id with
/// it.
pub struct AlongsideState<Main, Side, Reflex> {
    main: Option<Main>,
    side: Option<(OrderId, Side)>,
    reflex: Option<Reflex>,
}

impl<Main, Side, Reflex> Default for AlongsideState<Main, Side, Reflex> {
    fn default() -> Self {
        AlongsideState { main: None, side: None, reflex: None }
    }
}

impl<Main, Side, Reflex> BtNode<AiBlackboard, Orders> for Alongside<Main, Side, Reflex>
where
    Main: BtNode<AiBlackboard, Orders>,
    Side: BtNode<AiBlackboard, Orders>,
    Reflex: BtNode<AiBlackboard, Orders>,
{
    type State = AlongsideState<Main::State, Side::State, Reflex::State>;
    type Memory = (Main::Memory, Side::Memory, Reflex::Memory);
    const NODES: usize = 1 + Main::NODES + Side::NODES + Reflex::NODES;

    fn update(
        &self,
        state: &mut Self::State,
        memory: &mut Self::Memory,
        bb: &mut AiBlackboard,
        _: (),
        entry: Entry<'_>,
    ) -> NodeResult<Orders> {
        let main = match state.main.as_mut() {
            Some(running) => entry.run(1, &self.main, running, &mut memory.0, bb, ()),
            None => entry.run_candidate(1, &self.main, state.main.insert(Default::default()), &mut memory.0, bb, ()),
        };
        if !main.is_running() {
            state.main = None;
        }

        // A side order that went (cleared, cancelled) with its child running:
        // drop the child, let go of the button.
        if let Some((id, _)) = &state.side
            && !bb.order_queue.contains(*id)
        {
            state.side = None;
            bb.release_gadget();
        }
        let mut fresh = false;
        if state.side.is_none()
            && let Some(order) = bb.order_queue.peek_alongside()
        {
            state.side = Some((order.id, Default::default()));
            fresh = true;
        }
        let offset = 1 + Main::NODES;
        let side = match state.side.as_mut() {
            Some((_, running)) if fresh => entry.run_candidate(offset, &self.side, running, &mut memory.1, bb, ()),
            Some((_, running)) => entry.run(offset, &self.side, running, &mut memory.1, bb, ()),
            None => NodeResult::Failure,
        };
        if state.side.is_some() && !side.is_running() {
            state.side = None;
            bb.end_alongside(matches!(side, NodeResult::Success));
        }

        // The reflex: every step, whatever the lanes above did.
        let offset = offset + Side::NODES;
        let reflex = match state.reflex.as_mut() {
            Some(running) => entry.run(offset, &self.reflex, running, &mut memory.2, bb, ()),
            None => entry.run_candidate(offset, &self.reflex, state.reflex.insert(Default::default()), &mut memory.2, bb, ()),
        };
        if !reflex.is_running() {
            state.reflex = None;
        }

        // The acts, in the order they are laid over each other.
        let main_result = main;
        let act = [main, reflex, side].into_iter().fold(None, |acc: Option<Orders>, lane| match (acc, lane) {
            (Some(acc), NodeResult::Running(next)) => Some(acc.then(next)),
            (None, NodeResult::Running(next)) => Some(next),
            (acc, _) => acc,
        });
        match act {
            Some(act) => NodeResult::Running(act),
            None => main_result,
        }
    }

    fn inspect(&self, state: Option<&Self::State>, memory: &Self::Memory, inspector: &mut dyn Inspector) {
        let node = NodeInfo::new("alongside", state.is_some());
        inspector.node(node, |inspector| {
            BtNode::<AiBlackboard, Orders>::inspect(&self.main, state.and_then(|s| s.main.as_ref()), &memory.0, inspector);
            BtNode::<AiBlackboard, Orders>::inspect(&self.side, state.and_then(|s| s.side.as_ref().map(|(_, s)| s)), &memory.1, inspector);
            BtNode::<AiBlackboard, Orders>::inspect(&self.reflex, state.and_then(|s| s.reflex.as_ref()), &memory.2, inspector);
        });
    }
}
