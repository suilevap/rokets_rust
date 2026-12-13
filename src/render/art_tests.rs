use super::PAINTINGS;
use std::fs::File;
use std::io::BufReader;

fn size(path: String) -> [u32; 2] {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()));
    let reader = decoder.read_info().unwrap();
    [reader.info().width, reader.info().height]
}

#[test]
fn paintings_preserve_map_and_vehicle_dimensions() {
    for (name, file) in PAINTINGS {
        let original = size(format!("assets/Sprites/{name}.png"));
        let painting = size(format!("src/render/{file}"));
        assert_eq!(painting, original.map(|v| 2 * v), "{name}");
    }
}

#[test]
fn every_picture_has_a_matching_painting_except_map_data_and_math_masks() {
    let root = std::path::Path::new("assets/Sprites");
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path != root.join("Maps") {
                    pending.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "png") {
                continue;
            }
            let name = path
                .strip_prefix(root)
                .unwrap()
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            let utility = name.starts_with("Gradient") || name == "WhitePixel";
            assert_eq!(
                super::density(&name),
                if utility { 1. } else { 2. },
                "{name}"
            );
        }
    }
}
