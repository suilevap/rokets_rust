//! How much each end of a goal counts against it (`ai::planner::fails_for`).

use tilerider::ai::OrderOutcome;
use tilerider::ai::planner::{GoalEnd, fails_for};

#[test]
fn a_death_gives_the_goal_up_at_once() {
    assert_eq!(fails_for(GoalEnd::Death, 3), 3);
    assert_eq!(fails_for(GoalEnd::Death, 5), 5);
}

#[test]
fn a_failed_try_counts_once() {
    for outcome in [OrderOutcome::Done, OrderOutcome::Failed, OrderOutcome::TimedOut] {
        assert_eq!(fails_for(GoalEnd::Order(outcome), 3), 1, "{outcome:?}");
    }
}

#[test]
fn an_order_taken_away_does_not_count() {
    for outcome in [OrderOutcome::Cleared, OrderOutcome::Gone, OrderOutcome::Superseded, OrderOutcome::Cancelled] {
        assert_eq!(fails_for(GoalEnd::Order(outcome), 3), 0, "{outcome:?}");
    }
}
