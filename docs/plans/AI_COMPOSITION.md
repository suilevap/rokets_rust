# One brain for every car

Status: agreed design; step 1 (the Orders API) and step 2 (priorities and
preemption) are built. Supersedes the separate "assist"
machinery of `docs/plans/SMART_CONTROLS.md` in the long run; the Smart
scheme keeps working while it is moved over step by step.

## Idea

Enemy AI, the Smart touch scheme and a future AI player (or an LLM on top)
are one system. Every car can have the same brain built of the same
behaviour-tree blocks; cars differ only in

- **where orders come from, and their priority**: the map's scripts, the
  player's taps, an AI player's own planner, an LLM;
- **how autonomous the brain is** when it has no order: do nothing, keep
  only reflexes (aim, fire; later dodge), or run a full tree of its own.

Outer systems never steer: they give orders through one API and hear back
when an order ended. The blocks do the driving.

## Pieces

- **Blocks**: `flatbt` nodes over `AiBlackboard` (`src/ai/nodes/`), shared
  by every car. Differences between the enemy and the player versions of a
  block are parameters (e.g. a `FirePolicy`: pulses, energy pause, no
  shooting an explosive while we stand in its blast), not copies. The
  Smart assist's jobs (`assist/goto.rs`, `magnet.rs`, `boost.rs`) become
  blocks: GoTo is `MoveToPoint` plus a timeout and "manual wins".
- **Blackboard for the player's car**: the player's car gets an
  `AiBlackboard` like any AI car, filled by the same gather, plus what the
  player needs (manual stick, energy, the lock and soft target over cars
  and damageable things, gadget state).
- **Orders API** (built, step 1; `src/ai/order_queue.rs`): one message,
  `GiveOrder { car, order, removal, source, id }` (with `ClearOrders { car }`,
  both carried by the `OrderCommand` enum so a clear and a give keep their
  order), from any source; the order queue is a component of the car (so an
  order sent before the brain exists is kept, not lost as before), the
  blackboard holding the copy the tree reads. Every order has an `OrderId`
  (from the `OrderIds` resource, taken by the sender); the brain answers
  `OrderEnded { car, id, outcome }` once for each order that leaves its queue:
  `Done`, `Failed`, `Cleared`, `Gone`, and (step 2) `Superseded`; still to
  come: `Cancelled` (the manual stick) and `TimedOut`. Orders
  are not serialisable yet (they hold entities; an outer API will translate
  them to map ids at its edge, and is not a goal now).
- **Composite orders**: an order may carry several things at once ("go
  there, and this is your target"); its data is put on the blackboard and
  each block reads its part.

## Priorities

Built in step 2 (`src/ai/order_queue.rs`, `nodes/execute_orders.rs`); what was
decided:

- `OrderSource::priority()`: `Planner` 0 < `Map` 1 < `Llm` 2 < `Player` 3. The
  queue is kept ordered by it, higher first, first come first served within a
  priority, so with the map's orders only it is the old FIFO.
- `GiveOrder` has a `mode`: `OrderMode::Queue` (default) or
  `OrderMode::Replace`, which first drops the orders of the same source, each
  `OrderEnded(Superseded)`. `OrderGiver::give` is `Queue`; `give_as` takes a
  mode. A player's tap is a `Replace`.
- An order that goes before the first order **suspends** it: it stays queued,
  its removal rule is not applied, no `OrderEnded`; `OrderSuspended` is
  written, and `OrderResumed` when it is first again (the orders before it
  ended or were dropped). The first order counts as "carried out" even if the
  tree has not started it. Its subtree starts from scratch.
- The tree is interrupted by a flag, not by the node polling the queue:
  `OrderQueue::give` says whether the first order was displaced (or the mode
  was `Replace`); `apply_orders` then calls `AiBlackboard::interrupt_orders`.
  The next gather makes the tree think at once (`think_in = 0`) and sets
  `order_interrupted` for that tick; `ExecuteOrders`, entered in that pass
  with an order that is no longer first, replaces its state (dropping the
  subtree), releases the gadget if the order was a cargo one, and starts the
  first order in the same pass. A `ClearOrders` does not set the flag, so the
  map's `AIClearOrders` behaves as before.
- A dropped cargo order lets go of the button only if the car holds it
  (`intent.gadget`): `carry_out` turns `release_gadget` into a gadget cancel
  then (the cargo being dragged is let go; a cargo merely on the rope between
  the grab and the drop is left alone).
- No per-source clear: `ClearOrders` clears every order of every source.
  Nothing needs more yet (the player uses `Replace`); an LLM withdrawing its
  own orders would add a variant of `OrderCommand`.
- Not handled: a branch before `ExecuteOrders` in the tree (the support AI's
  attack) holding the car while an order is displaced: that order is then
  restarted when the node is next entered, with no gadget release (the
  same as for any interrupted tree today).

Original design: low to high: the AI player's own planner, map scripts, an LLM, the
player's taps. A higher order preempts a lower one: a script's order is
**suspended** and resumes afterwards (re-planned from where the car is); a
tap replaces the player's previous tap order. The player has one current
order, no visible queue.

The **manual stick** is not an order but a mask: while the player steers,
movement from every block is dropped and movement orders end (cancelled);
aiming and firing go on. A device holding the gadget button wins over the
brain's gadget writes. Death and `Inactive` stop everything, as now.

## Autonomy

| Car | Autonomy | With no order |
|---|---|---|
| Smart player | reflexes | idle; aim and fire on their own |
| Enemies | full | their existing trees, unchanged |
| Future AI player | full | a goal planner issuing its own orders |
| Future LLM | orders or reflexes | idle |

Enemy trees are not wrapped in a new top-level tree (that would risk their
resume and think-timing behaviour for no gain); they share the blocks, the
queue and the API, and can adopt the rest later.

## Steps (one pull request each)

1. Orders API: ids, `GiveOrder`, `OrderEnded`, the queue as a component,
   source and suspend/drop policy fields; map actions go through it;
   behaviour unchanged.
2. Priorities and preemption (suspend / drop), `OrderSuspended` /
   `OrderResumed`; a preempted gadget action is cancelled. **Built.**
3. The player's blackboard and the manual-stick mask.
4. Shared blocks for acquiring a target, aiming and firing (`FirePolicy`),
   taken out of `assist_drive` and the AI's fire nodes.
5. The player's GoTo as an order through the brain; then grab and drop;
   then boost. Each keeps its documented extras (refusal ring, pending
   wait, release window); the assist tests stay green.
6. Firing as a reflex block replaces the rest of `assist_drive`.
7. The autonomous player: a planner issuing orders, and an autoplay run of
   the campaign that reports which maps it passes.

Later, as ideas: dodging as a reflex block (projectiles' closest approach,
blast zones; blended into movement, never over a manual stick) for the
player and perhaps enemies; an outer API for an LLM.

## Risks

- Input is read every frame, the tree thinks in the fixed step and
  re-thinks every 0.25 s: a new order must force the tree to think at
  once, or taps lag.
- A suspended cargo order resumes into a changed rope state; it must
  re-read the magnet and fail cleanly if its cargo is gone.
- `flatbt` is pinned to a revision and its API is marked unstable.
