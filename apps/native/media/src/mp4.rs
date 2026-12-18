//! Moves an MP4's index (`moov`) in front of its media data, as FFmpeg's
//! `+faststart` does, so a player can start before the whole file arrives.
//! Media Foundation's own option for this (`MOOV_BEFORE_MDAT`) misplaces the
//! media data when it moves it.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

struct Mp4Box {
    start: u64,
    size: u64,
    kind: [u8; 4],
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("MP4: {what}"))
}

fn top_level(file: &mut File, length: u64) -> io::Result<Vec<Mp4Box>> {
    let mut boxes = Vec::new();
    let mut at = 0;
    while at + 8 <= length {
        file.seek(SeekFrom::Start(at))?;
        let mut header = [0_u8; 16];
        file.read_exact(&mut header[..8])?;
        let mut size = u64::from(u32::from_be_bytes([
            header[0], header[1], header[2], header[3],
        ]));
        let kind = [header[4], header[5], header[6], header[7]];
        if size == 1 {
            file.read_exact(&mut header[8..])?;
            size = u64::from_be_bytes(header[8..].try_into().map_err(|_| invalid("size"))?);
        } else if size == 0 {
            size = length - at;
        }
        if size < 8 || at + size > length {
            return Err(invalid("box size"));
        }
        boxes.push(Mp4Box {
            start: at,
            size,
            kind,
        });
        at += size;
    }
    Ok(boxes)
}

/// Adds `shift` to every chunk offset (`stco`, `co64`) in `data`, a run of
/// boxes such as a whole `moov`.
fn shift_offsets(data: &mut [u8], shift: u64) -> io::Result<()> {
    let mut at = 0;
    while at + 8 <= data.len() {
        let size =
            u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
        let kind = [data[at + 4], data[at + 5], data[at + 6], data[at + 7]];
        if size < 8 || at + size > data.len() {
            return Err(invalid("box size"));
        }
        let body = &mut data[at + 8..at + size];
        match &kind {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => shift_offsets(body, shift)?,
            b"stco" | b"co64" => {
                let width = if &kind == b"co64" { 8 } else { 4 };
                let count = body
                    .get(4..8)
                    .map(|count| u32::from_be_bytes([count[0], count[1], count[2], count[3]]))
                    .ok_or_else(|| invalid("chunk count"))? as usize;
                let entries = body
                    .get_mut(8..8 + count * width)
                    .ok_or_else(|| invalid("chunk offsets"))?;
                for entry in entries.chunks_exact_mut(width) {
                    if width == 8 {
                        let offset = u64::from_be_bytes(entry.try_into().unwrap_or_default());
                        entry.copy_from_slice(&(offset + shift).to_be_bytes());
                    } else {
                        let offset =
                            u64::from(u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]))
                                + shift;
                        let offset = u32::try_from(offset).map_err(|_| invalid("offset"))?;
                        entry.copy_from_slice(&offset.to_be_bytes());
                    }
                }
            }
            _ => {}
        }
        at += size;
    }
    Ok(())
}

fn copy_range(file: &mut File, out: &mut impl Write, start: u64, end: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(start))?;
    let copied = io::copy(&mut file.take(end - start), out)?;
    if copied == end - start {
        Ok(())
    } else {
        Err(invalid("short read"))
    }
}

/// Writes `input` to `output` with its `moov` before its first `mdat`.
pub fn faststart(input: &Path, output: &Path) -> io::Result<()> {
    let mut file = File::open(input)?;
    let length = file.metadata()?.len();
    let boxes = top_level(&mut file, length)?;
    let moov = boxes
        .iter()
        .find(|item| &item.kind == b"moov")
        .ok_or_else(|| invalid("no moov"))?;
    let mdat = boxes
        .iter()
        .find(|item| &item.kind == b"mdat")
        .ok_or_else(|| invalid("no mdat"))?;
    let mut out = io::BufWriter::new(File::create(output)?);
    if moov.start < mdat.start {
        copy_range(&mut file, &mut out, 0, length)?;
        return out.flush();
    }
    let mut index = vec![0_u8; usize::try_from(moov.size).map_err(|_| invalid("moov"))?];
    file.seek(SeekFrom::Start(moov.start))?;
    file.read_exact(&mut index)?;
    // Everything from the first mdat to the moov moves down by its size.
    shift_offsets(&mut index, moov.size)?;
    copy_range(&mut file, &mut out, 0, mdat.start)?;
    out.write_all(&index)?;
    copy_range(&mut file, &mut out, mdat.start, moov.start)?;
    copy_range(&mut file, &mut out, moov.start + moov.size, length)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn chunk_table(kind: &[u8; 4], offsets: &[u64]) -> Vec<u8> {
        let mut body = vec![0, 0, 0, 0];
        body.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        for offset in offsets {
            if kind == b"co64" {
                body.extend_from_slice(&offset.to_be_bytes());
            } else {
                body.extend_from_slice(&(*offset as u32).to_be_bytes());
            }
        }
        mp4_box(kind, &body)
    }

    #[test]
    fn moves_the_index_first_and_keeps_chunks_pointing_at_their_data() {
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0");
        let samples = b"FIRSTsecondTHIRD";
        let mdat = mp4_box(b"mdat", samples);
        let first = (ftyp.len() + 8) as u64;
        // Two tracks: one with 32-bit offsets, one with 64-bit.
        let track = |table: Vec<u8>| {
            mp4_box(
                b"trak",
                &mp4_box(b"mdia", &mp4_box(b"minf", &mp4_box(b"stbl", &table))),
            )
        };
        let moov = mp4_box(
            b"moov",
            &[
                track(chunk_table(b"stco", &[first, first + 5])),
                track(chunk_table(b"co64", &[first + 11])),
            ]
            .concat(),
        );
        let dir = std::env::temp_dir().join(format!("caper-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (input, output) = (dir.join("in.mp4"), dir.join("out.mp4"));
        std::fs::write(&input, [&ftyp[..], &mdat, &moov].concat()).unwrap();
        faststart(&input, &output).unwrap();
        let moved = std::fs::read(&output).unwrap();
        assert_eq!(moved.len(), ftyp.len() + mdat.len() + moov.len());
        assert_eq!(&moved[ftyp.len() + 4..ftyp.len() + 8], b"moov");
        let mut file = File::open(&output).unwrap();
        let kinds: Vec<[u8; 4]> = top_level(&mut file, moved.len() as u64)
            .unwrap()
            .iter()
            .map(|item| item.kind)
            .collect();
        assert_eq!(kinds, [*b"ftyp", *b"moov", *b"mdat"]);
        // Each offset still finds its sample.
        let at = |offset: usize, length: usize| &moved[offset..offset + length];
        let stco = moved.windows(4).position(|kind| kind == b"stco").unwrap();
        let read32 = |at: usize| u32::from_be_bytes(moved[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!(at(read32(stco + 12), 5), b"FIRST");
        assert_eq!(at(read32(stco + 16), 6), b"second");
        let co64 = moved.windows(4).position(|kind| kind == b"co64").unwrap();
        let wide = u64::from_be_bytes(moved[co64 + 12..co64 + 20].try_into().unwrap()) as usize;
        assert_eq!(at(wide, 5), b"THIRD");
        // Already first: copied unchanged.
        let again = dir.join("again.mp4");
        faststart(&output, &again).unwrap();
        assert_eq!(std::fs::read(&again).unwrap(), moved);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
