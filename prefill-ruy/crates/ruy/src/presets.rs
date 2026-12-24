use crate::config::ProviderKind;

pub struct Preset {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub kind: ProviderKind,
    pub base_url: &'static str,
    pub default_model: &'static str,
    pub env_var: &'static str,
    pub fallback_env_var: Option<&'static str>,
    pub key_required: bool,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "anthropic",
        aliases: &["claude"],
        kind: ProviderKind::Anthropic,
        base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-6",
        env_var: "ANTHROPIC_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "openai",
        aliases: &[],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4.1",
        env_var: "OPENAI_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "gemini",
        aliases: &["google"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        default_model: "gemini-2.5-pro",
        env_var: "GEMINI_API_KEY",
        fallback_env_var: Some("GOOGLE_API_KEY"),
        key_required: true,
    },
    Preset {
        name: "mistral",
        aliases: &[],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.mistral.ai/v1",
        default_model: "mistral-large-latest",
        env_var: "MISTRAL_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "openrouter",
        aliases: &[],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-sonnet-4",
        env_var: "OPENROUTER_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "deepseek",
        aliases: &[],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        env_var: "DEEPSEEK_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "xai",
        aliases: &["grok"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://api.x.ai/v1",
        default_model: "grok-3",
        env_var: "XAI_API_KEY",
        fallback_env_var: None,
        key_required: true,
    },
    Preset {
        name: "gateway",
        aliases: &["vercel", "vercel-pass", "ai-gateway"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://ai-gateway.vercel.sh/v1",
        default_model: "anthropic/claude-sonnet-4",
        env_var: "AI_GATEWAY_API_KEY",
        fallback_env_var: Some("VERCEL_AI_GATEWAY_API_KEY"),
        key_required: true,
    },
    Preset {
        name: "opencode",
        aliases: &["opencode-zen", "zen"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://opencode.ai/zen/v1",
        default_model: "claude-sonnet-4-5",
        env_var: "OPENCODE_API_KEY",
        fallback_env_var: Some("OPENCODE_ZEN_API_KEY"),
        key_required: true,
    },
    Preset {
        name: "opencode-go",
        aliases: &["opencode_go", "go"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "https://opencode.ai/zen/go/v1",
        default_model: "glm-5",
        env_var: "OPENCODE_API_KEY",
        fallback_env_var: Some("OPENCODE_GO_API_KEY"),
        key_required: true,
    },
    Preset {
        name: "ollama",
        aliases: &["local"],
        kind: ProviderKind::OpenAiCompat,
        base_url: "http://localhost:11434/v1",
        default_model: "qwen2.5-coder:14b",
        env_var: "OLLAMA_API_KEY",
        fallback_env_var: None,
        key_required: false,
    },
];

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::cli::CliArgs;
    use crate::config::{Config, ProviderKind};

    fn resolve_with(provider: Option<&str>, vars: &[(&str, &str)]) -> Config {
        let env: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        let args = CliArgs {
            provider: provider.map(str::to_string),
            ..CliArgs::default()
        };
        Config::resolve(&args, &env).unwrap()
    }

    #[test]
    fn resolves_opencode_go_with_primary_fallback_and_aliases() {
        for (alias, env_key, expected) in [
            ("opencode-go", "OPENCODE_API_KEY", "sk-primary"),
            ("opencode_go", "OPENCODE_GO_API_KEY", "sk-go"),
            (" GO ", "OPENCODE_GO_API_KEY", "sk-go-upper"),
        ] {
            let cfg = resolve_with(Some(alias), &[(env_key, expected)]);
            assert_eq!(cfg.provider_name, "opencode-go");
            assert_eq!(cfg.kind, ProviderKind::OpenAiCompat);
            assert_eq!(cfg.base_url, "https://opencode.ai/zen/go/v1");
            assert_eq!(cfg.model, "glm-5");
            assert_eq!(cfg.api_key.expose(), expected);
        }
        let both = resolve_with(
            Some("opencode-go"),
            &[
                ("OPENCODE_API_KEY", "sk-first"),
                ("OPENCODE_GO_API_KEY", "sk-second"),
            ],
        );
        assert_eq!(both.api_key.expose(), "sk-first");
    }

    #[test]
    fn resolves_gateway_vercel_aliases_and_fallback_key() {
        for (alias, env_key) in [
            ("gateway", "AI_GATEWAY_API_KEY"),
            ("vercel", "VERCEL_AI_GATEWAY_API_KEY"),
            ("vercel-pass", "VERCEL_AI_GATEWAY_API_KEY"),
            (" AI-Gateway ", "AI_GATEWAY_API_KEY"),
        ] {
            let cfg = resolve_with(Some(alias), &[(env_key, "gw-key")]);
            assert_eq!(cfg.provider_name, "gateway");
            assert_eq!(cfg.base_url, "https://ai-gateway.vercel.sh/v1");
            assert_eq!(cfg.model, "anthropic/claude-sonnet-4");
            assert_eq!(cfg.api_key.expose(), "gw-key");
        }
    }

    #[test]
    fn resolves_gemini_mistral_xai_and_opencode_presets() {
        let g = "https://generativelanguage.googleapis.com/v1beta/openai";
        let cases = [
            ("gemini", "GOOGLE_API_KEY", "gemini", g, "gemini-2.5-pro"),
            ("google", "GOOGLE_API_KEY", "gemini", g, "gemini-2.5-pro"),
            (
                "mistral",
                "MISTRAL_API_KEY",
                "mistral",
                "https://api.mistral.ai/v1",
                "mistral-large-latest",
            ),
            ("xai", "XAI_API_KEY", "xai", "https://api.x.ai/v1", "grok-3"),
            (
                "grok",
                "XAI_API_KEY",
                "xai",
                "https://api.x.ai/v1",
                "grok-3",
            ),
            (
                "opencode",
                "OPENCODE_ZEN_API_KEY",
                "opencode",
                "https://opencode.ai/zen/v1",
                "claude-sonnet-4-5",
            ),
            (
                "zen",
                "OPENCODE_API_KEY",
                "opencode",
                "https://opencode.ai/zen/v1",
                "claude-sonnet-4-5",
            ),
        ];
        for (req, env_key, name, url, model) in cases {
            let cfg = resolve_with(Some(req), &[(env_key, "test-key")]);
            assert_eq!(
                (
                    cfg.provider_name.as_str(),
                    cfg.base_url.as_str(),
                    cfg.model.as_str()
                ),
                (name, url, model)
            );
            assert_eq!(cfg.api_key.expose(), "test-key");
        }
    }

    #[test]
    fn auto_detects_via_fallback_env_var() {
        let cfg = resolve_with(None, &[("GOOGLE_API_KEY", "goog-key")]);
        assert_eq!(
            (cfg.provider_name.as_str(), cfg.api_key.expose()),
            ("gemini", "goog-key")
        );
        let cfg = resolve_with(None, &[("OPENCODE_GO_API_KEY", "go-key")]);
        assert_eq!(
            (cfg.provider_name.as_str(), cfg.api_key.expose()),
            ("opencode-go", "go-key")
        );
    }
}
