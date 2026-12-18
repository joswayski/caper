//! Debugging: nodes MODEL NAMES_FILE SPEC STATE OUT — writes each named tensor as raw f32, concatenated.
fn floats(path: &str) -> Vec<f32> {
    std::fs::read(path)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let names: Vec<String> = std::fs::read_to_string(&a[2])
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let (spec, state) = (floats(&a[3]), floats(&a[4]));
    let out = caper_denoise::__intermediates(
        &std::fs::read(&a[1]).unwrap(),
        &names,
        &[("spec", &spec), ("state_in", &state)],
    )
    .unwrap();
    let bytes: Vec<u8> = out.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&a[5], bytes).unwrap();
    for (n, v) in names.iter().zip(&out) {
        println!("{}\t{}", n, v.len());
    }
}
