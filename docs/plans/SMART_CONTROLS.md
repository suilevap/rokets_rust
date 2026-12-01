# Smart one-finger controls: steps

The Smart scheme (`ControlScheme::Smart`, option C of the touch-control
discussion) is built in layers so that an AI player can later drive the same
commands a finger does (`src/assist/mod.rs` has the design):

1. input produces `PlayerCommand`s (`Commanded` messages);
2. the `Assist` component on the player's car keeps the target the finger
   chose (and the soft one); the player's brain turns the commands (orders) and
   that target, with the manual stick, into the car's `PlayerIntent`;
3. an AI player emits the same commands instead of a finger.

## Steps

1. **Settings and menu** (PR #116, done): `ControlScheme`, `auto_fire`,
   `auto_aim`, `tap_to_go`, the Options tab.
2. **Lock, aim, fire** (done): one drag is the relative stick;
   a tap on an enemy is `LockTarget`, a tap on empty ground `ClearTarget`;
   the car aims and fires at the lock or, with none, at the nearest enemy in
   sight (since `docs/plans/AI_COMPOSITION.md` step 6 that is the player's
   brain's fire reflex, `ai/nodes/reflex.rs`, at the target `assist::choose_target`
   keeps); a lock marker; the mouse's short left click is a tap on desktop
   (`--controls smart`, `?controls=smart`).
3. **Tap to grab and drop** (done): a tap on a box is `Grab(Entity)`, a
   tap on the ground while something is towed is `DropAt(Vec2)`
   (`CancelCargo` gives a job up). They are orders of the player's since
   step 5b (see "Choices made in step 5b"): `assist/magnet.rs` gives them and
   the player's brain carries them out over several steps through the
   magnet's intent (`gadget`, `gadget_dir`, `gadget_cancel`), with the button
   rules shared with the AI (`gadget/handling.rs`). Magnet maps are playable
   in Smart.
4. **Tap your own car = accelerator** (`Boost`, done): the pad's gadget by
   tap; see "Choices made in step 4".
5. **Double-tap the ground = go there** (`GoTo(Vec2)`, `Settings::tap_to_go`,
   done): a path from `ai::navigation` followed as `ai/nodes/path.rs` does,
   writing `move_dir`; any manual drive input cancels it. See "Choices made
   in step 5".
6. **An AI player** that passes levels: emits the same `PlayerCommand`s from
   what it sees, with tests that drive `Assist` by messages as
   `tests/assist.rs` already does. What it needs:
   - *A level-goal reader*: where the level wants the car (the finish and
     gear markers of `markers`, trigger areas, `Orders`, the objectives of
     the map's actions), as a list of world points and things; nothing of
     this exists as one query yet.
   - *A choice of commands* each think (a few times a second, like the
     enemy trees): `GoTo` the next goal point; `LockTarget` the enemy that
     blocks the way or hurts (else leave the soft target to the assist);
     `Grab` / `DropAt` where a goal is a box on a pad; `Boost` on a long
     straight; `CancelGoTo` when the goal changes. It never writes
     `move_dir` itself.
   - *Jobs it can use as they are*: `GoTo` (`assist/goto.rs`, with the
     refusal marker's `Assist::refused` as feedback: a refused point means
     "pick another"), the magnet's and the boost's jobs, auto-aim and fire.
   - *Missing for it*: a `Grab` that drives within reach by itself (see
     step 5's follow-up), a way to tell that a job has ended (today only
     `Assist` fields going `None`; a `JobEnded` message would be better),
     and a `GoTo` that follows a moving point (C#'s `FollowBy`).

## Choices made in step 2

- A tap on empty ground clears the lock (rather than being ignored): it is
  the only way to let go of a target by touch. Steps 3 and 5 give the ground
  more meanings (drop what is towed; double-tap goes); a clear stays the
  meaning when nothing else applies.
- A lock outlives the aim help's view and sight rules (it is dropped only
  beyond twice the gun's range, or when the target dies), so it can be driven
  towards; firing still needs range and sight.

## Choices made in step 3

- **What a tap means** (`assist::resolve_taps`, `tap::tap_pick`): the
  nearest within 1.5 units of an enemy (alive, other team, visible) and a
  `Linkable` thing that is no live enemy car (box, ally, wreck; the player's
  own car excluded). An enemy wins a tie. So a tap on a live enemy always
  locks, even where the magnet could take that car (the thumb on a car in a
  fight means the gun); a dead enemy's wreck is a thing. With something on
  the rope every non-enemy tap, on a box or on the ground, is `DropAt` the tap
  (a grab would only drag the cargo: the magnet drags what it tows instead of
  looking for a new one). With nothing on the rope, empty ground clears the
  lock and gives up a pending grab. A car without a magnet sees boxes as
  ground.
- **The job** is the AI's, as one state machine (a pure `step`, now
  `ai/nodes/hand.rs`, run by the player's brain every fixed step) instead of
  a behaviour tree: hold the button aimed at the cargo (a unit way) or at the
  point, at least 1 s and at most 5 s; let go (which links or drops), wait
  up to 0.5 s for the magnet to show the result. Shared with the AI: the
  constants and the two let-go conditions (`gadget/handling.rs`). Differences
  from the AI: a grab lets go only when the magnet's candidate *is* the
  cargo (the AI at any candidate); a point that drifts out of reach during a
  drop does not abort it (the car stands while it drags).
- **Out of reach**: the request stays pending (a faint green ring on the
  target, or at the drop point) for 10 s while the player drives in range
  (7 units, no wall: the AI's `NEAR`); then it is dropped. The car never
  drives by itself (that is `GoTo`, step 5). A new tap replaces the job, an
  empty-ground tap with nothing towed cancels it. (Since step 5b the job is
  the player's order: a new tap, a `GoTo` or a grab replaces it, `Superseded`.)
- **The stick keeps driving**; the magnet's own rule that a dragged cargo
  stands the car is left as it is. A device holding the gadget button (right
  mouse, Shift, touch zone in Classic) wins: the assist writes nothing until
  it lets go, and the job ends `Done` if the player grabbed the cargo
  himself. A job on a car nobody drives (`NoInput`), a dead one or one
  without a magnet is dropped (step 5b: `Cancelled` for the first two, `Failed`
  for a car that loses its magnet while the order runs).
- **Testing aid**: `--grab-nearest` (`?grab-nearest`) grabs the nearest box a
  second into the play, as `--lock-nearest` does for the lock.

## Choices made in step 4

- **Gadgets ported: the Magnet and the Accelerator** (`gadget::WithGadget`;
  the `Bomb` and `EditorPointer` are not ported). Both are reachable in
  Smart: the magnet by `Grab` / `DropAt`, the accelerator by `Boost`. A car
  has one gadget.
- **What a tap on the own car means** (`assist::resolve_taps`): a tap within
  `tap::own_car_reach` of the car's middle (its radius plus 0.5, at least
  1.2 units) that is *strictly* nearer than the nearest enemy or thing
  (`tap_pick`; an enemy or box as near still wins, so a fight beside the car
  keeps the gun) is: `Boost` with an accelerator; with a magnet and a grab
  or drop pending `CancelCargo` (the tap on the own car is the way to give a
  job up while something is towed, where any ground tap is a drop; what is on
  the rope stays, there is no drop "at the car"); otherwise nothing (the lock
  stays, no clear).
- **The job** (an order since step 5c of `docs/plans/AI_COMPOSITION.md`:
  `OrderKind::Boost`, a side order of the player's carried out beside the order
  in hand by `ai::nodes::BoostByHand`; `assist/boost.rs` gives it): hold the
  gadget button until `Accelerator::active()` says it has worked (its own
  `CHARGE`, 0.25 s, read off the gadget, not copied), then let go; at most
  `CHARGE + 0.5` s, then let go and cancel. A pure `step` over a `Scene`, as
  the magnet's. It never replaces a drive or a grab in hand.
- **Not ready is refused**: a press without the whole energy bar only
  fizzles (a quarter of the boost, no blast, a ping), which a tap would
  never mean, so `apply_commands` ignores `Boost` unless
  `Accelerator::ready()` (nothing is shown). A device holding the gadget
  button wins (the job ends, nothing is repeated). The car must be alive and
  driven.
- **Feedback**: the green job ring closes on the own car while the button
  is held (`assist/view.rs`). The gadget's own glow and ring show the rest.
- **Testing aid**: `--boost-now` (`?boost-now`) boosts a second into the
  play (Race2, Revenge, WinnersRoom have accelerator cars).

## Choices made in step 5

- **Double tap** (`tap::is_double_tap`, `resolve_taps`): two taps within
  0.4 s (release to release; a tap itself may last 0.25 s, so the 0.35 s of
  the first sketch left no gap) and 1 world unit of each other. World units,
  not pixels: the camera zoom decides what a unit is on the screen. A third
  tap starts afresh. Taps are timed in real time (`Time<Real>`), as the
  devices are.
- **The first tap acts at once** (a single tap is never delayed to wait for
  a second: cheap and responsive). A double tap is a *plain-ground* tap
  twice: nothing under the finger, not the own car, nothing on the rope.
  Then the first tap was `ClearTarget` (and gave up a pending grab), the
  second adds `GoTo`; both harmless. On an enemy, a box or the own car a
  double tap is that tap twice (a lock, a grab, a boost refused for want of
  energy). **With something towed it is a drop twice, never a drive**: a
  drop is pending on the magnet's job and the magnet stands the car while it
  drags. `Settings::tap_to_go` off: no `GoTo` from taps (the command itself
  stays for an AI).
- **The order** (step 5a of `docs/plans/AI_COMPOSITION.md`): `GoTo` is an order
  of the player's, `OrderKind::Move` with `OrderSource::Player` and
  `OrderMode::Replace` (a new tap supersedes the last), carried out by the
  player's brain (`ai::nodes::GoToPoint`, in the tree `trees::player_ai`), no
  longer a job of the assist (`Assist::goto` and `assist_goto` are gone;
  `assist/goto.rs` gives the order and shows the rings, and lists where each
  extra lives now). A pure `step` over a `Going` and a `Scene` (the planner
  passed in) is the drive. Plan with `plan_path` and steer with `follow_stick`
  and `arrived`, which were extracted from the AI's `go_to_position`,
  `MoveBase.tick` and `path_complete` (the AI uses them too). Arrived is within
  the car's radius of the point. Re-plan every 3 s; not moved 0.5 in 2 s
  re-plans, twice running gives up (`Failed`); 30 s time-out (`TimedOut`).
- **Refusals**: no path, or a path a closed door blocks, is refused: the order
  ends `Failed` at once, the red ring (0.8 s, `Assist::refused`) shows the
  point one frame later, and the car does not move. With no navigation graph
  or no way in it the car drives straight when no wall is in the line
  (`SharedTerrain`); otherwise it is refused.
- **Manual input wins**: any nonzero `move_dir` the devices wrote (noted by
  `note_manual_input` before anything else writes) cancels the player's
  orders that drive (`Cancelled`, the mask of the player's brain) and the
  stick is left as the hand wrote it. A tap on the own car that does nothing
  else (no accelerator, no pending job) is `CancelGoTo` (`CancelOrders`, the
  player's orders `Cancelled`). A single tap elsewhere does not cancel the
  drive (it clears the lock, as ever); a new `GoTo` replaces it
  (`Superseded`). A dead car or one nobody drives drops it (`Cancelled`).
- **Independent of the rest**: auto-aim and fire run as before, and the
  accelerator's job (a side order since step 5c) runs beside the drive; the drive only writes `move_dir`. (Since step 5b the
  magnet's job is an order of the player's too, which a `GoTo` replaces and
  vice versa: one current order. The taps never had both: the tap that
  starts a drive gives a pending grab up.)
- **Visual**: a blue ring at the destination while the player has a `Move`
  order (`assist/view.rs`). The path's
  dots are not drawn (follow-up if wanted).
- **Follow-up, not built**: `Grab` on an out-of-reach box could drive within
  reach first (`GoTo` to the box with a 7-unit arrival). It needs a second
  arrival radius on the job and a rule for when the grab waits; left for
  step 6, where the AI needs it too. A double tap on a box is a grab twice
  until then.
- **C# ancestor**: `PlayerCarControlPath` (never enabled): while the mouse
  button or a touch was *held*, `FollowToPosition` made the car follow the
  cursor along navigation paths (new path every second, extended when the
  point moved a little). Here it is one point, one command; the held-finger
  following is the stick's job again.
- **Testing aid**: `--goto X,Y` (`?goto=X,Y`) sends `GoTo` to that map cell a
  second into the play.


## Choices made in step 5b

The grab and the drop are orders of the player's, carried out by the player's
brain (`docs/plans/AI_COMPOSITION.md`, "The player's grab and drop (step
5b)"); `assist/magnet.rs` lists where each extra of the old job lives now.

- **The orders**: `Grab(thing)` is `OrderKind::GrabCargo`, `DropAt(point)` is
  `OrderKind::MoveCargo` of what is on the rope (radius 0.75, the AI's `R`,
  `drop_at` the point); both `OrderSource::Player`, `OrderMode::Replace`,
  `RemoveOnTry`. `CancelCargo` is `CancelOrders` of the player's source. The
  tap layer, the context rules and the commands are as they were; the tap layer
  asks the queue (`magnet::cargo_order`) where it asked the job.
- **Actions**: `GrabByHand` and `DropByHand` (`ai/nodes/hand.rs`), beside the
  AI's `GrabByChainGadget` and `DropByChainGadget`, which are untouched (the AI's
  cargo orders from the map behave as ever: they drive to the cargo).
- **Ends**: the job's `Done` is the order `Done`; the 10 s wait out of reach is
  `TimedOut`; a lost cargo or rope, a release the magnet never shows and a
  button held in vain are `Failed`. A tap, a `GoTo` or `CancelCargo` ends it
  `Superseded` or `Cancelled`.
- **A hand on the stick does not end a grab or a drop** (it ends a `GoTo`): the
  player drives the car into reach while the order waits. The cargo orders are
  masked by nothing but a hand on the gadget's button. A dead car or one nobody
  drives has them `Cancelled`.
- **The button on a replaced order** is let go if the car holds it (as the old
  job's "engaged" did, but not in the one step the button is up for the magnet to
  see it: the release then goes through and the cargo is linked); under a hand on
  the button the brain's cancel is dropped too (the old job cancelled even then).
- **Player-visible differences**: a `GoTo` and a grab (or drop) now replace each
  other, where the old job ran beside a drive; the order is applied in the next
  fixed step, so the button goes down up to a step later; the timings run in
  fixed steps, not frames.

## Choices made for damageable things (step 2 follow-up)

User feedback: "you cannot choose an explosive box as an attack target, or
any object at all; what can take damage, first of all what explodes, must be
targetable."

- **What is damageable** (`assist::HurtableThing`): a thing with `Health` or
  an `Explosive` that has no `Team` (not a car), is no `Sensor` and is not an
  `IgnoresWeapons` low box: the test the weapons use for what a bullet hits.
  In the ported maps that is exactly one kind, the red `DamagableBox`
  (`EntityType::DamagableBox`: an `Explosive` with a hit fuse, blast range 5,
  damage 7, owner-less so it hurts everyone, the shooter too). Nothing but
  cars has `Health`. Bombs are sensors that bullets fly through and are not
  targets; `IgnoreWeaponBox` is shot over. A `DamagableBox` is not `Linkable`
  today, so no map thing is both; the rules for "both" below are for what may
  come (and are tested with such a thing).
- **`LockTarget`** takes an enemy car or a damageable thing. The lock rules
  (dead, despawned, farther than twice the gun's range) are the same; the aim
  leads by `LinearVelocity` when the thing has one; the ring is sized by the
  collider. Auto-fire at a locked thing needs range, sight and a pointing gun,
  as for a car.
- **Soft target stays enemy cars only**: boxes and explosives are never shot
  unprompted (a puzzle may need them whole).
- **Tap rules** (`resolve_taps`; the nearest within the pick radius wins):
  - gun that can be aimed (anything but the Hammer and the Zombie), no
    magnet: a damageable thing is `LockTarget`;
  - magnet, no aimable gun (also Hammer/Zombie with a magnet): a `Linkable`
    thing is `Grab`, as before; a thing that can only be shot is ground;
  - both: a damageable thing that is not `Linkable` is locked; a `Linkable`
    thing that cannot be damaged (a plain box) is grabbed; a thing that is
    both is decided by `assist::context::choose`, below.
- **Both damageable and grabbable, a car with gun and magnet**
  (`assist/context.rs`, a pure function so the AI player can ask the same
  question: own position and radius, the thing, whether no wall is between,
  its blast range, the enemies):
  1. within the magnet's reach (`handling::NEAR`, 7 units, in sight):
     `Grab`;
  2. farther, with at least one live enemy inside the blast (its range plus
     the enemy's radius, not sheltered from the thing by a wall) while the car
     is outside the safe distance (range + own radius + 1 unit): `LockTarget`;
  3. otherwise unclear: a tap `Grab`s (a pending job, as ever); a **double
     tap on the thing** (0.4 s, release to release) is the confirmation:
     `CancelCargo` (the first tap's pending grab) then `LockTarget`. The rule
     "a double tap on a thing is that tap twice" stays for everything else (a
     box, an enemy, the own car).
- **Safety, whatever the lock came from**: the car never fires at an
  explosive while it is within its blast plus own radius plus 1 unit
  (`context::holds_fire`; the fire reflex's `ReflexState::too_close` on the
  blackboard, which was `Assist::too_close`); it resumes 0.5 units farther
  out (a gap, so the trigger does not flicker). The aim stays on it, and the
  lock ring dims while fire is held. Not covered: a chain through further red
  boxes (their blasts set each other off), a blast reaching the car through
  another box's blast, and the player's own manual fire.
- **Open question**: with a magnet and a gun and an explosive that is
  *far* and *ambiguous*, a tap grabs and a double tap shoots. If players find
  the double tap hard to discover, a visible hint is the next step; if they
  want a grab on a thing that has an enemy in its blast, a tap on a thing
  that is already locked could mean grab. Not built.
- **Testing aid**: `--lock-nearest` still locks the nearest enemy car only.

## Choices made for auto-fire and energy

The player's shots draw on `Energy` (`weapon/model.rs`: a store of 1 that
refills 0.5 a second a second after the last spend; a pull without enough
overloads it, clicks, and locks the gun until it is over half). A finger
cannot watch the bar, so `assist::energy` does (the player's fire reflex asks
it every step; its state is `ReflexState::dry`, once `Assist::dry`):

- **Pause** auto-fire (locked or soft target alike) when the gun is
  overloaded or the bar holds less than one shot (`Options::energy`, at most
  the whole bar); nothing is pulled, so nothing clicks and nothing overloads.
- **Resume** when the gun is not overloaded and the bar holds the resume
  level: one shot for the pulse guns (Railgun, Rocket, Shotgun); for the
  rest a burst (the bullets of a pull times their cost, between a quarter and
  half the bar: half is the store's own cooldown level). While paused nothing is spent, so the bar only rises
  and the two levels make a hysteresis: no flicker at the edge.
- The aim stays on the target meanwhile; manual fire is untouched; a car with
  no `PlayerEnergy` (an AI's gun) never pauses. This replaces the earlier
  difference "no energy check before auto-firing".
- Not done: the Hammer (works by itself); a Laser held through its own empty
  bar stops by the same rule, it is not warned beforehand.

## Choices made in step 6 (the fire reflex)

The aim, the trigger and the accurate-shot pulses are no longer the assist's:
`docs/plans/AI_COMPOSITION.md`, "The player's fire reflex (step 6)", has the
design and `ai/nodes/reflex.rs` the table of where each branch of `assist_drive`
went. For the Smart scheme:

- **Same feel.** The aim at the lock or the soft target (led for flying bullets,
  from the gun's pivot), the camera's lean, the trigger when the gun points at it
  in range and in sight, the pulses every 0.3 s for the Railgun, rockets and
  Shotgun, the energy pause and its hysteresis, the blast hold with its gap, the
  Hammer and a car nobody drives left alone: the old rules, through the same
  shared blocks.
- **The finger's part stays.** Taps, `Commanded`, the lock and its upkeep, the
  soft target (it needs the screen), the rings: `assist::choose_target` and the
  tap layer. A test or an AI player still drives the Smart scheme by messages
  (`tests/assist.rs`); the car's gun then answers in the next fixed step.
- **Beside everything.** The reflex runs during a go-to, a grab, a drop and a
  boost, and under a manual stick: aim and fire are never masked. While the
  gadget's button is down the camera follows the gadget's aim, not the target.
- **Written in the fixed step**, put back between steps (no flicker at 30 Hz);
  the pulses and the pauses are counted in steps.
- **The trigger** is lowered by whoever raised it: the brain lowers its own
  unless a hand holds it; the devices' per-frame write is the release at the
  frame's end.

