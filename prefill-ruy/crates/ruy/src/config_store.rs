use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Config, SecretString, parse_dotenv};
use crate::error::RuyError;
use crate::presets::{PRESETS, Preset};

/// Finds a preset by canonical name or alias (case-insensitive).
pub fn find_preset(name: &str) -> Option<&'static Preset> {
    let needle = name.trim();
    PRESETS.iter().find(|p| {
        p.name.eq_ignore_ascii_case(needle)
            || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(needle))
    })
}

/// Loads the merged environment map from `~/.config/ruy/.env`, `./.env`, and process env.
pub fn load_env_map() -> HashMap<String, String> {
    let mut env = HashMap::new();
    if let Some(path) = global_env_path()
        && let Ok(content) = fs::read_to_string(path)
    {
        env.extend(parse_dotenv(&content));
    }
    if let Ok(content) = fs::read_to_string(".env") {
        env.extend(parse_dotenv(&content));
    }
    env.extend(std::env::vars());
    env
}

/// Returns whether a preset currently has an API key available (or doesn't need one).
pub fn preset_has_key(env: &HashMap<String, String>, preset: &Preset) -> bool {
    !preset.key_required || preset_api_key(env, preset).is_some()
}

/// Resolves the active API key for `preset` from `env`.
pub fn preset_api_key<'a>(env: &'a HashMap<String, String>, preset: &Preset) -> Option<&'a str> {
    let lookup = |k: &str| env.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    lookup(preset.env_var).or_else(|| preset.fallback_env_var.and_then(lookup))
}

/// Builds a `Config` for a chosen preset, optional model override, and optional key override.
pub fn build_config_for_preset(
    preset: &Preset,
    model_override: Option<&str>,
    key_override: Option<&str>,
    env: &HashMap<String, String>,
) -> Result<Config, RuyError> {
    let key = key_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| preset_api_key(env, preset));

    let api_key = match key {
        Some(k) => SecretString::new(k),
        None if !preset.key_required => SecretString::new("ollama"),
        None => {
            return Err(RuyError::MissingApiKey {
                provider: preset.name,
                env_var: preset.env_var,
            });
        }
    };

    let model = model_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(preset.default_model)
        .to_string();

    Ok(Config {
        provider_name: preset.name.to_string(),
        kind: preset.kind,
        base_url: preset.base_url.to_string(),
        model,
        api_key,
    })
}

/// Returns `~/.config/ruy/.env` if `HOME` is set.
pub fn global_env_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config/ruy/.env"))
}

/// Inserts or updates a `KEY="VALUE"` entry in `~/.config/ruy/.env` with `0600` permissions.
pub fn save_env_var(key: &str, value: &str) -> Result<PathBuf, RuyError> {
    let path = global_env_path().ok_or_else(|| {
        RuyError::Config("HOME is not set; cannot save ~/.config/ruy/.env".into())
    })?;
    save_env_var_at(&path, key, value)?;
    Ok(path)
}

pub(crate) fn save_env_var_at(path: &Path, key: &str, value: &str) -> Result<(), RuyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| RuyError::Config(format!("failed to create config dir: {err}")))?;
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    let new_line = format!("{key}=\"{escaped}\"");

    let mut out = Vec::new();
    let mut replaced = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        let stripped = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
        let matches_key = stripped
            .split_once('=')
            .is_some_and(|(k, _)| k.trim() == key);
        if matches_key {
            if !replaced {
                out.push(new_line.clone());
                replaced = true;
            }
        } else {
            out.push(line.to_string());
        }
    }
    if !replaced {
        out.push(new_line);
    }

    let mut content = out.join("\n");
    content.push('\n');
    fs::write(path, content)
        .map_err(|err| RuyError::Config(format!("failed to write {}: {err}", path.display())))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::save_env_var_at;
    use crate::config::parse_dotenv;

    #[test]
    fn save_env_var_updates_in_place_and_preserves_other_keys() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(".env");
        save_env_var_at(&path, "OPENAI_API_KEY", "sk-first").unwrap();
        save_env_var_at(&path, "ANTHROPIC_API_KEY", "sk-ant").unwrap();
        save_env_var_at(&path, "OPENAI_API_KEY", "sk-updated").unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let map = parse_dotenv(&content);
        assert_eq!(
            map.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-updated")
        );
        assert_eq!(
            map.get("ANTHROPIC_API_KEY").map(String::as_str),
            Some("sk-ant")
        );
        assert_eq!(content.lines().count(), 2);
    }
}
