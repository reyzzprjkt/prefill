use thiserror::Error;

/// Top-level error type for `ruy`.
/// New variants are added incrementally as each module needs them.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RuyError {
    #[error("invalid CLI argument: {0}")]
    InvalidArg(String),

    #[error("missing API key for provider '{provider}' (set {env_var})")]
    MissingApiKey {
        provider: &'static str,
        env_var: &'static str,
    },

    #[error("configuration error: {0}")]
    Config(String),

    #[error("provider error: {0}")]
    Provider(String),
}

#[cfg(test)]
mod tests {
    use super::RuyError;

    #[test]
    fn invalid_arg_formats_cleanly() {
        let err = RuyError::InvalidArg("--wat".to_string());
        assert_eq!(err.to_string(), "invalid CLI argument: --wat");
    }

    #[test]
    fn missing_api_key_formats_cleanly() {
        let err = RuyError::MissingApiKey {
            provider: "anthropic",
            env_var: "ANTHROPIC_API_KEY",
        };
        assert_eq!(
            err.to_string(),
            "missing API key for provider 'anthropic' (set ANTHROPIC_API_KEY)"
        );
    }
}
