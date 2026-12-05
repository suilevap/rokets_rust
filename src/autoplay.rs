//! `--autoplay`: the AI player plays one map by itself and the run ends with a
//! one-line report.
//!
//! New in the port (`docs/plans/AI_COMPOSITION.md`, step 7). The planner
//! ([`crate::ai::planner`]) gives the player's car orders; this module only
//! watches the game and ends the run, so it needs no window to be looked at
//! (it works under `xvfb` with no `--screenshot`):
//!
//! ```text
//! AUTOPLAY map=Escort result=won secs=123.4 deaths=2 objectives=3/7
//! ```
//!
//! - `result=won`: the level ended (`NextMap`: [`LevelEnd`] shows "Level
//!   complete").
//! - `result=lost`: the map started again: the player was out of lives (or the
//!   map has no respawn point and the car was wrecked), or the map's own script
//!   restarted it (`RestartMap`).
//! - `result=timeout`: [`Autoplay::limit_secs`] game seconds passed.
//! - `result=error`: the map did not load.
//!
//! `secs` are game seconds of play (real time at normal speed; with
//! [`Autoplay::fast`] the game runs faster than the clock), `deaths` the
//! player's wrecks, `objectives` the gears collected of the map's. The line is
//! the only thing written to stdout. The run then exits.

use bevy::prelude::*;

use crate::controls::LocalPlayer;
use crate::explosion::Tough;
use crate::game::{ChangeMap, CurrentMapName, GameState};
use crate::game_mode::Wreck;
use crate::pickups::CoinCount;
use crate::triggers::LevelEnd;

/// How much faster than the clock `--autoplay-fast` runs the game.
pub const FAST_SPEED: f32 = 4.0;
/// `--autoplay-secs` when none is given, game seconds.
pub const DEFAULT_SECS: f32 = 300.0;

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Won,
    Lost,
    Timeout,
    Error,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Won => "won",
            Verdict::Lost => "lost",
            Verdict::Timeout => "timeout",
            Verdict::Error => "error",
        }
    }
}

/// The autoplay run's settings; the run is on while this exists.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Autoplay {
    /// The run ends as `timeout` after this many game seconds of play.
    pub limit_secs: f32,
    /// Run the game [`FAST_SPEED`] times faster than the clock.
    pub fast: bool,
    /// The player's car takes every blow (`--autoplay-mortal`); otherwise it
    /// is [`Tough`]: only a blow that could wreck it whole hurts it.
    pub mortal: bool,
}

impl Default for Autoplay {
    fn default() -> Self {
        Autoplay { limit_secs: DEFAULT_SECS, fast: false, mortal: false }
    }
}

/// What the run has seen.
#[derive(Resource, Debug, Default)]
struct Tally {
    secs: f32,
    deaths: u32,
    done: bool,
}

/// The report line.
pub fn report(map: &str, result: Verdict, secs: f32, deaths: u32, collected: u32, total: u32) -> String {
    format!("AUTOPLAY map={map} result={} secs={secs:.1} deaths={deaths} objectives={collected}/{total}", result.word())
}

/// What ends a run, from what the game shows: the level's end, the map
/// starting again, the clock. A win is looked at first (a level that ended is
/// won even if the same step wrecked the car).
pub fn verdict(level_ended: bool, restarted: bool, secs: f32, limit_secs: f32) -> Option<Verdict> {
    if level_ended {
        Some(Verdict::Won)
    } else if restarted {
        Some(Verdict::Lost)
    } else if secs >= limit_secs {
        Some(Verdict::Timeout)
    } else {
        None
    }
}

pub struct AutoplayPlugin;

impl Plugin for AutoplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Tally>()
            .add_systems(Startup, speed_up.run_if(resource_exists::<Autoplay>))
            .add_systems(Update, toughen.run_if(resource_exists::<Autoplay>))
            .add_systems(Update, watch.run_if(in_state(GameState::Playing)).run_if(resource_exists::<Autoplay>))
            .add_systems(OnEnter(GameState::Failed), failed.run_if(resource_exists::<Autoplay>));
    }
}

/// Makes every new player car [`Tough`] unless the run is `mortal`.
fn toughen(mut commands: Commands, autoplay: Res<Autoplay>, cars: Query<Entity, (With<LocalPlayer>, Without<Tough>)>) {
    if autoplay.mortal {
        return;
    }
    for car in &cars {
        commands.entity(car).insert(Tough);
    }
}

fn speed_up(autoplay: Res<Autoplay>, mut time: ResMut<Time<Virtual>>) {
    if autoplay.fast {
        time.set_relative_speed(FAST_SPEED);
    }
}

fn finish(tally: &mut Tally, exit: &mut MessageWriter<AppExit>, name: &str, result: Verdict, coins: &CoinCount) {
    if tally.done {
        return;
    }
    tally.done = true;
    println!("{}", report(name, result, tally.secs, tally.deaths, coins.collected, coins.total));
    exit.write(AppExit::Success);
}

#[allow(clippy::too_many_arguments)]
fn watch(
    time: Res<Time>,
    autoplay: Res<Autoplay>,
    name: Res<CurrentMapName>,
    coins: Res<CoinCount>,
    end: Res<LevelEnd>,
    mut changes: MessageReader<ChangeMap>,
    wrecks: Query<(), (Added<Wreck>, Without<LocalPlayer>)>,
    mut tally: ResMut<Tally>,
    mut exit: MessageWriter<AppExit>,
) {
    tally.secs += time.delta_secs();
    tally.deaths += wrecks.iter().count() as u32;
    let (mut next, mut restart) = (false, false);
    for change in changes.read() {
        match change {
            ChangeMap::Next => next = true,
            ChangeMap::Restart => restart = true,
        }
    }
    if let Some(result) = verdict(end.timer.is_some() || next, restart, tally.secs, autoplay.limit_secs) {
        finish(&mut tally, &mut exit, &name.0, result, &coins);
    }
}

fn failed(name: Res<CurrentMapName>, coins: Res<CoinCount>, mut tally: ResMut<Tally>, mut exit: MessageWriter<AppExit>) {
    finish(&mut tally, &mut exit, &name.0, Verdict::Error, &coins);
}
