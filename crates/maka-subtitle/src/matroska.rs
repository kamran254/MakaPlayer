//! خواندن زیرنویس متنی از MKV و WebM.
//!
//! فقط سرآیند بلوک‌ها خوانده می‌شود و از روی صدا و تصویر پریده می‌شود؛ پس فیلم چند
//! گیگابایتی هم بدون خواندن کامل فایل بررسی می‌شود. داده نامعتبر فقط کار را کوتاه می‌کند.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::Line;
use crate::parse::clean;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CONTENT_ENCODINGS: u32 = 0x6D80;
const CONTENT_ENCODING: u32 = 0x6240;
const CONTENT_COMPRESSION: u32 = 0x5034;
const COMPRESSION_ALGORITHM: u32 = 0x4254;
const COMPRESSION_SETTINGS: u32 = 0x4255;
const CLUSTER: u32 = 0x1F43_B675;
const CLUSTER_TIME: u32 = 0xE7;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const BLOCK_DURATION: u32 = 0x9B;
const SIMPLE_BLOCK: u32 = 0xA3;

const SUBTITLE: u64 = 0x11;
/// بزرگ‌ترین جملهٔ معقول؛ چیزی بزرگ‌تر از این متن نیست.
const LARGEST_TEXT: u64 = 256 * 1024;
/// وقتی فایل مدت جمله را ننوشته باشد.
const USUAL_DURATION: f64 = 3.0;

#[derive(Default)]
struct Track {
    number: u64,
    kind: u64,
    codec: String,
    compression: Option<Compression>,
}

enum Compression {
    Zlib,
    /// بایت‌های یکسان ابتدای همهٔ بلوک‌ها که یک بار نوشته شده‌اند.
    Prefix(Vec<u8>),
    Unknown,
}

struct Element {
    id: u32,
    /// `None` یعنی اندازه نوشته نشده و عضوها پشت سر هم می‌آیند.
    end: Option<u64>,
    size: u64,
}

struct Reader {
    file: BufReader<File>,
    position: u64,
    length: u64,
}

impl Reader {
    fn byte(&mut self) -> io::Result<u8> {
        let mut byte = [0];
        self.file.read_exact(&mut byte)?;
        self.position += 1;
        Ok(byte[0])
    }

    /// عدد با طول متغیر؛ دومی `true` است اگر همهٔ بیت‌ها یک باشند (اندازهٔ نامعلوم).
    fn vint(&mut self, keep_marker: bool) -> io::Result<(u64, bool)> {
        let first = self.byte()?;
        let extra = first.leading_zeros();
        if extra > 7 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mask = (0xffu32 >> (extra + 1)) as u8;
        let mut value = u64::from(if keep_marker { first } else { first & mask });
        let mut ones = first & mask == mask;
        for _ in 0..extra {
            let next = self.byte()?;
            ones &= next == 0xff;
            value = value << 8 | u64::from(next);
        }
        Ok((value, ones))
    }

    fn element(&mut self) -> io::Result<Element> {
        let (id, _) = self.vint(true)?;
        let (size, unknown) = self.vint(false)?;
        Ok(Element {
            id: u32::try_from(id).map_err(|_| io::ErrorKind::InvalidData)?,
            end: (!unknown).then(|| self.position.saturating_add(size)),
            size,
        })
    }

    fn go(&mut self, to: u64) -> io::Result<()> {
        let distance =
            i64::try_from(to).and_then(|to| i64::try_from(self.position).map(|from| to - from));
        match distance {
            // پرش‌های کوتاه بافر را دور نمی‌ریزند.
            Ok(distance) => self.file.seek_relative(distance)?,
            Err(_) => {
                self.file.seek(SeekFrom::Start(to))?;
            }
        }
        self.position = to;
        Ok(())
    }

    fn skip(&mut self, element: &Element) -> io::Result<()> {
        match element.end {
            Some(end) if end <= self.length => self.go(end),
            _ => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    fn bytes(&mut self, size: u64) -> io::Result<Vec<u8>> {
        if size > LARGEST_TEXT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; size as usize];
        self.file.read_exact(&mut bytes)?;
        self.position += size;
        Ok(bytes)
    }

    fn number(&mut self, element: &Element) -> io::Result<u64> {
        if element.size > 8 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bytes = self.bytes(element.size)?;
        Ok(bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    }

    /// صدا زدن `visit` برای هر عضو؛ عضوی که `visit` کامل نخواند رد می‌شود.
    fn children(
        &mut self,
        parent: &Element,
        mut visit: impl FnMut(&mut Self, &Element) -> io::Result<()>,
    ) -> io::Result<()> {
        let end = parent.end.unwrap_or(self.length).min(self.length);
        while self.position < end {
            let child = self.element()?;
            visit(self, &child)?;
            self.skip(&child)?;
        }
        Ok(())
    }
}

/// جمله‌های زیرنویس شمارهٔ `wanted` (از ۱). فایلی که MKV نیست جمله‌ای ندارد.
pub fn read(video: &Path, wanted: usize, cancelled: &dyn Fn() -> bool) -> io::Result<Vec<Line>> {
    let file = File::open(video)?;
    let length = file.metadata()?.len();
    let mut reader = Reader {
        file: BufReader::with_capacity(16 * 1024, file),
        position: 0,
        length,
    };
    let Ok(header) = reader.element() else {
        return Ok(Vec::new());
    };
    if header.id != EBML {
        return Ok(Vec::new());
    }
    reader.skip(&header)?;
    let mut lines = Vec::new();
    // فایل ناقص (مثلاً دانلود نیمه‌کاره) هم تا همان‌جا به کار می‌آید.
    match read_segment(&mut reader, wanted, cancelled, &mut lines) {
        Err(e)
            if !matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData
            ) =>
        {
            Err(e)
        }
        _ => Ok(lines),
    }
}

fn read_segment(
    reader: &mut Reader,
    wanted: usize,
    cancelled: &dyn Fn() -> bool,
    lines: &mut Vec<Line>,
) -> io::Result<()> {
    let segment = reader.element()?;
    if segment.id != SEGMENT {
        return Ok(());
    }
    let end = segment.end.unwrap_or(reader.length).min(reader.length);
    let mut scale = 1_000_000u64;
    let mut track: Option<Track> = None;
    let mut cluster = 0;
    while reader.position < end && !cancelled() {
        let element = reader.element()?;
        match element.id {
            INFO => reader.children(&element, |r, e| {
                if e.id == TIMESTAMP_SCALE {
                    scale = r.number(e)?;
                }
                Ok(())
            })?,
            TRACKS => {
                track = read_tracks(reader, &element)?
                    .into_iter()
                    .filter(|t| t.kind == SUBTITLE)
                    .nth(wanted.saturating_sub(1));
                if !track.as_ref().is_some_and(is_text) {
                    return Ok(());
                }
            }
            // وارد خوشه می‌شویم تا عضوهایش در همین حلقه دیده شوند.
            CLUSTER => continue,
            CLUSTER_TIME => cluster = reader.number(&element)?,
            BLOCK_GROUP | SIMPLE_BLOCK if track.is_some() => {
                let track = track.as_ref().expect("checked above");
                let mut found = None;
                let mut duration = None;
                if element.id == SIMPLE_BLOCK {
                    found = read_block(reader, &element, track)?;
                } else {
                    reader.children(&element, |r, e| {
                        match e.id {
                            BLOCK => found = read_block(r, e, track)?,
                            BLOCK_DURATION => duration = Some(r.number(e)?),
                            _ => {}
                        }
                        Ok(())
                    })?;
                }
                if let Some((offset, text)) = found {
                    let seconds = |ticks: f64| ticks * scale as f64 / 1e9;
                    let start = seconds(cluster as f64 + f64::from(offset));
                    lines.push(Line {
                        start,
                        end: start + duration.map_or(USUAL_DURATION, |d| seconds(d as f64)),
                        text,
                    });
                }
            }
            _ => {}
        }
        reader.skip(&element)?;
    }
    Ok(())
}

fn is_text(track: &Track) -> bool {
    matches!(
        track.codec.as_str(),
        "S_TEXT/UTF8" | "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" | "S_TEXT/WEBVTT"
    ) && !matches!(track.compression, Some(Compression::Unknown))
}

fn read_tracks(reader: &mut Reader, tracks: &Element) -> io::Result<Vec<Track>> {
    let mut found = Vec::new();
    reader.children(tracks, |r, entry| {
        if entry.id != TRACK_ENTRY {
            return Ok(());
        }
        let mut track = Track::default();
        r.children(entry, |r, e| {
            match e.id {
                TRACK_NUMBER => track.number = r.number(e)?,
                TRACK_TYPE => track.kind = r.number(e)?,
                CODEC_ID => {
                    track.codec = String::from_utf8_lossy(&r.bytes(e.size)?)
                        .trim_end_matches('\0')
                        .to_owned();
                }
                CONTENT_ENCODINGS => track.compression = read_compression(r, e)?,
                _ => {}
            }
            Ok(())
        })?;
        found.push(track);
        Ok(())
    })?;
    Ok(found)
}

fn read_compression(reader: &mut Reader, encodings: &Element) -> io::Result<Option<Compression>> {
    let mut found = None;
    reader.children(encodings, |r, encoding| {
        if encoding.id != CONTENT_ENCODING {
            return Ok(());
        }
        // رمزگذاری یا چند لایه پشتیبانی نمی‌شود.
        let first = found.is_none();
        found = Some(Compression::Unknown);
        r.children(encoding, |r, e| {
            if e.id != CONTENT_COMPRESSION {
                return Ok(());
            }
            let (mut algorithm, mut settings) = (0, Vec::new());
            r.children(e, |r, e| {
                match e.id {
                    COMPRESSION_ALGORITHM => algorithm = r.number(e)?,
                    COMPRESSION_SETTINGS => settings = r.bytes(e.size)?,
                    _ => {}
                }
                Ok(())
            })?;
            if first {
                found = Some(match algorithm {
                    0 => Compression::Zlib,
                    3 => Compression::Prefix(settings),
                    _ => Compression::Unknown,
                });
            }
            Ok(())
        })
    })?;
    Ok(found)
}

/// زمان نسبت به خوشه و متن بلوک، اگر مال همین ترک باشد.
fn read_block(
    reader: &mut Reader,
    block: &Element,
    track: &Track,
) -> io::Result<Option<(i16, String)>> {
    let begin = reader.position;
    let (number, _) = reader.vint(false)?;
    if number != track.number {
        return Ok(None);
    }
    let offset = i16::from_be_bytes([reader.byte()?, reader.byte()?]);
    let _flags = reader.byte()?;
    let size = block.size.saturating_sub(reader.position - begin);
    let data = reader.bytes(size)?;
    let data = match &track.compression {
        None => data,
        Some(Compression::Zlib) => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&data[..])
                .take(LARGEST_TEXT)
                .read_to_end(&mut out)?;
            out
        }
        Some(Compression::Prefix(prefix)) => [prefix.as_slice(), &data].concat(),
        Some(Compression::Unknown) => return Ok(None),
    };
    let text = String::from_utf8_lossy(&data);
    // در MKV هر جملهٔ ASS هشت فیلد پیش از متن دارد و زمان ندارد.
    let body = if track.codec.contains("ASS") || track.codec.contains("SSA") {
        text.splitn(9, ',').nth(8).unwrap_or_default()
    } else {
        &text
    };
    Ok(Some((offset, clean(body))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x01);
        out.extend(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend(body);
        out
    }

    fn block(track: u8, offset: i16, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0x80 | track];
        out.extend(offset.to_be_bytes());
        out.push(0);
        out.extend(body);
        out
    }

    fn track(number: u8, kind: u8, codec: &str, more: &[u8]) -> Vec<u8> {
        let mut body = element(TRACK_NUMBER, &[number]);
        body.extend(element(TRACK_TYPE, &[kind]));
        body.extend(element(CODEC_ID, codec.as_bytes()));
        body.extend(more);
        element(TRACK_ENTRY, &body)
    }

    fn movie() -> Vec<u8> {
        let zlib = element(
            CONTENT_ENCODINGS,
            &element(CONTENT_ENCODING, &element(CONTENT_COMPRESSION, &[])),
        );
        let mut packed =
            flate2::read::ZlibEncoder::new("فشرده".as_bytes(), flate2::Compression::default());
        let mut squeezed = Vec::new();
        packed.read_to_end(&mut squeezed).unwrap();

        let mut tracks = track(1, 1, "V_MPEG4/ISO/AVC", &[]);
        tracks.extend(track(2, 0x11, "S_TEXT/UTF8", &zlib));
        tracks.extend(track(3, 0x11, "S_TEXT/ASS", &[]));
        tracks.extend(track(4, 0x11, "S_HDMV/PGS", &[]));

        let group = |b: Vec<u8>, duration: u16| {
            let mut body = element(BLOCK, &b);
            body.extend(element(BLOCK_DURATION, &duration.to_be_bytes()));
            element(BLOCK_GROUP, &body)
        };
        let mut cluster = element(CLUSTER_TIME, &[0x27, 0x10]);
        cluster.extend(element(SIMPLE_BLOCK, &block(1, 0, &[0; 5000])));
        cluster.extend(group(block(2, 500, &squeezed), 1500));
        cluster.extend(group(
            block(
                3,
                -200,
                "7,0,Default,,0,0,0,,{\\i1}خب، سلام\\Nدوست".as_bytes(),
            ),
            2000,
        ));

        let mut segment = element(TRACKS, &tracks);
        segment.extend(element(CLUSTER, &cluster));
        let mut file = element(EBML, &[]);
        file.extend(element(SEGMENT, &segment));
        file
    }

    fn read_bytes(bytes: &[u8], wanted: usize) -> Vec<Line> {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), bytes).unwrap();
        read(file.path(), wanted, &|| false).unwrap()
    }

    #[test]
    fn compressed_text_and_ass_lines_are_read() {
        let lines = read_bytes(&movie(), 1);
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].start, lines[0].end), (10.5, 12.0));
        assert_eq!(lines[0].text, "فشرده");
        let lines = read_bytes(&movie(), 2);
        assert!((lines[0].start - 9.8).abs() < 1e-9);
        assert_eq!(lines[0].text, "خب، سلام دوست");
    }

    #[test]
    fn pictures_missing_tracks_and_damaged_files_have_no_lines() {
        assert!(read_bytes(&movie(), 3).is_empty());
        assert!(read_bytes(&movie(), 9).is_empty());
        assert!(read_bytes(b"not a video", 1).is_empty());
        assert!(read_bytes(&[], 1).is_empty());
        let movie = movie();
        for cut in (0..movie.len()).step_by(37) {
            read_bytes(&movie[..cut], 1);
        }
    }
}
