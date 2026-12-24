use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;

use crate::cli::CliArgs;
use crate::error::RuyError;

#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"[REDACTED]\"")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Anthropic,
    OpenAiCompat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub provider_name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub api_key: SecretString,
}

pub fn parse_dotenv(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = unquote(value.trim());
        map.insert(key.to_string(), value.to_string());
    }

    map
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

struct Preset {
    name: &'static str,
    kind: ProviderKind,
    base_url: &'static str,
    default_model: &'static str,
    env_var: &'static str,
    key_required: bool,
}

const PRESETS: &[Preset] = &[
    Preset {
        name: "anthropic",
        kind: ProviderKind::Anthropic,
        base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-6",
        env_var: "ANTHROPIC_API_KEY",
        key_required: true,
    },
    Preset {
        name: "openrouter",
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-sonnet-4",
        env_var: "OPENROUTER_API_KEY",
        key_required: true,
    },
    Preset {
        name: "deepseek",
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        env_var: "DEEPSEEK_API_KEY",
        key_required: true,
    },
    Preset {
        name: "openai",
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4.1",
        env_var: "OPENAI_API_KEY",
        key_required: true,
    },
    Preset {
        name: "ollama",
        kind: ProviderKind::OpenAiCompat,
        base_url: "http://localhost:11434/v1",
        default_model: "qwen2.5-coder:14b",
        env_var: "OLLAMA_API_KEY",
        key_required: false,
    },
];

impl Config {
    pub fn load(args: &CliArgs) -> Result<Self, RuyError> {
        let mut env = HashMap::new();

        if let Some(home) = std::env::var_os("HOME") {
            let global_env = PathBuf::from(home).join(".config/ruy/.env");
            if let Ok(content) = fs::read_to_string(global_env) {
                env.extend(parse_dotenv(&content));
            }
        }

        if let Ok(content) = fs::read_to_string(".env") {
            env.extend(parse_dotenv(&content));
        }

        env.extend(std::env::vars());
        Self::resolve(args, &env)
    }

    pub fn resolve(args: &CliArgs, env: &HashMap<String, String>) -> Result<Self, RuyError> {
        let requested = args
            .provider
            .as_deref()
            .or_else(|| env.get("RUY_PROVIDER").map(String::as_str));

        let preset = match requested {
            Some(name) => {
                let needle = name.trim().to_ascii_lowercase();
                PRESETS
                    .iter()
                    .find(|p| p.name == needle)
                    .ok_or_else(|| RuyError::Config(format!("unknown provider '{name}'")))?
            }
            None => PRESETS
                .iter()
                .find(|p| p.key_required && has_non_empty(env, p.env_var))
                .ok_or(RuyError::MissingApiKey {
                    provider: "anthropic",
                    env_var: "ANTHROPIC_API_KEY",
                })?,
        };

        let api_key = match env.get(preset.env_var).filter(|v| !v.trim().is_empty()) {
            Some(key) => SecretString::new(key.trim()),
            None if !preset.key_required => SecretString::new("ollama"),
            None => {
                return Err(RuyError::MissingApiKey {
                    provider: preset.name,
                    env_var: preset.env_var,
                });
            }
        };

        let base_url = args
            .base_url
            .clone()
            .or_else(|| env.get("RUY_BASE_URL").cloned())
            .unwrap_or_else(|| preset.base_url.to_string());

        let model = args
            .model
            .clone()
            .or_else(|| env.get("RUY_MODEL").cloned())
            .unwrap_or_else(|| preset.default_model.to_string());

        Ok(Self {
            provider_name: preset.name.to_string(),
            kind: preset.kind,
            base_url,
            model,
            api_key,
        })
    }
}

fn has_non_empty(env: &HashMap<String, String>, key: &str) -> bool {
    env.get(key).is_some_and(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{Config, ProviderKind, SecretString, parse_dotenv};
    use crate::cli::CliArgs;
    use crate::error::RuyError;

    #[test]
    fn secret_string_redacts_debug_output() {
        let secret = SecretString::new("sk-ant-super-secret");
        assert_eq!(format!("{secret:?}"), "\"[REDACTED]\"");
        assert_eq!(secret.expose(), "sk-ant-super-secret");
    }

    #[test]
    fn parse_dotenv_handles_comments_export_and_quotes() {
        let input = "\
# comment line

export ANTHROPIC_API_KEY=\"sk-ant-123\"
OPENAI_API_KEY='sk-openai-456'
PLAIN_VAL = hello=world
INVALID_LINE_NO_EQUALS
";
        let map = parse_dotenv(input);
        assert_eq!(
            map.get("ANTHROPIC_API_KEY").map(String::as_str),
            Some("sk-ant-123")
        );
        assert_eq!(
            map.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-openai-456")
        );
        assert_eq!(
            map.get("PLAIN_VAL").map(String::as_str),
            Some("hello=world")
        );
        assert!(!map.contains_key("INVALID_LINE_NO_EQUALS"));
    }

    #[test]
    fn auto_detects_anthropic_and_respects_cli_overrides() {
        let mut env = HashMap::new();
        env.insert("ANTHROPIC_API_KEY".to_string(), "sk-ant-test".to_string());
        env.insert("RUY_MODEL".to_string(), "env-model".to_string());

        let args = CliArgs {
            model: Some("cli-model".to_string()),
            ..CliArgs::default()
        };

        let cfg = Config::resolve(&args, &env).unwrap();
        assert_eq!(cfg.kind, ProviderKind::Anthropic);
        assert_eq!(cfg.model, "cli-model");
        assert_eq!(cfg.provider_name, "anthropic");
    }

    #[test]
    fn ollama_works_without_api_key_and_missing_key_errors() {
        let env = HashMap::new();

        let ollama_args = CliArgs {
            provider: Some("ollama".to_string()),
            ..CliArgs::default()
        };
        let cfg = Config::resolve(&ollama_args, &env).unwrap();
        assert_eq!(cfg.kind, ProviderKind::OpenAiCompat);
        assert_eq!(cfg.base_url, "http://localhost:11434/v1");

        let default_args = CliArgs::default();
        assert_eq!(
            Config::resolve(&default_args, &env),
            Err(RuyError::MissingApiKey {
                provider: "anthropic",
                env_var: "ANTHROPIC_API_KEY",
            })
        );
    }
}
