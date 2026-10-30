use wrone_foundation::contracts::Language;

const DISALLOWED_PREFIXES: &[&str] = &[
    "as an ai",
    "i cannot",
    "i can't",
    "sorry",
    "以下是",
    "好的，",
    "当然可以",
    "作为一个人工智能",
    "作为一个ai",
    "作为一个 ai",
];

/// Validate an LLM rewrite before it is allowed to reach the input context.
/// Returning `None` means "fall back to the raw transcript".
pub fn sanitize_output(input: &str, output: &str, language: Language) -> Option<String> {
    let mut cleaned = output.trim().to_string();
    cleaned = strip_code_fence(&cleaned);
    cleaned = cleaned.trim().trim_matches('"').trim().to_string();
    if cleaned.is_empty() {
        return None;
    }

    let lower = cleaned.to_lowercase();
    if DISALLOWED_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return None;
    }
    if cleaned.contains("```") || cleaned.contains("作为AI") || cleaned.contains("作为 AI") {
        return None;
    }

    let input_chars = input.chars().count().max(1);
    let output_chars = cleaned.chars().count();
    if output_chars > input_chars.saturating_mul(3).saturating_add(80) {
        return None;
    }
    if output_chars < input_chars / 4 {
        return None;
    }

    if !language_shape_ok(input, &cleaned, language) {
        return None;
    }

    Some(cleaned)
}

fn strip_code_fence(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest
            .strip_prefix("text")
            .or_else(|| rest.strip_prefix("plaintext"))
            .unwrap_or(rest);
        return rest.trim().trim_end_matches("```").trim().to_string();
    }
    trimmed.to_string()
}

fn language_shape_ok(input: &str, output: &str, language: Language) -> bool {
    let input_has_cjk = input.chars().any(is_cjk);
    let output_has_cjk = output.chars().any(is_cjk);
    match language {
        Language::Zh => output_has_cjk,
        Language::En => !output_has_cjk || input_has_cjk,
        Language::Mixed | Language::Auto => {
            // A purely Chinese input must not turn into a purely English answer.
            if input_has_cjk && !output_has_cjk {
                return false;
            }
            true
        }
    }
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_normal_cleanup() {
        let result = sanitize_output(
            "嗯那个我们明天下午三点开会",
            "我们明天下午三点开会。",
            Language::Zh,
        );
        assert_eq!(result.as_deref(), Some("我们明天下午三点开会。"));
    }

    #[test]
    fn strips_code_fences_and_quotes() {
        let result = sanitize_output(
            "hello world",
            "```text\n\"Hello, world.\"\n```",
            Language::En,
        );
        assert_eq!(result.as_deref(), Some("Hello, world."));
    }

    #[test]
    fn rejects_assistant_answers() {
        assert!(
            sanitize_output(
                "what time is it",
                "I cannot answer that because I am an AI.",
                Language::En
            )
            .is_none()
        );
        assert!(sanitize_output("你好", "以下是整理后的文本：你好。", Language::Zh).is_none());
    }

    #[test]
    fn rejects_runaway_expansion() {
        assert!(sanitize_output("你好", &"你好。".repeat(200), Language::Zh).is_none());
    }

    #[test]
    fn rejects_language_flip() {
        assert!(sanitize_output("我们明天开会", "We will meet tomorrow.", Language::Zh).is_none());
    }

    #[test]
    fn rejects_empty() {
        assert!(sanitize_output("hello", "   ", Language::En).is_none());
    }
}
