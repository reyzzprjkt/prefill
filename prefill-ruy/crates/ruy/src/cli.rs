use crate::error::RuyError;
use crate::types::ReasoningEffort;

pub const DEFAULT_MAX_TURNS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub prompt: Option<String>,
    pub json: bool,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub reasoning: ReasoningEffort,
    pub max_turns: usize,
    pub session: Option<String>,
    pub version: bool,
    pub help: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            prompt: None,
            json: false,
            provider: None,
            model: None,
            base_url: None,
            reasoning: ReasoningEffort::default(),
            max_turns: DEFAULT_MAX_TURNS,
            session: None,
            version: false,
            help: false,
        }
    }
}

impl CliArgs {
    pub fn parse_from<I, S>(args: I) -> Result<Self, RuyError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut parsed = Self::default();
        let mut iter = args.into_iter().map(Into::into);

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--prompt" | "-p" => parsed.prompt = Some(next_value(&mut iter, "--prompt")?),
                "--json" => parsed.json = true,
                "--provider" => parsed.provider = Some(next_value(&mut iter, "--provider")?),
                "--model" => parsed.model = Some(next_value(&mut iter, "--model")?),
                "--base-url" => parsed.base_url = Some(next_value(&mut iter, "--base-url")?),
                "--reasoning" => {
                    let raw = next_value(&mut iter, "--reasoning")?;
                    parsed.reasoning = ReasoningEffort::parse(&raw)?;
                }
                "--max-turns" => {
                    let raw = next_value(&mut iter, "--max-turns")?;
                    let turns = raw.parse::<usize>().map_err(|_| {
                        RuyError::InvalidArg(format!("invalid --max-turns '{raw}'"))
                    })?;
                    if turns == 0 {
                        return Err(RuyError::InvalidArg(
                            "--max-turns must be greater than 0".to_string(),
                        ));
                    }
                    parsed.max_turns = turns;
                }
                "--session" => parsed.session = Some(next_value(&mut iter, "--session")?),
                "--version" | "-V" => parsed.version = true,
                "--help" | "-h" => parsed.help = true,
                other => return Err(RuyError::InvalidArg(other.to_string())),
            }
        }

        Ok(parsed)
    }

    pub fn usage() -> &'static str {
        "\
Usage: ruy [OPTIONS]

Options:
  -p, --prompt <TEXT>          Run a single prompt in headless mode
      --json                   Emit structured JSON output
      --provider <NAME>        Provider (anthropic | openai | gemini | mistral | openrouter |
                                         deepseek | xai | gateway | opencode | opencode-go | ollama)
      --model <NAME>           Model identifier
      --base-url <URL>         Custom OpenAI-compatible base URL
      --reasoning <LEVEL>      Reasoning effort: off | low | medium | high (default: medium)
      --max-turns <N>          Maximum agent turns (default: 40)
      --session <PATH>         Write JSONL session log to PATH
  -V, --version                Print version
  -h, --help                   Print help"
    }
}

fn next_value(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, RuyError> {
    iter.next()
        .ok_or_else(|| RuyError::InvalidArg(format!("missing value for {flag}")))
}

#[cfg(test)]
mod tests {
    use super::{CliArgs, DEFAULT_MAX_TURNS};
    use crate::types::ReasoningEffort;

    #[test]
    fn parses_all_supported_flags() {
        let args = CliArgs::parse_from([
            "--prompt",
            "fix the bug",
            "--json",
            "--provider",
            "anthropic",
            "--model",
            "claude-sonnet-4-6",
            "--base-url",
            "https://api.example.com/v1",
            "--reasoning",
            "high",
            "--max-turns",
            "12",
            "--session",
            "/tmp/ruy-session.jsonl",
        ])
        .unwrap();

        assert_eq!(args.prompt.as_deref(), Some("fix the bug"));
        assert!(args.json);
        assert_eq!(args.provider.as_deref(), Some("anthropic"));
        assert_eq!(args.model.as_deref(), Some("claude-sonnet-4-6"));
        assert_eq!(args.base_url.as_deref(), Some("https://api.example.com/v1"));
        assert_eq!(args.reasoning, ReasoningEffort::High);
        assert_eq!(args.max_turns, 12);
        assert_eq!(args.session.as_deref(), Some("/tmp/ruy-session.jsonl"));
    }

    #[test]
    fn defaults_when_no_args_given() {
        let args = CliArgs::parse_from(Vec::<String>::new()).unwrap();
        assert_eq!(args.prompt, None);
        assert!(!args.json);
        assert_eq!(args.reasoning, ReasoningEffort::Medium);
        assert_eq!(args.max_turns, DEFAULT_MAX_TURNS);
    }

    #[test]
    fn rejects_unknown_flag_missing_value_and_zero_turns() {
        assert!(CliArgs::parse_from(["--nope"]).is_err());
        assert!(CliArgs::parse_from(["--prompt"]).is_err());
        assert!(CliArgs::parse_from(["--max-turns", "0"]).is_err());
        assert!(CliArgs::parse_from(["--max-turns", "abc"]).is_err());
    }
}
