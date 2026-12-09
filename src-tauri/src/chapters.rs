//! Chapter marks inside M4B/M4A audiobooks.
//!
//! Two common layouts:
//! - Nero chapters: a `chpl` box in moov/udta (written by many converters).
//! - QuickTime chapters: a text track that the audio track points to with a
//!   `chap` reference (what iTunes and Audible files use). Each sample of that
//!   track is one chapter title; its duration comes from `stts`.
//!
//! Only box headers and the small chapter data are read, never the audio.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub title: String,
    /// Seconds from the start of the file.
    pub start: f64,
}

struct Box_ {
    kind: [u8; 4],
    /// Offset of the content (after the header).
    start: u64,
    /// Offset just past the box.
    end: u64,
}

fn read_box<R: Read + Seek>(r: &mut R, at: u64, limit: u64) -> Option<Box_> {
    if at + 8 > limit {
        return None;
    }
    r.seek(SeekFrom::Start(at)).ok()?;
    let mut h = [0u8; 8];
    r.read_exact(&mut h).ok()?;
    let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
    let kind = [h[4], h[5], h[6], h[7]];
    let mut header = 8;
    if size == 1 {
        let mut big = [0u8; 8];
        r.read_exact(&mut big).ok()?;
        size = u64::from_be_bytes(big);
        header = 16;
    } else if size == 0 {
        size = limit - at;
    }
    if size < header || at + size > limit {
        return None;
    }
    Some(Box_ { kind, start: at + header, end: at + size })
}

fn children<R: Read + Seek>(r: &mut R, parent_start: u64, parent_end: u64) -> Vec<Box_> {
    let mut out = Vec::new();
    let mut at = parent_start;
    while let Some(b) = read_box(r, at, parent_end) {
        at = b.end;
        out.push(b);
        if out.len() > 10_000 {
            break;
        }
    }
    out
}

fn find<'a>(boxes: &'a [Box_], kind: &[u8; 4]) -> Option<&'a Box_> {
    boxes.iter().find(|b| &b.kind == kind)
}

fn read_bytes<R: Read + Seek>(r: &mut R, b: &Box_, max: u64) -> Option<Vec<u8>> {
    let len = (b.end - b.start).min(max);
    r.seek(SeekFrom::Start(b.start)).ok()?;
    let mut v = vec![0; len as usize];
    r.read_exact(&mut v).ok()?;
    Some(v)
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64_at(d: &[u8], i: usize) -> Option<u64> {
    d.get(i..i + 8).map(|s| u64::from_be_bytes(s.try_into().unwrap_or([0; 8])))
}

pub fn read(path: &Path) -> Vec<Chapter> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return Vec::new() };
    read_from(&mut f, len)
}

pub fn read_from<R: Read + Seek>(r: &mut R, len: u64) -> Vec<Chapter> {
    let top = children(r, 0, len);
    let Some(moov) = find(&top, b"moov") else { return Vec::new() };
    let moov_kids = children(r, moov.start, moov.end);
    let qt = quicktime_chapters(r, &moov_kids);
    if qt.len() > 1 {
        return qt;
    }
    let nero = find(&moov_kids, b"udta")
        .map(|u| children(r, u.start, u.end))
        .and_then(|k| find(&k, b"chpl").and_then(|c| read_bytes(r, c, 1 << 20)))
        .map(|d| parse_chpl(&d))
        .unwrap_or_default();
    if nero.len() > 1 {
        nero
    } else {
        qt
    }
}

/// chpl: version(1) flags(3) [reserved(4) if v1] count(1), then per chapter
/// start in 100 ns units (8), title length (1), title.
fn parse_chpl(d: &[u8]) -> Vec<Chapter> {
    let version = d.first().copied().unwrap_or(0);
    let mut i = if version == 1 { 9 } else { 5 };
    let Some(&count) = d.get(i - 1) else { return Vec::new() };
    let mut out = Vec::new();
    for _ in 0..count {
        let Some(start) = u64_at(d, i) else { break };
        let Some(&n) = d.get(i + 8) else { break };
        let Some(title) = d.get(i + 9..i + 9 + n as usize) else { break };
        out.push(Chapter { title: String::from_utf8_lossy(title).trim().to_string(), start: start as f64 / 10_000_000.0 });
        i += 9 + n as usize;
    }
    out
}

fn quicktime_chapters<R: Read + Seek>(r: &mut R, moov_kids: &[Box_]) -> Vec<Chapter> {
    let traks: Vec<&Box_> = moov_kids.iter().filter(|b| &b.kind == b"trak").collect();
    // Track ids that other tracks name as their chapter track.
    let mut chapter_ids = Vec::new();
    let mut by_id = Vec::new();
    for t in &traks {
        let kids = children(r, t.start, t.end);
        let id = find(&kids, b"tkhd").and_then(|h| read_bytes(r, h, 32)).and_then(|d| {
            let v = d.first().copied().unwrap_or(0);
            u32_at(&d, if v == 1 { 20 } else { 12 })
        });
        if let Some(tref) = find(&kids, b"tref") {
            for c in children(r, tref.start, tref.end) {
                if &c.kind == b"chap" {
                    if let Some(d) = read_bytes(r, &c, 64) {
                        chapter_ids.extend(d.chunks_exact(4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])));
                    }
                }
            }
        }
        if let Some(id) = id {
            by_id.push((id, *t));
        }
    }
    let Some(trak) = chapter_ids.iter().find_map(|id| by_id.iter().find(|(i, _)| i == id).map(|(_, t)| *t)) else {
        return Vec::new();
    };
    let kids = children(r, trak.start, trak.end);
    let Some(mdia) = find(&kids, b"mdia") else { return Vec::new() };
    let mdia_kids = children(r, mdia.start, mdia.end);
    let timescale = find(&mdia_kids, b"mdhd").and_then(|h| read_bytes(r, h, 40)).and_then(|d| {
        let v = d.first().copied().unwrap_or(0);
        u32_at(&d, if v == 1 { 20 } else { 12 })
    });
    let Some(timescale) = timescale.filter(|t| *t > 0) else { return Vec::new() };
    let Some(minf) = find(&mdia_kids, b"minf") else { return Vec::new() };
    let minf_kids = children(r, minf.start, minf.end);
    let Some(stbl) = find(&minf_kids, b"stbl") else { return Vec::new() };
    let st = children(r, stbl.start, stbl.end);
    let table = |r: &mut R, k: &[u8; 4]| find(&st, k).and_then(|b| read_bytes(r, b, 1 << 22));
    let (Some(stts), Some(stsz), Some(stsc)) = (table(r, b"stts"), table(r, b"stsz"), table(r, b"stsc")) else {
        return Vec::new();
    };
    let offsets: Vec<u64> = if let Some(d) = table(r, b"stco") {
        let n = u32_at(&d, 4).unwrap_or(0) as usize;
        (0..n).filter_map(|i| u32_at(&d, 8 + i * 4).map(u64::from)).collect()
    } else if let Some(d) = table(r, b"co64") {
        let n = u32_at(&d, 4).unwrap_or(0) as usize;
        (0..n).filter_map(|i| u64_at(&d, 8 + i * 8)).collect()
    } else {
        return Vec::new();
    };
    // Sample durations.
    let mut durations = Vec::new();
    for i in 0..u32_at(&stts, 4).unwrap_or(0) as usize {
        let (Some(count), Some(delta)) = (u32_at(&stts, 8 + i * 8), u32_at(&stts, 12 + i * 8)) else { break };
        for _ in 0..count.min(10_000) {
            durations.push(delta);
        }
    }
    // Sample sizes.
    let fixed = u32_at(&stsz, 4).unwrap_or(0);
    let n_samples = u32_at(&stsz, 8).unwrap_or(0) as usize;
    let sizes: Vec<u32> = (0..n_samples.min(10_000))
        .map(|i| if fixed != 0 { fixed } else { u32_at(&stsz, 12 + i * 4).unwrap_or(0) })
        .collect();
    // Sample offsets from chunks (stsc: first_chunk, samples_per_chunk, desc).
    let entries: Vec<(u32, u32)> = (0..u32_at(&stsc, 4).unwrap_or(0) as usize)
        .filter_map(|i| Some((u32_at(&stsc, 8 + i * 12)?, u32_at(&stsc, 12 + i * 12)?)))
        .collect();
    let mut sample_offsets = Vec::with_capacity(sizes.len());
    for (ci, &chunk_off) in offsets.iter().enumerate() {
        let chunk_no = ci as u32 + 1;
        let per = entries.iter().rev().find(|(first, _)| *first <= chunk_no).map(|e| e.1).unwrap_or(1);
        let mut off = chunk_off;
        for _ in 0..per {
            let idx = sample_offsets.len();
            if idx >= sizes.len() {
                break;
            }
            sample_offsets.push(off);
            off += sizes[idx] as u64;
        }
    }
    let mut out = Vec::new();
    let mut t = 0u64;
    for (i, &off) in sample_offsets.iter().enumerate() {
        let size = sizes[i] as usize;
        let mut title = String::new();
        if size >= 2 && r.seek(SeekFrom::Start(off)).is_ok() {
            let mut buf = vec![0; size.min(1024)];
            if r.read_exact(&mut buf).is_ok() {
                let n = u16::from_be_bytes([buf[0], buf[1]]) as usize;
                title = String::from_utf8_lossy(buf.get(2..2 + n.min(buf.len() - 2)).unwrap_or(&[])).trim().to_string();
            }
        }
        out.push(Chapter { title, start: t as f64 / timescale as f64 });
        t += *durations.get(i).unwrap_or(&0) as u64;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn nero_chapters() {
        let mut chpl = vec![1, 0, 0, 0, 0, 0, 0, 0, 2];
        for (t, name) in [(0u64, "Opening"), (6_000_000_000, "Chapter 2")] {
            chpl.extend_from_slice(&t.to_be_bytes());
            chpl.push(name.len() as u8);
            chpl.extend_from_slice(name.as_bytes());
        }
        let file = [bx(b"ftyp", b"M4B "), bx(b"moov", &bx(b"udta", &bx(b"chpl", &chpl)))].concat();
        let ch = read_from(&mut Cursor::new(&file), file.len() as u64);
        assert_eq!(ch, vec![Chapter { title: "Opening".into(), start: 0.0 }, Chapter { title: "Chapter 2".into(), start: 600.0 }]);
    }

    #[test]
    fn quicktime_chapters() {
        // Chapter text samples live in mdat; the text track has id 2.
        let titles = ["One", "Two", "Three"];
        let mut mdat = Vec::new();
        let mut sizes = Vec::new();
        for t in titles {
            let s = [(t.len() as u16).to_be_bytes().to_vec(), t.as_bytes().to_vec()].concat();
            sizes.push(s.len() as u32);
            mdat.extend(s);
        }
        let full = |v: u8, body: &[u8]| [vec![v, 0, 0, 0], body.to_vec()].concat();
        let u32s = |xs: &[u32]| xs.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        let ftyp = bx(b"ftyp", b"M4B ");
        let mdat_box = bx(b"mdat", &mdat);
        let mdat_data = (ftyp.len() + 8) as u32;
        let stbl = [
            bx(b"stts", &full(0, &u32s(&[2, 2, 1000, 1, 500]))),
            bx(b"stsz", &full(0, &u32s(&[0, 3, sizes[0], sizes[1], sizes[2]]))),
            bx(b"stsc", &full(0, &u32s(&[1, 1, 3, 1]))),
            bx(b"stco", &full(0, &u32s(&[1, mdat_data]))),
        ]
        .concat();
        let mdhd = full(0, &u32s(&[0, 0, 100, 2500]));
        let text_trak = bx(
            b"trak",
            &[
                bx(b"tkhd", &full(0, &u32s(&[0, 0, 2, 0, 0]))),
                bx(b"mdia", &[bx(b"mdhd", &mdhd), bx(b"minf", &bx(b"stbl", &stbl))].concat()),
            ]
            .concat(),
        );
        let audio_trak = bx(
            b"trak",
            &[bx(b"tkhd", &full(0, &u32s(&[0, 0, 1, 0, 0]))), bx(b"tref", &bx(b"chap", &u32s(&[2])))].concat(),
        );
        let file = [ftyp, mdat_box, bx(b"moov", &[audio_trak, text_trak].concat())].concat();
        let ch = read_from(&mut Cursor::new(&file), file.len() as u64);
        assert_eq!(
            ch,
            vec![
                Chapter { title: "One".into(), start: 0.0 },
                Chapter { title: "Two".into(), start: 10.0 },
                Chapter { title: "Three".into(), start: 20.0 },
            ]
        );
    }

    #[test]
    fn not_mp4() {
        let junk = b"ID3\x04\x00 not an mp4 file at all".to_vec();
        assert!(read_from(&mut Cursor::new(&junk), junk.len() as u64).is_empty());
    }
}
