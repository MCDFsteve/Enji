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

use std::io::{Cursor, Read};
use std::sync::OnceLock;

/// Maximum kanji length indexed directly in the lexicon.
pub(super) const MAX_WORD_LEN: usize = 4;

const LEXICON_ZIP: &[u8] = include_bytes!("jp_lexicon.zip");

static LEXICON: OnceLock<Lexicon> = OnceLock::new();

struct Entry {
    start: u32,
    surf_end: u32,
    stand_end: u32,
    line_end: u32,
}

struct Lexicon {
    data: String,
    entries: Vec<Entry>,
}

impl Lexicon {
    fn load() -> Self {
        let mut data = String::new();
        if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(LEXICON_ZIP))
            && let Ok(mut file) = archive.by_index(0)
        {
            let _ = file.read_to_string(&mut data);
        }
        let mut entries = Vec::with_capacity(data.len() / 24);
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
                if line_end <= line_start {
                    continue;
                }
                let line = &bytes[line_start..line_end];
                let Some(tab1) = line.iter().position(|&b| b == b'\t') else {
                    continue;
                };
                let surf_end = line_start + tab1;
                let rest = &bytes[surf_end + 1..line_end];
                let stand_end = match rest.iter().position(|&b| b == b'\t') {
                    Some(tab2) => surf_end + 1 + tab2,
                    None => line_end,
                };
                entries.push(Entry {
                    start: line_start as u32,
                    surf_end: surf_end as u32,
                    stand_end: stand_end as u32,
                    line_end: line_end as u32,
                });
            }
        }
        Self { data, entries }
    }

    fn raw_lookup(&self, surface: &str) -> Option<(&str, &str)> {
        let idx = self
            .entries
            .binary_search_by(|e| self.data[e.start as usize..e.surf_end as usize].cmp(surface))
            .ok()?;
        let e = &self.entries[idx];
        let standalone = &self.data[e.surf_end as usize + 1..e.stand_end as usize];
        let okuri = if e.stand_end < e.line_end {
            &self.data[e.stand_end as usize + 1..e.line_end as usize]
        } else {
            ""
        };
        Some((standalone, okuri))
    }
}

fn lexicon() -> &'static Lexicon {
    LEXICON.get_or_init(Lexicon::load)
}

#[derive(Clone, Copy)]
pub(super) struct WordReadings {
    standalone: &'static str,
    okuri: &'static str,
    /// For productive 3-kanji derived nouns (`<2-kanji word><1-kanji suffix>`,
    /// e.g. `全能感`), holds the base word's standalone readings and the suffix's
    /// Sino-Japanese readings.
    derived: Option<(&'static str, &'static [&'static str])>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Match {
    Exact,
    Rendaku,
    WordOtherReading,
    Unlisted,
}

impl WordReadings {
    pub(super) const EMPTY: Self = Self {
        standalone: "",
        okuri: "",
        derived: None,
    };

    pub(super) fn has_surface(&self, allow_okuri: bool) -> bool {
        !self.standalone.is_empty()
            || (allow_okuri && !self.okuri.is_empty())
            || self.derived.is_some()
    }

    pub(super) fn classify(&self, reading: &str, allow_okuri: bool, allow_rendaku: bool) -> Match {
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
}

pub(super) fn lookup(surface: &str, allow_okuri: bool) -> WordReadings {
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
        assert!(lex.entries.len() > 100_000);
        assert!(lex.entries.windows(2).all(|w| {
            let a = &lex.data[w[0].start as usize..w[0].surf_end as usize];
            let b = &lex.data[w[1].start as usize..w[1].surf_end as usize];
            a < b
        }));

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
    }
}
