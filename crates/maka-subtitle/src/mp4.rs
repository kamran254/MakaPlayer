//! خواندن زیرنویس متنی از داخل MP4 و MOV.
//!
//! جای هر جمله در فهرست `moov` نوشته شده است و خود فیلم خوانده نمی‌شود.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::{Line, parse};

/// فهرست فیلم‌های چندساعته هم چند مگابایت است.
const LARGEST_INDEX: u64 = 128 * 1024 * 1024;
const LARGEST_TEXT: u32 = 64 * 1024;
const MOST_LINES: usize = 100_000;

#[derive(Default)]
struct Track<'a> {
    id: u32,
    /// ترک‌هایی که این ترک آن‌ها را فهرست بخش‌ها می‌داند.
    chapters: Vec<u32>,
    edits: &'a [u8],
    scale: u32,
    format: &'a [u8],
    durations: &'a [u8],
    chunks: &'a [u8],
    sizes: &'a [u8],
    offsets: Option<(&'a [u8], usize)>,
}

/// جمله‌های زیرنویس شمارهٔ `wanted` (از ۱). فایلی که MP4 نیست جمله‌ای ندارد.
pub fn read(video: &Path, wanted: usize, cancelled: &dyn Fn() -> bool) -> io::Result<Vec<Line>> {
    let mut file = File::open(video)?;
    let Some(index) = read_index(&mut file)? else {
        return Ok(Vec::new());
    };
    let mut lines = Vec::new();
    for (start, end, offset, size) in samples(&index, wanted) {
        if cancelled() {
            break;
        }
        // جملهٔ خالی، فاصلهٔ بین دو جمله است.
        if !(3..=LARGEST_TEXT).contains(&size) {
            continue;
        }
        let mut sample = vec![0; size as usize];
        file.seek(SeekFrom::Start(offset))?;
        if file.read_exact(&mut sample).is_err() {
            break; // فایل ناقص تا همان‌جا به کار می‌آید.
        }
        let length = usize::from(u16::from_be_bytes([sample[0], sample[1]]));
        let text = &sample[2..(2 + length).min(sample.len())];
        lines.push(Line {
            start,
            end,
            text: parse::clean(&parse::decode(text)),
        });
    }
    Ok(lines)
}

fn read_index(file: &mut File) -> io::Result<Option<Vec<u8>>> {
    let length = file.metadata()?.len();
    let mut at = 0u64;
    while at + 8 <= length {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head[..8])?;
        let kind = [head[4], head[5], head[6], head[7]];
        if at == 0 && !matches!(&kind, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free") {
            return Ok(None);
        }
        let (size, header) = match number(&head, 0) {
            Some(0) => (length - at, 8),
            Some(1) if at + 16 <= length => {
                file.read_exact(&mut head[8..])?;
                (long(&head, 8).unwrap_or(0), 16)
            }
            size => (u64::from(size.unwrap_or(0)), 8),
        };
        if size < header {
            return Ok(None);
        }
        if &kind == b"moov" {
            if size > LARGEST_INDEX || size > length - at {
                return Ok(None);
            }
            let mut index = vec![0; (size - header) as usize];
            file.read_exact(&mut index)?;
            return Ok(Some(index));
        }
        at = at.saturating_add(size);
    }
    Ok(None)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(four.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from(number(bytes, at)?) << 32 | u64::from(number(bytes, at + 4)?))
}

fn children(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = number(bytes, 0)? as usize;
        let child = bytes.get(..size)?;
        let found = (child.get(4..8)?, &child[8..]);
        bytes = &bytes[size..];
        Some(found)
    })
}

fn read_track<'a>(bytes: &'a [u8], track: &mut Track<'a>) {
    for (kind, body) in children(bytes) {
        // در نسخهٔ ۱ دو تاریخ پیش از این عدد هشت‌بایتی‌اند.
        let after_dates = if body.first() == Some(&1) { 20 } else { 12 };
        match kind {
            b"mdia" | b"minf" | b"stbl" | b"edts" => read_track(body, track),
            b"tkhd" => track.id = number(body, after_dates).unwrap_or(0),
            b"mdhd" => track.scale = number(body, after_dates).unwrap_or(0),
            b"tref" => {
                let chapters = children(body).filter(|(kind, _)| kind == b"chap");
                let ids = chapters.flat_map(|(_, ids)| ids.as_chunks::<4>().0);
                track.chapters.extend(ids.filter_map(|id| number(id, 0)));
            }
            b"elst" => track.edits = body,
            b"stsd" => track.format = body.get(12..16).unwrap_or_default(),
            b"stts" => track.durations = body,
            b"stsc" => track.chunks = body,
            b"stsz" => track.sizes = body,
            b"stco" => track.offsets = Some((body, 4)),
            b"co64" => track.offsets = Some((body, 8)),
            _ => {}
        }
    }
}

/// شروع و پایان به ثانیه، و جا و اندازهٔ هر جمله در فایل
fn samples(index: &[u8], wanted: usize) -> Vec<(f64, f64, u64, u32)> {
    let mut film_scale = 0;
    let mut tracks = Vec::new();
    for (kind, body) in children(index) {
        if kind == b"mvhd" {
            let at = if body.first() == Some(&1) { 20 } else { 12 };
            film_scale = number(body, at).unwrap_or(0);
        } else if kind == b"trak" {
            let mut track = Track::default();
            read_track(body, &mut track);
            tracks.push(track);
        }
    }
    let chapters: Vec<_> = tracks.iter().flat_map(|t| t.chapters.clone()).collect();
    // همان ترک‌هایی که mpv زیرنویس می‌شمارد؛ وگرنه شماره‌ها جابه‌جا می‌شوند.
    let mut subtitles = tracks.iter().filter(|t| {
        matches!(
            t.format,
            b"tx3g" | b"text" | b"c608" | b"wvtt" | b"stpp" | b"mp4s"
        ) && !chapters.contains(&t.id)
    });
    let track = subtitles.nth(wanted.saturating_sub(1));
    let Some(track) = track.filter(|t| matches!(t.format, b"tx3g" | b"text") && t.scale > 0) else {
        return Vec::new();
    };
    let delay = delay(track, film_scale);
    let offsets = offsets(track);
    let mut found = Vec::new();
    let mut time = 0u64;
    let rows = track.durations.get(8..).unwrap_or_default();
    'all: for row in rows.as_chunks::<8>().0 {
        let (count, length) = (number(row, 0).unwrap_or(0), number(row, 4).unwrap_or(0));
        for _ in 0..count {
            let Some(&(offset, size)) = offsets.get(found.len()) else {
                break 'all;
            };
            let seconds = |t: u64| t as f64 / f64::from(track.scale) + delay;
            let end = time + u64::from(length);
            found.push((seconds(time), seconds(end), offset, size));
            time = end;
        }
    }
    found
}

/// جابه‌جایی شروع ترک نسبت به فیلم
fn delay(track: &Track, film_scale: u32) -> f64 {
    let is_long = track.edits.first() == Some(&1);
    let size = if is_long { 20 } else { 12 };
    let mut delay = 0.0;
    for edit in track.edits.get(8..).unwrap_or_default().chunks_exact(size) {
        let (length, from) = if is_long {
            (long(edit, 0), long(edit, 8).map(|n| n as i64))
        } else {
            let from = number(edit, 4).map(|n| i64::from(n as i32));
            (number(edit, 0).map(u64::from), from)
        };
        match from {
            Some(-1) if film_scale > 0 => {
                delay += length.unwrap_or(0) as f64 / f64::from(film_scale);
            }
            Some(from) => return delay - from as f64 / f64::from(track.scale),
            None => break,
        }
    }
    delay
}

/// جا و اندازهٔ هر نمونه؛ نمونه‌ها در تکه‌هایی پشت سر هم نوشته شده‌اند.
fn offsets(track: &Track) -> Vec<(u64, u32)> {
    let Some((places, width)) = track.offsets else {
        return Vec::new();
    };
    let places = places.get(8..).unwrap_or_default().chunks_exact(width);
    let same_size = number(track.sizes, 4).unwrap_or(0);
    let count = (number(track.sizes, 8).unwrap_or(0) as usize).min(MOST_LINES);
    let rows = track.chunks.get(8..).unwrap_or_default();
    let mut rows = rows.as_chunks::<12>().0.iter().peekable();
    let mut in_chunk = 0;
    let mut found = Vec::new();
    for (i, place) in places.enumerate() {
        while rows
            .peek()
            .is_some_and(|r| number(*r, 0).is_some_and(|first| first as usize <= i + 1))
        {
            in_chunk = rows.next().and_then(|r| number(r, 4)).unwrap_or(0);
        }
        let place = if width == 8 {
            long(place, 0)
        } else {
            number(place, 0).map(u64::from)
        };
        let mut at = place.unwrap_or(0);
        for _ in 0..in_chunk {
            if found.len() == count {
                return found;
            }
            let size = if same_size > 0 {
                Some(same_size)
            } else {
                number(track.sizes, 12 + found.len() * 4)
            };
            let Some(size) = size else { return found };
            found.push((at, size));
            at = at.saturating_add(u64::from(size));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn part(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32 + 8).to_be_bytes();
        [&size, kind.as_slice(), body].concat()
    }

    fn table(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn track(id: u32, format: &[u8; 4], more: &[u8], tables: &[u8]) -> Vec<u8> {
        let stsd = [table(&[0, 1, 16]), format.to_vec(), table(&[0, 0])].concat();
        let stbl = part(b"stbl", &[part(b"stsd", &stsd), tables.to_vec()].concat());
        let mdhd = part(b"mdhd", &table(&[0, 0, 0, 1000, 0, 0]));
        let mdia = part(b"mdia", &[mdhd, part(b"minf", &stbl)].concat());
        let tkhd = part(b"tkhd", &table(&[0, 0, 0, id]));
        part(b"trak", &[tkhd, more.to_vec(), mdia].concat())
    }

    #[test]
    fn the_wanted_subtitle_is_read_and_chapters_are_not_counted() {
        let sample = |text: &str| {
            let length = (text.len() as u16).to_be_bytes();
            [&length, text.as_bytes()].concat()
        };
        let (first, second) = (sample("سلام"), sample("<i>خوبی؟</i>"));
        let (a, b) = (first.len() as u32, second.len() as u32);
        let ftyp = part(b"ftyp", b"isom");
        let start = ftyp.len() as u32 + 8;
        let mdat = part(b"mdat", &[first, vec![0, 0], second].concat());
        let tables = [
            part(b"stts", &table(&[0, 2, 1, 1500, 2, 500])),
            part(b"stsc", &table(&[0, 2, 1, 2, 1, 2, 1, 1])),
            part(b"stsz", &table(&[0, 0, 3, a, 2, b])),
            part(b"stco", &table(&[0, 2, start, start + a + 2])),
        ]
        .concat();
        let edits = table(&[0, 2, 1200, u32::MAX, 65536, 9000, 0, 65536]);
        let edits = part(b"edts", &part(b"elst", &edits));
        let chapters = part(b"tref", &part(b"chap", &table(&[2])));
        let moov = [
            part(b"mvhd", &table(&[0, 0, 0, 600])),
            track(1, b"avc1", &chapters, &[]),
            track(2, b"text", &[], &tables),
            track(3, b"stpp", &[], &[]),
            track(4, b"tx3g", &edits, &tables),
        ]
        .concat();
        let file = std::env::temp_dir().join(format!("maka-mp4-{}", std::process::id()));
        fs::write(&file, [ftyp, mdat, part(b"moov", &moov)].concat()).unwrap();
        let lines = |n| read(&file, n, &|| false).unwrap();
        let line = |start, end, text: &str| Line {
            start,
            end,
            text: text.into(),
        };
        let (other, wanted, none) = (lines(1), lines(2), lines(3));
        fs::remove_file(&file).unwrap();
        assert!(other.is_empty() && none.is_empty());
        assert_eq!(wanted, [line(2.0, 3.5, "سلام"), line(4.0, 4.5, "خوبی؟")]);
    }
}
