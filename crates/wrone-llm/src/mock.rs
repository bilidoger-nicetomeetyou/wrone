use async_trait::async_trait;
use wrone_foundation::contracts::{RewriteRequest, RewriteResult};
use wrone_foundation::{Result, WroneError};

use crate::TextRewriter;

#[derive(Debug, Clone)]
enum MockBehavior {
    Success(String),
    Failure(String),
}

/// Deterministic rewriter for core and CLI gates.
#[derive(Debug, Clone)]
pub struct MockRewriter {
    behavior: MockBehavior,
}

impl MockRewriter {
    pub fn success(text: impl Into<String>) -> Self {
        Self {
            behavior: MockBehavior::Success(text.into()),
        }
    }

    pub fn failure(message: impl Into<String>) -> Self {
        Self {
            behavior: MockBehavior::Failure(message.into()),
        }
    }
}

#[async_trait]
impl TextRewriter for MockRewriter {
    fn name(&self) -> &str {
        "mock"
    }

    async fn rewrite(&self, _request: RewriteRequest) -> Result<RewriteResult> {
        match &self.behavior {
            MockBehavior::Success(text) => Ok(RewriteResult {
                text: text.clone(),
                used_llm: true,
                reason: None,
            }),
            MockBehavior::Failure(message) => Err(WroneError::Llm(message.clone())),
        }
    }
}
