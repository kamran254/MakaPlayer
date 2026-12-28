//! شکستن متن به تکه‌هایی که مدل می‌شناسد، از روی فایل SentencePiece خود مدل.

use std::collections::HashMap;
use std::io;

/// نشانهٔ فاصله در فرهنگ تکه‌ها
const SPACE: char = '▁';

pub struct Pieces {
    texts: Vec<String>,
    scores: Vec<f32>,
    ids: HashMap<String, u32>,
    longest: usize,
    unknown_score: f32,
    unknown: u32,
    end: u32,
    rules: Rules,
}

/// قاعده‌های یکدست کردن حروف، به همان شکلی که مدل با آن آموزش دیده است.
#[derive(Default)]
struct Rules {
    trie: Vec<u32>,
    texts: Vec<u8>,
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "broken vocabulary")
}

/// یک فیلد protobuf
enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Float(f32),
}

fn number(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn field<'a>(data: &mut &'a [u8]) -> Option<(u64, Field<'a>)> {
    let key = number(data)?;
    let mut take = |n: usize| {
        let (head, rest) = data.split_at_checked(n)?;
        *data = rest;
        Some(head)
    };
    let field = match key & 7 {
        0 => Field::Number(number(data)?),
        1 => Field::Bytes(take(8)?),
        2 => {
            let length = usize::try_from(number(data)?).ok()?;
            let (head, rest) = data.split_at_checked(length)?;
            *data = rest;
            Field::Bytes(head)
        }
        5 => Field::Float(f32::from_le_bytes(take(4)?.try_into().ok()?)),
        _ => return None,
    };
    Some((key >> 3, field))
}

fn fields(mut data: &[u8]) -> io::Result<Vec<(u64, Field<'_>)>> {
    let mut all = Vec::new();
    while !data.is_empty() {
        all.push(field(&mut data).ok_or_else(broken)?);
    }
    Ok(all)
}

impl Rules {
    fn read(data: &[u8]) -> Option<Self> {
        let (size, rest) = data.split_first_chunk::<4>()?;
        let (trie, texts) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        let trie = trie.as_chunks::<4>().0.iter();
        Some(Self {
            trie: trie.map(|c| u32::from_le_bytes(*c)).collect(),
            texts: texts.to_vec(),
        })
    }

    /// بلندترین قاعده‌ای که با اول `text` جور است: طول آن و جانشینش.
    fn find(&self, text: &[u8]) -> Option<(usize, &[u8])> {
        let offset = |unit: u32| ((unit >> 10) << ((unit & 0x200) >> 6)) as usize;
        let mut at = offset(*self.trie.first()?);
        let mut found = None;
        for (i, byte) in text.iter().enumerate() {
            at ^= usize::from(*byte);
            let Some(unit) = self.trie.get(at) else { break };
            if unit & 0x8000_00ff != u32::from(*byte) {
                break;
            }
            at ^= offset(*unit);
            if unit & 0x100 != 0 {
                let value = self.trie.get(at)? & 0x7fff_ffff;
                found = Some((i + 1, value as usize));
            }
        }
        let (length, from) = found?;
        let text = self.texts.get(from..)?;
        let end = text.iter().position(|b| *b == 0)?;
        Some((length, &text[..end]))
    }

    fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let found = self.find(rest.as_bytes());
            let replaced =
                found.and_then(|(n, new)| Some((rest.get(n..)?, std::str::from_utf8(new).ok()?)));
            if let Some((after, new)) = replaced {
                out.push_str(new);
                rest = after;
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }
}

impl Pieces {
    pub fn read(data: &[u8]) -> io::Result<Self> {
        let mut pieces = Self {
            texts: Vec::new(),
            scores: Vec::new(),
            ids: HashMap::new(),
            longest: 0,
            unknown_score: 0.0,
            unknown: 0,
            end: 0,
            rules: Rules::default(),
        };
        for (key, value) in fields(data)? {
            match (key, value) {
                (1, Field::Bytes(piece)) => pieces.add(piece)?,
                (3, Field::Bytes(rules)) => {
                    for (key, value) in fields(rules)? {
                        if let (2, Field::Bytes(map)) = (key, value) {
                            pieces.rules = Rules::read(map).unwrap_or_default();
                        }
                    }
                }
                _ => {}
            }
        }
        if pieces.texts.is_empty() || pieces.end == pieces.unknown {
            return Err(broken());
        }
        let lowest = pieces.scores.iter().copied().fold(0.0, f32::min);
        pieces.unknown_score = lowest - 10.0;
        Ok(pieces)
    }

    fn add(&mut self, piece: &[u8]) -> io::Result<()> {
        let (mut text, mut score, mut kind) = (String::new(), 0.0, 1);
        for (key, value) in fields(piece)? {
            match (key, value) {
                (1, Field::Bytes(t)) => text = String::from_utf8_lossy(t).into_owned(),
                (2, Field::Float(s)) => score = s,
                (3, Field::Number(k)) => kind = k,
                _ => {}
            }
        }
        let id = u32::try_from(self.texts.len()).map_err(|_| broken())?;
        match kind {
            1 | 4 => {
                self.longest = self.longest.max(text.len());
                self.ids.insert(text.clone(), id);
            }
            2 => self.unknown = id,
            3 if text == "</s>" => self.end = id,
            _ => {}
        }
        self.texts.push(text);
        self.scores.push(score);
        Ok(())
    }

    pub fn end(&self) -> u32 {
        self.end
    }

    pub fn unknown(&self) -> u32 {
        self.unknown
    }

    /// محتمل‌ترین شکستن متن
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let clean = self.rules.apply(text);
        let mut text = String::with_capacity(clean.len() + 8);
        for word in clean.split_whitespace() {
            text.push(SPACE);
            text.push_str(word);
        }
        // برای هر جای متن: بهترین امتیاز تا آن‌جا، و تکه‌ای که به آن می‌رسد.
        let mut best = vec![(f32::NEG_INFINITY, 0, self.unknown); text.len() + 1];
        best[0].0 = 0.0;
        for (at, c) in text.char_indices() {
            let so_far = best[at].0;
            let mut offer = |end: usize, score: f32, id: u32| {
                if so_far + score > best[end].0 {
                    best[end] = (so_far + score, at, id);
                }
            };
            offer(at + c.len_utf8(), self.unknown_score, self.unknown);
            let window = &text[at..];
            for (i, c) in window.char_indices() {
                let end = i + c.len_utf8();
                if end > self.longest {
                    break;
                }
                if let Some(id) = self.ids.get(&window[..end]) {
                    offer(at + end, self.scores[*id as usize], *id);
                }
            }
        }
        let mut ids = Vec::new();
        let mut at = text.len();
        while at > 0 {
            let (_, from, id) = best[at];
            // چند حرف ناشناس پشت هم یکی حساب می‌شود.
            if id != self.unknown || ids.last() != Some(&id) {
                ids.push(id);
            }
            at = from;
        }
        ids.reverse();
        ids
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        let texts = ids.iter().filter_map(|id| self.texts.get(*id as usize));
        let text: String = texts.map(String::as_str).collect();
        text.replace(SPACE, " ").trim().to_owned()
    }
}
