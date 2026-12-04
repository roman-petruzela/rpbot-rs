//! OpenAI chat completions API, also spoken by OpenRouter, Ollama, llama.cpp and others.

use serde::Deserialize;
use serde_json::json;

use super::{AiProvider, BoxFuture, CallError, Generated, post_json};
use crate::config::ProviderConfig;

const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";

pub struct OpenAi {
    http: reqwest::Client,
    base_url: String,
    /// Local servers usually need no key.
    api_key: Option<String>,
    temperature: Option<f32>,
    max_output_tokens: u32,
    /// OpenAI itself rejects `max_tokens` for newer models, Ollama only knows `max_tokens`.
    token_limit_field: &'static str,
}

impl OpenAi {
    pub fn new(http: reqwest::Client, config: &ProviderConfig, api_key: Option<String>) -> Self {
        let (base_url, token_limit_field) = match config.base_url.as_deref() {
            Some(url) => (url, "max_tokens"),
            None => (DEFAULT_BASE_URL, "max_completion_tokens"),
        };
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key,
            temperature: config.temperature,
            max_output_tokens: config.max_output_tokens,
            token_limit_field,
        }
    }
}

impl AiProvider for OpenAi {
    fn generate<'a>(
        &'a self,
        model: &'a str,
        system: &'a str,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<Generated, CallError>> {
        Box::pin(async move {
            let mut body = json!({
                "model": model,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": prompt },
                ],
            });
            body[self.token_limit_field] = self.max_output_tokens.into();
            if let Some(temperature) = self.temperature {
                body["temperature"] = temperature.into();
            }
            let mut request = self
                .http
                .post(format!("{}/chat/completions", self.base_url))
                .json(&body);
            if let Some(key) = &self.api_key {
                request = request.bearer_auth(key);
            }
            post_json::<Response>(request)
                .await
                .map(Response::into_generated)
        })
    }
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Option<Message>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
}

impl Response {
    fn into_generated(self) -> Generated {
        let choice = self.choices.into_iter().next();
        let finish_reason = choice
            .as_ref()
            .and_then(|choice| choice.finish_reason.clone())
            .unwrap_or_else(|| "unknown".to_owned());
        let text = choice
            .and_then(|choice| choice.message)
            .and_then(|message| message.content)
            .unwrap_or_default();
        Generated {
            text,
            finish_reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_first_choice() {
        let response: Response = serde_json::from_str(
            r#"{"choices": [{"message": {"role": "assistant", "content": "Ahoj"},
                "finish_reason": "stop"}]}"#,
        )
        .unwrap();
        let generated = response.into_generated();
        assert_eq!(generated.text, "Ahoj");
        assert_eq!(generated.finish_reason, "stop");

        let empty: Response = serde_json::from_str(r#"{"choices": []}"#).unwrap();
        assert_eq!(empty.into_generated().text, "");
    }
}
