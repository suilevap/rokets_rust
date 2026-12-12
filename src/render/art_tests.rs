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
