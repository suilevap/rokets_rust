//! The AI player's planner: goals for the player's car, given as orders.
//!
//! New in the port (`docs/plans/AI_COMPOSITION.md`, step 7a). The C# game had
//! no player of its own; the level's friends and enemies are what its trees
//! drive. Here the planner is one more source of orders
//! ([`OrderSource::Planner`], the lowest priority): it looks at the world,
//! picks a goal and gives the player's car a `Move` order through
//! [`OrderGiver`], exactly as a tap does, and the player's brain drives it
//! (`GoToPoint`, the fire reflex shoots on its own). It never writes the
//! car's intent. A tap of the player's (source `Player`, a higher priority)
//! suspends the planner's order and goes before it; the planner waits while
//! the player's order is first and the order resumes after.
//!
//! The planner is on while the [`Planner`] resource exists (`--autoplay`).
//!
//! # Goals of this slice
//!
//! - **Gears** ([`Pickup`]): the nearest one that can be reached, if its way
//!   is no longer than [`GEAR_DETOUR`]; they are what the map counts.
//! - **The finish** ([`WinZones`]): the area of a trigger that, by the map's
//!   own actions, ends in `NextMap` ([`winning_triggers`]) and that the player
//!   alone sets off, while it is armed.
//! - Otherwise a far gear. Nothing reachable: the planner stands.
//! - **A door in the way** to any of these ([`GoalKey::Door`]): when the way is
//!   shut by a door (the path's first [`Blocker`], or the first shut, fixed
//!   door whose body the path crosses: most maps' doors make no navigation
//!   links, and the graph goes through them as if they were floor; a door
//!   that is not fixed is shoved open by the car) and a button the player
//!   presses opens it (its press action, followed through the map's named
//!   actions and sequences, runs `OpenDoor` on it: [`doors_opened_by`]), the
//!   goal becomes pressing that button (a `PressButton` order), ranked as the
//!   goal behind the door, its way the way to the button and on from there as
//!   the crow flies. Once the door is open the goal's own way is free and the
//!   door is no candidate any more. A press that leaves the door shut counts
//!   as a failure of the door, so three of them give it up. This is
//!   `CustomAi.FixBlocker`, which the C# Debug build's `MoveOrder` ran
//!   (`SmartMoveToPos`); the release build only drove and gave up.
//!
//! The choice ([`plan`]) is a pure function of the candidates' way lengths and
//! the failures so far; the system ([`plan_orders`]) only finds the
//! candidates (the navigation's paths) and gives the order. A goal whose order
//! failed (no way, stuck, timed out) or was done without the goal being
//! reached [`Planner::max_fails`] times is given up. A death on the way
//! (the car wrecked while the goal was in hand) gives the goal up at once
//! ([`GoalEnd::Death`]): under autoplay the car only dies to blows meant to
//! kill (`explosion::Tough`), so the way itself is deadly, and the same plan
//! after the respawn would die the same death. The memory lasts through
//! respawns; it re-plans when its order ends and every
//! [`Planner::replan_secs`] (a better goal, a goal that is gone), and starts
//! afresh on every map (a restart too).
//!
//! Not done (see the plan): boxes and the magnet, so a button that springs
//! back when left (C#'s `FixBlocker` pushed one of its subscribers' boxes onto
//! it with `CreateCarrierBehaviour`) and a button only others press (its
//! subscribers do not list the player's car) are no way through; a button whose own way is shut; hiding, exploring when nothing
//! is known, goals that are kills or escorts, and the planner's own dodging.
//! Of a door's buttons `FixBlocker` took the first that linked itself to it
//! (`LinkComponent.LinkedEntities[0]`, from the button's own press actions
//! only, not through sequences); the planner takes the nearest of all of
//! them, and skips one already pressed for good.

use std::collections::HashMap;

use avian2d::prelude::{ColliderAabb, Position};
use bevy::prelude::*;

use crate::content::actions::{ActionRef, RawAction};
use crate::ai::navigation::Navigation;
use crate::ai::nodes::{plan_path, room_for};
use crate::ai::order_queue::{OrderEnded, OrderGiver, OrderId, OrderKind, OrderMode, OrderOutcome, OrderQueue, OrderSource, OrderSystems};
use crate::ai::player::PlayerBrain;
use crate::content::actions::defs::{OpenCloseDoor, OrderType};
use crate::car::CarRadius;
use crate::content::map::MapData;
use crate::controls::{LocalPlayer, NoInput};
use crate::game::{GameState, LoadedMap, MapId};
use crate::game_mode::Wreck;
use crate::button::Button;
use crate::door::Door;
use crate::map::nav::Blocker;
use crate::pickups::Pickup;
use crate::triggers::Triggers;

/// A gear whose way is longer than this is left for after the finish, world
/// units.
pub const GEAR_DETOUR: f32 = 30.0;
/// A better goal must be this much nearer than the one in hand to take its
/// place, world units.
pub const SWITCH_MARGIN: f32 = 8.0;
/// Only this many gears (the nearest as the crow flies) are asked for a path.
pub const GEARS_ASKED: usize = 6;
/// With nothing to do, the planner looks again this often, s.
const IDLE_SECS: f32 = 0.5;

/// What the planner goes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GoalKey {
    /// A gear, by its entity.
    Gear(u64),
    /// A finish trigger, by its map id.
    Zone(i64),
    /// A door in the way to a goal, by its entity: opened by pressing a
    /// button.
    Door(u64),
}

/// A place the planner could go to, and the length of the way there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub key: GoalKey,
    /// World.
    pub at: Vec2,
    /// The way from the car, world units.
    pub cost: f32,
    /// For a door: the goal behind it, whose rank it takes.
    pub unlocks: Option<GoalKey>,
    /// For a door: the button that opens it (at `at`).
    pub button: Option<Entity>,
}

impl Candidate {
    /// A gear or a finish, `cost` away.
    pub fn new(key: GoalKey, at: Vec2, cost: f32) -> Candidate {
        Candidate { key, at, cost, unlocks: None, button: None }
    }

    /// Whether it is a gear, or a door in the way to one.
    fn is_gear(&self) -> bool {
        matches!(self.unlocks.unwrap_or(self.key), GoalKey::Gear(_))
    }
}

/// What the planner decides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plan {
    /// Go on with the goal in hand.
    Keep,
    /// Go for this one (in place of the goal in hand, if any).
    Go(Candidate),
    /// Nothing to go for.
    Idle,
}

/// The candidates not given up: neither they nor the goal a door is in the
/// way to failed `max_fails` times.
fn usable<'a>(cands: &'a [Candidate], fails: &'a HashMap<GoalKey, u8>, max_fails: u8) -> impl Iterator<Item = &'a Candidate> {
    let ok = move |key: &GoalKey| fails.get(key).copied().unwrap_or(0) < max_fails;
    cands.iter().filter(move |c| ok(&c.key) && c.unlocks.as_ref().is_none_or(ok))
}

fn nearest<'a>(iter: impl Iterator<Item = &'a Candidate>) -> Option<Candidate> {
    iter.min_by(|a, b| a.cost.total_cmp(&b.cost)).copied()
}

/// The best goal: the nearest gear within [`GEAR_DETOUR`], else the nearest
/// finish, else the nearest gear; a door counts as the goal behind it. Goals
/// that failed `max_fails` times are not taken.
pub fn choose(cands: &[Candidate], fails: &HashMap<GoalKey, u8>, max_fails: u8) -> Option<Candidate> {
    nearest(usable(cands, fails, max_fails).filter(|c| c.is_gear() && c.cost <= GEAR_DETOUR))
        .or_else(|| nearest(usable(cands, fails, max_fails).filter(|c| !c.is_gear())))
        .or_else(|| nearest(usable(cands, fails, max_fails).filter(|c| c.is_gear())))
}

/// What to do now, with `current` the goal in hand (its way is the one in
/// `cands`: a goal that is not there any more is gone or out of reach).
pub fn plan(current: Option<GoalKey>, cands: &[Candidate], fails: &HashMap<GoalKey, u8>, max_fails: u8) -> Plan {
    let best = choose(cands, fails, max_fails);
    let held = current.and_then(|key| usable(cands, fails, max_fails).find(|c| c.key == key).copied());
    match (held, best) {
        (_, None) => {
            if held.is_some() {
                Plan::Keep
            } else {
                Plan::Idle
            }
        }
        (None, Some(best)) => Plan::Go(best),
        (Some(held), Some(best)) => {
            let nearer = best.cost + SWITCH_MARGIN < held.cost;
            let gear_before_finish = best.is_gear() && !held.is_gear() && best.cost <= GEAR_DETOUR;
            if best.key != held.key && (nearer || gear_before_finish) { Plan::Go(best) } else { Plan::Keep }
        }
    }
}

/// The triggers of a map that the player alone sets off and whose actions,
/// followed through the map's named actions and sequences, end in the
/// level's end (`NextMap()`, a `MoveToNextMap` action): the finish areas.
/// A trigger others set off (an escorted car, a subscriber) is left out, as
/// are the ones that reach `NextMap` only by an entity's own action
/// (`ActionOnDestroy` of a target, as in Derby).
pub fn winning_triggers(data: &MapData) -> Vec<i64> {
    data.triggers
        .items
        .iter()
        .filter(|t| t.subscribers.is_empty())
        .filter(|t| t.actions.items.iter().any(|a| reaches_end(data, a)))
        .map(|t| t.id)
        .collect()
}

/// Whether the segment from `a` to `b` crosses the box from `min` to `max`.
pub fn crosses(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for axis in 0..2 {
        if d[axis].abs() < f32::EPSILON {
            if a[axis] < min[axis] || a[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let (mut near, mut far) = ((min[axis] - a[axis]) / d[axis], (max[axis] - a[axis]) / d[axis]);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// How deep the search through named actions goes (a loop guard).
const DEPTH: usize = 12;

/// What [`walk`] comes upon.
enum Step<'a> {
    /// An action reference (`Name`, `Name(args)`).
    Ref(&'a ActionRef),
    /// A named action of the map.
    Action(&'a RawAction),
}

/// Follows the action reference `text` through the map's named actions and
/// sequences, as running it would, showing `visit` every reference and
/// named action on the way.
fn walk(data: &MapData, text: &str, depth: usize, visit: &mut dyn FnMut(Step)) {
    if depth > DEPTH {
        return;
    }
    let r = ActionRef::parse(text);
    visit(Step::Ref(&r));
    // `Seq(A B C, 1)`: the names are the first argument.
    let mut names = vec![r.name.clone()];
    if r.name.eq_ignore_ascii_case("seq")
        && let Some(first) = r.args.as_ref().and_then(|a| a.first())
    {
        names = first.split_whitespace().map(String::from).collect();
    }
    for name in &names {
        for action in data.actions.named(name) {
            visit(Step::Action(action));
            let mut texts = Vec::new();
            collect_texts(&action.node, &mut texts);
            for t in texts.iter().filter(|t| *t != name) {
                walk(data, t, depth + 1, visit);
            }
        }
    }
}

/// Whether running the action reference `text` can end the level.
fn reaches_end(data: &MapData, text: &str) -> bool {
    let mut end = false;
    walk(data, text, 0, &mut |step| {
        end |= match step {
            Step::Ref(r) => r.name == "NextMap" || r.name == "MoveToNextMap",
            Step::Action(a) => a.kind == "MoveToNextMap",
        }
    });
    end
}

/// The map ids of the doors that running the action reference `text` opens
/// (`OpenDoor(id)`, an `OpenCloseDoor` action with `Open`), followed through
/// the map's named actions and sequences.
pub fn doors_opened_by(data: &MapData, text: &str) -> Vec<i64> {
    let mut doors = Vec::new();
    walk(data, text, 0, &mut |step| {
        let id = match step {
            Step::Ref(r) if r.name == "OpenDoor" => r.args.as_ref().and_then(|a| a.first()).and_then(|id| id.trim().parse().ok()),
            Step::Action(a) if a.kind == "OpenCloseDoor" => OpenCloseDoor::read_fields(&a.node).ok().filter(|d| d.open).map(|d| d.item_id),
            _ => None,
        };
        if let Some(id) = id.filter(|&id| id != 0 && !doors.contains(&id)) {
            doors.push(id);
        }
    });
    doors
}

fn collect_texts(node: &crate::content::node::Node, out: &mut Vec<String>) {
    let text = node.text.trim();
    if !text.is_empty() {
        out.push(text.to_string());
    }
    for child in &node.children {
        collect_texts(child, out);
    }
}

/// One finish area of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WinZone {
    /// The trigger's map id.
    pub id: i64,
    /// The middle of its area, world.
    pub at: Vec2,
}

/// The map's finish areas ([`winning_triggers`]), made when the map starts.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct WinZones(pub Vec<WinZone>);

impl WinZones {
    /// The finish areas of `map`.
    pub fn of(map: &LoadedMap) -> WinZones {
        let wins = winning_triggers(&map.data);
        WinZones(
            map.data
                .triggers
                .items
                .iter()
                .filter(|t| wins.contains(&t.id))
                .map(|t| WinZone {
                    id: t.id,
                    at: map.world(t.area.x as f32 + t.area.w as f32 / 2.0, t.area.y as f32 + t.area.h as f32 / 2.0),
                })
                .collect(),
        )
    }
}

/// The goal in hand and its order.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    order: OrderId,
    key: GoalKey,
}

/// The planner is on while this exists. Its memory is of this map and this
/// car.
#[derive(Resource, Debug, Clone)]
pub struct Planner {
    /// How often the goal is looked at again while one is in hand, s.
    pub replan_secs: f32,
    /// A goal that failed this many times is given up.
    pub max_fails: u8,
    car: Option<Entity>,
    held: Option<Held>,
    fails: HashMap<GoalKey, u8>,
    since: f32,
    /// What the last idle report said, so that it is said once.
    idle: Option<(usize, usize, usize)>,
}

impl Default for Planner {
    fn default() -> Self {
        Planner { replan_secs: 3.0, max_fails: 3, car: None, held: None, fails: HashMap::new(), since: f32::INFINITY, idle: None }
    }
}

impl Planner {
    /// The goal the planner is going for, if any.
    pub fn goal(&self) -> Option<GoalKey> {
        self.held.map(|h| h.key)
    }

    /// How many times the goal failed.
    pub fn fails(&self, key: GoalKey) -> u8 {
        self.fails.get(&key).copied().unwrap_or(0)
    }

    fn forget_map(&mut self) {
        self.car = None;
        self.held = None;
        self.fails.clear();
        self.since = f32::INFINITY;
        self.idle = None;
    }
}

pub struct PlannerPlugin;

impl Plugin for PlannerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(GameState::Playing), start_map.run_if(resource_exists::<Planner>))
            .add_systems(
                FixedUpdate,
                plan_orders
                    .before(OrderSystems)
                    .run_if(in_state(GameState::Playing))
                    .run_if(resource_exists::<Planner>),
            );
    }
}

fn start_map(mut commands: Commands, mut planner: ResMut<Planner>, map: Res<LoadedMap>) {
    planner.forget_map();
    let zones = WinZones::of(&map);
    debug!("planner: finish areas {zones:?}");
    commands.insert_resource(zones);
}

/// How the going for a goal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalEnd {
    /// Its order ended.
    Order(OrderOutcome),
    /// The car was wrecked on the way.
    Death,
}

/// The fails a goal's end adds, given `max_fails`: one for an order that
/// failed, timed out or arrived without the goal being taken (it is still
/// there, or the finish did not end the level), all of them for a death,
/// none for an order that was cleared, superseded, cancelled or whose goal
/// is gone.
pub fn fails_for(end: GoalEnd, max_fails: u8) -> u8 {
    match end {
        GoalEnd::Death => max_fails,
        GoalEnd::Order(OrderOutcome::Done | OrderOutcome::Failed | OrderOutcome::TimedOut) => 1,
        GoalEnd::Order(OrderOutcome::Cleared | OrderOutcome::Gone | OrderOutcome::Superseded | OrderOutcome::Cancelled) => 0,
    }
}

/// What the planner learns from how the goal in hand ended.
fn note_end(planner: &mut Planner, end: GoalEnd) {
    let Some(held) = planner.held.take() else {
        return;
    };
    let add = fails_for(end, planner.max_fails);
    let fails = planner.fails.entry(held.key).or_default();
    *fails = fails.saturating_add(add);
    debug!("planner: {:?} ended {end:?}; fails {}", held.key, *fails);
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn plan_orders(
    time: Res<Time>,
    mut planner: ResMut<Planner>,
    mut ended: MessageReader<OrderEnded>,
    mut give: OrderGiver,
    nav: Option<Res<Navigation>>,
    zones: Option<Res<WinZones>>,
    triggers: Option<Res<Triggers>>,
    cars: Query<(Entity, &Position, Option<&OrderQueue>, Has<NoInput>, Option<&CarRadius>, Option<&MapId>), (With<LocalPlayer>, With<PlayerBrain>)>,
    pickups: Query<(Entity, &Transform), With<Pickup>>,
    wrecked: Query<Entity, Added<Wreck>>,
    map: Option<Res<LoadedMap>>,
    doors: Query<(Entity, &MapId, &Door, &ColliderAabb)>,
    buttons: Query<(Entity, &Button, &Transform)>,
) {
    let ended: Vec<OrderEnded> = ended.read().copied().collect();
    // The car died going for the goal: before the car is looked for, as the
    // wreck is no longer the player's.
    if planner.car.is_some_and(|car| wrecked.contains(car)) {
        note_end(&mut planner, GoalEnd::Death);
        planner.since = f32::INFINITY;
    }
    let Some((car, at, queue, off, radius, car_id)) = cars.iter().next() else {
        return;
    };
    if planner.car != Some(car) {
        planner.car = Some(car);
        planner.held = None;
        planner.since = f32::INFINITY;
    }
    for e in ended.iter().filter(|e| e.car == car) {
        if planner.held.is_some_and(|h| h.order == e.id) {
            note_end(&mut planner, GoalEnd::Order(e.outcome));
            planner.since = f32::INFINITY;
        }
    }
    if off {
        return;
    }
    // The player's own order is first: it has the car, ours waits.
    if queue.and_then(|q| q.peek()).is_some_and(|o| o.source != OrderSource::Planner && o.source != OrderSource::Map) {
        return;
    }
    planner.since += time.delta_secs();
    let wait = if planner.held.is_some() { planner.replan_secs } else { IDLE_SECS };
    if planner.since < wait {
        return;
    }
    planner.since = 0.0;

    let from = at.0;
    let nav = nav.as_deref();
    let room = radius.map_or(0.0, |r| room_for(r.0));
    // The first shut door whose body the way crosses: most maps' doors make
    // no navigation links (`IsGenerateNavLink`), so the graph goes through
    // them as if they were floor. A door that is not fixed is shoved open by
    // the car and stands in no way.
    let shut_door_on = |points: &[Vec2]| -> Option<Blocker> {
        points.windows(2).find_map(|leg| {
            doors
                .iter()
                .filter(|(_, _, door, _)| !door.is_open() && door.is_fixed())
                .find(|(_, _, _, aabb)| crosses(leg[0], leg[1], aabb.min, aabb.max))
                .map(|(e, ..)| Blocker(e.to_bits()))
        })
    };
    let way = |to: Vec2| -> Result<f32, Option<Blocker>> {
        let (points, length) = match nav {
            Some(nav) => {
                let path = plan_path(Some(nav), from, to, room)?;
                (path.points().to_vec(), path.full_length())
            }
            None => (vec![from, to], from.distance(to)),
        };
        match shut_door_on(&points) {
            Some(door) => Err(Some(door)),
            None => Ok(length),
        }
    };
    // The nearest button the player can press that opens the door `blocker`
    // stands for (`CustomAi.FixBlocker`).
    let opener = |blocker: Blocker| -> Option<(Entity, Vec2)> {
        let door = doors.get(Entity::try_from_bits(blocker.0)?).ok()?.1.0;
        let map = map.as_deref()?;
        buttons
            .iter()
            .filter(|(_, b, _)| b.pressed_by_player(car_id.map(|id| id.0)) && !b.state.releases && !b.state.pressed)
            .filter(|(_, b, _)| b.press_action().is_some_and(|press| doors_opened_by(&map.data, press).contains(&door)))
            .map(|(e, _, t)| (e, t.translation.truncate()))
            .min_by(|a, b| a.1.distance_squared(from).total_cmp(&b.1.distance_squared(from)))
    };
    // A goal with a free way, or the door in its way if a button opens it.
    let candidate = |key: GoalKey, to: Vec2| -> Option<Candidate> {
        match way(to) {
            Ok(cost) => Some(Candidate::new(key, to, cost)),
            Err(blocker) => {
                let door = blocker.and_then(|b| opener(b).map(|o| (b, o)));
                let Some((blocker, (button, at))) = door else {
                    debug!("planner: no way from {from:?} to {to:?} (blocked by {blocker:?})");
                    return None;
                };
                // The button must be reachable itself; the way on from it is
                // as the crow flies (the door's own link is closed).
                let cost = way(at).ok()? + at.distance(to);
                Some(Candidate { key: GoalKey::Door(blocker.0), at, cost, unlocks: Some(key), button: Some(button) })
            }
        }
    };
    let mut cands = Vec::new();
    let (mut seen_gears, mut seen_zones) = (0, 0);
    let mut gears: Vec<(Entity, Vec2)> = pickups.iter().map(|(e, t)| (e, t.translation.truncate())).collect();
    gears.sort_by(|a, b| a.1.distance_squared(from).total_cmp(&b.1.distance_squared(from)));
    seen_gears += gears.len();
    for (gear, to) in gears.into_iter().take(GEARS_ASKED) {
        cands.extend(candidate(GoalKey::Gear(gear.to_bits()), to));
    }
    for zone in zones.iter().flat_map(|z| z.0.iter()) {
        if triggers.as_ref().is_some_and(|t| !t.is_armed(zone.id)) {
            continue;
        }
        seen_zones += 1;
        cands.extend(candidate(GoalKey::Zone(zone.id), zone.at));
    }
    let current = planner.held.map(|h| h.key);
    match plan(current, &cands, &planner.fails, planner.max_fails) {
        Plan::Keep => {}
        Plan::Idle => {
            let said = (seen_gears, seen_zones, cands.len());
            if planner.idle != Some(said) {
                debug!("planner: idle at {from:?}: {seen_gears} gears, {seen_zones} armed finish areas, {} with a way", cands.len());
                planner.idle = Some(said);
            }
            if let Some(held) = planner.held.take() {
                debug!("planner: {:?} is gone, nothing to go for", held.key);
                give.cancel(car, OrderSource::Planner);
            }
        }
        Plan::Go(goal) => {
            let mode = if planner.held.is_some() { OrderMode::Replace } else { OrderMode::Queue };
            let kind = goal.button.map_or(OrderKind::Move { to: goal.at }, |button| OrderKind::PressButton { button });
            let order = give.give_as(car, kind, OrderType::RemoveOnTry, OrderSource::Planner, mode);
            debug!("planner: goal {:?} at {:?}, way {:.1}, order {order:?} ({mode:?})", goal.key, goal.at, goal.cost);
            planner.held = Some(Held { order, key: goal.key });
        }
    }
}
