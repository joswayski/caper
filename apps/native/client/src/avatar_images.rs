//! The 800 bundled mascots: 100 designs (`shared/avatars/characters.json`,
//! exported by scripts/generate-avatar-vectors.mjs) in eight hues each. Each
//! SVG is rebuilt to the same text as web's `/images/avatars/v3/{id}.svg` and
//! `/images/branding/v1/{id}.svg`, so every client draws identical artwork.
use serde::Deserialize;
use std::sync::OnceLock;

/// Persisted avatar IDs are `hue * 100 + design`, 0–799; never reorder them.
pub const COUNT: usize = 800;

#[derive(Deserialize)]
struct Layer {
    d: String,
    x: serde_json::Number,
    y: serde_json::Number,
    fills: [String; 8],
}

fn characters() -> &'static [Vec<Layer>] {
    static CHARACTERS: OnceLock<Vec<Vec<Layer>>> = OnceLock::new();
    CHARACTERS.get_or_init(|| {
        serde_json::from_slice(include_bytes!("../../../../shared/avatars/characters.json"))
            .expect("embedded avatar designs are valid")
    })
}

const HEADER: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 256 256\" width=\"256\" height=\"256\">\n";

/// Appends `index`'s layers as SVG paths into `out`, from `first` (1 skips the background tile).
fn write_paths(out: &mut String, index: usize, first: usize) -> Option<()> {
    use std::fmt::Write as _;
    let layers = characters().get(index % 100).filter(|_| index < COUNT)?;
    let hue = index / 100;
    for (offset, l) in layers[first..].iter().enumerate() {
        if offset > 0 {
            out.push('\n');
        }
        let _ = write!(
            out,
            "<path d=\"{}\" fill=\"{}\" transform=\"translate({},{})\"/>",
            l.d, l.fills[hue], l.x, l.y
        );
    }
    Some(())
}

/// Avatar `index` (0–799): its tile and character in a circle.
pub fn svg(index: usize) -> Option<String> {
    let mut out = String::with_capacity(4096);
    out.push_str(HEADER);
    out.push_str("<defs><clipPath id=\"crop\"><path d=\"M128 0A128 128 0 1 1 128 256A128 128 0 1 1 128 0Z\"/></clipPath></defs><g clip-path=\"url(#crop)\">\n");
    write_paths(&mut out, index, 0)?;
    out.push_str("\n</g></svg>\n");
    Some(out)
}

/// Avatar `index`'s character alone, without its tile or circle, for in-app branding.
pub fn branding(index: usize) -> Option<String> {
    let mut out = String::with_capacity(4096);
    out.push_str(HEADER);
    write_paths(&mut out, index, 1)?;
    out.push_str("\n</svg>\n");
    Some(out)
}

/// Drawn over the mascot in Edit profile while there is no custom picture.
pub const CHANGE_ME: &[u8] = include_bytes!("../../../web/public/images/avatars/change-me.svg");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilds_the_exact_web_artwork_for_every_id() {
        let web = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/public/images");
        // A Windows checkout may give the web files CRLF line endings.
        let read = |path: String| std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        for index in 0..COUNT {
            let avatar = read(format!("{web}/avatars/v3/{index}.svg"));
            assert_eq!(
                svg(index).as_deref(),
                Some(avatar.as_str()),
                "avatar {index}"
            );
            let art = read(format!("{web}/branding/v1/{index}.svg"));
            assert_eq!(
                branding(index).as_deref(),
                Some(art.as_str()),
                "branding {index}"
            );
        }
        assert_eq!((svg(COUNT), branding(COUNT)), (None, None));
    }
}
