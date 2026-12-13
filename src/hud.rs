//! Compact instrument strip. F3 adds controls and rendering diagnostics. `R` restarts the map;
//! `N` skips to the next one.
//! The frame rate is also logged every few seconds, to compare builds.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;

use crate::controls::ActiveScheme;
use crate::game::{ChangeMap, CurrentMapName, GameState};
use crate::pickups::CoinCount;
use crate::triggers::LevelEnd;

#[derive(Component)]
struct InstrumentStrip;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
            app.add_plugins(FrameTimeDiagnosticsPlugin::default());
        }
        app.add_systems(OnEnter(GameState::Playing), spawn_text)
            .add_systems(Update, (update_text, map_keys).run_if(in_state(GameState::Playing)))
            .add_systems(Update, log_frame_rate);
    }
}

fn spawn_text(mut commands: Commands) {
    commands.spawn((
        InstrumentStrip,
        crate::game::MapEntity,
        GlobalZIndex(79),
        Pickable::IGNORE,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(13.0),
            ..default()
        },
        TextColor(Color::srgb(0.98, 0.91, 0.76)),
        BackgroundColor(Color::srgba(0.018, 0.053, 0.065, 0.86)),
        BorderColor::all(Color::srgb(0.27, 0.83, 0.76)),
        Node {
            position_type: PositionType::Absolute,
            // At the bottom: the player's HUD and the splashes' top
            // layers are at the top, scaled with the window.
            max_width: Val::Percent(94.0),
            padding: UiRect::axes(Val::Px(9.0), Val::Px(5.0)),
            border: UiRect::left(Val::Px(2.0)),
            bottom: Val::Px(16.0),
            left: Val::Px(8.0),
            ..default()
        },
    ));
}

/// Smoothed frames per second and milliseconds per frame.
fn frame_rate(diagnostics: &DiagnosticsStore) -> Option<(f64, f64)> {
    let fps = diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS)?.smoothed()?;
    let ms = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)?.smoothed()?;
    Some((fps, ms))
}

/// Every five seconds of real time, the frame rate to the log.
fn log_frame_rate(time: Res<Time<Real>>, diagnostics: Res<DiagnosticsStore>, mut last: Local<f32>) {
    let now = time.elapsed_secs();
    if now - *last < 5.0 {
        return;
    }
    *last = now;
    if let Some((fps, ms)) = frame_rate(&diagnostics) {
        info!("{fps:.1} fps, {ms:.1} ms a frame");
    }
}

fn update_text(
    diagnostics: Res<DiagnosticsStore>,
    (boost, map, flash): (
        Res<crate::render::additive_light::GlowBoost>,
        Option<Res<crate::game::LoadedMap>>,
        Res<crate::render::particles::FlashBoost>,
    ),
    name: Res<CurrentMapName>,
    coins: Res<CoinCount>,
    (scheme, keys, mut debug): (Res<ActiveScheme>, Res<ButtonInput<KeyCode>>, Local<bool>),
    (end, respawn): (Res<LevelEnd>, Res<crate::game_mode::Respawn>),
    mut text: Query<&mut Text, With<InstrumentStrip>>,
) {
    let done = if end.timer.is_some() { "\nLEVEL COMPLETE" } else { "" };
    if keys.just_pressed(KeyCode::F3) {
        *debug = !*debug;
    }
    let mut s = format!("{}   /   GEARS {} / {}", name.0, coins.collected, coins.total);
    if respawn.point.is_some() {
        s.push_str(&format!("   LIVES {}", respawn.lives.max(0)));
    }
    s.push_str(done);
    if *debug {
        s.push_str(&format!("\n{:?}   R restart   N next   flash {:.2}", *scheme, flash.0));
        if map.is_some_and(|m| m.light.additive.is_some()) {
            s.push_str(&format!("  glow {:.2}", boost.0));
        }
        if let Some((fps, ms)) = frame_rate(&diagnostics) {
            s.push_str(&format!("  {fps:.0} fps {ms:.1} ms"));
        }
    }
    for mut t in &mut text {
        if t.0 != s {
            t.0 = s.clone();
        }
    }
}

fn map_keys(keys: Res<ButtonInput<KeyCode>>, mut change: MessageWriter<ChangeMap>) {
    if keys.just_pressed(KeyCode::KeyR) {
        change.write(ChangeMap::Restart);
    }
    if keys.just_pressed(KeyCode::KeyN) {
        change.write(ChangeMap::Next);
    }
}
