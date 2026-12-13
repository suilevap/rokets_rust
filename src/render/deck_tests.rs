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
        moulding(&mut mesh, &path, 1., 2., foot);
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
        slab(&mut mesh, (i % 128, i % 128 + 1, i / 128), i / 128 + 1, 1.0);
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
