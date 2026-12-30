//! Embedded compact Japanese kanji morpheme & reading lexicon.
//!
//! Built from SudachiDict (`small_lex.zip` + `core_lex.zip`, release 20261015,
//! Works Applications Co., Ltd., licensed under the Apache License 2.0) using
//! `build_lexicon.py` in this directory.
//!
//! `jp_lexicon.zip` holds a single UTF-8 TSV file (`lex.tsv`) sorted strictly
//! in UTF-8 lexicographic order (matching `str::cmp`), with lines formatted as:
//! - `<surface>\t<standalone_readings>`
//! - `<surface>\t<standalone_readings>\t<okurigana_stem_readings>`
//!
//! Readings are comma-separated hiragana strings. Standalone readings apply to
//! independent kanji morphemes (nouns, adverbs, pronouns, zero-okurigana verb
//! stems such as `見` / `居` / `出`, jukujikun, and established idioms);
//! okurigana-stem readings apply only when the kanji span is immediately
//! followed by kana in the written lyric (e.g. `響` before `いて`, `上` before
//! `げて`).

use std::borrow::Cow;
use std::io::{Cursor, Read};
use std::sync::OnceLock;

/// Maximum kanji length indexed directly in the lexicon.
pub const MAX_WORD_LEN: usize = 4;

const LEXICON_ZIP: &[u8] = include_bytes!("jp_lexicon.zip");

static LEXICON: OnceLock<Lexicon> = OnceLock::new();

struct Lexicon {
    /// Exact-fit contiguous UTF-8 text pool (zero per-entry `String` heap
    /// allocations and zero slack capacity).
    data: Box<str>,
    /// Compact line-start byte offsets (4 bytes/entry) followed by a sentinel
    /// `data.len() as u32`. Every line is at most ~126 bytes, so slicing tabs
    /// directly inside `&data[start..next]` keeps the binary-search index 4x
    /// smaller (~444 KiB vs ~1.8+ MiB) and denser in CPU cache.
    offsets: Box<[u32]>,
}

impl Lexicon {
    fn load() -> Self {
        let mut data = String::new();
        if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(LEXICON_ZIP))
            && let Ok(mut file) = archive.by_index(0)
        {
            if let Ok(cap) = usize::try_from(file.size()) {
                data.reserve_exact(cap);
            }
            let _ = file.read_to_string(&mut data);
        }
        let mut offsets = Vec::with_capacity(data.len() / 22 + 1);
        if u32::try_from(data.len()).is_ok() {
            let bytes = data.as_bytes();
            let mut pos = 0usize;
            while pos < bytes.len() {
                let line_start = pos;
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
                let mut line_end = pos;
                if pos < bytes.len() && bytes[pos] == b'\n' {
                    pos += 1;
                }
                if line_end > line_start && bytes[line_end - 1] == b'\r' {
                    line_end -= 1;
                }
                if line_end > line_start && bytes[line_start..line_end].contains(&b'\t') {
                    offsets.push(line_start as u32);
                }
            }
            offsets.push(bytes.len() as u32);
        }
        Self {
            data: data.into_boxed_str(),
            offsets: offsets.into_boxed_slice(),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    fn line_at(&self, idx: usize) -> &str {
        let start = self.offsets[idx] as usize;
        let next = self.offsets[idx + 1] as usize;
        let slice = &self.data[start..next];
        let trimmed = match slice.as_bytes().iter().position(|&b| b == b'\n') {
            Some(nl) => &slice[..nl],
            None => slice,
        };
        trimmed.strip_suffix('\r').unwrap_or(trimmed)
    }

    #[inline]
    fn surface_at(&self, idx: usize) -> &str {
        let line = self.line_at(idx);
        let tab = line.as_bytes().iter().position(|&b| b == b'\t').unwrap_or(line.len());
        &line[..tab]
    }

    fn raw_lookup(&self, surface: &str) -> Option<(&str, &str)> {
        let count = self.len();
        let (mut lo, mut hi) = (0usize, count);
        let idx = loop {
            if lo >= hi {
                return None;
            }
            let mid = lo + (hi - lo) / 2;
            match self.surface_at(mid).cmp(surface) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => break mid,
            }
        };
        let line = self.line_at(idx);
        let (_, rest) = line.split_once('\t')?;
        match rest.split_once('\t') {
            Some((standalone, okuri)) => Some((standalone, okuri)),
            None => Some((rest, "")),
        }
    }
}

fn lexicon() -> &'static Lexicon {
    LEXICON.get_or_init(Lexicon::load)
}

#[derive(Clone, Copy)]
pub struct WordReadings {
    standalone: &'static str,
    okuri: &'static str,
    /// For productive 3-kanji derived nouns (`<2-kanji word><1-kanji suffix>`,
    /// e.g. `全能感`), holds the base word's standalone readings and the suffix's
    /// Sino-Japanese readings.
    derived: Option<(&'static str, &'static [&'static str])>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Match {
    Exact,
    Rendaku,
    WordOtherReading,
    Unlisted,
}

impl WordReadings {
    pub const EMPTY: Self = Self {
        standalone: "",
        okuri: "",
        derived: None,
    };

    pub fn has_surface(&self, allow_okuri: bool) -> bool {
        !self.standalone.is_empty()
            || (allow_okuri && !self.okuri.is_empty())
            || self.derived.is_some()
    }

    pub fn classify(&self, reading: &str, allow_okuri: bool, allow_rendaku: bool) -> Match {
        if list_matches(self.standalone, reading, eq_norm)
            || (allow_okuri && list_matches(self.okuri, reading, eq_norm))
        {
            return Match::Exact;
        }
        if allow_rendaku
            && (list_matches(self.standalone, reading, eq_rendaku)
                || (allow_okuri && list_matches(self.okuri, reading, eq_rendaku)))
        {
            return Match::Rendaku;
        }
        if let Some((base_standalone, suffix_readings)) = self.derived {
            for &suf in suffix_readings {
                if let Some(prefix) = reading.strip_suffix(suf)
                    && !prefix.is_empty()
                    && list_matches(base_standalone, prefix, eq_norm)
                {
                    return Match::Exact;
                }
            }
        }
        if self.has_surface(allow_okuri) {
            Match::WordOtherReading
        } else {
            Match::Unlisted
        }
    }

    /// Iterates all hiragana readings for this entry: standalone readings,
    /// optional okurigana-stem readings (when `allow_okuri` is true), and
    /// productive derived Sino-Japanese readings (when present).
    pub fn readings_iter(self, allow_okuri: bool) -> impl Iterator<Item = Cow<'static, str>> {
        let standalone = (!self.standalone.is_empty())
            .then_some(self.standalone)
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter(|s| !s.is_empty())
            .map(Cow::Borrowed);
        let okuri = (allow_okuri && !self.okuri.is_empty())
            .then_some(self.okuri)
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter(|s| !s.is_empty())
            .map(Cow::Borrowed);
        let derived = self.derived.into_iter().flat_map(|(base_standalone, suffixes)| {
            base_standalone
                .split(',')
                .filter(|b| !b.is_empty())
                .flat_map(move |base| {
                    suffixes
                        .iter()
                        .map(move |suf| Cow::Owned(format!("{base}{suf}")))
                })
        });
        standalone.chain(okuri).chain(derived)
    }
}

pub fn lookup(surface: &str, allow_okuri: bool) -> WordReadings {
    let lex = lexicon();
    let (standalone, okuri) = lex.raw_lookup(surface).unwrap_or(("", ""));
    let derived = if !allow_okuri && standalone.is_empty() {
        derived_kango(lex, surface)
    } else {
        None
    };
    WordReadings {
        standalone,
        okuri,
        derived,
    }
}

fn derived_kango(
    lex: &'static Lexicon,
    surface: &str,
) -> Option<(&'static str, &'static [&'static str])> {
    let mut indices = surface.char_indices();
    indices.next()?;
    indices.next()?;
    let (last_byte, last_ch) = indices.next()?;
    if indices.next().is_some() {
        return None;
    }
    let suffix_readings = bound_kango_suffix(last_ch)?;
    let (base_standalone, _) = lex.raw_lookup(&surface[..last_byte])?;
    (!base_standalone.is_empty()).then_some((base_standalone, suffix_readings))
}

fn bound_kango_suffix(c: char) -> Option<&'static [&'static str]> {
    match c {
        '感' | '観' => Some(&["かん"]),
        '的' => Some(&["てき"]),
        '性' | '製' => Some(&["せい"]),
        '力' => Some(&["りょく", "りき"]),
        '化' | '家' => Some(&["か"]),
        '者' => Some(&["しゃ"]),
        '度' => Some(&["ど"]),
        '率' => Some(&["りつ"]),
        '界' => Some(&["かい"]),
        '員' => Some(&["いん"]),
        '型' => Some(&["がた", "けい"]),
        '式' => Some(&["しき"]),
        '症' => Some(&["しょう"]),
        '論' => Some(&["ろん"]),
        '学' => Some(&["がく"]),
        '派' => Some(&["は"]),
        '系' => Some(&["けい"]),
        '版' => Some(&["ばん"]),
        '用' => Some(&["よう"]),
        '中' => Some(&["ちゅう"]),
        '達' => Some(&["たち"]),
        _ => None,
    }
}

fn norm_kana(c: char) -> char {
    match c {
        'ぢ' => 'じ',
        'づ' => 'ず',
        'ゐ' => 'い',
        'ゑ' => 'え',
        _ => c,
    }
}

fn eq_norm(a: &str, b: &str) -> bool {
    a.chars().map(norm_kana).eq(b.chars().map(norm_kana))
}

fn unvoice_rendaku(c: char) -> Option<(char, Option<char>)> {
    match norm_kana(c) {
        'が' => Some(('か', None)),
        'ぎ' => Some(('き', None)),
        'ぐ' => Some(('く', None)),
        'げ' => Some(('け', None)),
        'ご' => Some(('こ', None)),
        'ざ' => Some(('さ', None)),
        'じ' => Some(('し', Some('ち'))),
        'ず' => Some(('す', Some('つ'))),
        'ぜ' => Some(('せ', None)),
        'ぞ' => Some(('そ', None)),
        'だ' => Some(('た', None)),
        'で' => Some(('て', None)),
        'ど' => Some(('と', None)),
        'ば' | 'ぱ' => Some(('は', None)),
        'び' | 'ぴ' => Some(('ひ', None)),
        'ぶ' | 'ぷ' => Some(('ふ', None)),
        'べ' | 'ぺ' => Some(('へ', None)),
        'ぼ' | 'ぽ' => Some(('ほ', None)),
        _ => None,
    }
}

fn eq_rendaku(dict_rd: &str, sung_rd: &str) -> bool {
    let mut di = dict_rd.chars().map(norm_kana);
    let mut si = sung_rd.chars().map(norm_kana);
    let (Some(d0), Some(s0)) = (di.next(), si.next()) else {
        return false;
    };
    let Some((u1, u2)) = unvoice_rendaku(s0) else {
        return false;
    };
    (d0 == u1 || u2 == Some(d0)) && di.eq(si)
}

fn list_matches(list: &str, target: &str, pred: fn(&str, &str) -> bool) -> bool {
    !list.is_empty() && list.split(',').any(|rd| pred(rd, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexicon_loads_sorted_and_covers_core_morphemes() {
        let lex = lexicon();
        assert!(lex.len() > 100_000);
        assert_eq!(lex.offsets.len(), lex.len() + 1);
        assert!(lex.data.len() < 3 * 1024 * 1024);
        assert!(std::mem::size_of_val(&*lex.offsets) < 600 * 1024);
        assert!((0..lex.len() - 1).all(|i| lex.surface_at(i) < lex.surface_at(i + 1)));

        assert_eq!(
            lookup("突然", false).classify("とつぜん", false, false),
            Match::Exact
        );
        assert_eq!(lookup("居", true).classify("い", true, false), Match::Exact);
        assert_eq!(
            lookup("響", true).classify("ひび", true, false),
            Match::Exact
        );
        assert_eq!(lookup("上", true).classify("あ", true, false), Match::Exact);
        assert_eq!(
            lookup("見", false).classify("み", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("今日", false).classify("きょう", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("大人", false).classify("おとな", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("一人", false).classify("ひとり", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("五臓六腑", false).classify("ごぞうろっぷ", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("全能感", false).classify("ぜんのうかん", false, false),
            Match::Exact
        );
        assert_eq!(
            lookup("気付", true).classify("きず", true, false),
            Match::Exact
        );
        assert_eq!(
            lookup("扉", false).classify("どびら", false, true),
            Match::Rendaku
        );
        assert_eq!(
            lookup("扉", false).classify("どびら", false, false),
            Match::WordOtherReading
        );
        assert_eq!(
            lookup("突然居", true).classify("とつぜんい", true, false),
            Match::Unlisted
        );
        assert_eq!(
            lookup("即興", false).classify("いんぷろ", false, false),
            Match::WordOtherReading
        );

        let yoru: Vec<_> = lookup("夜", false).readings_iter(false).collect();
        assert!(yoru.iter().any(|r| r.as_ref() == "よる"));
        let kake: Vec<_> = lookup("駆", false).readings_iter(true).collect();
        assert!(kake.iter().any(|r| r.as_ref() == "か"));
        let derived: Vec<_> = lookup("全能感", false).readings_iter(false).collect();
        assert!(derived.iter().any(|r| r.as_ref() == "ぜんのうかん"));
    }
}
