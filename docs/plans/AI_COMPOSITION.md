# One brain for every car

Status: agreed design; step 1 (the Orders API), step 2 (priorities and
preemption), step 3 (the player's blackboard and the manual-stick mask),
step 4 (the shared fire blocks), step 5a (the player's GoTo as an order),
step 5b (the player's grab and drop as orders), step 5c (the player's boost
as a side order) and step 6 (the player's aim and fire as a reflex of the brain)
are built. Supersedes the separate "assist"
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
  `Done`, `Failed`, `Cleared`, `Gone`, and (step 2) `Superseded`, (step 3) `Cancelled`
  (the manual stick, or a source's `CancelOrders`), (step 5a) `TimedOut`. Orders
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
- `ClearOrders` clears every order of every source; withdrawing one
  source's orders is `CancelOrders` (step 5a), each `Cancelled`.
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

## The player's brain

Built in step 3 (`src/ai/player.rs`); what was decided:

- **One marker.** `PlayerBrain` is on the `LocalPlayer` car while the Smart
  scheme is on, with an `AiBlackboard` (both added and removed by
  `assist::sync_assist` together with `Assist`; a car that has them and
  loses `LocalPlayer` in a hand-over loses them; `set_control` removes the
  marker with the blackboard). "Has a blackboard" no longer means "is an AI
  car": `Without<PlayerBrain>` is on `carry_out`, `AIAdjustment`, `SetPath`
  and `GrabCargoOrder`'s `ActionOnGrab`, and the flocking trees' `Mind`s skip
  it (the player stays a `Mate` with no mind). The audit is in
  `ARCHITECTURE.md`. The car gets no `Behavior`.
- **What the blackboard adds** (`AiBlackboard::player`, `PlayerView`): `Manual`
  (stick, gadget), the assist's `lock` and `soft`, and the energy store's
  `level` and `overloaded`. The magnet state is the one every car has. No
  more: nothing speculative.
- **Manual is noted before the assist writes.** The devices write the intent
  afresh each frame and the assist writes over it, so `note_manual_input`
  runs between them in the assist's chain: stick = `move_dir != 0` (the test
  `GoTo` made for itself), gadget = `intent.gadget` (the magnet job's).
- **One rule.** `masked(manual, Channel)` (movement: a hand on the stick;
  gadget: a hand on its button; aim and fire: never) and
  `masks_movement(manual, kind)` (a manual stick masks the orders that
  `OrderKind::drives`: `Move` and `PressButton`; since step 5b not the cargo orders, which the player's hand works while the player drives).
  The write path (`carry_out_player`, over the pure `write_orders`) uses the
  first, `cancel_on_manual` the second. Under a hand the stick the tree
  clears at the end of an action (and the stick a gadget end clears) is not
  cleared either. The trigger: the brain raises it and, since step 6, lowers
  what it raised itself unless a hand holds it (see "The player's fire reflex";
  an AI car's `carry_out` owns its own).
- **Cancel** ends only `OrderSource::Player` orders (the player's own taps);
  a map's order to the player's car is masked in the write but not ended.
  `OrderOutcome::Cancelled` for each; a cancelled first order interrupts the
  tree (think at once) and releases the magnet's button if it was a cargo
  order; an order that was suspended and is first now gets `OrderResumed`.
- **No orders, no writes**: with no `Orders` on the car `carry_out_player`
  writes nothing, and the intent is the devices' and the assist's, as before.
  The gather treats the player's blackboard as running, so it thinks on the
  0.25 s period rather than every step (with no order, the tree would
  otherwise think, and cast sight lines to every enemy in range, each step).
  Since step 5a the car has a tree (below); step 3 had none.
- A GoTo, grab or boost that moves to the brain in step 5 should keep its
  own `manual` test off `PlayerView::manual`: the GoTo's is the stick (5a), the
  grab and drop's the gadget's button (5b), the boost's the same (5c).

## The player's GoTo (step 5a)

Built in step 5a (`src/ai/nodes/go_to.rs`, `src/assist/goto.rs`,
`tests/assist_goto.rs`); what was decided:

- **The player's tree** (`trees::player_ai`, a `Behavior` that `sync_assist`
  adds and removes with the brain, and `set_control` stops): the smallest tree
  that carries out orders, `ExecuteOrders` over the same four order trees as
  the order executor AI's, with `GoToPoint` for the `Move` order. No
  autonomy: no target finding, no wandering (aim and fire were `assist_drive`'s
  until step 6, which gave them a lane of this tree). With an empty queue the tree fails and the car has no `Orders`,
  so `carry_out_player` writes nothing and the stick and the trigger stay the
  devices' and the assist's (`tests/assist_goto.rs`). A map's order given to
  the player's car is now carried out too (before, it was kept and never run);
  no map does that with the Smart scheme.
- **The order**: a double tap on bare ground still sends `ClearTarget` and
  `GoTo` (the commands the tap layer, and later the AI player, send);
  `apply_commands` turns `GoTo` into `GiveOrder { Move { to }, RemoveOnTry,
  Player, Replace }` and `CancelGoTo` into `CancelOrders { Player }`. `RemoveOnTry`:
  a try that fails (no way, stuck, out of time) is the end of it, never tried again.
- **`CancelOrders { car, source }`** is a new `OrderCommand`: every order of
  that source ends `Cancelled`, the tree is interrupted (think at once, the
  order's subtree dropped, a cargo order lets go of the button) and a
  suspended lower order resumes. The earlier "no per-source clear" said
  nothing needed one yet; `CancelGoTo` does. The manual stick's cancel
  (`cancel_on_manual`) shares the code (`order_queue::cancel_orders`), and now
  also cancels the player's orders that drive for a dead car or one nobody
  drives (`NoInput`), as the job dropped itself then.
- **`GoToPoint` and the map's `MoveToPoint`**: the order tree the map's
  `MoveOrder` has (`MoveToPoint`) already does the plan (`plan_path`), the
  steering (`follow_stick`), the arrival test and the clearing of the stick, and
  refuses a point with no path; it is not touched, so AI cars behave as before
  (`tests/ai_orders.rs`: a map `MoveOrder` has no time limit). What the job had
  and it has not is `GoToPoint`'s: a 30 s time-out (`OrderOutcome::TimedOut`,
  the new outcome the design held back), a re-plan every 3 s from where the
  car is (a failed re-plan keeps the path), a stuck check that re-plans once
  before giving up (`MoveToPoint`'s own check gives up on the first miss), a straight line
  where the graph has no way and no wall is in it, and arrival within the car's
  radius (the map's order: radius + 1). They are an action beside `MoveToPoint`,
  not parameters of it, because they need state of their own (the old job's pure
  `step` moved over, tests and all). The full table of where each extra of the job
  lives now is in `assist/goto.rs`.
- **Refusal and the rings**: a point with no path does not start the action,
  the order ends `Failed`, and the action notes the point on the blackboard
  (`AiBlackboard::refuse`); the assist (`goto::note_refusal`, its next frame)
  turns it into the red ring (`Assist::refused`, fading in 0.8 s). A stuck car
  also ends `Failed`, but is no refusal, as before. The blue ring is shown
  while the player's queue holds a `Move` order of the player's (`goto::going_to`),
  no job state in the assist any more (`Assist::goto` and `assist_goto` are gone).
- **A manual stick** cancels the order (`Cancelled`) in the fixed step the
  hand is noted, where the job ended itself in the frame; the hand's stick is
  never overwritten.
- **Systems order.** The devices and the assist run in `PreUpdate`; the tree in
  `FixedUpdate`, after `apply_orders` and `cancel_on_manual`, before
  `carry_out_player`, which is before the car drives. The devices write
  `move_dir` afresh each frame and the old job wrote it every frame after
  them; the brain writes it in the fixed step, so in a frame with no fixed step
  the stick would be zero, `Update` systems (the engine's sound, the speed
  trail) would see it flicker, and the next gather would see a zero stick, so
  `MoveBase`'s stuck check, which reads the car's own stick, could never fire.
  `hold_brain_stick` (assist chain, after `note_manual_input`) puts the stick
  the brain drove with back unless a hand is on it, as an AI car's stays
  between steps; `carry_out_player` lets it go the step nothing drives. A frame
  with several fixed steps keeps the intent from the first for the next.
- **Latency**: a `Replace` interrupts the tree, so the order the command gives in
  `PreUpdate` is applied in the next fixed step of the same frame, the tree
  thinks at once and the car's stick is written in that step
  (`tests/assist_goto.rs`: one update from the command). A frame with no fixed step
  waits for the next; the red ring of a refusal shows one frame later (the
  assist notes it in its next `PreUpdate`).
- **Differences a player could feel**: none meant. The drive starts in the
  step the order is applied (the same frame as the double tap when it holds a
  fixed step, one frame later otherwise), the cancel by a hand happens in the
  fixed step of the frame the hand is noted (the hand's stick is the car's
  either way), and the red ring of a refusal comes one frame later. A stuck
  car, a re-plan and the time-out are the job's rules over again. A point that
  is arrived at is left within the car's radius, as before (the map's order
  would stop a unit short).

## The player's grab and drop (step 5b)

Built in step 5b (`src/ai/nodes/hand.rs`, `src/assist/magnet.rs`,
`tests/assist_magnet.rs`); what was decided. Where each extra of the old job
(`Assist::cargo`, `assist_cargo`) lives now is the table in `assist/magnet.rs`.

- **The orders**: `apply_commands` turns `Grab(thing)` into `GiveOrder
  { GrabCargo { cargo: thing }, RemoveOnTry, Player, Replace }` and `DropAt(at)`
  into `{ MoveCargo { cargo: what is on the rope, to: at, radius: 0.75, drop_at:
  Some(at) }, RemoveOnTry, Player, Replace }`; `CancelCargo` is `CancelOrders {
  Player }` (the player has one current order, so it withdraws whichever is in
  hand). The kinds are the AI's own (`holds_gadget` is true for both, so a dropped
  order releases the button by the same rule); a map's cargo orders for an AI car
  are carried out by the same nodes as ever (`GrabByChainGadget`,
  `DropByChainGadget`: they drive the car to the cargo and the point;
  `tests/ai_cargo.rs`: `a_map_cargo_order_is_the_ais_and_the_players_is_the_hands`).
- **New actions beside them, not parameters of them**: `GrabByHand` and
  `DropByHand` fill the `GrabCargo` and `MoveCargo` slots of the player's tree
  (`trees::player_drop_order`, `player_grab_order`), as `GoToPoint` fills `Move`.
  The old job's pure `step` over a `Scene` moved over, tests and all. The player
  drives, so they never write the stick (`OrderKind::drives` is now `Move` and
  `PressButton` only: the stick does not end a grab or a drop, which wait for the
  player to bring the car into reach). A map's `MoveCargo` given to the player's
  car is carried out the same way (a drop of what is on the rope; it does not
  drive or grab first).
- **Start and resume**: an action starts only if the car has a magnet and the
  cargo is there now (`Thing` gathered), and a drop only if the rope holds the
  cargo the order names; otherwise the order fails at once (`Failed`). A suspended
  cargo order restarts from scratch when it is first again, so it re-reads the
  magnet and the cargo and fails cleanly if the cargo is gone
  (`tests/assist_magnet.rs`). A car that loses its magnet while the order runs
  ends it `Failed`.
- **Ends**: the job's `Done` is `Done`; the 10 s pending wait is `TimedOut`
  (`AiBlackboard::time_out`, as `GoTo`'s); `Gone`, a release the magnet never
  shows and a button held in vain are `Failed`, the last two and a cargo lost
  while the button is held asking for the gadget's cancel.
- **Manual**: the job's own test is `PlayerView::manual.gadget` (noted before
  the assist writes): under a hand on the button the action stands still (its
  timers too) and only notices a job done or a cargo lost; the brain's gadget
  writes and its cancel are dropped by the mask's gadget channel
  (`write_orders`), so a replaced or cancelled order never cancels a grab the
  player holds by hand (the old job did, if its button was in the job's hand).
  A dead car or one nobody drives has the player's orders `Cancelled`, all of
  them now (`cancel_on_manual`), as the job dropped itself.
- **Which orders release the button**: the rule of step 2, unchanged: a dropped
  cargo order (replaced, cancelled, preempted) lets go only if the car holds the
  button now (`intent.gadget`). So a `GoTo` that replaces a grab being held
  cancels the gadget; one that replaces a pending grab, or a drop waiting for
  the car to come near (the cargo is on the rope, the button up), does not touch
  the rope. A finished grab or drop leaves the rope as it is.
- **The view** reads the queue (`magnet::cargo_order`: the player's grab or
  drop) as the blue ring reads `goto::going_to`, and `PlayerView::hand`
  (the brain wrote the button this step) for the full or faint green; the tap
  layer asks the queue where it asked `Assist::cargo`. `Assist::cargo`,
  `cancel_gadget` and `assist_cargo` are gone.
- **The camera**: the old job wrote the aim into `intent.look`, which the camera
  leans along. `write_orders` does for a held button, and `hold_brain_stick` puts
  the button, its aim and the look back in frames with no fixed step, as it does
  the stick (the devices let them go every frame).
- **Differences a player could feel**: a `GoTo` and a grab or drop now replace
  each other (one current order; the old job ran beside a drive, though no tap
  made both); the button goes down in the fixed step after the command (the
  same frame when it has one), and the timings run in fixed steps; an order
  replaced in the single step its button is up for the magnet to see links the
  cargo anyway, where the job cancelled; a hand on the gadget's button stops the
  brain's cancel on a replaced order; the cargo and aim are written from the
  fixed step, not each frame. Nothing else: the waits, windows, rules and rings
  are the job's.

## The player's boost (step 5c)

Built in step 5c (`src/ai/nodes/boost.rs`, `src/ai/nodes/alongside.rs`,
`src/assist/boost.rs`, `tests/assist_boost.rs`); what was decided. Where each
extra of the old job (`Assist::boost`, `assist_boost`) lives now is the table in
`assist/boost.rs`.

- **The mode and priority decision: a side order.** A tap's `GoTo`, grab or drop
  is a `Replace` of the player's one current order, so a boost given the same
  way would cancel a drive or a grab (the old job ran beside them). It is not
  given that way, and it is not queued behind the drive either (it would wait
  for the arrival). `OrderKind::Boost` is a **side order** (`OrderKind::alongside`):
  given as `OrderSource::Player`, `OrderMode::Queue`, `RemoveOnTry`, kept in the
  car's queue but in a lane of its own. `OrderQueue::peek`, the order to carry
  out, skips it (`peek_alongside` finds it), so a boost suspends, supersedes and
  interrupts nothing, and nothing suspends it; a `Replace` drops only the
  source's orders of its own lane (a new go-to leaves the boost, a `Replace` of a
  boost leaves the drive), and `CancelOrders` (`CancelGoTo`, `CancelCargo`)
  leaves the lane too, as the old job was never touched by them. What ends a boost
  is its own work, `ClearOrders` (`Cleared`), a manual hand on the gadget button
  (`Failed`), and the car dying or going unused (`Cancelled`, by
  `cancel_on_manual`, which takes every player order). A manual stick does not
  end it (`OrderKind::drives` is false for it). The other choice, one current
  order for the boost as well, was rejected: a boost in the middle of a drive
  would have stopped the car for a quarter of a second and dropped the go-to.
- **The tree runs two lanes** (`nodes::Alongside`, the root of `trees::player_ai`
  now): the first child is the `ExecuteOrders` of before, entered as the root
  was (resumed while it runs, afresh when it does not), the second the side
  lane's `BoostByHand`, started from the first side order and ticked every step,
  its order ended by `AiBlackboard::end_alongside` (replayed on the component by
  `finish_orders` as any end). The acts are written together (`Orders::then`,
  the gadget over the stick). A side order that has left the queue while its
  action runs drops it and asks the gadget to be let go (`release_gadget`: a
  cancel if the car holds the button). flatbt has no parallel node, only the
  action-level `All`, so this is a node of our own; its children keep their own
  state, and nothing else in any tree changed (`ExecuteOrders` only learned that
  a side order is never its first: `tree_of` has no tree for it).
- **`BoostByHand`** holds the old pure `step` over a `Scene`, tests and all. The
  accelerator's `ready` and `active` are on the player's blackboard
  (`PlayerView::boost`, filled by `gather_player`). Ends: `Done` is `Done`;
  `Gone` (a device holds the button, or the car lost the accelerator),
  `NotReady` and `Failed` (held `HOLD_MAX` without the gadget working, with the
  cancel) are `Failed`. The refusal stays at the command (`apply_commands` gives
  no order unless the accelerator is ready, nor while one is in hand), and
  `NotReady` is still the first step only: an energy that goes while the button
  is down does not stop the hold, as before.
- **The button** is written by `carry_out_player` through the mask's gadget
  channel (a hand on the button wins, the brain's writes and cancel are
  dropped). `hold_brain_stick` keeps the button in frames with no fixed step;
  the boost has no aim, so `PlayerView::held_gadget` is now a `HeldButton { aim:
  Option<Vec2> }` and only an aimed one sets `gadget_dir` and the camera's look
  (the magnet's did, a boost must not centre the camera for a quarter of a
  second).
- **A gadget's end no longer clears the stick the brain drives with**
  (`write_orders`): the end of a gadget clears the stick (`Control.ClearAxis`),
  which for the magnet's hand never mattered (it writes no stick) and for a
  boost beside a go-to would have zeroed the drive for the step it lets go. A
  stick the brain writes in the same step stays; a hand's stick is kept as before.
- **The view** reads the queue (`boost::boosting`: the player's `Boost`) as the
  rings read the other orders; `Assist::boost` and `assist_boost` are gone.
- **Differences a player could feel**: the button goes down in the fixed step of
  the frame of the tap (the old job wrote it in the frame, the gadget saw it in
  the same step: no change in the time the gadget works), the car goes on driving
  under a boost whatever it is doing (the old job did, too), a boost no longer
  ends when the player's own drive ends, and a second tap in the same frame as a
  first is queued and fails as `NotReady` (the old job refused it; the energy
  is spent by then in both). A boost is also cancelled when the car is given
  `ClearOrders`, which the old job knew nothing of (nothing sends it to the
  player's car).

## The player's fire reflex (step 6)

Built in step 6 (`src/ai/nodes/reflex.rs`, `src/ai/nodes/alongside.rs`,
`src/ai/player.rs`, `src/assist/mod.rs`, `tests/assist_fire.rs`); what was
decided. Where each branch of the old `assist_drive` went is the table in the
module doc of `ai/nodes/reflex.rs`.

- **What is left of the assist, and why.** `assist_drive` is gone; nothing of the
  assist writes the car's intent any more. `assist::choose_target` stayed: the
  lock's upkeep (dropped when the target dies, changes team or is out of twice
  the gun's range) and the soft target (the nearest enemy that is visible for
  auto aim, **on the screen**, in range and in sight, kept while it qualifies).
  It needs the camera (`in_view`), and the lock is the finger's: the choice is
  the assist's, as the task fixed it, and the brain reads it off the blackboard.
  It still runs every frame in `PreUpdate`, as the finger does; the reflex reads
  the result in the next fixed step.
- **A third lane of `Alongside`.** The reflex is an action (`FireReflex`) in the
  tree's third lane, `alongside(main, side, reflex)`: entered afresh whenever it
  is not running and ticked every step while it runs, whatever the orders do. It
  never ends while the car has a gun; with no gun it fails and the tree is as
  it was (no orders, nothing written). The three lanes' acts are laid over each
  other in `Orders::then` (main, reflex, side), so a go-to's stick, the reflex's
  aim and trigger and a boost's button meet in one `Orders` and one write.
- **Aim and fire are never masked** (`masked`): a manual stick, a hand on the
  gadget's button, a go-to, a grab or a boost leave the reflex alone, and it
  leaves them alone (`tests/assist_goto.rs`, `assist_magnet.rs`,
  `assist_boost.rs`, `assist_fire.rs`). The one interaction is the old one: the
  camera does not lean to the target (`Orders::look`) while the gadget's button is
  down, the gadget's aim being what it looks along (`write_orders`, after the
  gadget block, checks `written.gadget`).
- **New `Orders` fields**: `held` (the trigger without the accurate pull: a
  Minigun's), `accurate` (the pulse alone) and `look` (the camera's lean). `fire`
  stays what it was, both flags, so the enemies' nodes are untouched (the tests
  `ai_*` stay green); `carry_out` honours the new ones too, so a tree that wrote
  them for an AI car would not lose them.
- **What the blackboard carries for it** (`PlayerView`, filled by `gather_player`
  after the gather): `target: Option<AimTarget>` (the lock, else the soft target,
  with where it is, its speed, its size and its blast range, read off the world
  now, so a target that has gone is `None`), `gun: Option<GunView>` (the pivot
  the aim is taken from, the kind and the options), `auto_aim`, `auto_fire`, `off`
  ([`NoInput`]), the energy as before; and what the reflex keeps,
  `reflex: ReflexState { dry, too_close, pulse }`, which were `Assist::{dry,
  too_close, pulse}`. The lock ring reads `too_close` off the blackboard
  (`view.rs`: it dims while the car is in the blast).
- **Trigger ownership (rethought).** The step-3 rule was "the brain only ever
  raises the trigger for the player; the devices and the assist own its release".
  The assist no longer writes, and the release by the devices is only per frame:
  in a frame with two fixed steps a trigger the brain raised in the first would
  stay for the second after its target had died (and `hold_brain_stick` puts the
  trigger back in the frames with no step, so it could carry into one). The new
  owner: **the brain lowers the trigger it raised itself** (`PlayerView::held_fire`,
  `Flags::fire_held`): in a step that does not hold it again, with no hand on it
  (`Manual::fire`, noted by `note_manual_input` from the intent the devices wrote,
  before anything is put back), `write_orders` lowers it. A hand's own trigger is
  never lowered; the devices' per-frame write remains the release at the frame's
  end; the accurate pull (`fire_accurate`) is a pulse the gun takes and is never
  lowered by the brain. The brain's trigger is `Orders::trigger()`
  (`fire || held`) or a thinking pass's `Fire!`.
- **Frames with no fixed step.** `hold_brain_stick` (assist chain, after
  `note_manual_input`) also puts back the aim, the camera's lean (unless the
  gadget's button is down) and the trigger the reflex wrote
  (`held_aim`, `held_look`, `held_fire`), so that the camera and anything else
  that reads them in `Update` see no flicker at 30 Hz (`tests/assist_fire.rs`,
  `assist_goto.rs`). When the reflex has none to write any more, the devices'
  aim and lean noted before the put-back (`device_aim`, `device_look`) are
  written back, so a lost target gives the aim to the hand at once rather than
  for a frame later.
- **Time.** The reflex counts in fixed steps (`bb.step`): the pulse beat of 0.3 s
  is nine steps at 30 Hz and eighteen at 60 Hz, the same time. The old system
  counted frames; a frame with two steps counted once.
- **Ordering.** `note_manual_input` must read the trigger before
  `hold_brain_stick` puts it back (it does: the chain's order); `gather_player`
  runs after the gather and before the tree (the target and the gun are read in
  the step they are used in); the tree now always has a saved invocation while the
  car has a gun (the reflex lane runs), so it is resumed on the steps between its
  thinks (every 0.25 s, and at once when an order interrupts) where, with no
  order, every step used to start it afresh; the main lane still is entered
  afresh each step while nothing runs in it, as it was beside a boost. A car
  with no gun (no reflex) and no order is as before: the tree fails, no `Orders`.
- **Differences a player could feel**: the aim, the trigger and the pulses are
  written in the fixed step, not each frame (a frame with no step shows the last
  step's, put back); the target is read in the fixed step after the assist
  chose it, so it is as fresh as the step and not the frame start; the pulse
  beat is in steps; and a lock's `too_close` ring state comes from the step. The
  rules (the lead, reach, pointing, pulses, energy pause with its hysteresis, the
  blast hold with its gap, the Hammer and `NoInput` left alone) are the old
  ones through the same shared blocks. Nothing else.

## Shared fire blocks

Built in step 4 (`src/ai/fire_blocks.rs`, `tests/fire_blocks.rs`); a pure
extraction, no behaviour changed (the assist and `ai_*` tests are the proof).
What was decided:

- **Shared** (pure functions over positions, velocities, radii, the gun's
  `Options` and `FireRange`, sight as a `bool` or a closure): `nearest_by` (the
  first of the least keys; the enemies key it by `|dx| + |dy|`, the assist by
  distance) and `acquire` (a kept choice first, else the nearest; the
  candidates are not asked for while there is a kept one); `lead_secs` and
  `aim_direction` (the unit direction to where the target will be, by a
  `Lead`); `in_reach` (Chebyshev of the range and no wall; the wall is asked
  only when near); `pointing` (`TargetInFireRange` with the radius scaled by
  `accuracy`); `energy_paused` and `blast_held` (the `assist::energy` and
  `context::holds_fire` rules behind their policy switches); `pull` (the
  trigger from `Facts`, with the accurate-shot pulse).
- **`FirePolicy` fields**: `aim`, `fire` (the player's toggles), `lead`
  (`None`, `Seconds(s)`, `BulletSpeed`), `check_reach`, `accuracy`,
  `barrel_only` (a gun with no barrel is never asked to point), `pulse`
  (`Some(period)` or none), `energy_pause`, `blast_safety`.
  `FirePolicy::enemy(predict, accuracy)`: lead by seconds, the car's
  `FireAccuracy`, everything else off. `FirePolicy::assist(aim, fire)`: lead
  by bullet speed, reach checked, accuracy 1, barrel only, pulses every 0.3 s,
  energy pause and blast safety on. The same blocks serve step 6.
- **Kept apart**: choosing the target. `FindNearestEnemy` is the C# rule
  (hit-back first, a kept target only while it is within `ScanDistance` and
  seen, else any other enemy, nothing found leaves the old one) and the
  assist's lock (a tap, kept to twice the gun's range, over cars and
  damageable things) and soft target (on screen, in range, kept while it
  qualifies) are another; forcing one rule on both would change the
  enemies. The enemies' gates (sight now or in 0.5 s, the target's life, the
  node's start / end results, `AimToTarget`'s turning and minimum time,
  `TryFireToAnyone`'s period) stay in their nodes, as does the assist's (the
  Hammer, `NoInput`, the toggles). The aim's origin stays the caller's: the
  car for the enemies, the gun's pivot for the assist. The accurate pull of an
  enemy is raised by `carry_out` with the trigger, so the enemy policy has no
  `pulse`.
- Differences kept on purpose: `nearest_by` ignores NaN keys (the assist's
  old `min_by(total_cmp)` would have picked a NaN one when all were); a
  position is never NaN.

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
3. The player's blackboard and the manual-stick mask. **Built.**
4. Shared blocks for acquiring a target, aiming and firing (`FirePolicy`),
   taken out of `assist_drive` and the AI's fire nodes. **Built.**
5. The player's GoTo as an order through the brain (**5a built**); then
   grab and drop (**5b built**); then boost (**5c built**). Each keeps its documented extras (refusal
   ring, pending wait, release window); the assist tests stay green.
6. Firing as a reflex block replaces the rest of `assist_drive`. **Built.**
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
