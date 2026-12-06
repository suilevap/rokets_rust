//! Where a car will be: its own driving model ([`super::drive`]) run ahead
//! for a held stick, with the body integrated as the physics would.
//!
//! New in the port (the C# game's AI never looked ahead through its car's
//! handling). It is what local avoidance (`ai::avoid`) tries its sticks
//! against: the buggy slides and turns slowly at speed, so a stick that
//! points away from a bomb can still carry the car into it, and only the
//! car's own model says which ones do.
//!
//! The integration is the physics engine's in outline: the drive's
//! velocities, then its forces (linear and, about the centre, angular), then
//! damping (`v / (1 + dt × damping)`), then the position. It knows nothing
//! of walls or other bodies; callers check what the path crosses.

use bevy::math::Vec2;

use super::drive::{Body, DriveParams, DriveState, STEP_SECONDS, drive_step};

/// What the prediction needs of a car.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarModel {
    pub params: DriveParams,
    /// The drive's state now (its turning speed carries over).
    pub drive: DriveState,
    pub mass: f32,
    /// About the centre.
    pub inertia: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub max_angular_velocity: f32,
}

/// A car's place and motion, world units and radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub pos: Vec2,
    pub angle: f32,
    pub velocity: Vec2,
    pub angular_velocity: f32,
}

/// Runs the car `steps` drive steps (60 a second) with `stick` held, calling
/// `visit` with each pose after the step; it stops early when `visit`
/// returns false. Returns the last pose.
pub fn simulate(model: &CarModel, start: Pose, stick: Vec2, steps: usize, mut visit: impl FnMut(usize, Pose) -> bool) -> Pose {
    let dt = STEP_SECONDS;
    let mut drive = model.drive;
    let mut pose = start;
    for i in 0..steps {
        let out = drive_step(
            &model.params,
            &mut drive,
            Body { angle: pose.angle, velocity: pose.velocity, angular_velocity: pose.angular_velocity },
            stick,
        );
        let mut v = out.velocity;
        let mut w = out.angular_velocity.clamp(-model.max_angular_velocity, model.max_angular_velocity);
        let rotate = Vec2::from_angle(pose.angle);
        for f in &out.forces {
            v += f.force / model.mass * dt;
            let arm = rotate.rotate(f.local_point);
            if model.inertia > 0.0 {
                w += arm.perp_dot(f.force) / model.inertia * dt;
            }
        }
        v /= 1.0 + dt * model.linear_damping;
        w /= 1.0 + dt * model.angular_damping;
        pose = Pose { pos: pose.pos + v * dt, angle: pose.angle + w * dt, velocity: v, angular_velocity: w };
        if !visit(i, pose) {
            break;
        }
    }
    pose
}
