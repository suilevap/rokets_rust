use super::*;

#[test]
fn secondary_glints_are_bounded_and_keep_complete_quads() {
    let mut q = Quads::default();
    for _ in 0..LIMIT + 20 {
        glint(&mut q, Vec2::ZERO, Vec2::X, 0.3, [1.; 4]);
    }
    assert_eq!(q.positions.len(), LIMIT * 4);
    assert_eq!(q.uvs.len(), q.positions.len());
    assert_eq!(q.colors.len(), q.positions.len());
}

#[test]
fn bursts_use_the_original_particles_without_drawing_from_the_pool() {
    let mut pool = Particles::default();
    pool.add(&styles::BOOM_FIRE, Vec2::new(1., 3.), 0., 0.);
    pool.add(&styles::EXHAUST, Vec2::new(2., 1.), 0., 0.);
    let before: Vec<_> = pool.iter().copied().collect();
    let mut q = Quads::default();
    for p in pool.iter() {
        burst(&mut q, p, 1.0);
    }
    assert!(q.positions.len() > 4 * before.len());
    assert_eq!(pool.iter().copied().collect::<Vec<_>>(), before);
}

#[test]
fn motion_leaves_a_wake_but_teleporting_clears_it() {
    let mut a = Accents::default();
    let body = CastsShadow {
        size: Vec2::new(1.5, 0.8),
    };
    let mut drive_to = |x| {
        let car = Transform::from_xyz(x, 0., 0.);
        a.quads = default();
        a.drive(1.0 / 60.0, Some((Entity::PLACEHOLDER, &car, &body)));
        a.quads.positions.len()
    };
    assert_eq!(drive_to(0.), 0);
    assert!(drive_to(1.) > 0);
    assert_eq!(drive_to(90.), 0);
    assert_eq!(drive_to(90.), 0);
}
