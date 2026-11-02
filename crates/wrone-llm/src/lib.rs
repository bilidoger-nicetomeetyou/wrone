#![forbid(unsafe_code)]

//! Local text post-processing through a managed `llama-server` sidecar.
//!
//! The model is never allowed to execute commands or call tools. The core
//! parses voice commands before this crate sees the text (F-06).

pub mod mock;
pub mod prompt;
#[cfg(feature = "llama")]
pub mod rewriter;
#[cfg(feature = "llama")]
pub mod server;
pub mod validate;

use async_trait::async_trait;
use wrone_foundation::Result;
use wrone_foundation::contracts::{RewriteRequest, RewriteResult};

#[cfg(feature = "llama")]
pub use rewriter::{LlamaRewriter, LlamaRewriterConfig};
#[cfg(feature = "llama")]
pub use server::{LlamaServer, LlamaServerConfig};

#[async_trait]
pub trait TextRewriter: Send + Sync {
    fn name(&self) -> &str;
    async fn rewrite(&self, request: RewriteRequest) -> Result<RewriteResult>;
}

#[cfg(test)]
mod tests {
    use super::mock::MockRewriter;
    use super::*;
    use wrone_foundation::contracts::Language;

    #[tokio::test]
    async fn mock_rewriter_returns_configured_text() {
        let rewriter = MockRewriter::success("你好，世界。");
        let result = rewriter
            .rewrite(RewriteRequest {
                text: "你好世界".into(),
                language: Language::Zh,
            })
            .await
            .unwrap();
        assert_eq!(result.text, "你好，世界。");
        assert!(result.used_llm);
    }
}
