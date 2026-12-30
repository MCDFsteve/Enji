//! Unified multilingual search & filtering engine shared by in-page filters
//! and global local search.
//!
//! Supports:
//! - Multi-term whitespace tokenization (AND across tokens, full-width space aware)
//! - Case folding + full-width/half-width ASCII normalization
//! - Local song file name & parent directory matching (`file://` percent-decoded)
//! - Chinese pinyin full/initial/mixed/prefix matching with heteronyms and `ü` (`v`/`u`)
//! - Japanese hiragana/katakana interchange, romaji (Hepburn & common keyboard
//!   spellings, sokuon gemination, syllabic `n`, prolonged sound `ー`, trailing
//!   prefixes), and kanji reading search backed by the shared SudachiDict lexicon.

use crate::jp_dict;
use enji_protocol::enji::Song;
use pinyin::ToPinyinMulti;

/// Compiled multi-term search query reusable across thousands of items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterQuery {
    tokens: Vec<QueryToken>,
}

impl FilterQuery {
    /// Parses `raw` into whitespace-separated AND terms (compatible with ASCII
    /// and Unicode whitespace including full-width space `　`).
    pub fn parse(raw: &str) -> Self {
        let tokens = raw
            .split_whitespace()
            .filter_map(QueryToken::new)
            .collect();
        Self { tokens }
    }

    /// Returns `true` when the query contains no non-whitespace terms.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Returns `true` when every token matches `text`.
    pub fn matches_text(&self, text: &str) -> bool {
        self.tokens.iter().all(|token| token.matches_text(text))
    }

    /// Returns `true` when every token matches at least one field in `fields`.
    pub fn matches_fields(&self, fields: &[&str]) -> bool {
        if self.tokens.is_empty() {
            return true;
        }
        self.tokens
            .iter()
            .all(|token| fields.iter().any(|field| token.matches_text(field)))
    }

    /// Returns `true` when every token matches at least one of the song's
    /// metadata fields (`name`, `artists`, `album`), `extra_fields`, or (for
    /// local songs with a non-empty `file`) its decoded file name or parent
    /// directory name.
    pub fn matches_song(&self, song: &Song, extra_fields: &[&str]) -> bool {
        if self.tokens.is_empty() {
            return true;
        }
        let mut file_parts: Option<(String, String)> = None;
        for token in &self.tokens {
            let mut hit = token.matches_text(&song.name)
                || token.matches_text(&song.artists)
                || token.matches_text(&song.album)
                || extra_fields.iter().any(|field| token.matches_text(field));
            if !hit && !song.file.is_empty() {
                let (file_name, parent_name) =
                    file_parts.get_or_insert_with(|| extract_file_parts(&song.file));
                hit = (!file_name.is_empty() && token.matches_text(file_name))
                    || (!parent_name.is_empty() && token.matches_text(parent_name));
            }
            if !hit {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct QueryToken {
    /// Folded token: full-width ASCII -> half-width, lowercased, katakana -> hiragana, `ｰ` -> `ー`.
    folded: String,
    /// Whether `folded` is pure ASCII (unlocks zero-allocation ASCII fast path).
    folded_is_ascii: bool,
    /// Characters used for Chinese pinyin DP (`'` stripped into `pinyin_boundaries`).
    pinyin_chars: Vec<char>,
    /// `pinyin_boundaries[i]` is `true` when an apostrophe preceded `pinyin_chars[i]`.
    pinyin_boundaries: Vec<bool>,
    /// Whether Chinese pinyin matching can possibly succeed for this token.
    can_match_pinyin: bool,
    /// Characters used for Japanese kana/romaji/kanji DP (macrons expanded).
    jp_chars: Vec<char>,
    /// Whether this token parses as a valid Japanese kana/romaji/mixed query.
    can_match_jp: bool,
    /// Whether `jp_chars` contains any ASCII letter (romaji input).
    jp_has_ascii_alpha: bool,
    /// Whether `jp_chars` contains any hiragana or `'ー'`.
    jp_has_kana: bool,
}

impl QueryToken {
    fn new(raw: &str) -> Option<Self> {
        let mut folded = String::with_capacity(raw.len());
        fold_into(raw, &mut folded);
        if folded.is_empty() {
            return None;
        }
        let folded_is_ascii = folded.is_ascii();

        // Build pinyin token representation: apostrophes mark syllable boundaries.
        let mut pinyin_chars = Vec::with_capacity(folded.len());
        let mut pinyin_boundaries = Vec::with_capacity(folded.len());
        let mut pending_boundary = false;
        let mut has_pinyin_latin = false;
        for c in folded.chars() {
            if c == '\'' {
                pending_boundary = true;
                continue;
            }
            if c.is_ascii_lowercase() || c == 'ü' {
                has_pinyin_latin = true;
            }
            pinyin_chars.push(c);
            pinyin_boundaries.push(pending_boundary);
            pending_boundary = false;
        }
        let can_match_pinyin = has_pinyin_latin && !pinyin_chars.is_empty();

        // Build Japanese token representation (expanding romaji macrons/circumflexes).
        let mut jp_chars = Vec::with_capacity(folded.len());
        let mut jp_has_ascii_alpha = false;
        let mut jp_has_kana = false;
        for c in folded.chars() {
            match c {
                'ā' | 'â' => {
                    jp_chars.push('a');
                    jp_chars.push('a');
                    jp_has_ascii_alpha = true;
                }
                'ī' | 'î' => {
                    jp_chars.push('i');
                    jp_chars.push('i');
                    jp_has_ascii_alpha = true;
                }
                'ū' | 'û' => {
                    jp_chars.push('u');
                    jp_chars.push('u');
                    jp_has_ascii_alpha = true;
                }
                'ē' | 'ê' => {
                    jp_chars.push('e');
                    jp_chars.push('e');
                    jp_has_ascii_alpha = true;
                }
                'ō' | 'ô' => {
                    jp_chars.push('o');
                    jp_chars.push('u');
                    jp_has_ascii_alpha = true;
                }
                _ => {
                    if c.is_ascii_lowercase() {
                        jp_has_ascii_alpha = true;
                    } else if is_hiragana(c) || c == 'ー' {
                        jp_has_kana = true;
                    }
                    jp_chars.push(c);
                }
            }
        }
        let can_match_jp =
            (jp_has_ascii_alpha || jp_has_kana) && is_valid_jp_query(&jp_chars);

        Some(Self {
            folded,
            folded_is_ascii,
            pinyin_chars,
            pinyin_boundaries,
            can_match_pinyin,
            jp_chars,
            can_match_jp,
            jp_has_ascii_alpha,
            jp_has_kana,
        })
    }

    fn matches_text(&self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }

        // Tier 0: zero-allocation ASCII fast path. An ASCII haystack has no
        // CJK or kana, so neither pinyin nor Japanese reading search applies.
        if self.folded_is_ascii && text.is_ascii() {
            return contains_ascii_ignore_case(text.as_bytes(), self.folded.as_bytes());
        }

        // Tier 1a: zero-allocation exact check before folding.
        if text.contains(&self.folded) {
            return true;
        }

        // Tier 1b: single-pass fold (case + full-width ASCII + katakana -> hiragana)
        // while recording whether the target contains kanji or kana.
        let mut folded_text = String::with_capacity(text.len());
        let (has_kanji, has_kana) = fold_into_with_flags(text, &mut folded_text);
        if folded_text.contains(&self.folded) {
            return true;
        }

        // Tier 2: Chinese pinyin DP (zero SudachiDict cost).
        if self.can_match_pinyin
            && has_kanji
            && matches_pinyin(&folded_text, &self.pinyin_chars, &self.pinyin_boundaries)
        {
            return true;
        }

        // Tier 3: Japanese kana / romaji / SudachiDict kanji reading DP.
        // Pure-kana targets never touch `jp_dict`; non-Japanese queries (like
        // `zjl`, `qlx`, `zhoujielun`, `coldplay`) are filtered out by `can_match_jp`.
        if self.can_match_jp
            && (has_kanji || (has_kana && (self.jp_has_ascii_alpha || self.jp_has_kana)))
        {
            return matches_japanese(&folded_text, has_kanji, &self.jp_chars);
        }

        false
    }
}

/// Extracts `(file_name, parent_dir_name)` from a local song URL or path.
/// Uses `bern::files::file_path` for `file://` URLs and falls back to safe
/// percent-decoding + separator splitting for other path/URI forms.
fn extract_file_parts(raw: &str) -> (String, String) {
    if let Some(path) = bern::files::file_path(raw) {
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent_name = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return (file_name, parent_name);
    }

    let stripped = raw.split(['?', '#']).next().unwrap_or(raw);
    let decoded = percent_decode_lossy(stripped);
    let mut last = "";
    let mut prev = "";
    for seg in decoded.split(['/', '\\']).filter(|seg| !seg.is_empty()) {
        prev = last;
        last = seg;
    }
    let parent = if prev.ends_with(':') { "" } else { prev };
    (last.to_string(), parent.to_string())
}

fn percent_decode_lossy(input: &str) -> String {
    if !input.as_bytes().contains(&b'%') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn contains_ascii_ignore_case(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if needle_lower.len() > haystack.len() {
        return false;
    }
    let first = needle_lower[0];
    let limit = haystack.len() - needle_lower.len();
    for i in 0..=limit {
        if haystack[i].to_ascii_lowercase() == first
            && haystack[i + 1..i + needle_lower.len()]
                .iter()
                .zip(&needle_lower[1..])
                .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return true;
        }
    }
    false
}

/// Folds `c`: full-width ASCII (`！..=～`) -> half-width, full-width space -> `' '`,
/// katakana (`ァ..=ヶ`) -> hiragana, half-width prolonged mark `ｰ` -> `ー`,
/// and Unicode lowercase.
#[inline]
fn push_folded_char(c: char, out: &mut String) {
    match c {
        'A'..='Z' => out.push(c.to_ascii_lowercase()),
        'a'..='z' | '0'..='9' | ' ' => out.push(c),
        '\u{3000}' => out.push(' '),
        '\u{FF01}'..='\u{FF5E}' => {
            let ascii = char::from_u32(c as u32 - 0xFEE0).unwrap_or(c);
            out.push(ascii.to_ascii_lowercase());
        }
        'ァ'..='ヶ' => {
            let hira = char::from_u32(c as u32 - 0x60).unwrap_or(c);
            out.push(hira);
        }
        'ｰ' => out.push('ー'),
        '’' => out.push('\''),
        _ if c.is_ascii() => out.push(c),
        _ => {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
}

fn fold_into(text: &str, out: &mut String) {
    for c in text.chars() {
        push_folded_char(c, out);
    }
}

fn fold_into_with_flags(text: &str, out: &mut String) -> (bool, bool) {
    let mut has_kanji = false;
    let mut has_kana = false;
    for c in text.chars() {
        if is_kanji(c) {
            has_kanji = true;
            out.push(c);
        } else if is_hiragana(c) || c == 'ー' {
            has_kana = true;
            out.push(c);
        } else if ('ァ'..='ヶ').contains(&c) {
            has_kana = true;
            out.push(char::from_u32(c as u32 - 0x60).unwrap_or(c));
        } else if c == 'ｰ' {
            has_kana = true;
            out.push('ー');
        } else {
            push_folded_char(c, out);
        }
    }
    (has_kanji, has_kana)
}

#[inline]
fn is_kanji(c: char) -> bool {
    matches!(
        c,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{323AF}'
            | '々'
            | '〆'
            | '〇'
    )
}

#[inline]
fn is_hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{3096}').contains(&c)
}

#[inline]
fn is_small_kana(c: char) -> bool {
    matches!(
        c,
        'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ゕ' | 'ゖ'
    )
}

#[inline]
fn is_skippable_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\'' | '·' | '・')
}

/// Compact bitset of reachable query positions `0..=q_len`.
/// Uses inline `[u64; 2]` (zero heap allocations) for queries up to 127 chars,
/// falling back to a heap `Vec<u64>` for arbitrarily long queries.
#[derive(Clone)]
enum ReachBits {
    Inline([u64; 2]),
    Heap(Vec<u64>),
}

impl ReachBits {
    #[inline]
    fn empty(max_pos: usize) -> Self {
        if max_pos < 128 {
            Self::Inline([0, 0])
        } else {
            Self::Heap(vec![0; max_pos / 64 + 1])
        }
    }

    #[inline]
    fn words(&self) -> &[u64] {
        match self {
            Self::Inline(w) => w,
            Self::Heap(w) => w,
        }
    }

    #[inline]
    fn words_mut(&mut self) -> &mut [u64] {
        match self {
            Self::Inline(w) => w,
            Self::Heap(w) => w,
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.words_mut().fill(0);
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.words().iter().all(|&w| w == 0)
    }

    #[inline]
    fn insert(&mut self, pos: usize) {
        let w = self.words_mut();
        w[pos / 64] |= 1u64 << (pos % 64);
    }

    #[inline]
    fn union_with(&mut self, other: &Self) {
        for (dst, &src) in self.words_mut().iter_mut().zip(other.words().iter()) {
            *dst |= src;
        }
    }

    #[inline]
    fn any(&self, mut f: impl FnMut(usize) -> bool) -> bool {
        for (word_idx, &raw) in self.words().iter().enumerate() {
            let mut word = raw;
            let base = word_idx * 64;
            while word != 0 {
                let bit = word.trailing_zeros() as usize;
                if f(base + bit) {
                    return true;
                }
                word &= word - 1;
            }
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Tier 2: Chinese Pinyin position-state DP
// ---------------------------------------------------------------------------

#[inline]
fn pinyin_char_matches(syl_char: char, query_char: char) -> bool {
    match syl_char {
        'ü' => matches!(query_char, 'v' | 'u' | 'ü'),
        'ê' => matches!(query_char, 'e' | 'ê'),
        _ => syl_char == query_char,
    }
}

fn matches_pinyin(folded_text: &str, query_chars: &[char], boundaries: &[bool]) -> bool {
    let q_len = query_chars.len();
    if q_len == 0 {
        return false;
    }

    let mut cur = ReachBits::empty(q_len);
    let mut next = ReachBits::empty(q_len);

    for c in folded_text.chars() {
        cur.insert(0);
        next.clear();

        if let Some(multi) = c.to_pinyin_multi() {
            // Deduplicate toneless `plain()` readings on the stack (max 11 in pinyin.txt).
            let mut plains = [""; 16];
            let mut count = 0usize;
            for py in multi {
                let plain = py.plain();
                if !plains[..count].contains(&plain) && count < plains.len() {
                    plains[count] = plain;
                    count += 1;
                }
            }

            let hit = cur.any(|q| {
                if q >= q_len {
                    return false;
                }
                if query_chars[q] == c {
                    if q + 1 == q_len {
                        return true;
                    }
                    next.insert(q + 1);
                }
                for &syl in &plains[..count] {
                    let is_digraph_initial =
                        syl.starts_with("zh") || syl.starts_with("ch") || syl.starts_with("sh");
                    let mut matched_all = true;
                    let mut syl_chars = 0usize;
                    for (r, sc) in syl.chars().enumerate() {
                        if q + r >= q_len
                            || (r > 0 && boundaries[q + r])
                            || !pinyin_char_matches(sc, query_chars[q + r])
                        {
                            matched_all = false;
                            break;
                        }
                        syl_chars = r + 1;
                        if q + syl_chars == q_len {
                            return true;
                        }
                        if syl_chars == 1 || (syl_chars == 2 && is_digraph_initial) {
                            next.insert(q + syl_chars);
                        }
                    }
                    if matched_all && syl_chars > 0 {
                        next.insert(q + syl_chars);
                    }
                }
                false
            });
            if hit {
                return true;
            }
        } else {
            if is_skippable_separator(c) {
                next.union_with(&cur);
            }
            let hit = cur.any(|q| {
                if q < q_len && query_chars[q] == c {
                    if q + 1 == q_len {
                        return true;
                    }
                    next.insert(q + 1);
                }
                false
            });
            if hit {
                return true;
            }
        }

        std::mem::swap(&mut cur, &mut next);
    }

    false
}

// ---------------------------------------------------------------------------
// Tier 3: Japanese Kana / Romaji / SudachiDict Kanji Reading DP
// ---------------------------------------------------------------------------

/// All romaji spellings produced by `single_kana_romaji`, `digraph_romaji`, and
/// explicit sokuon spellings, used once per query in `is_valid_jp_query`.
const ALL_ROMAJI: &[&str] = &[
    // Vowels
    "a", "i", "u", "e", "o",
    // K / G
    "ka", "ki", "ku", "ke", "ko", "kya", "kyi", "kyu", "kye", "kyo", "kwa", "kwi", "kwe", "kwo",
    "ga", "gi", "gu", "ge", "go", "gya", "gyi", "gyu", "gye", "gyo", "gwa", "gwi", "gwe", "gwo",
    // S / Z / J
    "sa", "si", "shi", "su", "se", "so", "sya", "syi", "syu", "sye", "syo", "sha", "shu", "she", "sho",
    "za", "zi", "ji", "zu", "ze", "zo", "zya", "zyi", "zyu", "zye", "zyo", "ja", "ju", "je", "jo",
    "jya", "jyi", "jyu", "jye", "jyo",
    // T / C / D
    "ta", "ti", "chi", "tu", "tsu", "te", "to", "tya", "tyi", "tyu", "tye", "tyo",
    "cha", "chu", "che", "cho", "cya", "cyi", "cyu", "cye", "cyo",
    "tsa", "tsi", "tse", "tso", "thi", "thu", "twu",
    "da", "di", "du", "dzu", "de", "do", "dya", "dyi", "dyu", "dye", "dyo", "dhi", "dhu", "dwu",
    // N
    "na", "ni", "nu", "ne", "no", "nya", "nyi", "nyu", "nye", "nyo",
    // H / F / B / P
    "ha", "hi", "hu", "fu", "he", "ho", "hya", "hyi", "hyu", "hye", "hyo",
    "fa", "fi", "fe", "fo", "fya", "fyu", "fyo", "fua", "fui", "fue", "fuo",
    "hua", "hui", "hue", "huo",
    "ba", "bi", "bu", "be", "bo", "bya", "byi", "byu", "bye", "byo",
    "pa", "pi", "pu", "pe", "po", "pya", "pyi", "pyu", "pye", "pyo",
    // M / Y / R / W / V
    "ma", "mi", "mu", "me", "mo", "mya", "myi", "myu", "mye", "myo",
    "ya", "yi", "yu", "ye", "yo",
    "ra", "ri", "ru", "re", "ro", "rya", "ryi", "ryu", "rye", "ryo",
    "wa", "wi", "we", "wo", "wha", "whi", "whe", "who",
    "va", "vi", "vu", "ve", "vo", "vya", "vyu", "vyo",
    // Small kana / explicit sokuon IME forms
    "xa", "xi", "xu", "xe", "xo", "xya", "xyu", "xyo", "xwa", "xka", "xke", "xtu", "xtsu",
    "la", "li", "lu", "le", "lo", "lya", "lyu", "lyo", "lwa", "lka", "lke", "ltu", "ltsu",
];

#[inline]
fn is_geminatable_consonant(b: u8) -> bool {
    matches!(
        b,
        b'b' | b'c'
            | b'd'
            | b'f'
            | b'g'
            | b'h'
            | b'j'
            | b'k'
            | b'm'
            | b'p'
            | b'r'
            | b's'
            | b't'
            | b'v'
            | b'w'
            | b'y'
            | b'z'
    )
}

/// Checks once per query whether `qchars` can be parsed as valid Japanese kana,
/// kanji, symbols, or romaji (including trailing romaji prefixes).
fn is_valid_jp_query(qchars: &[char]) -> bool {
    let n = qchars.len();
    if n == 0 {
        return false;
    }
    let mut reach = vec![false; n + 1];
    reach[0] = true;

    for i in 0..n {
        if !reach[i] {
            continue;
        }
        let c = qchars[i];
        if !c.is_ascii_lowercase() {
            reach[i + 1] = true;
            continue;
        }
        // Syllabic `ん`: `"n"`, `"nn"`, `"n'"`, or `"m"` before `b`/`p`/`m`.
        if c == 'n' {
            reach[i + 1] = true;
            if i + 1 < n && matches!(qchars[i + 1], 'n' | '\'') {
                reach[i + 2] = true;
            }
        } else if c == 'm' && i + 1 < n && matches!(qchars[i + 1], 'b' | 'p' | 'm') {
            reach[i + 1] = true;
        }
        // Sokuon gemination: doubled consonant or `t` before `ch`.
        let b0 = c as u8;
        if is_geminatable_consonant(b0) && i + 1 < n && qchars[i + 1] == c {
            reach[i + 1] = true;
        }
        if c == 't' && i + 2 < n && qchars[i + 1] == 'c' && qchars[i + 2] == 'h' {
            reach[i + 1] = true;
        }
        if c == 't' && i + 2 == n && qchars[i + 1] == 'c' {
            reach[n] = true;
        }
        // Romaji syllables (full match or trailing prefix reaching `n`).
        for &rom in ALL_ROMAJI {
            let bytes = rom.as_bytes();
            if bytes[0] != b0 {
                continue;
            }
            let mut k = 1;
            while k < bytes.len() && i + k < n && qchars[i + k] == bytes[k] as char {
                k += 1;
            }
            if k == bytes.len() {
                reach[i + k] = true;
            } else if i + k == n {
                reach[n] = true;
            }
        }
    }

    reach[n]
}

fn digraph_romaji(c0: char, c1: char) -> Option<&'static [&'static str]> {
    let list: &'static [&'static str] = match (c0, c1) {
        ('き', 'ゃ') => &["kya"],
        ('き', 'ぃ') => &["kyi"],
        ('き', 'ゅ') => &["kyu"],
        ('き', 'ぇ') => &["kye"],
        ('き', 'ょ') => &["kyo"],
        ('ぎ', 'ゃ') => &["gya"],
        ('ぎ', 'ぃ') => &["gyi"],
        ('ぎ', 'ゅ') => &["gyu"],
        ('ぎ', 'ぇ') => &["gye"],
        ('ぎ', 'ょ') => &["gyo"],
        ('し', 'ゃ') => &["sha", "sya"],
        ('し', 'ぃ') => &["syi"],
        ('し', 'ゅ') => &["shu", "syu"],
        ('し', 'ぇ') => &["she", "sye"],
        ('し', 'ょ') => &["sho", "syo"],
        ('じ', 'ゃ') => &["ja", "jya", "zya"],
        ('じ', 'ぃ') => &["jyi", "zyi"],
        ('じ', 'ゅ') => &["ju", "jyu", "zyu"],
        ('じ', 'ぇ') => &["je", "jye", "zye"],
        ('じ', 'ょ') => &["jo", "jyo", "zyo"],
        ('ち', 'ゃ') => &["cha", "tya", "cya"],
        ('ち', 'ぃ') => &["tyi", "cyi"],
        ('ち', 'ゅ') => &["chu", "tyu", "cyu"],
        ('ち', 'ぇ') => &["che", "tye", "cye"],
        ('ち', 'ょ') => &["cho", "tyo", "cyo"],
        ('ぢ', 'ゃ') => &["dya", "ja", "jya", "zya"],
        ('ぢ', 'ぃ') => &["dyi"],
        ('ぢ', 'ゅ') => &["dyu", "ju", "jyu", "zyu"],
        ('ぢ', 'ぇ') => &["dye", "je"],
        ('ぢ', 'ょ') => &["dyo", "jo", "jyo", "zyo"],
        ('に', 'ゃ') => &["nya"],
        ('に', 'ぃ') => &["nyi"],
        ('に', 'ゅ') => &["nyu"],
        ('に', 'ぇ') => &["nye"],
        ('に', 'ょ') => &["nyo"],
        ('ひ', 'ゃ') => &["hya"],
        ('ひ', 'ぃ') => &["hyi"],
        ('ひ', 'ゅ') => &["hyu"],
        ('ひ', 'ぇ') => &["hye"],
        ('ひ', 'ょ') => &["hyo"],
        ('び', 'ゃ') => &["bya"],
        ('び', 'ぃ') => &["byi"],
        ('び', 'ゅ') => &["byu"],
        ('び', 'ぇ') => &["bye"],
        ('び', 'ょ') => &["byo"],
        ('ぴ', 'ゃ') => &["pya"],
        ('ぴ', 'ぃ') => &["pyi"],
        ('ぴ', 'ゅ') => &["pyu"],
        ('ぴ', 'ぇ') => &["pye"],
        ('ぴ', 'ょ') => &["pyo"],
        ('み', 'ゃ') => &["mya"],
        ('み', 'ぃ') => &["myi"],
        ('み', 'ゅ') => &["myu"],
        ('み', 'ぇ') => &["mye"],
        ('み', 'ょ') => &["myo"],
        ('り', 'ゃ') => &["rya"],
        ('り', 'ぃ') => &["ryi"],
        ('り', 'ゅ') => &["ryu"],
        ('り', 'ぇ') => &["rye"],
        ('り', 'ょ') => &["ryo"],
        // Loanword combinations
        ('ふ', 'ぁ') => &["fa", "fua", "hua"],
        ('ふ', 'ぃ') => &["fi", "fui", "hui"],
        ('ふ', 'ぇ') => &["fe", "fue", "hue"],
        ('ふ', 'ぉ') => &["fo", "fuo", "huo"],
        ('ふ', 'ゃ') => &["fya"],
        ('ふ', 'ゅ') => &["fyu"],
        ('ふ', 'ょ') => &["fyo"],
        ('て', 'ぃ') => &["ti", "thi"],
        ('て', 'ゅ') => &["thu"],
        ('で', 'ぃ') => &["di", "dhi"],
        ('で', 'ゅ') => &["dhu"],
        ('と', 'ぅ') => &["tu", "twu"],
        ('ど', 'ぅ') => &["du", "dwu"],
        ('つ', 'ぁ') => &["tsa"],
        ('つ', 'ぃ') => &["tsi"],
        ('つ', 'ぇ') => &["tse"],
        ('つ', 'ぉ') => &["tso"],
        ('う', 'ぁ') => &["wha"],
        ('う', 'ぃ') => &["wi", "whi"],
        ('う', 'ぇ') => &["we", "whe"],
        ('う', 'ぉ') => &["wo", "who"],
        ('ゔ', 'ぁ') => &["va", "ba"],
        ('ゔ', 'ぃ') => &["vi", "bi"],
        ('ゔ', 'ぇ') => &["ve", "be"],
        ('ゔ', 'ぉ') => &["vo", "bo"],
        ('ゔ', 'ゃ') => &["vya"],
        ('ゔ', 'ゅ') => &["vyu"],
        ('ゔ', 'ょ') => &["vyo"],
        ('く', 'ぁ') => &["kwa"],
        ('く', 'ぃ') => &["kwi"],
        ('く', 'ぇ') => &["kwe"],
        ('く', 'ぉ') => &["kwo"],
        ('ぐ', 'ぁ') => &["gwa"],
        ('ぐ', 'ぃ') => &["gwi"],
        ('ぐ', 'ぇ') => &["gwe"],
        ('ぐ', 'ぉ') => &["gwo"],
        ('い', 'ぇ') => &["ye"],
        _ => return None,
    };
    Some(list)
}

fn single_kana_romaji(c: char, is_literal_text: bool) -> &'static [&'static str] {
    match c {
        'あ' => &["a"],
        'い' => &["i", "yi"],
        'う' => &["u"],
        'え' => &["e"],
        'お' => &["o"],
        'か' => &["ka"],
        'き' => &["ki"],
        'く' => &["ku"],
        'け' => &["ke"],
        'こ' => &["ko"],
        'が' => &["ga"],
        'ぎ' => &["gi"],
        'ぐ' => &["gu"],
        'げ' => &["ge"],
        'ご' => &["go"],
        'さ' => &["sa"],
        'し' => &["shi", "si"],
        'す' => &["su"],
        'せ' => &["se"],
        'そ' => &["so"],
        'ざ' => &["za"],
        'じ' => &["ji", "zi"],
        'ず' => &["zu"],
        'ぜ' => &["ze"],
        'ぞ' => &["zo"],
        'た' => &["ta"],
        'ち' => &["chi", "ti"],
        'つ' => &["tsu", "tu"],
        'て' => &["te"],
        'と' => &["to"],
        'だ' => &["da"],
        'ぢ' => &["di", "ji", "zi"],
        'づ' => &["du", "dzu", "zu"],
        'で' => &["de"],
        'ど' => &["do"],
        'な' => &["na"],
        'に' => &["ni"],
        'ぬ' => &["nu"],
        'ね' => &["ne"],
        'の' => &["no"],
        'は' => {
            if is_literal_text {
                &["ha", "wa"]
            } else {
                &["ha"]
            }
        }
        'ひ' => &["hi"],
        'ふ' => &["fu", "hu"],
        'へ' => {
            if is_literal_text {
                &["he", "e"]
            } else {
                &["he"]
            }
        }
        'ほ' => &["ho"],
        'ば' => &["ba"],
        'び' => &["bi"],
        'ぶ' => &["bu"],
        'べ' => &["be"],
        'ぼ' => &["bo"],
        'ぱ' => &["pa"],
        'ぴ' => &["pi"],
        'ぷ' => &["pu"],
        'ぺ' => &["pe"],
        'ぽ' => &["po"],
        'ま' => &["ma"],
        'み' => &["mi"],
        'む' => &["mu"],
        'め' => &["me"],
        'も' => &["mo"],
        'や' => &["ya"],
        'ゆ' => &["yu"],
        'よ' => &["yo"],
        'ら' => &["ra"],
        'り' => &["ri"],
        'る' => &["ru"],
        'れ' => &["re"],
        'ろ' => &["ro"],
        'わ' => &["wa"],
        'ゐ' => &["wi", "i"],
        'ゑ' => &["we", "e"],
        'を' => &["wo", "o"],
        'ゔ' => &["vu", "bu"],
        'ぁ' => &["xa", "la", "a"],
        'ぃ' => &["xi", "li", "i"],
        'ぅ' => &["xu", "lu", "u"],
        'ぇ' => &["xe", "le", "e"],
        'ぉ' => &["xo", "lo", "o"],
        'ゃ' => &["xya", "lya", "ya"],
        'ゅ' => &["xyu", "lyu", "yu"],
        'ょ' => &["xyo", "lyo", "yo"],
        'ゎ' => &["xwa", "lwa", "wa"],
        'ゕ' => &["xka", "lka", "ka"],
        'ゖ' => &["xke", "lke", "ke"],
        _ => &[],
    }
}

#[inline]
fn kana_vowel(c: char) -> Option<char> {
    match c {
        'あ' | 'か' | 'が' | 'さ' | 'ざ' | 'た' | 'だ' | 'な' | 'は' | 'ば' | 'ぱ' | 'ま'
        | 'や' | 'ら' | 'わ' | 'ぁ' | 'ゃ' | 'ゎ' | 'ゕ' => Some('a'),
        'い' | 'き' | 'ぎ' | 'し' | 'じ' | 'ち' | 'ぢ' | 'に' | 'ひ' | 'び' | 'ぴ' | 'み'
        | 'り' | 'ゐ' | 'ぃ' => Some('i'),
        'う' | 'く' | 'ぐ' | 'す' | 'ず' | 'つ' | 'づ' | 'ぬ' | 'ふ' | 'ぶ' | 'ぷ' | 'む'
        | 'ゆ' | 'る' | 'ゔ' | 'ぅ' | 'ゅ' => Some('u'),
        'え' | 'け' | 'げ' | 'せ' | 'ぜ' | 'て' | 'で' | 'ね' | 'へ' | 'べ' | 'ぺ' | 'め'
        | 'れ' | 'ゑ' | 'ぇ' | 'ゖ' => Some('e'),
        'お' | 'こ' | 'ご' | 'そ' | 'ぞ' | 'と' | 'ど' | 'の' | 'ほ' | 'ぼ' | 'ぽ' | 'も'
        | 'よ' | 'ろ' | 'を' | 'ぉ' | 'ょ' => Some('o'),
        _ => None,
    }
}

#[inline]
fn matches_prolonged_vowel(prev_vowel: Option<char>, qc: char) -> bool {
    match prev_vowel {
        Some('a') => matches!(qc, 'a' | 'あ'),
        Some('i') => matches!(qc, 'i' | 'い'),
        Some('u') => matches!(qc, 'u' | 'う'),
        Some('e') => matches!(qc, 'e' | 'i' | 'え' | 'い'),
        Some('o') => matches!(qc, 'o' | 'u' | 'お' | 'う'),
        _ => matches!(qc, 'a' | 'i' | 'u' | 'e' | 'o' | 'あ' | 'い' | 'う' | 'え' | 'お'),
    }
}

#[inline]
fn norm_kana_equiv(c: char) -> char {
    match c {
        'ぢ' => 'じ',
        'づ' => 'ず',
        'ゐ' => 'い',
        'ゑ' => 'え',
        _ => c,
    }
}

#[inline]
fn voice_rendaku(c: char) -> (Option<char>, Option<char>) {
    match c {
        'か' => (Some('が'), None),
        'き' => (Some('ぎ'), None),
        'く' => (Some('ぐ'), None),
        'け' => (Some('げ'), None),
        'こ' => (Some('ご'), None),
        'さ' => (Some('ざ'), None),
        'し' => (Some('じ'), None),
        'す' => (Some('ず'), None),
        'せ' => (Some('ぜ'), None),
        'そ' => (Some('ぞ'), None),
        'た' => (Some('だ'), None),
        'ち' => (Some('ぢ'), None),
        'つ' => (Some('づ'), None),
        'て' => (Some('で'), None),
        'と' => (Some('ど'), None),
        'は' => (Some('ば'), Some('ぱ')),
        'ひ' => (Some('び'), Some('ぴ')),
        'ふ' => (Some('ぶ'), Some('ぷ')),
        'へ' => (Some('べ'), Some('ぺ')),
        'ほ' => (Some('ぼ'), Some('ぽ')),
        _ => (None, None),
    }
}

/// Matches ASCII romaji string `rom` against `qchars[q..]`.
/// Returns `true` immediately when the end of `qchars` is reached (including
/// a trailing prefix of `rom`); otherwise inserts `q + rom.len()` into `out`.
#[inline]
fn match_romaji_at(qchars: &[char], q: usize, rom: &str, out: &mut ReachBits) -> bool {
    let q_len = qchars.len();
    let bytes = rom.as_bytes();
    let mut k = 0;
    while k < bytes.len() && q + k < q_len {
        if qchars[q + k] != bytes[k] as char {
            return false;
        }
        k += 1;
    }
    if k == 0 {
        return false;
    }
    if q + k == q_len {
        return true;
    }
    if k == bytes.len() {
        out.insert(q + k);
    }
    false
}

#[inline]
fn match_geminated_romaji_at(
    qchars: &[char],
    q: usize,
    first: u8,
    rom: &str,
    out: &mut ReachBits,
) -> bool {
    let q_len = qchars.len();
    if q >= q_len || qchars[q] != first as char {
        return false;
    }
    if q + 1 == q_len {
        return true;
    }
    match_romaji_at(qchars, q + 1, rom, out)
}

fn step_romaji_list(
    qchars: &[char],
    romajis: &[&str],
    in_normal: &ReachBits,
    in_sokuon: &ReachBits,
    out_normal: &mut ReachBits,
) -> bool {
    if in_normal.any(|q| {
        romajis
            .iter()
            .any(|&rom| match_romaji_at(qchars, q, rom, out_normal))
    }) {
        return true;
    }
    if !in_sokuon.is_empty()
        && in_sokuon.any(|q| {
            romajis.iter().any(|&rom| {
                let b0 = rom.as_bytes()[0];
                (is_geminatable_consonant(b0)
                    && match_geminated_romaji_at(qchars, q, b0, rom, out_normal))
                    || (rom.starts_with("ch")
                        && match_geminated_romaji_at(qchars, q, b't', rom, out_normal))
            })
        })
    {
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn step_single_kana(
    c: char,
    prev_vowel: Option<char>,
    is_literal_text: bool,
    qchars: &[char],
    in_normal: &ReachBits,
    in_sokuon: &ReachBits,
    out_normal: &mut ReachBits,
    out_sokuon: &mut ReachBits,
) -> bool {
    let q_len = qchars.len();
    match c {
        'っ' => {
            if in_normal.any(|q| {
                if q >= q_len {
                    return false;
                }
                if qchars[q] == 'っ' {
                    if q + 1 == q_len {
                        return true;
                    }
                    out_normal.insert(q + 1);
                }
                ["xtu", "ltu", "xtsu", "ltsu"]
                    .iter()
                    .any(|&rom| match_romaji_at(qchars, q, rom, out_normal))
            }) {
                return true;
            }
            out_sokuon.union_with(in_normal);
            false
        }
        'ん' => in_normal.any(|q| {
            if q >= q_len {
                return false;
            }
            match qchars[q] {
                'ん' => {
                    if q + 1 == q_len {
                        return true;
                    }
                    out_normal.insert(q + 1);
                }
                'n' => {
                    if q + 1 == q_len {
                        return true;
                    }
                    out_normal.insert(q + 1);
                    if q + 1 < q_len && matches!(qchars[q + 1], 'n' | '\'') {
                        if q + 2 == q_len {
                            return true;
                        }
                        out_normal.insert(q + 2);
                    }
                }
                'm' if q + 1 < q_len && matches!(qchars[q + 1], 'b' | 'p' | 'm') => {
                    out_normal.insert(q + 1);
                }
                _ => {}
            }
            false
        }),
        'ー' => {
            // Optional omission of prolonged sound mark (e.g. `kohi` -> `コーヒー`).
            out_normal.union_with(in_normal);
            in_normal.any(|q| {
                if q < q_len
                    && (matches!(qchars[q], 'ー' | '-')
                        || matches_prolonged_vowel(prev_vowel, qchars[q]))
                {
                    if q + 1 == q_len {
                        return true;
                    }
                    out_normal.insert(q + 1);
                }
                false
            })
        }
        _ => {
            let nc = norm_kana_equiv(c);
            if in_normal.any(|q| {
                if q < q_len && norm_kana_equiv(qchars[q]) == nc {
                    if q + 1 == q_len {
                        return true;
                    }
                    out_normal.insert(q + 1);
                }
                false
            }) {
                return true;
            }
            let romajis = single_kana_romaji(c, is_literal_text);
            step_romaji_list(qchars, romajis, in_normal, in_sokuon, out_normal)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step_kana_reading(
    rd: &str,
    first_override: Option<char>,
    qchars: &[char],
    in_normal: &ReachBits,
    in_sokuon: &ReachBits,
    out_normal: &mut ReachBits,
    out_sokuon: &mut ReachBits,
    scratch_chars: &mut Vec<char>,
    scratch_normal: &mut Vec<ReachBits>,
    scratch_sokuon: &mut Vec<ReachBits>,
) -> bool {
    scratch_chars.clear();
    scratch_chars.extend(rd.chars());
    let r_len = scratch_chars.len();
    if r_len == 0 {
        return false;
    }
    if let Some(first) = first_override {
        scratch_chars[0] = first;
    }

    let q_len = qchars.len();
    if scratch_normal.len() <= r_len {
        scratch_normal.resize_with(r_len + 1, || ReachBits::empty(q_len));
        scratch_sokuon.resize_with(r_len + 1, || ReachBits::empty(q_len));
    }
    for k in 0..=r_len {
        scratch_normal[k].clear();
        scratch_sokuon[k].clear();
    }
    scratch_normal[0].union_with(in_normal);
    scratch_sokuon[0].union_with(in_sokuon);

    for k in 0..r_len {
        if k > 0 && !is_small_kana(scratch_chars[k]) {
            scratch_normal[k].insert(0);
        }
        if scratch_normal[k].is_empty() && scratch_sokuon[k].is_empty() {
            continue;
        }
        let cur_normal = scratch_normal[k].clone();
        let cur_sokuon = scratch_sokuon[k].clone();
        let c = scratch_chars[k];

        if k + 1 < r_len
            && let Some(romajis) = digraph_romaji(c, scratch_chars[k + 1])
            && step_romaji_list(
                qchars,
                romajis,
                &cur_normal,
                &cur_sokuon,
                &mut scratch_normal[k + 2],
            )
        {
            return true;
        }

        let prev_vowel = k.checked_sub(1).and_then(|p| kana_vowel(scratch_chars[p]));
        if step_single_kana(
            c,
            prev_vowel,
            false,
            qchars,
            &cur_normal,
            &cur_sokuon,
            &mut scratch_normal[k + 1],
            &mut scratch_sokuon[k + 1],
        ) {
            return true;
        }
    }

    out_normal.union_with(&scratch_normal[r_len]);
    out_sokuon.union_with(&scratch_sokuon[r_len]);
    false
}

fn matches_japanese(folded_text: &str, has_kanji: bool, qchars: &[char]) -> bool {
    let q_len = qchars.len();
    if q_len == 0 {
        return false;
    }

    let target: Vec<(usize, char)> = folded_text.char_indices().collect();
    let t_len = target.len();
    if t_len == 0 {
        return false;
    }
    let total_bytes = folded_text.len();

    let mut dp_normal = vec![ReachBits::empty(q_len); t_len + 1];
    let mut dp_sokuon = vec![ReachBits::empty(q_len); t_len + 1];

    // Scratch buffers reused across all kanji readings (only allocated when needed).
    let mut scratch_chars: Vec<char> = Vec::new();
    let mut scratch_normal: Vec<ReachBits> = Vec::new();
    let mut scratch_sokuon: Vec<ReachBits> = Vec::new();

    for i in 0..t_len {
        dp_normal[i].insert(0);
        let cur_normal = dp_normal[i].clone();
        let cur_sokuon = dp_sokuon[i].clone();
        let (byte_start, c) = target[i];

        if has_kanji && is_kanji(c) {
            // Literal kanji step (supports mixed queries such as `夜nikakeru`).
            if cur_normal.any(|q| {
                if q < q_len && qchars[q] == c {
                    if q + 1 == q_len {
                        return true;
                    }
                    dp_normal[i + 1].insert(q + 1);
                }
                false
            }) {
                return true;
            }

            // Contiguous kanji span lookups (1..=MAX_WORD_LEN) via shared SudachiDict.
            let mut run_end = i + 1;
            while run_end < t_len && is_kanji(target[run_end].1) {
                run_end += 1;
            }
            let max_len = (run_end - i).min(jp_dict::MAX_WORD_LEN);
            let run_has_following_kana = run_end < t_len && is_hiragana(target[run_end].1);
            let allow_rendaku = i > 0 && is_kanji(target[i - 1].1);

            for len in 1..=max_len {
                let end = i + len;
                let byte_end = if end < t_len {
                    target[end].0
                } else {
                    total_bytes
                };
                let surface = &folded_text[byte_start..byte_end];
                let entry = jp_dict::lookup(surface, false);
                let include_okuri =
                    (end == run_end && run_has_following_kana) || !entry.has_surface(false);
                if !entry.has_surface(include_okuri) {
                    continue;
                }

                for reading in entry.readings_iter(include_okuri) {
                    let rd: &str = reading.as_ref();
                    if step_kana_reading(
                        rd,
                        None,
                        qchars,
                        &cur_normal,
                        &cur_sokuon,
                        &mut dp_normal[end],
                        &mut dp_sokuon[end],
                        &mut scratch_chars,
                        &mut scratch_normal,
                        &mut scratch_sokuon,
                    ) {
                        return true;
                    }
                    if allow_rendaku && let Some(first_ch) = rd.chars().next() {
                        let (v1, v2) = voice_rendaku(first_ch);
                        for voiced in [v1, v2].into_iter().flatten() {
                            if step_kana_reading(
                                rd,
                                Some(voiced),
                                qchars,
                                &cur_normal,
                                &cur_sokuon,
                                &mut dp_normal[end],
                                &mut dp_sokuon[end],
                                &mut scratch_chars,
                                &mut scratch_normal,
                                &mut scratch_sokuon,
                            ) {
                                return true;
                            }
                        }
                    }
                }
            }
        } else if is_hiragana(c) || c == 'ー' {
            if i + 1 < t_len
                && let Some(romajis) = digraph_romaji(c, target[i + 1].1)
                && step_romaji_list(
                    qchars,
                    romajis,
                    &cur_normal,
                    &cur_sokuon,
                    &mut dp_normal[i + 2],
                )
            {
                return true;
            }
            let prev_vowel = i.checked_sub(1).and_then(|p| kana_vowel(target[p].1));
            if step_single_kana(
                c,
                prev_vowel,
                true,
                qchars,
                &cur_normal,
                &cur_sokuon,
                &mut dp_normal[i + 1],
                &mut dp_sokuon[i + 1],
            ) {
                return true;
            }
        } else {
            if is_skippable_separator(c) {
                dp_normal[i + 1].union_with(&cur_normal);
                dp_sokuon[i + 1].union_with(&cur_sokuon);
            }
            if cur_normal.any(|q| {
                if q < q_len && qchars[q] == c {
                    if q + 1 == q_len {
                        return true;
                    }
                    dp_normal[i + 1].insert(q + 1);
                }
                false
            }) {
                return true;
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use bern::media::MediaSource;

    fn make_song(name: &str, artists: &str, album: &str, file: &str) -> Song {
        Song {
            id: 1,
            index: 0,
            rank: 1,
            name: name.into(),
            artists: artists.into(),
            artist_list: Vec::new(),
            album: album.into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 180.0,
            duration: "3:00".into(),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: file.into(),
            plays: 0,
            added: 0,
            place: 0,
            downloaded: false,
        }
    }

    #[test]
    fn empty_and_whitespace_queries_match_everything() {
        let empty = FilterQuery::parse("");
        assert!(empty.is_empty());
        assert!(empty.matches_text("anything"));
        assert!(empty.matches_fields(&["foo", "bar"]));

        let spaces = FilterQuery::parse("   \t　\n ");
        assert!(spaces.is_empty());
        assert!(spaces.matches_text(""));
    }

    #[test]
    fn multi_term_and_case_and_fullwidth_normalization() {
        let q = FilterQuery::parse("  BLUE　sky ");
        assert!(!q.is_empty());
        assert!(q.matches_text("Deep Blue Sky (Remix)"));
        assert!(!q.matches_text("Blue Ocean"));
        assert!(q.matches_fields(&["Blue", "Skyline"]));
        assert!(!q.matches_fields(&["Blue", "Ocean"]));

        assert!(FilterQuery::parse("ＡＢＣ１２３").matches_text("abc123"));
        assert!(FilterQuery::parse("abc123").matches_text("ＡＢＣ１２３"));
        assert!(FilterQuery::parse("(live)").matches_text("晴天（Live）"));
    }

    #[test]
    fn chinese_pinyin_full_initials_mixed_prefix_and_heteronyms() {
        // 周杰伦: full, initials, mixed, digraph initial, partial trailing prefix
        for q in ["zjl", "zhoujielun", "zhoujl", "zjlun", "zhjl", "zhouji", "jielun", "周jl"] {
            assert!(
                FilterQuery::parse(q).matches_text("周杰伦"),
                "expected `{q}` to match 周杰伦"
            );
        }
        assert!(!FilterQuery::parse("zhoujun").matches_text("周杰伦"));

        // 七里香
        for q in ["qlx", "qilixiang", "qilix", "qilixia", "qlxiang"] {
            assert!(
                FilterQuery::parse(q).matches_text("七里香"),
                "expected `{q}` to match 七里香"
            );
        }

        // 多音字: 音乐 (yinyue / yinle), 旅行 (lvxing / luxing / lüxing)
        assert!(FilterQuery::parse("yinyue").matches_text("音乐"));
        assert!(FilterQuery::parse("yinle").matches_text("音乐"));
        assert!(FilterQuery::parse("yy").matches_text("音乐"));
        assert!(FilterQuery::parse("yl").matches_text("音乐"));

        assert!(FilterQuery::parse("lvxing").matches_text("旅行"));
        assert!(FilterQuery::parse("luxing").matches_text("旅行"));
        assert!(FilterQuery::parse("lüxing").matches_text("旅行"));
        assert!(FilterQuery::parse("lx").matches_text("旅行"));

        // Apostrophe syllable boundary
        assert!(FilterQuery::parse("xi'an").matches_text("西安"));
        assert!(!FilterQuery::parse("xi'an").matches_text("鲜"));
    }

    #[test]
    fn japanese_kana_interchange_and_romaji_variants() {
        // Hiragana <-> Katakana
        assert!(FilterQuery::parse("あいどる").matches_text("アイドル"));
        assert!(FilterQuery::parse("アイドル").matches_text("あいどる"));
        assert!(FilterQuery::parse("れもん").matches_text("レモン"));

        // Romaji prefixes & full forms
        assert!(FilterQuery::parse("aido").matches_text("アイドル"));
        assert!(FilterQuery::parse("aidoru").matches_text("アイドル"));
        assert!(FilterQuery::parse("rem").matches_text("レモン"));
        assert!(FilterQuery::parse("remon").matches_text("レモン"));

        // Hepburn vs keyboard spellings: shi/si, chi/ti, tsu/tu, fu/hu, ji/zi
        assert!(FilterQuery::parse("shi").matches_text("しずか"));
        assert!(FilterQuery::parse("si").matches_text("しずか"));
        assert!(FilterQuery::parse("chi").matches_text("ちいさな"));
        assert!(FilterQuery::parse("ti").matches_text("ちいさな"));
        assert!(FilterQuery::parse("tsu").matches_text("つばさ"));
        assert!(FilterQuery::parse("tu").matches_text("つばさ"));
        assert!(FilterQuery::parse("fu").matches_text("ふゆ"));
        assert!(FilterQuery::parse("hu").matches_text("ふゆ"));
        assert!(FilterQuery::parse("ji").matches_text("じだい"));
        assert!(FilterQuery::parse("zi").matches_text("じだい"));

        // Sokuon gemination: kk, tt, ss, pp, tch/cch, prefix before second consonant
        assert!(FilterQuery::parse("gakkou").matches_text("がっこう"));
        assert!(FilterQuery::parse("gak").matches_text("がっこう"));
        assert!(FilterQuery::parse("kitte").matches_text("きって"));
        assert!(FilterQuery::parse("zasshi").matches_text("ざっし"));
        assert!(FilterQuery::parse("zassi").matches_text("ざっし"));
        assert!(FilterQuery::parse("nippon").matches_text("にっぽん"));
        assert!(FilterQuery::parse("kocchi").matches_text("こっち"));
        assert!(FilterQuery::parse("kotchi").matches_text("こっち"));
        assert!(FilterQuery::parse("kotti").matches_text("こっち"));

        // Syllabic n: n / nn / n' / m before b/p
        assert!(FilterQuery::parse("renai").matches_text("れんあい"));
        assert!(FilterQuery::parse("rennai").matches_text("れんあい"));
        assert!(FilterQuery::parse("ren'ai").matches_text("れんあい"));
        assert!(FilterQuery::parse("sembon").matches_text("せんぼん"));

        // Prolonged sound mark `ー`: repeated vowel, hyphen, ou, or omitted
        assert!(FilterQuery::parse("koohii").matches_text("コーヒー"));
        assert!(FilterQuery::parse("kouhii").matches_text("コーヒー"));
        assert!(FilterQuery::parse("ko-hi-").matches_text("コーヒー"));
        assert!(FilterQuery::parse("kohi").matches_text("コーヒー"));
        assert!(FilterQuery::parse("paatii").matches_text("パーティー"));
        assert!(FilterQuery::parse("pati").matches_text("パーティー"));
    }

    #[test]
    fn japanese_kanji_reading_search_via_sudachidict() {
        // 夜に駆ける
        for q in ["yoru", "よる", "yorunikakeru", "よるにかける", "kakeru", "かける", "夜nikakeru"] {
            assert!(
                FilterQuery::parse(q).matches_text("夜に駆ける"),
                "expected `{q}` to match 夜に駆ける"
            );
        }

        // 紅蓮華
        for q in ["gurenge", "ぐれんげ", "guren", "ぐれん"] {
            assert!(
                FilterQuery::parse(q).matches_text("紅蓮華"),
                "expected `{q}` to match 紅蓮華"
            );
        }

        // 千本桜
        for q in ["senbon", "zakura", "sakura", "senbonzakura", "senbonsakura", "せんぼんざくら", "sembon"] {
            assert!(
                FilterQuery::parse(q).matches_text("千本桜"),
                "expected `{q}` to match 千本桜"
            );
        }

        // 君の名は (particle `は` -> `wa`)
        assert!(FilterQuery::parse("kiminonawa").matches_text("君の名は"));
        assert!(FilterQuery::parse("zennoukan").matches_text("全能感"));
    }

    #[test]
    fn non_japanese_queries_skip_jp_matcher_cleanly() {
        assert!(!is_valid_jp_query(&['z', 'j', 'l']));
        assert!(!is_valid_jp_query(&['q', 'l', 'x']));
        assert!(!is_valid_jp_query(&['z', 'h', 'o', 'u', 'j', 'i', 'e', 'l', 'u', 'n']));
        assert!(!is_valid_jp_query(&['l', 'v', 'x', 'i', 'n', 'g']));
        assert!(is_valid_jp_query(&['y', 'o', 'r', 'u', 'n', 'i', 'k', 'a', 'k', 'e', 'r', 'u']));
        assert!(is_valid_jp_query(&['r', 'e', 'm']));
        assert!(is_valid_jp_query(&['g', 'a', 'k']));
    }

    #[test]
    fn matches_song_includes_metadata_extra_fields_and_decoded_local_paths() {
        let song = make_song(
            "夜に駆ける",
            "YOASOBI",
            "THE BOOK",
            "file:///Users/alice/Music/J-Pop%20Hits/01%20%E5%A4%9C%E3%81%AB%E9%A7%86%E3%81%91%E3%82%8B.flac",
        );

        // Multi-term across artist + kanji reading
        assert!(FilterQuery::parse("yoasobi yorunikakeru").matches_song(&song, &[]));
        // Decoded parent directory & file name
        assert!(FilterQuery::parse("j-pop flac").matches_song(&song, &[]));
        assert!(FilterQuery::parse("hits yoru").matches_song(&song, &[]));
        // Extra fields
        assert!(FilterQuery::parse("favorite yoasobi").matches_song(&song, &["Favorite 2026"]));
        // Non-matching grandparent directory is NOT matched (only file name + parent dir)
        assert!(!FilterQuery::parse("alice").matches_song(&song, &[]));

        // Fallback path decoding when not a `file://` URL
        let fallback_song = make_song(
            "Track 01",
            "Unknown",
            "",
            r"C:\Music\周杰伦\01%20%E6%99%B4%E5%A4%A9.mp3",
        );
        assert!(FilterQuery::parse("zjl qingtian").matches_song(&fallback_song, &[]));
        assert!(FilterQuery::parse("mp3").matches_song(&fallback_song, &[]));
    }
}
