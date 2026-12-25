use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::SecretString;
use crate::tools::truncate::truncate_head_tail;

const DEFAULT_MAX_RESULTS: usize = 5;
const MAX_ALLOWED_RESULTS: usize = 10;
const MAX_FETCH_BYTES: usize = 8_192;
const WEB_TIMEOUT: Duration = Duration::from_secs(15);

/// Metadata for a supported internet search API provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchPreset {
    pub kind: SearchProviderKind,
    pub name: &'static str,
    pub env_var: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchProviderKind {
    Tavily,
    Brave,
    Exa,
    Serper,
}

pub const SEARCH_PRESETS: &[SearchPreset] = &[
    SearchPreset {
        kind: SearchProviderKind::Tavily,
        name: "tavily",
        env_var: "TAVILY_API_KEY",
        description: "AI-optimized search snippets & answers",
    },
    SearchPreset {
        kind: SearchProviderKind::Brave,
        name: "brave",
        env_var: "BRAVE_API_KEY",
        description: "Independent web index via Brave Search API",
    },
    SearchPreset {
        kind: SearchProviderKind::Exa,
        name: "exa",
        env_var: "EXA_API_KEY",
        description: "Neural web search for docs & research",
    },
    SearchPreset {
        kind: SearchProviderKind::Serper,
        name: "serper",
        env_var: "SERPER_API_KEY",
        description: "Fast Google Search JSON API",
    },
];

/// Active internet search configuration backed by a user-supplied API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchConfig {
    pub kind: SearchProviderKind,
    pub provider_name: String,
    pub api_key: SecretString,
}

impl WebSearchConfig {
    pub fn from_env_map(env: &HashMap<String, String>) -> Option<Self> {
        for preset in SEARCH_PRESETS {
            if let Some(key) = env
                .get(preset.env_var)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
            {
                return Some(Self {
                    kind: preset.kind,
                    provider_name: preset.name.to_string(),
                    api_key: SecretString::new(key),
                });
            }
        }
        None
    }

    pub fn for_preset(preset: &SearchPreset, api_key: impl Into<String>) -> Self {
        Self {
            kind: preset.kind,
            provider_name: preset.name.to_string(),
            api_key: SecretString::new(api_key),
        }
    }
}

pub fn find_search_preset(name: &str) -> Option<&'static SearchPreset> {
    let needle = name.trim();
    SEARCH_PRESETS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(needle))
}

/// Runs a live web search using the configured search provider.
pub async fn web_search(
    cfg: &WebSearchConfig,
    query: &str,
    max_results: Option<usize>,
) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("web_search query cannot be empty".to_string());
    }
    let limit = max_results
        .unwrap_or(DEFAULT_MAX_RESULTS)
        .clamp(1, MAX_ALLOWED_RESULTS);
    let client = build_client()?;

    let resp = match cfg.kind {
        SearchProviderKind::Tavily => client
            .post("https://api.tavily.com/search")
            .json(&json!({
                "api_key": cfg.api_key.expose(),
                "query": query,
                "max_results": limit,
                "include_answer": true
            }))
            .send()
            .await
            .map_err(|e| format!("tavily request failed: {e}"))?,
        SearchProviderKind::Brave => client
            .get("https://api.search.brave.com/res/v1/web/search")
            .header("X-Subscription-Token", cfg.api_key.expose())
            .header("Accept", "application/json")
            .query(&[("q", query), ("count", &limit.to_string())])
            .send()
            .await
            .map_err(|e| format!("brave request failed: {e}"))?,
        SearchProviderKind::Exa => client
            .post("https://api.exa.ai/search")
            .header("x-api-key", cfg.api_key.expose())
            .json(&json!({
                "query": query,
                "numResults": limit,
                "contents": { "highlights": { "maxCharacters": 400 } }
            }))
            .send()
            .await
            .map_err(|e| format!("exa request failed: {e}"))?,
        SearchProviderKind::Serper => client
            .post("https://google.serper.dev/search")
            .header("X-API-KEY", cfg.api_key.expose())
            .json(&json!({ "q": query, "num": limit }))
            .send()
            .await
            .map_err(|e| format!("serper request failed: {e}"))?,
    };

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("failed to read search response: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "{} search failed (HTTP {status}): {}",
            cfg.provider_name,
            truncate_head_tail(&body, 300)
        ));
    }

    let val: Value =
        serde_json::from_str(&body).map_err(|e| format!("invalid search JSON: {e}"))?;
    Ok(format_search_results(cfg.kind, query, &val, limit))
}

/// Fetches a public HTTP(S) URL and returns cleaned, truncated plain text.
pub async fn web_fetch(url: &str) -> Result<String, String> {
    let url = url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("web_fetch only supports http:// and https:// URLs".to_string());
    }
    let client = build_client()?;
    let resp = client
        .get(url)
        .header(
            "User-Agent",
            "ruy/0.4 (+https://github.com/sahil0x01/prefill)",
        )
        .send()
        .await
        .map_err(|e| format!("fetch failed: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("failed to read response body: {e}"))?;
    if !status.is_success() {
        return Err(format!("HTTP {status} fetching {url}"));
    }
    let cleaned = strip_html_to_text(&body);
    Ok(truncate_head_tail(&cleaned, MAX_FETCH_BYTES))
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(WEB_TIMEOUT)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

pub(crate) fn format_search_results(
    kind: SearchProviderKind,
    query: &str,
    val: &Value,
    limit: usize,
) -> String {
    let mut out = Vec::new();
    if let Some(ans) = val
        .get("answer")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        out.push(format!("Summary: {}", ans.trim()));
    }

    let items: &[Value] = match kind {
        SearchProviderKind::Tavily | SearchProviderKind::Exa => {
            val.get("results").and_then(Value::as_array)
        }
        SearchProviderKind::Brave => val
            .get("web")
            .and_then(|w| w.get("results"))
            .and_then(Value::as_array),
        SearchProviderKind::Serper => val.get("organic").and_then(Value::as_array),
    }
    .map(Vec::as_slice)
    .unwrap_or(&[]);

    for (i, item) in items.iter().take(limit).enumerate() {
        let title = str_field(item, &["title"]).unwrap_or("(untitled)");
        let url = str_field(item, &["url", "link"]).unwrap_or("");
        let snippet = str_field(item, &["content", "description", "snippet", "text"])
            .or_else(|| {
                item.get("highlights")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
            })
            .unwrap_or("");
        let clean = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(format!("{}. {title}\n   {url}\n   {clean}", i + 1));
    }

    if out.is_empty() {
        return format!("No web results found for '{query}'.");
    }
    truncate_head_tail(&out.join("\n\n"), MAX_FETCH_BYTES)
}

fn str_field<'a>(item: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| item.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Lightweight zero-dep HTML-to-text extractor (drops script/style blocks & tags).
pub(crate) fn strip_html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(MAX_FETCH_BYTES));
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest_lower = &lower[i..];
            if rest_lower.starts_with("<script")
                && let Some(end) = rest_lower.find("</script>")
            {
                i += end + 9;
                continue;
            }
            if rest_lower.starts_with("<style")
                && let Some(end) = rest_lower.find("</style>")
            {
                i += end + 8;
                continue;
            }
            if let Some(gt) = html[i..].find('>') {
                out.push(' ');
                i += gt + 1;
                continue;
            }
        }
        if let Some(ch) = html[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::{SearchProviderKind, WebSearchConfig, format_search_results, strip_html_to_text};

    #[test]
    fn detects_search_provider_from_env_map() {
        let mut env = HashMap::new();
        assert!(WebSearchConfig::from_env_map(&env).is_none());

        env.insert("BRAVE_API_KEY".into(), "brv-123".into());
        let cfg = WebSearchConfig::from_env_map(&env).unwrap();
        assert_eq!(cfg.kind, SearchProviderKind::Brave);
        assert_eq!(cfg.api_key.expose(), "brv-123");
    }

    #[test]
    fn formats_tavily_and_brave_results_and_strips_html() {
        let tavily = json!({
            "answer": "Rust 2024 is stable.",
            "results": [{ "title": "Rust Blog", "url": "https://blog.rust-lang.org", "content": "Edition 2024." }]
        });
        let formatted = format_search_results(SearchProviderKind::Tavily, "rust", &tavily, 5);
        assert!(formatted.contains("Summary: Rust 2024 is stable."));
        assert!(formatted.contains("1. Rust Blog"));

        let brave = json!({
            "web": { "results": [{ "title": "Docs", "url": "https://docs.rs", "description": "Crate docs" }] }
        });
        let formatted = format_search_results(SearchProviderKind::Brave, "docs", &brave, 5);
        assert!(formatted.contains("https://docs.rs") && formatted.contains("Crate docs"));

        let text = strip_html_to_text(
            "<html><head><style>body{}</style></head><body><h1>Hello</h1><script>alert(1)</script><p>World</p></body></html>",
        );
        assert_eq!(text, "Hello World");
    }
}
