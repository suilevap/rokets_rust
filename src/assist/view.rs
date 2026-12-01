//! The lock marker: a ring on the car or thing the player's car aims at.
//!
//! A red ring (`UI/BigCircle`, the touch gadget's circle), a bit
//! wider than the target and turning slowly, drawn above everything in the
//! world. A locked target gets a bright one; the soft target, picked for
//! the player while nothing is locked, a faint one, so it can be seen where
//! the gun is going to point. One marker entity does for the player's car; it
//! lives with the map. The magnet's order (the player's `GrabCargo` or
//! `MoveCargo` in the car's queue, [`super::magnet::cargo_order`]) has its own
//! green ring, on the thing to grab or at the point to drop it (fainter while
//! the hand is not on the button: it waits for the car to come in reach); the same ring closes on the player's own car while a
//! boost is in hand (the player's `Boost` in the queue, [`super::boost::boosting`]). A drive to a point (`goto`) has a
//! blue ring at its destination (while the player has a `Move` order); a point that was refused (no way there) gets
//! a red one for a moment.

use bevy::prelude::*;
use avian2d::prelude::{Collider, Position};

use super::Assist;
use super::boost;
use super::magnet::{CargoOrder, cargo_order};
use crate::ai::{AiBlackboard, OrderQueue};
use crate::car::CarRadius;
use crate::controls::LocalPlayer;
use crate::game::{GameState, LoadedMap, MapEntity};
use crate::render::layers::Layer;
use crate::render::sprite::{SpriteTint, UnitQuad, sprite_bundle};

/// The ring's picture.
pub const RING: &str = "UI/BigCircle";
/// Opacity of the lock's ring and of the soft target's.
const LOCK_ALPHA: f32 = 0.9;
const SOFT_ALPHA: f32 = 0.3;
/// A lock whose fire is held (the car is in the blast): dimmed.
const HELD_ALPHA: f32 = 0.35;
/// The ring's diameter in the target's diameters.
const SIZE: f32 = 1.8;
/// Turns a second.
const TURNS: f32 = 0.25;

/// The textures the marker needs, for the map's sprite list.
pub fn textures() -> [&'static str; 1] {
    [RING]
}

/// The magnet job's ring colour (green, against the lock's red) and its
/// opacity waiting for the car to come in reach and when the button is in
/// the assist's hand.
const CARGO_COLOR: [f32; 4] = [0.2, 1.0, 0.3, 0.0];
const CARGO_WAITING_ALPHA: f32 = 0.45;
const CARGO_ALPHA: f32 = 0.9;
/// The ring at a drop point, in units across.
const DROP_DIAMETER: f32 = 1.4;
/// The ring on a grab target, in the target's sizes, and its size when the
/// target has none.
const CARGO_SIZE: f32 = 1.5;
const DEFAULT_CARGO: f32 = 0.5;

#[derive(Component)]
struct LockMarker;

/// The ring of the magnet's order: on what is to be grabbed, or at the point
/// the cargo is to be dropped.
#[derive(Component)]
struct CargoMarker;

/// The ring at the end of a `GoTo`, or on a refused point.
#[derive(Component)]
struct GoToMarker;

/// The `GoTo` ring's colour (blue), the refused point's (red), the ring's
/// diameter in units and its opacity.
const GOTO_COLOR: [f32; 3] = [0.3, 0.7, 1.0];
const REFUSED_COLOR: [f32; 3] = [1.0, 0.1, 0.1];
const GOTO_DIAMETER: f32 = 1.6;
const GOTO_ALPHA: f32 = 0.8;

pub struct AssistViewPlugin;

impl Plugin for AssistViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (show_marker, show_cargo_marker, show_goto_marker).run_if(in_state(GameState::Playing)));
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show_marker(
    mut commands: Commands,
    time: Res<Time>,
    map: Res<LoadedMap>,
    quad: Res<UnitQuad>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    players: Query<(&Assist, Option<&AiBlackboard>), With<LocalPlayer>>,
    cars: Query<(&Position, Option<&CarRadius>, Option<&Collider>)>,
    mut markers: Query<(Entity, &mut Transform, &mut Visibility, &mut SpriteTint), With<LockMarker>>,
) {
    let aimed = players.iter().find_map(|(a, brain)| {
        // The fire reflex holds fire at a locked explosive while the car is in
        // its blast ([`PlayerView::reflex`](crate::ai::PlayerView)).
        let held = brain.is_some_and(|b| b.player.reflex.too_close);
        let (target, alpha) = a.lock.map(|e| (e, if held { HELD_ALPHA } else { LOCK_ALPHA })).or(a.soft.map(|e| (e, SOFT_ALPHA)))?;
        cars.get(target).ok().map(|(at, radius, collider)| (at.0, radius.map_or_else(|| super::thing_radius(collider), |r| r.0), alpha))
    });
    let Some((_, mut transform, mut visibility, mut tint)) = markers.iter_mut().next() else {
        // Not there yet: make it, hidden, once something is aimed at.
        if aimed.is_some()
            && let Some(info) = map.sprites.get(RING)
        {
            debug!("assist: lock marker made");
            let tint = SpriteTint { color: [1.0, 0.1, 0.1, 0.0], lit: false };
            commands.spawn((
                Name::new("Lock marker"),
                MapEntity,
                LockMarker,
                Visibility::Hidden,
                sprite_bundle(info, 1.0, Layer::Hint, tint, &quad, &mut materials),
            ));
        }
        return;
    };
    match aimed {
        Some((at, radius, alpha)) => {
            debug!("assist: marker at {at:?} radius {radius} alpha {alpha}");
            let diameter = radius * 2.0 * SIZE;
            transform.translation = at.extend(Layer::Hint.z());
            transform.rotation = Quat::from_rotation_z(-time.elapsed_secs() * TURNS * std::f32::consts::TAU);
            transform.scale = Vec3::new(diameter, diameter, 1.0);
            tint.color[3] = alpha;
            visibility.set_if_neq(Visibility::Inherited);
        }
        None => {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Where the magnet's job is shown: the middle and diameter of the ring, and
/// its opacity. The job is the player's cargo order in the car's queue
/// ([`cargo_order`]); the ring is faint while the hand is not on the button
/// (`PlayerView::hand`: waiting for the car to come in reach).
fn cargo_ring(
    car: Entity,
    orders: Option<&OrderQueue>,
    brain: Option<&AiBlackboard>,
    things: &Query<(&Position, Option<&Collider>, Option<&CarRadius>)>,
) -> Option<(Vec2, f32, f32)> {
    // A boost in hand: the ring on the player's own car.
    if orders.is_some_and(boost::boosting) {
        let (at, _, radius) = things.get(car).ok()?;
        return Some((at.0, radius.map_or(DEFAULT_CARGO, |r| r.0) * 2.0 * CARGO_SIZE, CARGO_ALPHA));
    }
    let order = cargo_order(orders?)?;
    let alpha = if brain.is_some_and(|b| b.player.hand) { CARGO_ALPHA } else { CARGO_WAITING_ALPHA };
    match order {
        CargoOrder::Drop(at) => Some((at, DROP_DIAMETER, alpha)),
        CargoOrder::Grab(thing) => {
            let (at, collider, car) = things.get(thing).ok()?;
            let radius = car.map(|c| c.0).or_else(|| collider.map(|c| c.shape_scaled().compute_local_aabb().half_extents().max_element())).unwrap_or(DEFAULT_CARGO);
            Some((at.0, radius * 2.0 * CARGO_SIZE, alpha))
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show_cargo_marker(
    mut commands: Commands,
    time: Res<Time>,
    map: Res<LoadedMap>,
    quad: Res<UnitQuad>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    players: Query<(Entity, &Assist, Option<&OrderQueue>, Option<&AiBlackboard>), With<LocalPlayer>>,
    things: Query<(&Position, Option<&Collider>, Option<&CarRadius>)>,
    mut markers: Query<(&mut Transform, &mut Visibility, &mut SpriteTint), With<CargoMarker>>,
) {
    let ring = players.iter().find_map(|(car, _, orders, brain)| cargo_ring(car, orders, brain, &things));
    let Some((mut transform, mut visibility, mut tint)) = markers.iter_mut().next() else {
        if ring.is_some()
            && let Some(info) = map.sprites.get(RING)
        {
            debug!("assist: cargo marker made");
            let tint = SpriteTint { color: CARGO_COLOR, lit: false };
            commands.spawn((
                Name::new("Cargo marker"),
                MapEntity,
                CargoMarker,
                Visibility::Hidden,
                sprite_bundle(info, 1.0, Layer::Hint, tint, &quad, &mut materials),
            ));
        }
        return;
    };
    match ring {
        Some((at, diameter, alpha)) => {
            transform.translation = at.extend(Layer::Hint.z());
            transform.rotation = Quat::from_rotation_z(time.elapsed_secs() * TURNS * std::f32::consts::TAU);
            transform.scale = Vec3::new(diameter, diameter, 1.0);
            tint.color[3] = alpha;
            visibility.set_if_neq(Visibility::Inherited);
        }
        None => {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Where a drive is shown: the point, the colour and the opacity (a refused
/// point fades out over its time). Blue while the player has a `Move` order
/// ([`super::goto::going_to`]), red for a refusal.
fn goto_ring(assist: &Assist, orders: Option<&OrderQueue>) -> Option<(Vec2, [f32; 3], f32)> {
    if let Some(at) = orders.and_then(super::goto::going_to) {
        return Some((at, GOTO_COLOR, GOTO_ALPHA));
    }
    let (at, left) = assist.refused?;
    Some((at, REFUSED_COLOR, GOTO_ALPHA * (left / super::goto::REFUSED_SECS).clamp(0.0, 1.0)))
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show_goto_marker(
    mut commands: Commands,
    time: Res<Time>,
    map: Res<LoadedMap>,
    quad: Res<UnitQuad>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    players: Query<(&Assist, Option<&OrderQueue>), With<LocalPlayer>>,
    mut markers: Query<(&mut Transform, &mut Visibility, &mut SpriteTint), With<GoToMarker>>,
) {
    let ring = players.iter().find_map(|(assist, orders)| goto_ring(assist, orders));
    let Some((mut transform, mut visibility, mut tint)) = markers.iter_mut().next() else {
        if ring.is_some()
            && let Some(info) = map.sprites.get(RING)
        {
            debug!("assist: go-to marker made");
            let tint = SpriteTint { color: [GOTO_COLOR[0], GOTO_COLOR[1], GOTO_COLOR[2], 0.0], lit: false };
            commands.spawn((
                Name::new("Go-to marker"),
                MapEntity,
                GoToMarker,
                Visibility::Hidden,
                sprite_bundle(info, 1.0, Layer::Hint, tint, &quad, &mut materials),
            ));
        }
        return;
    };
    match ring {
        Some((at, color, alpha)) => {
            transform.translation = at.extend(Layer::Hint.z());
            transform.rotation = Quat::from_rotation_z(-time.elapsed_secs() * TURNS * std::f32::consts::TAU);
            transform.scale = Vec3::new(GOTO_DIAMETER, GOTO_DIAMETER, 1.0);
            tint.color = [color[0], color[1], color[2], alpha];
            visibility.set_if_neq(Visibility::Inherited);
        }
        None => {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}
