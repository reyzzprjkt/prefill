use std::fs;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tempfile::tempdir;
use tokio::process::Command;

const DEFAULT_RUY_BIN: &str = "./target/release/ruy";
const DEFAULT_HARNESS: &str = "ruy";
const DEFAULT_TIMEOUT_SECS: u64 = 180;
const VERIFY_TIMEOUT_SECS: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalTask {
    pub id: String,
    pub prompt: String,
    #[serde(default)]
    pub setup_files: Vec<(String, String)>,
    #[serde(default)]
    pub expected_substrings: Vec<String>,
    #[serde(default)]
    pub expected_files: Vec<(String, String)>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenUsage {
    fn total(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadlessMetrics {
    pub turns: u32,
    pub total_usage: TokenUsage,
    pub cache_hit_ratio: f64,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub tool_error_rate: f64,
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
    pub compactions: u32,
    pub stop_reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadlessOutput {
    pub version: String,
    pub provider: String,
    pub model: String,
    pub final_text: String,
    pub metrics: HeadlessMetrics,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalCaseResult {
    pub id: String,
    pub passed: bool,
    pub failure_reasons: Vec<String>,
    pub turns: u32,
    pub total_tokens: u64,
    pub cache_hit_ratio: f64,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalReport {
    pub harness: String,
    pub model: String,
    pub total: usize,
    pub passed: usize,
    pub pass_rate: f64,
    pub total_tokens: u64,
    pub cache_hit_ratio: f64,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub tool_error_rate: f64,
    pub avg_duration_ms: f64,
    pub cases: Vec<EvalCaseResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliArgs {
    suite: Option<PathBuf>,
    ruy_bin: PathBuf,
    external_cmd: Option<String>,
    harness: String,
    provider: Option<String>,
    model: Option<String>,
    reasoning: Option<String>,
    timeout_secs: u64,
    json: bool,
    output: Option<PathBuf>,
    help: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            suite: None,
            ruy_bin: PathBuf::from(DEFAULT_RUY_BIN),
            external_cmd: None,
            harness: DEFAULT_HARNESS.to_string(),
            provider: None,
            model: None,
            reasoning: None,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            json: false,
            output: None,
            help: false,
        }
    }
}

fn next_val(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String> {
    let mut parsed = CliArgs::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--suite" => parsed.suite = Some(PathBuf::from(next_val(&mut iter, "--suite")?)),
            "--ruy-bin" => parsed.ruy_bin = PathBuf::from(next_val(&mut iter, "--ruy-bin")?),
            "--external-cmd" => parsed.external_cmd = Some(next_val(&mut iter, "--external-cmd")?),
            "--harness" => parsed.harness = next_val(&mut iter, "--harness")?,
            "--provider" => parsed.provider = Some(next_val(&mut iter, "--provider")?),
            "--model" => parsed.model = Some(next_val(&mut iter, "--model")?),
            "--reasoning" => parsed.reasoning = Some(next_val(&mut iter, "--reasoning")?),
            "--timeout" => {
                let raw = next_val(&mut iter, "--timeout")?;
                parsed.timeout_secs = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --timeout '{raw}'"))?;
            }
            "--json" => parsed.json = true,
            "--output" => parsed.output = Some(PathBuf::from(next_val(&mut iter, "--output")?)),
            "-h" | "--help" => parsed.help = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(parsed)
}

fn usage() -> &'static str {
    "\
Usage: ruy-evals [OPTIONS]

Options:
      --suite <JSON_PATH>     Path to a JSON file containing EvalTask entries
      --ruy-bin <PATH>        Path to ruy binary (default: ./target/release/ruy)
      --external-cmd <CMD>    Shell command template ({prompt}, {workdir} substituted)
      --harness <NAME>        Harness label for report (default: ruy)
      --provider <NAME>       Provider override forwarded to ruy
      --model <NAME>          Model override forwarded to ruy
      --reasoning <LEVEL>     Reasoning level forwarded to ruy
      --timeout <SECS>        Per-task timeout in seconds (default: 180)
      --json                  Emit JSON EvalReport to stdout
      --output <PATH>         Write pretty JSON EvalReport to PATH
  -h, --help                  Print help"
}

fn default_suite() -> Vec<EvalTask> {
    vec![
        EvalTask {
            id: "reply-ok".to_string(),
            prompt: "Reply with OK".to_string(),
            setup_files: Vec::new(),
            expected_substrings: vec!["OK".to_string()],
            expected_files: Vec::new(),
            verify_cmd: None,
        },
        EvalTask {
            id: "read-note".to_string(),
            prompt: "Read note.txt and repeat its secret word.".to_string(),
            setup_files: vec![("note.txt".to_string(), "cobalt\n".to_string())],
            expected_substrings: vec!["cobalt".to_string()],
            expected_files: Vec::new(),
            verify_cmd: None,
        },
    ]
}

fn parse_headless_output(stdout: &str) -> Result<HeadlessOutput, String> {
    let trimmed = stdout.trim();
    if let Ok(parsed) = serde_json::from_str::<HeadlessOutput>(trimmed) {
        return Ok(parsed);
    }
    for line in trimmed.lines().rev() {
        let candidate = line.trim();
        if candidate.starts_with('{')
            && let Ok(parsed) = serde_json::from_str::<HeadlessOutput>(candidate)
        {
            return Ok(parsed);
        }
    }
    Err("stdout did not contain valid HeadlessOutput JSON".to_string())
}

fn setup_files(workspace: &Path, task: &EvalTask) -> Result<(), String> {
    for (rel, content) in &task.setup_files {
        let target = workspace.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
        }
        fs::write(&target, content)
            .map_err(|err| format!("failed to write {}: {err}", target.display()))?;
    }
    Ok(())
}

fn verify_task_outputs(task: &EvalTask, workspace: &Path, final_text: &str) -> Vec<String> {
    let mut reasons = Vec::new();
    for expected in &task.expected_substrings {
        if !final_text.contains(expected) {
            reasons.push(format!("missing substring {expected:?}"));
        }
    }
    for (rel, expected_content) in &task.expected_files {
        match fs::read_to_string(workspace.join(rel)) {
            Ok(actual) if actual.contains(expected_content) => {}
            Ok(_) => reasons.push(format!("file {rel:?} missing {expected_content:?}")),
            Err(err) => reasons.push(format!("file {rel:?} unreadable: {err}")),
        }
    }
    reasons
}

async fn run_verify_cmd(workspace: &Path, cmd: &str) -> Result<(), String> {
    let fut = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(workspace)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(VERIFY_TIMEOUT_SECS), fut).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => Err(format!("verify_cmd failed with status {}", out.status)),
        Ok(Err(err)) => Err(format!("verify_cmd spawn failed: {err}")),
        Err(_) => Err(format!("verify_cmd timed out after {VERIFY_TIMEOUT_SECS}s")),
    }
}

async fn run_task(task: &EvalTask, args: &CliArgs) -> (EvalCaseResult, Option<String>, (u64, u64)) {
    let started = Instant::now();
    let dir = match tempdir() {
        Ok(d) => d,
        Err(err) => {
            return (
                fail_case(task, format!("tempdir error: {err}"), 0),
                None,
                (0, 0),
            );
        }
    };
    if let Err(err) = setup_files(dir.path(), task) {
        return (fail_case(task, err, 0), None, (0, 0));
    }

    let mut cmd = if let Some(template) = &args.external_cmd {
        let rendered = template
            .replace("{prompt}", &task.prompt)
            .replace("{workdir}", &dir.path().to_string_lossy());
        let mut c = Command::new("sh");
        c.arg("-c")
            .arg(rendered)
            .env("EVAL_PROMPT", &task.prompt)
            .env("EVAL_WORKDIR", dir.path());
        c
    } else {
        let mut c = Command::new(&args.ruy_bin);
        c.arg("--prompt").arg(&task.prompt).arg("--json");
        if let Some(p) = &args.provider {
            c.arg("--provider").arg(p);
        }
        if let Some(m) = &args.model {
            c.arg("--model").arg(m);
        }
        if let Some(r) = &args.reasoning {
            c.arg("--reasoning").arg(r);
        }
        c
    };

    let fut = cmd
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();

    let output = match tokio::time::timeout(Duration::from_secs(args.timeout_secs), fut).await {
        Ok(Ok(o)) => o,
        Ok(Err(err)) => {
            let ms = started.elapsed().as_millis() as u64;
            return (
                fail_case(task, format!("spawn error: {err}"), ms),
                None,
                (0, 0),
            );
        }
        Err(_) => {
            let ms = started.elapsed().as_millis() as u64;
            let msg = format!("timed out after {}s", args.timeout_secs);
            return (fail_case(task, msg, ms), None, (0, 0));
        }
    };

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut failure_reasons = Vec::new();
    if !output.status.success() {
        failure_reasons.push(format!("subprocess exited with {}", output.status));
    }

    let (final_text, model, turns, usage, cache_ratio, tool_calls, tool_errors, duration_ms) =
        match parse_headless_output(&stdout) {
            Ok(parsed) => {
                let m = parsed.metrics;
                (
                    parsed.final_text,
                    Some(parsed.model),
                    m.turns,
                    m.total_usage,
                    m.cache_hit_ratio,
                    m.tool_calls,
                    m.tool_errors,
                    m.duration_ms.max(elapsed_ms),
                )
            }
            Err(err) if args.external_cmd.is_none() => {
                failure_reasons.push(err);
                (
                    stdout.into_owned(),
                    None,
                    0,
                    TokenUsage::default(),
                    0.0,
                    0,
                    0,
                    elapsed_ms,
                )
            }
            Err(_) => (
                stdout.into_owned(),
                None,
                0,
                TokenUsage::default(),
                0.0,
                0,
                0,
                elapsed_ms,
            ),
        };

    failure_reasons.extend(verify_task_outputs(task, dir.path(), &final_text));
    if let Some(verify_cmd) = task.verify_cmd.as_deref()
        && let Err(err) = run_verify_cmd(dir.path(), verify_cmd).await
    {
        failure_reasons.push(err);
    }

    let input_total = usage
        .input
        .saturating_add(usage.cache_read)
        .saturating_add(usage.cache_write);
    let case = EvalCaseResult {
        id: task.id.clone(),
        passed: failure_reasons.is_empty(),
        failure_reasons,
        turns,
        total_tokens: usage.total(),
        cache_hit_ratio: cache_ratio,
        tool_calls,
        tool_errors,
        duration_ms,
    };
    (case, model, (usage.cache_read, input_total))
}

fn fail_case(task: &EvalTask, reason: String, duration_ms: u64) -> EvalCaseResult {
    EvalCaseResult {
        id: task.id.clone(),
        passed: false,
        failure_reasons: vec![reason],
        turns: 0,
        total_tokens: 0,
        cache_hit_ratio: 0.0,
        tool_calls: 0,
        tool_errors: 0,
        duration_ms,
    }
}

fn build_report(
    harness: String,
    model: String,
    cases: Vec<EvalCaseResult>,
    cache_read_total: u64,
    input_total: u64,
) -> EvalReport {
    let total = cases.len();
    let passed = cases.iter().filter(|c| c.passed).count();
    let total_tokens: u64 = cases.iter().map(|c| c.total_tokens).sum();
    let tool_calls: u32 = cases.iter().map(|c| c.tool_calls).sum();
    let tool_errors: u32 = cases.iter().map(|c| c.tool_errors).sum();
    let avg_duration_ms = if total == 0 {
        0.0
    } else {
        cases.iter().map(|c| c.duration_ms as f64).sum::<f64>() / total as f64
    };
    EvalReport {
        harness,
        model,
        total,
        passed,
        pass_rate: if total == 0 {
            0.0
        } else {
            passed as f64 / total as f64
        },
        total_tokens,
        cache_hit_ratio: if input_total == 0 {
            0.0
        } else {
            cache_read_total as f64 / input_total as f64
        },
        tool_calls,
        tool_errors,
        tool_error_rate: if tool_calls == 0 {
            0.0
        } else {
            tool_errors as f64 / tool_calls as f64
        },
        avg_duration_ms,
        cases,
    }
}

fn format_summary(report: &EvalReport) -> String {
    let mut out = format!(
        "ruy-evals: harness={} model={} pass={}/{} ({:.1}%) tokens={} cache={:.1}% tool_err={:.1}% avg={}ms\n",
        report.harness,
        report.model,
        report.passed,
        report.total,
        report.pass_rate * 100.0,
        report.total_tokens,
        report.cache_hit_ratio * 100.0,
        report.tool_error_rate * 100.0,
        report.avg_duration_ms.round() as u64,
    );
    for c in &report.cases {
        let tag = if c.passed { "PASS" } else { "FAIL" };
        out.push_str(&format!(
            "  [{tag}] {} ({}ms, turns={}, tools={}/{})\n",
            c.id, c.duration_ms, c.turns, c.tool_calls, c.tool_errors
        ));
        for reason in &c.failure_reasons {
            out.push_str(&format!("    - {reason}\n"));
        }
    }
    out
}

async fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    if args.help {
        print!("{}", usage());
        return Ok(());
    }

    let tasks: Vec<EvalTask> = match &args.suite {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|err| format!("failed to read suite {}: {err}", path.display()))?;
            serde_json::from_str(&text)
                .map_err(|err| format!("failed to parse suite {}: {err}", path.display()))?
        }
        None => default_suite(),
    };

    let mut cases = Vec::with_capacity(tasks.len());
    let mut model = args.model.clone().unwrap_or_else(|| "unknown".to_string());
    let (mut cache_read_total, mut input_total) = (0_u64, 0_u64);

    for task in &tasks {
        let (case, detected_model, (cr, inp)) = run_task(task, &args).await;
        if let Some(m) = detected_model {
            model = m;
        }
        cache_read_total = cache_read_total.saturating_add(cr);
        input_total = input_total.saturating_add(inp);
        cases.push(case);
    }

    let report = build_report(
        args.harness.clone(),
        model,
        cases,
        cache_read_total,
        input_total,
    );
    let pretty = serde_json::to_string_pretty(&report)
        .map_err(|err| format!("failed to serialize report: {err}"))?;
    if let Some(path) = &args.output {
        fs::write(path, &pretty)
            .map_err(|err| format!("failed to write {}: {err}", path.display()))?;
    }
    if args.json {
        println!("{pretty}");
    } else {
        print!("{}", format_summary(&report));
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{EvalTask, parse_args, parse_headless_output, verify_task_outputs};

    #[test]
    fn parses_cli_flags() {
        let args = parse_args(
            [
                "--suite",
                "tasks.json",
                "--ruy-bin",
                "/bin/ruy",
                "--external-cmd",
                "pi -p {prompt}",
                "--harness",
                "pi",
                "--provider",
                "anthropic",
                "--model",
                "claude-sonnet-4-6",
                "--reasoning",
                "low",
                "--timeout",
                "45",
                "--json",
                "--output",
                "out.json",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();

        assert_eq!(args.suite, Some(PathBuf::from("tasks.json")));
        assert_eq!(args.ruy_bin, PathBuf::from("/bin/ruy"));
        assert_eq!(args.external_cmd.as_deref(), Some("pi -p {prompt}"));
        assert_eq!(args.harness, "pi");
        assert_eq!(args.provider.as_deref(), Some("anthropic"));
        assert_eq!(args.model.as_deref(), Some("claude-sonnet-4-6"));
        assert_eq!(args.reasoning.as_deref(), Some("low"));
        assert_eq!(args.timeout_secs, 45);
        assert!(args.json);
        assert_eq!(args.output, Some(PathBuf::from("out.json")));
    }

    #[test]
    fn parses_headless_output_json() {
        let raw = r#"{"version":"0.4.0-dev","provider":"anthropic","model":"claude-sonnet-4-6","final_text":"OK","metrics":{"turns":1,"total_usage":{"input":100,"output":20,"cache_read":300,"cache_write":0},"cache_hit_ratio":0.75,"tool_calls":2,"tool_errors":0,"tool_error_rate":0.0,"ttft_ms":90,"duration_ms":420,"compactions":0,"stop_reason":"end_turn"}}"#;
        let parsed = parse_headless_output(raw).unwrap();
        assert_eq!(parsed.final_text, "OK");
        assert_eq!(parsed.metrics.turns, 1);
        assert_eq!(parsed.metrics.total_usage.cache_read, 300);
        assert!((parsed.metrics.cache_hit_ratio - 0.75).abs() < 1e-9);
    }

    #[test]
    fn verifies_expected_substrings_and_files() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "hello world").unwrap();
        let task = EvalTask {
            id: "t1".to_string(),
            prompt: "test".to_string(),
            setup_files: Vec::new(),
            expected_substrings: vec!["done".to_string()],
            expected_files: vec![("hello.txt".to_string(), "world".to_string())],
            verify_cmd: None,
        };

        assert!(verify_task_outputs(&task, dir.path(), "all done").is_empty());
        let errs = verify_task_outputs(&task, dir.path(), "nope");
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("missing substring"));

        let missing_file = EvalTask {
            expected_files: vec![("absent.txt".to_string(), "x".to_string())],
            ..task
        };
        let errs = verify_task_outputs(&missing_file, dir.path(), "done");
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("unreadable"));
    }
}
