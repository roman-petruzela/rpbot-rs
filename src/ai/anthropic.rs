//! Anthropic Claude (Messages API).

use serde::Deserialize;
use serde_json::json;

use super::{AiProvider, BoxFuture, CallError, Generated, post_json};
use crate::config::ProviderConfig;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const API_VERSION: &str = "2023-06-01";

pub struct Anthropic {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    temperature: Option<f32>,
    max_output_tokens: u32,
}

impl Anthropic {
    /// The config check guarantees an API key variable for this kind.
    pub fn new(http: reqwest::Client, config: &ProviderConfig, api_key: Option<String>) -> Self {
        Self {
            http,
            base_url: config
                .base_url
                .as_deref()
                .unwrap_or(DEFAULT_BASE_URL)
                .trim_end_matches('/')
                .to_owned(),
            api_key: api_key.unwrap_or_default(),
            temperature: config.temperature,
            max_output_tokens: config.max_output_tokens,
        }
    }
}

impl AiProvider for Anthropic {
    fn generate<'a>(
        &'a self,
        model: &'a str,
        system: &'a str,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<Generated, CallError>> {
        Box::pin(async move {
            let mut body = json!({
                "model": model,
                "max_tokens": self.max_output_tokens,
                "system": system,
                "messages": [{ "role": "user", "content": prompt }],
            });
            if let Some(temperature) = self.temperature {
                body["temperature"] = temperature.into();
            }
            let request = self
                .http
                .post(format!("{}/messages", self.base_url))
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", API_VERSION)
                .json(&body);
            post_json::<Response>(request)
                .await
                .map(Response::into_generated)
        })
    }
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    content: Vec<Block>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

impl Response {
    fn into_generated(self) -> Generated {
        // Only text blocks; thinking blocks are the model's reasoning.
        let text = self
            .content
            .into_iter()
            .filter(|block| block.kind == "text")
            .filter_map(|block| block.text)
            .collect();
        Generated {
            text,
            finish_reason: self.stop_reason.unwrap_or_else(|| "unknown".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_blocks() {
        let response: Response = serde_json::from_str(
            r#"{"content": [{"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": "Ahoj"}],
                "stop_reason": "end_turn"}"#,
        )
        .unwrap();
        let generated = response.into_generated();
        assert_eq!(generated.text, "Ahoj");
        assert_eq!(generated.finish_reason, "end_turn");
    }
}
