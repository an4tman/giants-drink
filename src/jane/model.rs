//! Reaching a model: which one, by which road, and what to tell the player when it fails.

use std::time::Duration;

use anthropic::{
    Client,
    types::beta::messages::{
        BetaContentBlock, BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, MessageCreateParams,
    },
};

pub fn model() -> String {
    std::env::var("GIANTS_DRINK_MODEL").unwrap_or_else(|_| "claude-opus-5-5".into())
}

/// The small, quick model, for jobs that must finish while the player is still looking at
/// the first second of a loading screen.
pub fn fast_model() -> String {
    std::env::var("GIANTS_DRINK_FAST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into())
}

pub fn design_model() -> String {
    std::env::var("GIANTS_DRINK_DESIGN_MODEL").unwrap_or_else(|_| model())
}

/// Where the model is reached.
#[derive(Clone)]
pub enum Backend {
    /// The Anthropic API: the real thing.
    Api(Client),
    /// The local `claude` command-line tool, for testing without API credits.
    Local,
}

impl Backend {
    pub fn from_env() -> Result<Self, String> {
        if crate::local::enabled() {
            return Ok(Backend::Local);
        }
        Client::from_env().map(Backend::Api).map_err(|error| error.to_string())
    }
}

/// One finished answer to a single question.
pub(super) struct Answer {
    pub(super) text: String,
    pub(super) model: String,
    pub(super) output_tokens: u64,
    pub(super) stop_reason: String,
}

pub(super) fn effort_name(effort: &BetaEffortLevel) -> &'static str {
    match effort {
        BetaEffortLevel::Low => "low",
        BetaEffortLevel::Medium => "medium",
        _ => "high",
    }
}

/// One question, one answer, on either backend. The API reply is streamed, so that a long
/// one is not cut off by the limit on unstreamed replies.
pub(super) async fn complete(
    backend: &Backend,
    model: &str,
    system: &str,
    ask: &str,
    effort: BetaEffortLevel,
    max_tokens: i64,
    limit: Duration,
) -> Result<Answer, String> {
    match backend {
        Backend::Local => {
            let reply = crate::local::complete(system, ask, model, effort_name(&effort), limit).await?;
            Ok(Answer { text: reply.text, model: reply.model, output_tokens: reply.output_tokens, stop_reason: reply.stop_reason })
        }
        Backend::Api(client) => {
            let mut params = MessageCreateParams::new(model.to_string(), vec![BetaMessageParam::user(ask.to_string())], max_tokens)
                .system(system.to_string())
                .output_config(BetaOutputConfig::new().effort(effort));
            // The small model has no server-side fallback to hand a refusal to.
            if !model.contains("haiku") {
                params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
            }
            let call = async {
                let mut stream = client.beta().messages().create_stream(&params).accumulate().await.map_err(|e| e.to_string())?;
                while stream.try_next().await.map_err(|e| e.to_string())?.is_some() {}
                stream.final_message().await.map_err(|e| e.to_string())
            };
            let reply = tokio::time::timeout(limit, call).await.map_err(|_| "timed out".to_string())??;
            let text = reply
                .content
                .iter()
                .filter_map(|block| match block {
                    BetaContentBlock::Text(text) => Some(text.text.as_str()),
                    _ => None,
                })
                .collect();
            Ok(Answer {
                text,
                model: format!("{:?}", reply.model),
                output_tokens: reply.usage.output_tokens as u64,
                stop_reason: reply.stop_reason.as_ref().map(|r| format!("{r:?}")).unwrap_or_default(),
            })
        }
    }
}

/// One plain line for the player when a call to the model fails.
pub fn unreachable(error: &str) -> String {
    let lower = error.to_lowercase();
    let why = if lower.contains("credit balance") {
        "the API account is out of credits".to_string()
    } else if lower.contains("401") || lower.contains("authentication") || lower.contains("invalid_grant") {
        "the sign-in has expired (run `ant auth login`)".to_string()
    } else if lower.contains("429") || lower.contains("rate limit") {
        "the API is rate-limiting requests".to_string()
    } else if lower.contains("could not start") {
        "the `claude` command was not found".to_string()
    } else if lower.contains("usage limit") || lower.contains("limit reached") {
        "the Claude plan's usage limit has been reached".to_string()
    } else if lower.contains("overloaded") || lower.contains("529") {
        "the API is overloaded".to_string()
    } else {
        let short: String = error.chars().take(70).collect();
        format!("the model could not be reached ({short})")
    };
    format!("Jane has gone quiet: {why}. The shell still works.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_call_is_put_plainly() {
        assert!(unreachable("turn failed: 400 Your credit balance is too low").contains("out of credits"));
        assert!(unreachable("something else").contains("could not be reached"));
    }
}
