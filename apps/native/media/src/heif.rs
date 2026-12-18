//! HEIC and AVIF stills: the HEIF container (ISO/IEC 23008-12), its primary
//! item (one coded picture or a grid of tiles, as iPhones save photos), and
//! the item's crop (`clap`), turn (`irot`) and mirror (`imir`), applied in
//! the order the file lists them. Tiles decode in parallel.

use rayon::prelude::*;

use crate::picture::{Color, Frame};

/// Decoded stills larger than this many pixels are refused (16384×16384).
const MAX_PIXELS: usize = 16_384 * 16_384;
/// Grids with more tiles than this are refused.
const MAX_TILES: usize = 4096;

#[derive(Debug)]
pub struct Still {
    pub frame: Frame,
    /// Display P3 primaries, from the colour box or the coded picture.
    pub display_p3: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Property {
    Hvcc {
        nals: Vec<Vec<u8>>,
        length_size: usize,
    },
    Av1c(Vec<u8>),
    Size(u32, u32),
    Nclx(Color),
    Rotate(u8),
    Mirror(u8),
    Crop([i64; 8]),
    Other,
}

#[derive(Default, Debug)]
struct Item {
    kind: [u8; 4],
    /// Indices into the property list.
    properties: Vec<usize>,
    construction: u8,
    base_offset: u64,
    extents: Vec<(u64, u64)>,
    /// `dimg` references: the grid's tiles, in order.
    tiles: Vec<u32>,
}

#[derive(Default, Debug)]
struct Meta {
    primary: Option<u32>,
    items: std::collections::BTreeMap<u32, Item>,
    properties: Vec<Property>,
    idat: (usize, usize),
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let slice = self.data.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(slice)
    }

    fn uint(&mut self, size: usize) -> Option<u64> {
        Some(
            self.bytes(size)?
                .iter()
                .fold(0_u64, |total, byte| (total << 8) | u64::from(*byte)),
        )
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(self.uint(2)? as u16)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(self.uint(4)? as u32)
    }

    fn fourcc(&mut self) -> Option<[u8; 4]> {
        self.bytes(4)?.try_into().ok()
    }

    fn remaining(&self) -> &'a [u8] {
        &self.data[self.at.min(self.data.len())..]
    }
}

/// The child boxes of `data` as (type, payload, payload offset in `data`).
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8], usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let mut reader = Reader::new(&data[at..]);
        let (Some(size), Some(kind)) = (reader.u32(), reader.fourcc()) else {
            break;
        };
        let (size, header) = match size {
            1 => match reader.uint(8) {
                Some(size) => (size as usize, 16),
                None => break,
            },
            0 => (data.len() - at, 8),
            size => (size as usize, 8),
        };
        if size < header || at + size > data.len() {
            break;
        }
        found.push((kind, &data[at + header..at + size], at + header));
        at += size;
    }
    found
}

fn parse_meta(file: &[u8]) -> Option<Meta> {
    let (_, meta, meta_at) = boxes(file).into_iter().find(|(kind, ..)| kind == b"meta")?;
    // A full box: version and flags first.
    let body = meta.get(4..)?;
    let body_at = meta_at + 4;
    let mut parsed = Meta::default();
    for (kind, payload, at) in boxes(body) {
        let mut reader = Reader::new(payload);
        match &kind {
            b"pitm" => {
                let version = reader.u8()?;
                reader.bytes(3)?;
                parsed.primary = Some(if version == 0 {
                    u32::from(reader.u16()?)
                } else {
                    reader.u32()?
                });
            }
            b"iinf" => {
                let version = reader.u8()?;
                reader.bytes(3)?;
                reader.bytes(if version == 0 { 2 } else { 4 })?;
                for (kind, infe, _) in boxes(reader.remaining()) {
                    if &kind != b"infe" {
                        continue;
                    }
                    let mut infe = Reader::new(infe);
                    let version = infe.u8()?;
                    infe.bytes(3)?;
                    if version < 2 {
                        continue;
                    }
                    let id = if version == 2 {
                        u32::from(infe.u16()?)
                    } else {
                        infe.u32()?
                    };
                    infe.u16()?;
                    parsed.items.entry(id).or_default().kind = infe.fourcc()?;
                }
            }
            b"iloc" => parse_iloc(&mut reader, &mut parsed)?,
            b"iref" => {
                let version = reader.u8()?;
                reader.bytes(3)?;
                let size = if version == 0 { 2 } else { 4 };
                for (kind, reference, _) in boxes(reader.remaining()) {
                    let mut reference = Reader::new(reference);
                    let from = reference.uint(size)? as u32;
                    let count = reference.u16()?;
                    let to: Option<Vec<u32>> = (0..count)
                        .map(|_| reference.uint(size).map(|id| id as u32))
                        .collect();
                    if &kind == b"dimg" {
                        parsed.items.entry(from).or_default().tiles = to?;
                    }
                }
            }
            b"iprp" => {
                for (kind, child, _) in boxes(payload) {
                    match &kind {
                        b"ipco" => {
                            parsed.properties = boxes(child)
                                .into_iter()
                                .map(|(kind, body, _)| property(&kind, body))
                                .collect();
                        }
                        b"ipma" => parse_ipma(child, &mut parsed)?,
                        _ => {}
                    }
                }
            }
            b"idat" => parsed.idat = (body_at + at, payload.len()),
            _ => {}
        }
    }
    Some(parsed)
}

fn parse_iloc(reader: &mut Reader, meta: &mut Meta) -> Option<()> {
    let version = reader.u8()?;
    reader.bytes(3)?;
    let sizes = reader.u16()?;
    let offset_size = usize::from(sizes >> 12);
    let length_size = usize::from((sizes >> 8) & 15);
    let base_size = usize::from((sizes >> 4) & 15);
    let index_size = if version > 0 {
        usize::from(sizes & 15)
    } else {
        0
    };
    let count = if version < 2 {
        u32::from(reader.u16()?)
    } else {
        reader.u32()?
    };
    for _ in 0..count {
        let id = if version < 2 {
            u32::from(reader.u16()?)
        } else {
            reader.u32()?
        };
        let construction = if version > 0 {
            (reader.u16()? & 15) as u8
        } else {
            0
        };
        reader.u16()?;
        let base_offset = reader.uint(base_size)?;
        let extents = reader.u16()?;
        let mut list = Vec::new();
        for _ in 0..extents {
            reader.uint(index_size)?;
            let offset = reader.uint(offset_size)?;
            let length = reader.uint(length_size)?;
            list.push((offset, length));
        }
        let item = meta.items.entry(id).or_default();
        item.construction = construction;
        item.base_offset = base_offset;
        item.extents = list;
    }
    Some(())
}

fn parse_ipma(data: &[u8], meta: &mut Meta) -> Option<()> {
    let mut reader = Reader::new(data);
    let version = reader.u8()?;
    let flags = reader.uint(3)?;
    let count = reader.u32()?;
    for _ in 0..count {
        let id = if version < 1 {
            u32::from(reader.u16()?)
        } else {
            reader.u32()?
        };
        let associations = reader.u8()?;
        let mut indices = Vec::new();
        for _ in 0..associations {
            let index = if flags & 1 != 0 {
                usize::from(reader.u16()? & 0x7fff)
            } else {
                usize::from(reader.u8()? & 0x7f)
            };
            // 1-based; 0 means none.
            if index > 0 {
                indices.push(index - 1);
            }
        }
        meta.items.entry(id).or_default().properties = indices;
    }
    Some(())
}

fn property(kind: &[u8; 4], body: &[u8]) -> Property {
    let mut reader = Reader::new(body);
    let parsed = match kind {
        b"hvcC" => hvcc(body),
        b"av1C" => body.get(4..).map(|obus| Property::Av1c(obus.to_vec())),
        b"ispe" => (|| {
            reader.bytes(4)?;
            Some(Property::Size(reader.u32()?, reader.u32()?))
        })(),
        b"colr" => (|| {
            if &reader.fourcc()? != b"nclx" {
                return Some(Property::Other);
            }
            let code = |value: u16| u8::try_from(value).unwrap_or(2);
            Some(Property::Nclx(Color {
                primaries: code(reader.u16()?),
                transfer: code(reader.u16()?),
                matrix: code(reader.u16()?),
                full_range: reader.u8()? & 0x80 != 0,
            }))
        })(),
        b"irot" => reader.u8().map(|angle| Property::Rotate(angle & 3)),
        b"imir" => reader.u8().map(|axis| Property::Mirror(axis & 1)),
        b"clap" => (|| {
            let mut values = [0_i64; 8];
            for (index, value) in values.iter_mut().enumerate() {
                let raw = reader.u32()?;
                // Offsets (fields 4 and 6) are signed.
                *value = if index == 4 || index == 6 {
                    i64::from(raw as i32)
                } else {
                    i64::from(raw)
                };
            }
            Some(Property::Crop(values))
        })(),
        _ => Some(Property::Other),
    };
    parsed.unwrap_or(Property::Other)
}

/// An HEVCDecoderConfigurationRecord's parameter sets.
fn hvcc(body: &[u8]) -> Option<Property> {
    let mut reader = Reader::new(body);
    reader.bytes(21)?;
    let length_size = usize::from(reader.u8()? & 3) + 1;
    let arrays = reader.u8()?;
    let mut nals = Vec::new();
    for _ in 0..arrays {
        reader.u8()?;
        let count = reader.u16()?;
        for _ in 0..count {
            let length = usize::from(reader.u16()?);
            nals.push(reader.bytes(length)?.to_vec());
        }
    }
    Some(Property::Hvcc { nals, length_size })
}

impl Meta {
    fn item_data(&self, file: &[u8], item: &Item) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        for &(offset, length) in &item.extents {
            let start = usize::try_from(item.base_offset.checked_add(offset)?).ok()?;
            let source: &[u8] = match item.construction {
                0 => file,
                1 => file.get(self.idat.0..self.idat.0 + self.idat.1)?,
                _ => return None,
            };
            let end = if length == 0 {
                source.len()
            } else {
                start.checked_add(usize::try_from(length).ok()?)?
            };
            data.extend_from_slice(source.get(start..end)?);
        }
        Some(data)
    }

    fn properties<'a>(&'a self, item: &'a Item) -> impl Iterator<Item = &'a Property> + 'a {
        item.properties
            .iter()
            .filter_map(|index| self.properties.get(*index))
    }

    /// One coded picture (an `hvc1` or `av01` item).
    fn decode_coded(&self, file: &[u8], id: u32, threads: usize) -> Option<Frame> {
        let item = self.items.get(&id)?;
        let data = self.item_data(file, item)?;
        match &item.kind {
            b"hvc1" => {
                let Some(Property::Hvcc { nals, length_size }) = self
                    .properties(item)
                    .find(|property| matches!(property, Property::Hvcc { .. }))
                else {
                    return None;
                };
                let mut decoder = crate::hevc::Hevc::new(threads)?;
                for nal in nals {
                    decoder.push_nal(nal, 0);
                }
                decoder.push_length_prefixed(&data, *length_size, 0);
                decoder.end_frame();
                decoder.flush();
                decoder.decode().into_iter().next()
            }
            b"av01" => {
                let mut decoder = crate::av1::Av1::new(threads.max(1))?;
                let config = self.properties(item).find_map(|property| match property {
                    Property::Av1c(obus) => Some(obus.clone()),
                    _ => None,
                });
                let mut unit = config.unwrap_or_default();
                unit.extend_from_slice(&data);
                let mut frames = decoder.decode(&unit, 0);
                frames.extend(decoder.finish());
                frames.into_iter().next()
            }
            _ => None,
        }
    }

    fn decode_grid(&self, file: &[u8], item: &Item) -> Option<Frame> {
        let data = self.item_data(file, item)?;
        let mut reader = Reader::new(&data);
        reader.u8()?;
        let flags = reader.u8()?;
        let rows = usize::from(reader.u8()?) + 1;
        let columns = usize::from(reader.u8()?) + 1;
        let size = if flags & 1 != 0 { 4 } else { 2 };
        let width = reader.uint(size)? as usize;
        let height = reader.uint(size)? as usize;
        if item.tiles.len() < rows * columns
            || rows * columns > MAX_TILES
            || width == 0
            || height == 0
            || width.checked_mul(height)? > MAX_PIXELS
        {
            return None;
        }
        let tiles: Vec<Frame> = item.tiles[..rows * columns]
            .par_iter()
            .map(|id| self.decode_coded(file, *id, 0))
            .collect::<Option<_>>()?;
        let first = tiles.first()?;
        let (tile_width, tile_height) = (first.width, first.height);
        let mut canvas = Frame::black(width, height, first.depth, first.color);
        for (index, tile) in tiles.iter().enumerate() {
            if tile.depth != first.depth {
                return None;
            }
            canvas.paste(
                tile,
                (index % columns) * tile_width,
                (index / columns) * tile_height,
            );
        }
        Some(canvas)
    }
}

/// Decodes the primary item upright. `None` for anything else, damaged or
/// too large.
pub fn decode(file: &[u8]) -> Option<Still> {
    let meta = parse_meta(file)?;
    let primary = meta.primary?;
    let item = meta.items.get(&primary)?;
    if let Some(Property::Size(width, height)) = meta
        .properties(item)
        .find(|property| matches!(property, Property::Size(..)))
        && (*width as usize).checked_mul(*height as usize)? > MAX_PIXELS
    {
        return None;
    }
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let mut frame = match &item.kind {
        b"grid" => meta.decode_grid(file, item)?,
        _ => meta.decode_coded(file, primary, threads)?,
    };
    if frame.width * frame.height > MAX_PIXELS {
        return None;
    }
    // The container's colour box overrides the coded picture's.
    if let Some(Property::Nclx(color)) = meta
        .properties(item)
        .find(|property| matches!(property, Property::Nclx(_)))
    {
        frame.color = *color;
    }
    for property in meta.properties(item) {
        frame = match property {
            Property::Crop(values) => clean_aperture(&frame, values)?,
            // Anticlockwise quarter turns.
            Property::Rotate(turns) => frame.rotate((4 - u16::from(*turns)) % 4 * 90),
            // Axis 0 is vertical: left and right swap.
            Property::Mirror(axis) => frame.mirror(*axis == 0),
            _ => continue,
        };
    }
    let display_p3 = frame.color.display_p3();
    Some(Still { frame, display_p3 })
}

/// A `clap` crop: a centred clean aperture, its offsets from the centre.
fn clean_aperture(frame: &Frame, values: &[i64; 8]) -> Option<Frame> {
    let fraction = |numerator: i64, denominator: i64| {
        (denominator != 0).then(|| numerator as f64 / denominator as f64)
    };
    let width = fraction(values[0], values[1])?;
    let height = fraction(values[2], values[3])?;
    let horizontal = fraction(values[4], values[5])?;
    let vertical = fraction(values[6], values[7])?;
    let left = (horizontal + (frame.width as f64 - 1.0) / 2.0 - (width - 1.0) / 2.0).round();
    let top = (vertical + (frame.height as f64 - 1.0) / 2.0 - (height - 1.0) / 2.0).round();
    if left < 0.0 || top < 0.0 || width < 1.0 || height < 1.0 {
        return None;
    }
    Some(frame.crop(
        left as usize,
        top as usize,
        width.round() as usize,
        height.round() as usize,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iphone_grids_decode_upright() {
        // A 500x400 grid turned a quarter anticlockwise, tagged Display P3
        // (caper-client's fixture, from joswayski/ffmpeg-desktop).
        let file = include_bytes!("../../client/tests/fixtures/iphone-grid.heic");
        let still = decode(file).unwrap();
        assert_eq!((still.frame.width, still.frame.height), (400, 500));
        assert!(still.display_p3);
        let rgb = still.frame.to_rgb(&[0, 1, 2]);
        // Upright, as libheif shows it: green, white / red, blue.
        for ((x, y), expected) in [
            ((50, 50), [0, 1, 0]),
            ((350, 50), [1, 1, 1]),
            ((50, 450), [1, 0, 0]),
            ((350, 450), [0, 0, 1]),
        ] {
            let at = (y * 400 + x) * 3;
            let pixel = &rgb[at..at + 3];
            assert!(
                pixel
                    .iter()
                    .zip(expected)
                    .all(|(value, high)| (*value > 150) == (high == 1)),
                "({x}, {y}): {pixel:?}"
            );
        }
    }

    #[test]
    fn damaged_files_are_refused() {
        let file = include_bytes!("../../client/tests/fixtures/iphone-grid.heic");
        assert!(decode(b"not a heif").is_none());
        assert!(decode(&file[..file.len() / 2]).is_none());
        let mut flipped = file.to_vec();
        let end = flipped.len();
        flipped[end - 100..]
            .iter_mut()
            .for_each(|byte| *byte ^= 0x5a);
        // Corrupt tile data decodes to something or nothing, never a crash.
        let _ = decode(&flipped);
    }

    #[test]
    fn clean_apertures_are_centred() {
        let frame = Frame::black(100, 60, 8, Color::default());
        // 50x30 at the centre, then shifted 10 right.
        let crop = clean_aperture(&frame, &[50, 1, 30, 1, 10, 1, 0, 1]).unwrap();
        assert_eq!((crop.width, crop.height), (50, 30));
        assert!(clean_aperture(&frame, &[50, 0, 30, 1, 0, 1, 0, 1]).is_none());
    }
}
