use super::*;
use crate::content::map::MapData;
use bevy::mesh::VertexAttributeValues;

fn room(rows: &str) -> MapGrid {
    let map = MapData::parse(&format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>Deck</Name><Scale>64</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>#:#FFFFFFFF;.:#100000A0</CharMapDictionary>
        <CharMap>{rows}</CharMap></Asset></XnaContent>"#
    ))
    .unwrap();
    MapGrid::build(&map, None)
}

#[test]
fn corridors_share_one_surface_even_across_wall_bases() {
    let map = room("############\n............\n############");
    let mesh = surface(&map, 2.0).build();
    assert_eq!(mesh.count_vertices(), 4);
    assert!(halls(&map, 2.0).is_empty());
}

#[test]
fn voids_remain_open_and_the_trim_follows_bends() {
    let map = room("###.....\n..#.....\n..#.....\n..#.....\n..#.....");
    let mut mb = MeshBuilder::default();
    super::super::wall_outline::build(&map, 2.0, Some(&mut mb));
    let mesh = mb.build();
    let Some(VertexAttributeValues::Float32x3(points)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("positions")
    };
    assert!(points.iter().flatten().all(|n| n.is_finite()));
    assert!(
        points
            .iter()
            .any(|p| p[0].fract() != 0. && p[1].fract() != 0.)
    );
    let grid = room("...    ...\n...    ...");
    let deck = surface(&grid, 1.0).build();
    let Some(VertexAttributeValues::Float32x3(points)) = deck.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("positions")
    };
    assert_eq!(points.len(), 8);
    for q in points.chunks_exact(4) {
        assert!(q.iter().all(|p| p[0] <= 3.) || q.iter().all(|p| p[0] >= 7.));
    }
}

#[test]
fn inlays_fit_in_open_halls_and_stay_below_the_light_layer() {
    let grid = room(&["............"; 12].join("\n"));
    assert_eq!(halls(&grid, 2.).len(), 1);
    let mesh = surface(&grid, 2.).build();
    let Some(VertexAttributeValues::Float32x3(points)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("positions")
    };
    assert!(points.iter().all(|p| p[2] <= FLOOR_TOP));
    assert!(points.len() > 4);
}

#[test]
fn both_sides_of_a_sharp_bend_face_the_camera() {
    let path = [Vec2::ZERO, Vec2::X, Vec2::Y];
    for foot in [false, true] {
        let mut mesh = MeshBuilder::default();
        moulding(&mut mesh, &path, 1., 2., foot, &room("..."));
        let mesh = mesh.build();
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions")
        };
        let indices = mesh.indices().unwrap().iter().collect::<Vec<_>>();
        for tri in indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from_array(p[i]));
            assert!((b - a).cross(c - a).z > 0.);
        }
    }
}

#[test]
fn large_decks_keep_every_triangle_when_partitioned_for_culling() {
    let mut mesh = MeshBuilder::default();
    for i in 0..8192 {
        slab(
            &mut mesh,
            (i % 128, i % 128 + 1, i / 128),
            i / 128 + 1,
            1.0,
            &[],
        );
    }
    let parts = mesh.sections();
    assert!(parts.len() > 1);
    let mut seen = std::collections::HashSet::new();
    for section in parts {
        let Some(VertexAttributeValues::Float32x3(p)) = section.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions")
        };
        let indices = section.indices().unwrap().iter().collect::<Vec<_>>();
        for tri in indices.chunks_exact(3) {
            let coords = [tri[0], tri[1], tri[2]].map(|i| [p[i][0] as i32, p[i][1] as i32]);
            assert!(seen.insert(coords));
        }
    }
    assert_eq!(seen.len(), 2 * 8192);
}

#[test]
fn carved_backing_follows_the_mask_even_when_two_wells_cross_a_slab_boundary() {
    let mut mesh = MeshBuilder::default();
    let speakers = [(Vec2::new(5., -4.), 3.), (Vec2::new(17., -3.5), 3.5)];
    for span in [(1, 22, 0), (0, 21, 4)] {
        slab(&mut mesh, span, span.2 + 4, 1., &speakers);
    }
    let mesh = mesh.build();
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        panic!("positions")
    };
    let mut area = 0.;
    let mut lowered = 0.;
    let mut pieces = Vec::new();
    for q in p.chunks_exact(4) {
        let rect = Rect::new(q[0][0], q[0][1], q[2][0], q[2][1]);
        assert!(pieces.iter().all(|&other| rect.intersect(other).is_empty()));
        pieces.push(rect);
        let size = rect.width() * rect.height();
        area += size;
        if q[0][2] < FLOOR_TOP - 0.5 {
            assert!(speakers.iter().any(|&(centre, radius)| {
                q.iter()
                    .all(|p| centre.distance(Vec2::new(p[0], p[1])) < radius)
            }));
            lowered += size;
        }
    }
    let holes: f32 = speakers
        .iter()
        .map(|(_, r)| (2. * diaphragm::CUT * r).powi(2))
        .sum();
    assert!((area - 168.).abs() < 0.001);
    assert!((lowered - holes).abs() < 0.001);
}

#[test]
fn speaker_has_a_deep_cone_a_flush_lip_and_no_back_facing_or_collapsed_faces() {
    for radius in [2.5, 6.2] {
        let mut mesh = MeshBuilder::default();
        let centre = Vec2::new(39., -55.);
        diaphragm::build(&mut mesh, centre, radius);
        let mesh = mesh.build();
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions")
        };
        assert!(p.iter().any(|&[_, _, z]| z < FLOOR_TOP - 0.38));
        for &[x, y, z] in p {
            let distance = centre.distance(Vec2::new(x, y));
            assert!(distance <= radius + 0.0001);
            assert!(z <= FLOOR_TOP && z > FLOOR_TOP - 1.);
            if distance >= diaphragm::CUT * radius {
                assert!(z > FLOOR_TOP - 0.09);
            }
        }
        let indices = mesh.indices().unwrap().iter().collect::<Vec<_>>();
        for tri in indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from_array(p[i]));
            assert!((b - a).cross(c - a).z > 0.);
        }
    }
}

#[test]
fn illuminated_arch_and_factory_bevels_face_the_play_camera() {
    let mut mesh = MeshBuilder::default();
    let path = [Vec2::new(27., 0.), Vec2::ZERO];
    moulding(&mut mesh, &path, 2., 6., false, &room(&".".repeat(27)));
    let mesh = mesh.build();
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        panic!("positions")
    };
    let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("surfaces")
    };
    assert!(uv.contains(&foundry::LAMP));
    assert!(p.iter().any(|v| v[2] > 6.));
    assert!(p.iter().all(|v| v[2] > 0.));
    let indices = mesh.indices().unwrap().iter().collect::<Vec<_>>();
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from_array(p[i]));
        assert!((b - a).cross(c - a).z >= -1e-6);
    }
}

#[test]
fn full_width_floor_panels_do_not_expand_the_bounds_of_nearby_fittings() {
    let mut mesh = MeshBuilder::default();
    slab(&mut mesh, (0, 288, 0), 288, 1., &[]);
    // Hardware at both triangle centres would share the floor's full
    // bounds if it were grouped by centroid alone.
    for x in [96., 192.] {
        let origin = Vec3::new(x, -x, 1.);
        for j in 0..4096 {
            let p = origin + Vec3::Z * (j as f32 * 0.001);
            mesh.quad_linear(
                [p, p + Vec3::X, p + Vec3::X + Vec3::Y, p + Vec3::Y],
                WHITE,
                [foundry::METAL; 4],
            );
        }
    }
    let mut wide = 0;
    for section in mesh.sections() {
        let Some(VertexAttributeValues::Float32x3(p)) = section.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions")
        };
        let left = p.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min);
        let right = p.iter().map(|v| v[0]).fold(f32::NEG_INFINITY, f32::max);
        if right - left > 1. {
            assert!(p.iter().all(|v| v[2] < FLOOR_TOP));
            wide += 1;
        }
    }
    assert_eq!(wide, 1);
}

#[test]
fn electrical_pulses_cross_the_elbows_and_wrap_without_a_phase_jump() {
    let path = [
        Vec2::ZERO,
        Vec2::new(0., 6.),
        Vec2::splat(6.),
        Vec2::new(6., 0.),
        Vec2::ZERO,
    ];
    let mut mesh = MeshBuilder::default();
    moulding(
        &mut mesh,
        &path,
        2.,
        0.,
        true,
        &room(&["......"; 6].join("\n")),
    );
    let mesh = mesh.build();
    let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("surface selectors")
    };
    let mut phase = 0.;
    let pulse: Vec<_> = uv
        .iter()
        .filter_map(|&[u, s]| (s == foundry::BUS).then_some(u))
        .collect();
    assert!(pulse.len() > path.len() * 4);
    for q in pulse.chunks_exact(4) {
        assert_eq!([q[0], q[3]], [phase, phase]);
        assert_eq!(q[1], q[2]);
        assert!(q[1] > phase);
        phase = q[1];
    }
    assert!((phase - phase.round()).abs() < 0.00001);
}

#[test]
fn machinery_only_fills_the_wall_side_of_a_street_facing_bay() {
    use super::super::{
        factory,
        wave::{Part, Socket},
    };
    let part = Part {
        inlet: Socket::Closed,
        outlet: Socket::Closed,
    };
    let grid = room("...\n###\n...");
    let a = Vec2::new(0., -2.);
    let b = Vec2::new(6., -2.);
    let mut mesh = MeshBuilder::default();
    factory::build(&mut mesh, &grid, 2., b, a, 1., part);
    assert_eq!(mesh.build().count_vertices(), 0);

    let mut mesh = MeshBuilder::default();
    factory::build(&mut mesh, &grid, 2., a, b, 1., part);
    let mesh = mesh.build();
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        panic!("factory positions")
    };
    assert!(!p.is_empty());
    // Two opposing facades can share a cell. Only the glazing projects
    // towards the street, by less than the width of the outline.
    assert!(p.iter().all(|v| (-3.0..=-1.98).contains(&v[1])));
}
