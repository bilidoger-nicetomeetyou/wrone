//! Sentence-ish segmentation for low-latency speech synthesis.
//!
//! Kokoro synthesizes a whole input at once. A long paragraph would therefore
//! block the first audible sample for several seconds. We split the text into
//! short segments and synthesize them sequentially: the first segment is kept
//! especially short so playback can start quickly, later segments may be longer
//! to amortize per-call overhead.
//!
//! The splitter is deliberately language-agnostic: terminal punctuation, soft
//! punctuation and whitespace are all considered, and hard splits never cut an
//! ASCII word in half.

/// First segment budget. Four CJK characters take Kokoro ~0.65 s on this
/// machine; six pushed the first packet to ~0.8-0.9 s under load. ASCII words
/// are never cut, so an English first segment may exceed this budget.
pub const FIRST_SEGMENT_MAX_CHARS: usize = 4;
/// Later segment budget. 28 characters keeps each synthesis call around 1–2 s
/// while avoiding a new call for every short clause.
pub const FOLLOWING_SEGMENT_MAX_CHARS: usize = 28;

const HARD_STOPS: &[char] = &['。', '！', '？', '!', '?', '；', ';', '…', '\n'];
const SOFT_STOPS: &[char] = &['，', ',', '、', '：', ':', '—'];
const CLOSERS: &[char] = &['”', '’', '」', '』', '）', ')', '】', '》', '〉', '"', '\''];

/// Split `text` into ordered, non-overlapping segments.
///
/// Empty and punctuation-only inputs produce an empty vector. Whitespace is
/// trimmed at segment boundaries; leading soft punctuation left over from a
/// hard split is discarded because it carries no phonemes.
pub fn segment_text(text: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut rest = text.trim();
    let mut first = true;

    while !rest.is_empty() {
        let max = if first {
            FIRST_SEGMENT_MAX_CHARS
        } else {
            FOLLOWING_SEGMENT_MAX_CHARS
        };
        let split = choose_split(rest, max, first);
        debug_assert!(split > 0 && split <= rest.len());
        debug_assert!(rest.is_char_boundary(split));

        let head = rest[..split].trim();
        if is_speakable(head) {
            segments.push(head.to_string());
        }

        rest = rest[split..].trim_start();
        // A hard split can land immediately before a comma; do not start the
        // next synthesis call with bare punctuation.
        rest = rest.trim_start_matches(|c: char| SOFT_STOPS.contains(&c));
        first = false;
    }

    segments
}

fn choose_split(text: &str, max_chars: usize, first: bool) -> usize {
    if text.chars().count() <= max_chars {
        return text.len();
    }

    let limit = byte_index_after_chars(text, max_chars);
    let window = &text[..limit];

    if first {
        // Earliest natural pause gives the fastest first packet.
        if let Some(pos) = first_stop(window) {
            return pos;
        }
        if let Some(pos) = first_whitespace(window) {
            return pos;
        }
    } else {
        // Latest hard stop packs complete sentences into one call.
        if let Some(pos) = last_stop(window, HARD_STOPS) {
            return pos;
        }
        if let Some(pos) = last_stop(window, SOFT_STOPS) {
            return pos;
        }
        if let Some(pos) = last_whitespace(window) {
            return pos;
        }
    }

    hard_split_index(text, max_chars)
}

/// End of the first natural pause (hard or soft punctuation) inside `window`.
fn first_stop(window: &str) -> Option<usize> {
    for (index, ch) in window.char_indices() {
        if HARD_STOPS.contains(&ch) || SOFT_STOPS.contains(&ch) {
            let end = include_closers(window, index + ch.len_utf8());
            if is_speakable(&window[..end]) {
                return Some(end);
            }
        }
    }
    None
}

fn last_stop(window: &str, stops: &[char]) -> Option<usize> {
    let mut found = None;
    for (index, ch) in window.char_indices() {
        if stops.contains(&ch) {
            let end = include_closers(window, index + ch.len_utf8());
            if is_speakable(&window[..end]) {
                found = Some(end);
            }
        }
    }
    found
}

fn include_closers(window: &str, mut end: usize) -> usize {
    while let Some(ch) = window[end..].chars().next() {
        if !CLOSERS.contains(&ch) {
            break;
        }
        end += ch.len_utf8();
    }
    end
}

fn first_whitespace(window: &str) -> Option<usize> {
    for (index, ch) in window.char_indices() {
        if ch.is_whitespace() {
            let end = index + ch.len_utf8();
            if is_speakable(&window[..end]) {
                return Some(end);
            }
        }
    }
    None
}

fn last_whitespace(window: &str) -> Option<usize> {
    let mut found = None;
    for (index, ch) in window.char_indices() {
        if ch.is_whitespace() {
            let end = index + ch.len_utf8();
            if is_speakable(&window[..end]) {
                found = Some(end);
            }
        }
    }
    found
}

/// Byte index after `count` characters, or `text.len()` when shorter.
fn byte_index_after_chars(text: &str, count: usize) -> usize {
    text.char_indices()
        .nth(count)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

fn hard_split_index(text: &str, max_chars: usize) -> usize {
    let limit = byte_index_after_chars(text, max_chars);
    if limit == 0 {
        return text.len();
    }
    avoid_splitting_ascii_word(text, limit)
}

/// Move a hard split so that an ASCII word is not cut in half.
///
/// If the split falls inside a word, break before the word. A word that starts
/// at the very beginning and is longer than the budget is kept whole (it is
/// allowed to exceed the budget; splitting it would garble pronunciation).
fn avoid_splitting_ascii_word(text: &str, mut index: usize) -> usize {
    let before = text[..index].chars().next_back();
    let after = text[index..].chars().next();
    let inside_word = before.is_some_and(is_word_char) && after.is_some_and(is_word_char);
    if !inside_word {
        return index;
    }

    while index > 0 {
        let previous = text[..index]
            .chars()
            .next_back()
            .expect("index is not zero");
        if !is_word_char(previous) {
            break;
        }
        index -= previous.len_utf8();
    }

    if index == 0 {
        // The oversized word starts at the beginning; take all of it, plus
        // any punctuation directly attached to it (for example `Hello,`).
        let end = text
            .char_indices()
            .take_while(|(_, ch)| is_word_char(*ch))
            .map(|(start, ch)| start + ch.len_utf8())
            .last()
            .unwrap_or(text.len());
        return include_trailing_punctuation(text, end);
    }

    index
}

/// Extend `end` over punctuation that belongs to the preceding word/sentence.
fn include_trailing_punctuation(text: &str, mut end: usize) -> usize {
    while let Some(ch) = text[end..].chars().next() {
        if !(HARD_STOPS.contains(&ch) || SOFT_STOPS.contains(&ch) || CLOSERS.contains(&ch)) {
            break;
        }
        end += ch.len_utf8();
    }
    end
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '\'' || ch == '-'
}

fn is_speakable(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn char_count(text: &str) -> usize {
        text.chars().count()
    }

    #[test]
    fn empty_and_punctuation_only_inputs_have_no_segments() {
        assert!(segment_text("").is_empty());
        assert!(segment_text("   \n\t ").is_empty());
        assert!(segment_text("。！？，…").is_empty());
    }

    #[test]
    fn first_segment_ends_at_the_earliest_soft_stop() {
        assert_eq!(
            segment_text("你好，世界。今天天气不错。"),
            vec!["你好，", "世界。今天天气不错。"]
        );
    }

    #[test]
    fn first_segment_honours_the_small_budget() {
        let segments = segment_text("这是一个比较长的句子，用来测试首包时间是否能够满足要求。");
        // Four characters keep Kokoro's first packet under the 800 ms budget
        // even when the sentence starts without any punctuation.
        assert_eq!(segments[0], "这是一个");
        assert_eq!(char_count(&segments[0]), 4);
        assert!(segments[1].starts_with("比较长的句子"));
        assert!(segments.iter().all(|segment| is_speakable(segment)));
    }

    #[test]
    fn later_segments_stay_within_budget() {
        let text = "这是一个没有标点的很长句子需要被切分成多段。";
        let segments = segment_text(text);
        assert!(char_count(&segments[0]) <= FIRST_SEGMENT_MAX_CHARS);
        for segment in &segments[1..] {
            assert!(
                char_count(segment) <= FOLLOWING_SEGMENT_MAX_CHARS,
                "{segment:?} has {} chars",
                char_count(segment)
            );
        }
        assert_eq!(segments.concat(), text);
    }

    #[test]
    fn mixed_chinese_and_english() {
        let text = "中英文 mixed content 测试一下首包延迟。";
        let segments = segment_text(text);
        assert_eq!(segments[0], "中英文");
        assert_eq!(segments.join(" "), text);
        assert!(char_count(&segments[0]) <= FIRST_SEGMENT_MAX_CHARS);
    }

    #[test]
    fn english_never_splits_words() {
        let text = "Hello this is a long sentence to test the first packet latency.";
        let segments = segment_text(text);
        for segment in &segments {
            assert!(!segment.trim().is_empty());
        }
        // If a split cut a word, joining with spaces would insert a space in
        // the middle of that word and no longer match the original text.
        assert_eq!(segments.join(" "), text);
    }

    #[test]
    fn english_word_keeps_its_trailing_comma() {
        // A first-segment hard split must not leave the comma behind: it is
        // the only pause marker the next synthesis call would otherwise lose.
        assert_eq!(segment_text("Hello, this is fine.")[0], "Hello,");
    }

    #[test]
    fn oversized_word_is_kept_whole() {
        let word = "supercalifragilisticexpialidocious";
        let segments = segment_text(word);
        assert_eq!(segments, vec![word]);
    }

    #[test]
    fn closing_quotes_stay_with_the_sentence() {
        assert_eq!(
            segment_text("你好。”然后我们继续。"),
            vec!["你好。”", "然后我们继续。"]
        );
    }

    #[test]
    fn long_text_is_fully_covered() {
        let text = "第一句话。第二句话，带着逗号；第三句话没有结束标点但是会继续下去直到超过二十八字符的上限。";
        let segments = segment_text(text);
        assert_eq!(segments.concat(), text);
        assert!(segments.len() >= 2);
    }
}
