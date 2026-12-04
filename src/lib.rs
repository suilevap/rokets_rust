//! TileRider in Rust and Bevy. See `ARCHITECTURE.md` for the layout.

pub mod actions;
pub mod ai;
pub mod animation;
pub mod assets;
pub mod assist;
pub mod autoplay;
pub mod boost;
pub mod button;
pub mod car;
pub mod content;
pub mod control_highlight;
pub mod controls;
pub mod door;
pub mod explosion;
pub mod feedback;
pub mod gadget;
pub mod game;
pub mod game_mode;
pub mod hint;
pub mod hud;
pub mod info;
pub mod light;
pub mod map;
pub mod markers;
pub mod menu;
pub mod particles;
pub mod pickups;
pub mod platform;
pub mod player_hud;
pub mod render;
pub mod script;
pub mod settings;
pub mod sound;
pub mod stamp;
pub mod splash;
pub mod stun;
pub mod teleport;
pub mod trigger_subscribers;
pub mod triggers;
pub mod units;
pub mod weapon;

use avian2d::prelude::*;
use bevy::prelude::*;

/// Everything the game adds to a Bevy app (with `DefaultPlugins` already added).
pub struct TileRiderPlugin {
    pub map: String,
}

impl Plugin for TileRiderPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(game::CurrentMapName(self.map.clone()))
            // The C# game stepped physics and the car at 60 Hz.
            .insert_resource(Time::<Fixed>::from_hz(60.0))
            .insert_resource(Gravity::ZERO)
            .add_plugins((
                PhysicsPlugins::default(),
                assets::ContentAssetsPlugin,
                game::GamePlugin,
                map::colliders::WallCollidersPlugin,
                render::RenderPlugin,
                controls::ControlsPlugin,
                car::CarPlugin,
                pickups::PickupsPlugin,
                (assist::AssistPlugin, assist::view::AssistViewPlugin, boost::BoostPlugin, explosion::ExplosionPlugin, game_mode::GameModePlugin, feedback::FeedbackPlugin, sound::SoundPlugin),
                map::spawn::MapEntitiesPlugin,
                render::spin::SpinPlugin,
                render::animate::AnimatePlugin,
                (triggers::TriggersPlugin, trigger_subscribers::TriggerSubscribersPlugin, actions::ActionsPlugin, door::DoorPlugin, button::ButtonPlugin, teleport::TeleportPlugin, platform::PlatformPlugin, info::InfoPlugin, markers::MarkersPlugin, gadget::GadgetPlugin, weapon::WeaponPlugin, stun::StunPlugin, ai::AiPlugin),
                (hud::HudPlugin, hint::HintPlugin, splash::SplashPlugin, control_highlight::ControlHighlightPlugin, player_hud::PlayerHudPlugin, stamp::StampPlugin, menu::MenuPlugin),
                (script::ScriptPlugin, autoplay::AutoplayPlugin),
            ));
    }
}
