//! The autoplay's tough car (`explosion::Tough`): only a blow that could wreck
//! it whole hurts it, and `--autoplay-mortal` turns that off.

use tilerider::autoplay::Autoplay;
use tilerider::explosion::{lethal_by_design, takes_blow};

#[test]
fn a_blow_as_big_as_the_whole_health_is_meant_to_kill() {
    assert!(lethal_by_design(100, 100));
    assert!(lethal_by_design(250, 100));
    assert!(!lethal_by_design(99, 100));
    assert!(!lethal_by_design(1, 100));
}

#[test]
fn a_tough_car_takes_only_the_blows_meant_to_kill() {
    assert!(!takes_blow(true, 10, 100), "a gun's shot is shrugged off");
    assert!(!takes_blow(true, 99, 100), "even a heavy one short of the whole health");
    assert!(takes_blow(true, 100, 100), "a blast as big as the health kills");
    assert!(takes_blow(true, 500, 100), "a trap far bigger kills");
}

#[test]
fn every_other_car_takes_every_blow() {
    for damage in [0, 1, 10, 99, 100, 500] {
        assert!(takes_blow(false, damage, 100));
    }
}

#[test]
fn an_autoplay_run_is_tough_unless_asked_to_be_mortal() {
    assert!(!Autoplay::default().mortal);
}
