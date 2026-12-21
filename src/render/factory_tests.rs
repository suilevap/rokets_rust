use super::*;

#[test]
fn motion_bounds_include_a_single_blade_tip_after_a_full_turn() {
    // Only one triangle may end up on the far side of a region seam.
    // Its resting position alone gives a very small bounding box.
    let pivot = Vec3::new(16., -32., 1.);
    for kind in [COOLER, IMPELLER] {
        let mut mesh = MeshBuilder::default();
        for offset in [Vec2::X, Vec2::new(3., 4.), Vec2::Y] {
            mesh.moving(pivot + offset.extend(0.), Vec3::Z, BLUE, offset, kind);
        }
        mesh.triangle(0, 1, 2);
        let bounds = motion_bounds(&mesh.build());
        assert_eq!(Vec3::from(bounds.center), pivot);
        assert_eq!(Vec3::from(bounds.half_extents), Vec3::new(5., 5., 0.));
    }
}

#[test]
fn bounds_cover_the_highest_piston_and_both_edges_of_a_discharge() {
    let frame = Frame {
        origin: Vec3::new(14., -10., 2.),
        axis: Vec2::X,
    };
    let half = Vec2::new(2., 0.8);
    let mut mesh = MeshBuilder::default();
    pumps(&mut mesh, frame, half, 0.6);
    let roof = motion_bounds(&mesh.build()).max().z;
    assert!((roof - (2. + 1.25 + 0.85)).abs() < 0.0001);

    let mut mesh = MeshBuilder::default();
    substation(&mut mesh, frame, half, 0.4);
    let mesh = mesh.build();
    let bounds = motion_bounds(&mesh);
    let Some(VertexAttributeValues::Float32x4(paint)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
    else {
        panic!("motion selectors")
    };
    let Some(VertexAttributeValues::Float32x2(data)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("terminal coordinates")
    };
    let arc: Vec<_> = paint
        .iter()
        .zip(data)
        .filter_map(|(c, uv)| (c[3] == ARC).then_some(*uv))
        .collect();
    assert_eq!(arc.first().unwrap()[0], 0.);
    assert_eq!(arc.last().unwrap()[0], 1.);
    assert!(arc.chunks_exact(2).all(|pair| pair[0] == pair[1]));
    assert!(arc.iter().all(|p| p[1] == arc[0][1]));
    assert!(bounds.max().z >= frame.origin.z + 1.55 + 0.4 + 0.02 + 0.31 + 0.195);
}
