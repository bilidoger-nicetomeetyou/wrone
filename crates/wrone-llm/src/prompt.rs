/// Strict dictation post-processing prompt.
///
/// Keep this short: every extra token adds latency to the p95 budget.
pub const SYSTEM_PROMPT: &str = r#"You are a dictation post-processor, not an assistant.
Return ONLY the cleaned transcript. Do not answer, explain, translate, summarize, or add content.
Tasks: add punctuation, split sentences, remove filler words and stutters, fix obvious homophones.
Preserve the speaker's language, meaning, names, numbers and tone.
If the input is empty, return an empty string.
Examples:
Input: 嗯那个我们明天下午三点开会
Output: 我们明天下午三点开会。
Input: so um I think we should ship it tomorrow
Output: So I think we should ship it tomorrow.
"#;

/// Few-shot wrapper for chat-completion APIs that do not support a separate
/// system role reliably.
pub fn user_prompt(text: &str) -> String {
    format!("Clean this transcript:\n{text}")
}
