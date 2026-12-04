//! Google Gemini (`generateContent` REST API).

use serde::Deserialize;
use serde_json::json;

use super::{AiProvider, BoxFuture, CallError, Generated, post_json};
use crate::config::ProviderConfig;

const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

pub struct Gemini {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    temperature: Option<f32>,
    max_output_tokens: u32,
}

impl Gemini {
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

impl AiProvider for Gemini {
    fn generate<'a>(
        &'a self,
        model: &'a str,
        system: &'a str,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<Generated, CallError>> {
        Box::pin(async move {
            let mut generation = json!({ "maxOutputTokens": self.max_output_tokens });
            if let Some(temperature) = self.temperature {
                generation["temperature"] = temperature.into();
            }
            let body = json!({
                "systemInstruction": { "parts": [{ "text": system }] },
                "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
                "generationConfig": generation,
            });
            let request = self
                .http
                .post(format!("{}/models/{model}:generateContent", self.base_url))
                .header("x-goog-api-key", &self.api_key)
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
    candidates: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    content: Option<Content>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(default)]
    parts: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    text: Option<String>,
    /// Thinking models also return their reasoning; it is not part of the answer.
    #[serde(default)]
    thought: bool,
}

impl Response {
    fn into_generated(self) -> Generated {
        // No candidate: the prompt itself was blocked by the safety filters.
        let Some(candidate) = self.candidates.into_iter().next() else {
            return Generated {
                text: String::new(),
                finish_reason: "NO_CANDIDATES".to_owned(),
            };
        };
        let text = candidate
            .content
            .into_iter()
            .flat_map(|content| content.parts)
            .filter(|part| !part.thought)
            .filter_map(|part| part.text)
            .collect();
        Generated {
            text,
            finish_reason: candidate
                .finish_reason
                .unwrap_or_else(|| "UNKNOWN".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_answer_without_thoughts() {
        let response: Response = serde_json::from_str(
            r#"{"candidates": [{"content": {"parts": [
                {"text": "hmm", "thought": true}, {"text": "Ahoj"}, {"text": " světe"}
            ]}, "finishReason": "STOP"}]}"#,
        )
        .unwrap();
        let generated = response.into_generated();
        assert_eq!(generated.text, "Ahoj světe");
        assert_eq!(generated.finish_reason, "STOP");

        let blocked: Response = serde_json::from_str(r#"{"promptFeedback": {}}"#).unwrap();
        assert_eq!(blocked.into_generated().text, "");
    }
}
