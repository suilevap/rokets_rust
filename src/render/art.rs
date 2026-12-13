//! Original double-resolution paint for world sprites. The game measures
//! vehicles, triggers and shadows in *logical* pixels (see sprite.rs).
use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::prelude::*;

macro_rules! paintings {
    ($($name:literal => $file:literal),* $(,)?) => {
        pub(super) fn register(app: &mut App) {
            $(embedded_asset!(app, $file);)*
        }

        /// Image and texels per logical pixel. No second HTTP request for
        /// the low-resolution original on web.
        pub(crate) fn load(server: &AssetServer, name: &str) -> (Handle<Image>, f32) {
            match name {
                $($name => (load_embedded_asset!(server, $file), 2.0),)*
                _ => (server.load(crate::assets::sprite_path(name)), 1.0),
            }
        }

        #[cfg(test)]
        const PAINTINGS: &[(&str, &str)] = &[$(($name, $file)),*];
    };
}

paintings! {
    "Particles/Spark" => "art/glint.png",
    "Particles/Smoke" => "art/vapour.png",
    "Particles/Explosion" => "art/plume.png",
    "Particles/firetrail" => "art/cinder.png",
    "Cars/SandBuggy/Base" => "art/dune.png",
    "Cars/SandBuggy/Body" => "art/dune-cab.png",
    "Cars/Buggy/Base" => "art/buggy.png",
    "Cars/Buggy/Body" => "art/buggy-cab.png",
    "Cars/Scout/Base" => "art/scout.png",
    "Cars/Scout/Body" => "art/scout-cab.png",
    "Cars/HoverScout/Base" => "art/hover.png",
    "Cars/HoverScout/Body" => "art/hover-cab.png",
    "Cars/SimpleBuggy/Base" => "art/simple.png",
    "Cars/Truck/Base" => "art/truck.png",
    "Cars/Truck/Body" => "art/truck-cab.png",
    "Cars/TurretStat/Base" => "art/turret.png",
    "Entities/Button" => "art/pressure.png",
    "Entities/ButtonPressed" => "art/pressure-down.png",
    "Entities/ButtonWithoutRelease" => "art/switch.png",
    "Entities/ButtonWithoutReleasePressed" => "art/switch-down.png",
    "Entities/GearStar" => "art/star.png",
    "Entities/CargoQuest" => "art/cargo.png",
    "Entities/DamagableBox" => "art/hazard.png",
    "Entities/HeavyBox" => "art/steel.png",
    "Entities/Accelerator" => "art/pad.png",
    "Entities/DoorBox" => "art/door.png",
    "Entities/DoorBoxNoArrow" => "art/blind.png",
    "Entities/DoorBoxNonLinkable" => "art/locked.png",
}

#[cfg(test)]
#[path = "art_tests.rs"]
mod tests;
