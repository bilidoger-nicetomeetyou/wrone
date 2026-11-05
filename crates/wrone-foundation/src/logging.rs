use tracing_subscriber::EnvFilter;

/// Initialize stderr logging. `WRONE_LOG` uses the usual `tracing` filter
/// syntax; the default is intentionally quiet for a desktop daemon.
pub fn init(debug: bool) {
    let default = if debug { "debug" } else { "info" };
    let filter = EnvFilter::try_from_env("WRONE_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new(format!("wrone={default},warn")));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Never log raw audio, transcript or prompt content by default (F-03).
/// This helper records shape, not content.
pub fn redact_text(text: &str) -> String {
    format!("<redacted:{} chars>", text.chars().count())
}

/// A safe one-line description for debug logs.
pub fn summarize_text(text: &str) -> String {
    let chars = text.chars().count();
    let words = text.split_whitespace().count();
    format!("{chars} chars / {words} words")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_log_redaction_does_not_leak_content() {
        let secret = "这是一段不能进日志的听写内容";
        let redacted = redact_text(secret);
        assert!(!redacted.contains("听写"));
        assert!(redacted.contains("chars"));
    }

    #[test]
    fn summary_counts_shape_only() {
        let summary = summarize_text("hello world");
        assert_eq!(summary, "11 chars / 2 words");
    }
}
