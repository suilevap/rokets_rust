//! A Smart app with the real chain, for the tests of what the player's brain
//! does with the gun (`docs/plans/AI_COMPOSITION.md`, step 6): `sync_assist`
//! gives the car its brain and tree, the assist chooses the target, and the
//! gather, the `player_ai` tree (with its fire reflex), `carry_out_player` and
//! `hold_brain_stick` write the intent. Only what the world around the car
//! does is the test's: the devices (what a hand holds, written afresh every
//! frame as the real ones do) and the gun (it takes the accurate pulse and
//! notes what it saw in each fixed step).

#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use avian2d::prelude::{LinearVelocity, Physics, Position, RigidBody, Rotation};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::{BehaviorPlugin, BehaviorSystems};
use rand::SeedableRng;
use rand::rngs::SmallRng;
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::player::{PlayerBrainPlugin, PlayerBrainSystems, cancel_on_manual};
use tilerider::ai::trees::player_ai;
use tilerider::ai::{AiBlackboard, OrderSystems, SharedTerrain, gather_blackboards, gather_things, tick_mode};
use tilerider::assist::{Assist, AssistPlugin, AssistSystems, Commanded, PlayerCommand};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, NoInput, PlayerIntent};
use tilerider::explosion::Health;
use tilerider::game::LoadedMap;
use tilerider::map::grid::MapGrid;
use tilerider::map::terrain::Terrain;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::units::CellSize;
use tilerider::weapon::Weapon;
use tilerider::weapon::model::{Kind, Options};

/// One frame.
pub const DT: f32 = 1.0 / 60.0;

/// What the devices hold this frame (nothing, unless a test says); they are
/// written into the intent afresh at the start of every frame.
#[derive(Resource, Default)]
pub struct Hands {
    pub stick: Vec2,
    pub fire: bool,
    pub aim: Vec2,
    pub gadget: bool,
}

/// What the gun saw in a fixed step: the trigger, the accurate pull it took
/// and the aim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub fire: bool,
    pub accurate: bool,
    pub aim: Vec2,
}

/// The gun's log, one entry for each fixed step.
#[derive(Resource, Default)]
pub struct Gun(pub Vec<Seen>);

fn devices(hands: Res<Hands>, mut cars: Query<(&mut PlayerIntent, Has<NoInput>), With<LocalPlayer>>) {
    for (mut intent, off) in &mut cars {
        intent.move_dir = hands.stick;
        intent.fire = !off && hands.fire;
        intent.aim_dir = if off { Vec2::ZERO } else { hands.aim };
        intent.look = Vec2::ZERO;
        intent.gadget = !off && hands.gadget;
    }
}

/// The weapon's end of the step: it takes the pulse and notes what it saw.
fn gun(mut log: ResMut<Gun>, mut cars: Query<&mut PlayerIntent, With<LocalPlayer>>) {
    for mut intent in &mut cars {
        log.0.push(Seen { fire: intent.fire, accurate: intent.fire_accurate, aim: intent.aim_dir });
        if intent.fire_accurate {
            intent.fire_accurate = false;
        }
    }
}

/// A Smart (or Classic) scheme's settings.
pub fn settings(scheme: ControlScheme) -> Settings {
    let mut s = Settings::default();
    s.control_scheme = scheme;
    s
}

/// An app with the whole chain; `hz` is the fixed step (a frame is 1/60 s, so
/// 30 leaves every other frame with no step) and `scheme` the control scheme.
pub fn app(scheme: ControlScheme, hz: f64) -> App {
    // The map the gather looks at for sight: a bare one.
    let bare = MapData::parse(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap></Asset></XnaContent>"#,
    )
    .unwrap();
    let grid = MapGrid::build(&bare, None);
    let light = tilerider::light::bake::LightMap::bake(&bare, &grid, &tilerider::light::raster::Mask::from_alpha(1, 1, &[255; 4]), &[]);
    let actions = bare.actions.clone();
    let loaded = LoadedMap { data: bare, grid, light, cell: CellSize::from_map_scale(64.0), cars: default(), list: default(), sprites: default() };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        ActionsPlugin,
        OrdersPlugin,
        AssistPlugin,
        PlayerBrainPlugin,
        BehaviorPlugin::for_tree(player_ai).in_schedule(FixedUpdate).tick_mode(tick_mode),
    ))
    .insert_resource(Time::<Fixed>::from_hz(hz))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
    .init_resource::<Time<Physics>>()
    .init_resource::<Variables>()
    .insert_resource(CurrentActions(actions))
    .insert_resource(loaded)
    .insert_resource(settings(scheme))
    .insert_resource(Hands::default())
    .insert_resource(Gun::default())
    .add_systems(PreUpdate, devices.before(AssistSystems))
    .add_systems(
        FixedUpdate,
        (
            (
                gather_blackboards.after(OrderSystems).after(cancel_on_manual).before(BehaviorSystems),
                gather_things.after(gather_blackboards).before(BehaviorSystems),
            ),
            gun.after(PlayerBrainSystems),
        ),
    );
    app.finish();
    app.cleanup();
    app.update();
    app
}

/// The Smart scheme's app at 60 Hz.
pub fn smart_app() -> App {
    app(ControlScheme::Smart, 60.0)
}

/// Two rooms with a wall between them and a gap in neither: a map picture, a
/// character three cells (the rows go down from 0, y is up).
pub fn walled_terrain() -> SharedTerrain {
    let rows = "\n***********\n*....*....*\n*....*....*\n*....*....*\n*....*....*\n***********\n";
    let mut big = String::from("\n");
    for row in rows.trim().lines() {
        let wide: String = row.chars().flat_map(|c| std::iter::repeat_n(c, 3)).collect();
        for _ in 0..3 {
            big.push_str(&wide);
            big.push('\n');
        }
    }
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>{big}</CharMap></Asset></XnaContent>"#
    );
    let grid = MapGrid::build(&MapData::parse(&xml).unwrap(), None);
    SharedTerrain(Arc::new(Terrain::from_grid(&grid, 1.0)))
}

/// A weapon at the car's middle.
pub fn weapon(kind: Kind, options: Options) -> Weapon {
    Weapon::new(kind, options, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1))
}

/// The player's car at the origin with `gun`; one update later the Smart
/// scheme has given it its assist and brain.
pub fn player(app: &mut App, gun: Option<Weapon>) -> Entity {
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            Position(Vec2::ZERO),
            Rotation::default(),
            LinearVelocity::default(),
            RigidBody::Dynamic,
            Team(0),
            Health::full(100),
            AutoAimVisible(true),
            CarRadius(1.0),
        ))
        .id();
    if let Some(gun) = gun {
        app.world_mut().entity_mut(car).insert(gun);
    }
    app.update();
    car
}

/// A car of `team` at `at`, as the assist sees one.
pub fn car_at(app: &mut App, team: u8, at: Vec2) -> Entity {
    app.world_mut().spawn((Team(team), Position(at), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id()
}

pub fn command(app: &mut App, car: Entity, command: PlayerCommand) {
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command });
}

pub fn intent(app: &App, car: Entity) -> PlayerIntent {
    *app.world().get::<PlayerIntent>(car).unwrap()
}

pub fn assist(app: &App, car: Entity) -> Assist {
    app.world().get::<Assist>(car).unwrap().clone()
}

pub fn brain(app: &App, car: Entity) -> AiBlackboard {
    app.world().get::<AiBlackboard>(car).unwrap().clone()
}

/// The gun points at `angle` (world radians).
pub fn point(app: &mut App, car: Entity, angle: f32) {
    app.world_mut().get_mut::<Weapon>(car).unwrap().direction = angle;
}

/// What the gun has seen since the last call.
pub fn seen(app: &mut App) -> Vec<Seen> {
    std::mem::take(&mut app.world_mut().resource_mut::<Gun>().0)
}

/// `n` frames; what the gun saw in them.
pub fn run(app: &mut App, n: usize) -> Vec<Seen> {
    seen(app);
    for _ in 0..n {
        app.update();
    }
    seen(app)
}
