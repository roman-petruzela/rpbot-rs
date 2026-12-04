//! AI chat: providers behind one trait, model fallback, retries and a per-channel rate limit.
//!
//! Providers only translate a request into their HTTP API ([`AiProvider`]); everything that
//! is the same for all of them (which model to try, when to retry, timeouts) lives in [`Ai`].

mod anthropic;
pub mod chat;
mod gemini;
mod openai;
pub mod prompt;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use serde::de::DeserializeOwned;
use sqlx::SqlitePool;

use crate::config::{AiConfig, ProviderKind};

/// Pause before the first retry; doubled for every further one.
const RETRY_BACKOFF: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(1)
};

/// How much of an error response body goes into the error message.
const MAX_ERROR_BODY_CHARS: usize = 300;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Generated text and why the model stopped (`STOP`, `MAX_TOKENS`, `end_turn`, …).
#[derive(Debug)]
pub struct Generated {
    pub text: String,
    pub finish_reason: String,
}

/// A failed API call, classified so [`Ai`] knows what to do next.
#[derive(Debug)]
pub enum CallError {
    /// The model does not exist or is not available: try the next fallback model.
    ModelNotFound(anyhow::Error),
    /// Rate limit, server error, timeout: retry, then try the next model.
    Transient(anyhow::Error),
    /// Bad request, invalid API key, …: retrying would not help.
    Fatal(anyhow::Error),
}

/// One AI API. A trait object, so the active provider can be switched at runtime.
pub trait AiProvider: Send + Sync {
    fn generate<'a>(
        &'a self,
        model: &'a str,
        system: &'a str,
        prompt: &'a str,
    ) -> BoxFuture<'a, Result<Generated, CallError>>;
}

struct Provider {
    api: Box<dyn AiProvider>,
    /// The main model first, then the fallback models.
    models: Vec<String>,
}

/// Configured providers and the state shared by all AI replies.
pub struct Ai {
    pub config: AiConfig,
    providers: BTreeMap<String, Provider>,
    /// When the bot last answered in a channel.
    last_reply: Mutex<HashMap<u64, Instant>>,
}

impl Ai {
    /// `None` when no provider is configured. Fails when an API key variable is not set.
    pub fn new(config: &AiConfig) -> Result<Option<Self>> {
        if config.providers.is_empty() {
            return Ok(None);
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs))
            .build()
            .context("cannot create HTTP client")?;
        let mut providers = BTreeMap::new();
        for (name, provider) in &config.providers {
            let api_key = match &provider.api_key_env {
                Some(var) => Some(
                    std::env::var(var)
                        .with_context(|| {
                            format!("{var} is not set (API key of AI provider \"{name}\")")
                        })?
                        .trim()
                        .to_owned(),
                ),
                None => None,
            };
            let http = http.clone();
            let api: Box<dyn AiProvider> = match provider.kind {
                ProviderKind::Gemini => Box::new(gemini::Gemini::new(http, provider, api_key)),
                ProviderKind::Anthropic => {
                    Box::new(anthropic::Anthropic::new(http, provider, api_key))
                }
                ProviderKind::Openai => Box::new(openai::OpenAi::new(http, provider, api_key)),
            };
            let models = std::iter::once(&provider.model)
                .chain(
                    provider
                        .fallback_models
                        .iter()
                        .filter(|m| **m != provider.model),
                )
                .cloned()
                .collect();
            providers.insert(name.clone(), Provider { api, models });
        }
        Ok(Some(Self {
            config: config.clone(),
            providers,
            last_reply: Mutex::default(),
        }))
    }

    /// Names of the configured providers, sorted.
    pub fn provider_names(&self) -> impl Iterator<Item = &str> {
        self.providers.keys().map(String::as_str)
    }

    /// Main model of a provider.
    pub fn model(&self, provider: &str) -> Option<&str> {
        self.providers
            .get(provider)
            .and_then(|provider| provider.models.first())
            .map(String::as_str)
    }

    /// The provider chosen by the bot owner (stored in the database), or the default one when
    /// none was chosen or it is no longer in the config.
    pub async fn active_provider(&self, pool: &SqlitePool) -> Result<String> {
        let stored = crate::db::ai::provider(pool).await?;
        Ok(stored
            .filter(|name| self.providers.contains_key(name))
            .unwrap_or_else(|| self.config.default_provider.clone()))
    }

    /// Answers `prompt` with provider `name`; returns the answer and the model that wrote it.
    pub async fn generate(&self, name: &str, prompt: &str) -> Result<(Generated, &str)> {
        let provider = self
            .providers
            .get(name)
            .with_context(|| format!("unknown AI provider \"{name}\""))?;
        let timeout = Duration::from_secs(self.config.timeout_secs);
        tokio::time::timeout(timeout, self.try_models(provider, prompt))
            .await
            .map_err(|_| anyhow!("AI did not answer within {} s", timeout.as_secs()))?
    }

    async fn try_models<'a>(
        &self,
        provider: &'a Provider,
        prompt: &str,
    ) -> Result<(Generated, &'a str)> {
        let system = &self.config.system_prompt;
        let mut last_error = None;
        for model in &provider.models {
            for attempt in 0..=self.config.max_retries {
                match provider.api.generate(model, system, prompt).await {
                    Ok(generated) => return Ok((generated, model)),
                    Err(CallError::Fatal(err)) => return Err(err.context(format!("model {model}"))),
                    Err(CallError::ModelNotFound(err)) => {
                        tracing::warn!(model, "AI model not available: {err:#}");
                        last_error = Some(err.context(format!("model {model}")));
                        break;
                    }
                    Err(CallError::Transient(err)) => {
                        tracing::warn!(model, attempt, "AI request failed: {err:#}");
                        last_error = Some(err.context(format!("model {model}")));
                        if attempt < self.config.max_retries {
                            tokio::time::sleep(RETRY_BACKOFF * 2u32.pow(attempt)).await;
                        }
                    }
                }
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("no AI model configured")))
    }

    /// Takes the channel's reply slot; `false` when the bot answered there less than
    /// `min_interval_secs` ago. Taken before the request, so two quick messages cannot both pass.
    pub fn try_reserve(&self, channel_id: u64) -> bool {
        let interval = Duration::from_secs(self.config.min_interval_secs);
        let now = Instant::now();
        let mut last = self
            .last_reply
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if last
            .get(&channel_id)
            .is_some_and(|at| now.duration_since(*at) < interval)
        {
            return false;
        }
        last.insert(channel_id, now);
        true
    }
}

/// Sends a JSON request and parses the JSON response, classifying failures by HTTP status.
async fn post_json<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T, CallError> {
    let response = request.send().await.map_err(|err| {
        // Connection problems and timeouts may pass; a request that cannot be built will not.
        if err.is_builder() {
            CallError::Fatal(err.into())
        } else {
            CallError::Transient(err.into())
        }
    })?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let body: String = body.chars().take(MAX_ERROR_BODY_CHARS).collect();
        let err = anyhow!("HTTP {status}: {body}");
        return Err(match status.as_u16() {
            404 => CallError::ModelNotFound(err),
            408 | 429 | 500..=599 => CallError::Transient(err),
            _ => CallError::Fatal(err),
        });
    }
    response
        .json()
        .await
        .map_err(|err| CallError::Fatal(anyhow!("invalid response: {err}")))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use super::*;

    /// Answers with the scripted results in order and records which models were asked.
    struct Scripted {
        results: Mutex<VecDeque<Result<&'static str, CallError>>>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl AiProvider for Scripted {
        fn generate<'a>(
            &'a self,
            model: &'a str,
            _system: &'a str,
            _prompt: &'a str,
        ) -> BoxFuture<'a, Result<Generated, CallError>> {
            self.asked.lock().unwrap().push(model.to_owned());
            let result = self.results.lock().unwrap().pop_front().unwrap();
            Box::pin(async move {
                result.map(|text| Generated {
                    text: text.to_owned(),
                    finish_reason: "STOP".to_owned(),
                })
            })
        }
    }

    /// Provider "p" with models "main" and "backup", one retry; also returns the asked models.
    fn ai(results: Vec<Result<&'static str, CallError>>) -> (Ai, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::default();
        let provider = Provider {
            api: Box::new(Scripted {
                results: Mutex::new(results.into()),
                asked: Arc::clone(&asked),
            }),
            models: vec!["main".to_owned(), "backup".to_owned()],
        };
        let ai = Ai {
            config: AiConfig {
                max_retries: 1,
                min_interval_secs: 60,
                ..AiConfig::default()
            },
            providers: BTreeMap::from([("p".to_owned(), provider)]),
            last_reply: Mutex::default(),
        };
        (ai, asked)
    }

    fn asked(asked: &Mutex<Vec<String>>) -> Vec<String> {
        asked.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn retries_then_falls_back() {
        let (ai, scripted) = ai(vec![
            Err(CallError::Transient(anyhow!("503"))),
            Err(CallError::Transient(anyhow!("503"))),
            Ok("hi"),
        ]);
        let (generated, model) = ai.generate("p", "q").await.unwrap();
        assert_eq!((generated.text.as_str(), model), ("hi", "backup"));
        assert_eq!(asked(&scripted), ["main", "main", "backup"]);
    }

    #[tokio::test]
    async fn missing_model_is_skipped_without_retry() {
        let (ai, scripted) = ai(vec![
            Err(CallError::ModelNotFound(anyhow!("404"))),
            Ok("hi"),
        ]);
        assert_eq!(ai.generate("p", "q").await.unwrap().1, "backup");
        assert_eq!(asked(&scripted), ["main", "backup"]);
    }

    #[tokio::test]
    async fn fatal_error_stops() {
        let (ai, scripted) = ai(vec![Err(CallError::Fatal(anyhow!("401")))]);
        assert!(ai.generate("p", "q").await.is_err());
        assert_eq!(asked(&scripted), ["main"]);
        assert!(ai.generate("unknown", "q").await.is_err());
    }

    #[test]
    fn rate_limit_per_channel() {
        let (ai, _) = ai(Vec::new());
        assert!(ai.try_reserve(1));
        assert!(!ai.try_reserve(1));
        assert!(ai.try_reserve(2));
    }
}
