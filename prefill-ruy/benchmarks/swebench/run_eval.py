#!/usr/bin/env python3
"""Sequential, resumable SWE-bench Verified benchmark harness.

Compares ruy v2, pi, opencode, codex, and fx on opencode-go / deepseek-v4.1-flash
using official SWE-bench Docker images for workspace extraction and patch grading.

Uses only Python 3 standard library modules.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from proxy import OpenCodeGoProxy  # noqa: E402

DEFAULT_TASKS = SCRIPT_DIR / "tasks_20.json"
DEFAULT_RESULTS = SCRIPT_DIR / "results.jsonl"
DEFAULT_REPORT = SCRIPT_DIR / "REPORT.md"
DEFAULT_HARNESSES = "ruy,pi,opencode,codex,fx"
DEFAULT_MODEL = "deepseek-v4.1-flash"
DEFAULT_TIMEOUT = 300

PI_BIN = "/Users/introvertedbot/.local/bin/pi"
OPENCODE_BIN = "/Users/introvertedbot/.opencode/bin/opencode"
CODEX_BIN = "/Users/introvertedbot/.local/share/vite-plus/bin/codex"
FX_BIN = "/Users/introvertedbot/.local/bin/fx"
RUY_BIN = (REPO_ROOT / "target" / "release" / "ruy").resolve()

DJANGO_TEST_RE = re.compile(r"^(?P<method>\S+)\s+\((?P<qual>[^)]+)\)$")


def fmt_tokens(n: int | float) -> str:
    """Format token count concisely (e.g. 18.2k)."""
    if n >= 1000:
        return f"{n / 1000.0:.1f}k"
    return f"{int(round(n))}"


def remove_tree(path: Path) -> None:
    """Remove a directory tree even if some files are read-only."""
    if not path.exists() and not path.is_symlink():
        return

    def _on_error(func: Any, target: str, _exc_info: Any) -> None:
        try:
            parent = os.path.dirname(target)
            if parent:
                os.chmod(parent, os.stat(parent).st_mode | stat.S_IWUSR)
            os.chmod(target, os.stat(target).st_mode | stat.S_IWUSR)
            func(target)
        except OSError:
            pass

    shutil.rmtree(path, onerror=_on_error)


def run_cmd(
    cmd: list[str],
    *,
    cwd: Path | None = None,
    timeout: int = 300,
) -> subprocess.CompletedProcess[str]:
    """Run a command with UTF-8 decoding and safe replacement."""
    return subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )


def resolve_docker_image(instance_id: str) -> tuple[str, list[str]]:
    """Resolve and pull the official SWE-bench Docker image for an instance.

    Prefers arm64; falls back to x86_64 with `--platform linux/amd64`.
    Returns `(image_tag, platform_args)`.
    """
    repo_part, rest = instance_id.split("__", 1)
    slug = f"{repo_part}_1776_{rest}".lower()

    candidates = [
        (f"swebench/sweb.eval.arm64.{slug}:latest", []),
        (f"swebench/sweb.eval.x86_64.{slug}:latest", ["--platform", "linux/amd64"]),
    ]

    # Reuse already-pulled image if available locally.
    for image, platform_args in candidates:
        inspect = run_cmd(["docker", "image", "inspect", image], timeout=30)
        if inspect.returncode == 0:
            return image, platform_args

    errors: list[str] = []
    for image, platform_args in candidates:
        print(f"  pulling {image} ...", file=sys.stderr)
        pull_cmd = ["docker", "pull", *platform_args, image]
        proc = run_cmd(pull_cmd, timeout=900)
        if proc.returncode == 0:
            return image, platform_args
        errors.append(f"{image}: {proc.stderr.strip() or proc.stdout.strip()}")

    raise RuntimeError(f"Failed to pull Docker image for {instance_id}: {'; '.join(errors)}")


def extract_testbed(image: str, platform_args: list[str], dest_dir: Path) -> None:
    """Extract `/testbed` from the task's Docker image into `dest_dir`."""
    create_cmd = ["docker", "create", *platform_args, image]
    created = run_cmd(create_cmd, timeout=120)
    if created.returncode != 0:
        raise RuntimeError(f"docker create failed for {image}: {created.stderr.strip()}")
    container_id = created.stdout.strip()
    try:
        copied = run_cmd(["docker", "cp", f"{container_id}:/testbed", str(dest_dir)], timeout=300)
        if copied.returncode != 0:
            raise RuntimeError(f"docker cp failed for {image}: {copied.stderr.strip()}")
    finally:
        run_cmd(["docker", "rm", "-f", container_id], timeout=60)


def build_prompt(task: dict[str, Any]) -> str:
    """Build a clear, concise SWE-bench prompt for the agent."""
    return (
        "Fix the following issue in this repository directly. "
        "Make the minimal necessary changes, do not modify unrelated files, "
        "and keep changes focused on resolving the issue. "
        "Do not modify existing test files (evaluation tests are applied separately).\n\n"
        f"Repository: {task['repo']}\n"
        f"Issue ({task['instance_id']}):\n\n"
        f"{task['problem_statement'].strip()}\n"
    )


def build_harness_command(
    harness: str,
    model: str,
    prompt: str,
    session_path: Path | None = None,
    cwd: Path | None = None,
) -> list[str]:
    """Return the CLI invocation for the requested harness."""
    if harness == "ruy":
        cmd = [
            str(RUY_BIN),
            "--provider",
            "opencode-go",
            "--model",
            model,
            "--prompt",
            prompt,
            "--json",
        ]
        if session_path is not None:
            cmd.extend(["--session", str(session_path)])
        return cmd
    if harness == "pi":
        return [
            PI_BIN,
            "--provider",
            "opencode-go",
            "--model",
            model,
            "-p",
            "--no-session",
            "--mode",
            "json",
            prompt,
        ]
    if harness == "opencode":
        return [
            OPENCODE_BIN,
            "run",
            "--model",
            f"opencode-go/{model}",
            "--auto",
            "--archived",
            "--standalone",
            "--format",
            "json",
            prompt,
        ]
    if harness == "codex":
        cmd = [
            CODEX_BIN,
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--dangerously-bypass-approvals-and-sandbox",
            "--json",
        ]
        if cwd is not None:
            cmd.extend(["-C", str(cwd)])
        cmd.extend(["-m", model, prompt])
        return cmd
    if harness == "fx":
        return [
            FX_BIN,
            "ask",
            "--no-save",
            "--full-access",
            "--provider",
            "opencode-go",
            "--model",
            model,
            "--json",
            prompt,
        ]
    raise ValueError(f"Unknown harness: {harness}")


def run_with_timeout(
    cmd: list[str],
    cwd: Path,
    timeout: int,
    env: dict[str, str] | None = None,
) -> tuple[int | None, str, str, int, bool]:
    """Execute a subprocess in its own process group with a strict timeout.

    Returns `(returncode, stdout, stderr, wall_duration_ms, timed_out)`.
    """
    start = time.monotonic()
    timed_out = False
    stdout = ""
    stderr = ""
    returncode: int | None = None

    proc = subprocess.Popen(
        cmd,
        cwd=str(cwd),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        start_new_session=True,
    )
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
        returncode = proc.returncode
    except subprocess.TimeoutExpired:
        timed_out = True
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            stdout, stderr = proc.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            stdout, stderr = proc.communicate()
        returncode = proc.returncode
    except KeyboardInterrupt:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        raise

    duration_ms = int(round((time.monotonic() - start) * 1000.0))
    return returncode, stdout or "", stderr or "", duration_ms, timed_out


def iter_json_objects(text: str) -> list[dict[str, Any]]:
    """Parse JSONL lines into dicts, skipping non-JSON lines safely."""
    objs: list[dict[str, Any]] = []
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or not line.startswith("{"):
            continue
        try:
            parsed = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(parsed, dict):
            objs.append(parsed)
    return objs


def empty_telemetry() -> dict[str, Any]:
    return {
        "turns": 0,
        "input_tokens": 0,
        "output_tokens": 0,
        "cache_read_tokens": 0,
        "cache_write_tokens": 0,
        "total_tokens": 0,
        "cache_hit_pct": 0.0,
        "tool_calls": 0,
        "tool_errors": 0,
        "tool_error_rate_pct": 0.0,
        "ttft_ms": None,
        "agent_duration_ms": None,
        "stop_reason": "",
    }


def finalize_telemetry(t: dict[str, Any]) -> dict[str, Any]:
    inp = int(t.get("input_tokens") or 0)
    out = int(t.get("output_tokens") or 0)
    cr = int(t.get("cache_read_tokens") or 0)
    cw = int(t.get("cache_write_tokens") or 0)
    tc = int(t.get("tool_calls") or 0)
    te = int(t.get("tool_errors") or 0)

    total_input = inp + cr + cw
    t["input_tokens"] = inp
    t["output_tokens"] = out
    t["cache_read_tokens"] = cr
    t["cache_write_tokens"] = cw
    t["total_tokens"] = inp + out + cr + cw
    t["cache_hit_pct"] = (cr / total_input * 100.0) if total_input > 0 else 0.0
    t["tool_calls"] = tc
    t["tool_errors"] = te
    t["tool_error_rate_pct"] = (te / tc * 100.0) if tc > 0 else 0.0
    return t


def parse_ruy_output(stdout: str) -> dict[str, Any]:
    """Parse `ruy --json` stdout telemetry."""
    t = empty_telemetry()
    objs = iter_json_objects(stdout)
    payload: dict[str, Any] | None = None
    if objs:
        for obj in reversed(objs):
            if "metrics" in obj:
                payload = obj
                break
    if payload is None:
        try:
            parsed = json.loads(stdout)
            if isinstance(parsed, dict):
                payload = parsed
        except json.JSONDecodeError:
            pass

    if not payload:
        return finalize_telemetry(t)

    metrics = payload.get("metrics") if isinstance(payload.get("metrics"), dict) else {}
    usage = metrics.get("total_usage") if isinstance(metrics.get("total_usage"), dict) else {}

    t["turns"] = int(metrics.get("turns") or 0)
    t["input_tokens"] = int(usage.get("input") or 0)
    t["output_tokens"] = int(usage.get("output") or 0)
    t["cache_read_tokens"] = int(usage.get("cache_read") or 0)
    t["cache_write_tokens"] = int(usage.get("cache_write") or 0)
    t["tool_calls"] = int(metrics.get("tool_calls") or 0)
    t["tool_errors"] = int(metrics.get("tool_errors") or 0)
    t["ttft_ms"] = metrics.get("ttft_ms")
    t["agent_duration_ms"] = metrics.get("duration_ms")
    t["stop_reason"] = str(metrics.get("stop_reason") or "")
    return finalize_telemetry(t)


def parse_pi_output(stdout: str) -> dict[str, Any]:
    """Parse `pi --mode json` JSONL telemetry."""
    t = empty_telemetry()
    for ev in iter_json_objects(stdout):
        if ev.get("type") != "turn_end":
            continue
        t["turns"] += 1
        msg = ev.get("message") if isinstance(ev.get("message"), dict) else {}
        usage = msg.get("usage") if isinstance(msg.get("usage"), dict) else {}
        t["input_tokens"] += int(usage.get("input") or 0)
        t["output_tokens"] += int(usage.get("output") or 0)
        t["cache_read_tokens"] += int(usage.get("cacheRead") or 0)
        t["cache_write_tokens"] += int(usage.get("cacheWrite") or 0)
        if msg.get("stopReason"):
            t["stop_reason"] = str(msg["stopReason"])

        tool_results = ev.get("toolResults")
        if isinstance(tool_results, list):
            t["tool_calls"] += len(tool_results)
            t["tool_errors"] += sum(
                1 for tr in tool_results if isinstance(tr, dict) and tr.get("isError")
            )
    return finalize_telemetry(t)


def parse_opencode_output(stdout: str) -> dict[str, Any]:
    """Parse `opencode run --format json` JSONL telemetry."""
    t = empty_telemetry()
    seen_tools: dict[str, bool] = {}
    anon_tool_calls = 0
    anon_tool_errors = 0

    for ev in iter_json_objects(stdout):
        ev_type = ev.get("type")
        part = ev.get("part") if isinstance(ev.get("part"), dict) else {}

        if ev_type == "step_finish":
            t["turns"] += 1
            tokens = part.get("tokens") if isinstance(part.get("tokens"), dict) else {}
            cache = tokens.get("cache") if isinstance(tokens.get("cache"), dict) else {}
            t["input_tokens"] += int(tokens.get("input") or 0)
            t["output_tokens"] += int(tokens.get("output") or 0)
            t["cache_read_tokens"] += int(cache.get("read") or 0)
            t["cache_write_tokens"] += int(cache.get("write") or 0)
            if part.get("reason"):
                t["stop_reason"] = str(part["reason"])

        if ev_type == "tool_use" or part.get("type") == "tool":
            state = part.get("state") if isinstance(part.get("state"), dict) else {}
            status = str(state.get("status") or ev.get("status") or "").lower()
            is_err = (
                status == "error"
                or bool(state.get("error"))
                or bool(ev.get("is_error"))
                or bool(ev.get("error"))
            )
            call_id = part.get("callID") or part.get("id") or ev.get("id")
            if isinstance(call_id, str) and call_id:
                seen_tools[call_id] = seen_tools.get(call_id, False) or is_err
            else:
                anon_tool_calls += 1
                if is_err:
                    anon_tool_errors += 1

        if ev_type == "error" and not t["stop_reason"]:
            t["stop_reason"] = "error"

    t["tool_calls"] = len(seen_tools) + anon_tool_calls
    t["tool_errors"] = sum(1 for err in seen_tools.values() if err) + anon_tool_errors
    return finalize_telemetry(t)


def parse_codex_output(stdout: str) -> dict[str, Any]:
    """Parse `codex exec --json` JSONL telemetry."""
    t = empty_telemetry()
    for ev in iter_json_objects(stdout):
        ev_type = ev.get("type")
        if ev_type == "turn.completed":
            t["turns"] += 1
            usage = ev.get("usage") if isinstance(ev.get("usage"), dict) else {}
            raw_inp = int(usage.get("input_tokens") or 0)
            cached = int(usage.get("cached_input_tokens") or 0)
            cw = int(usage.get("cache_write_input_tokens") or 0)
            t["input_tokens"] += max(0, raw_inp - cached)
            t["output_tokens"] += int(usage.get("output_tokens") or 0)
            t["cache_read_tokens"] += cached
            t["cache_write_tokens"] += cw
            t["stop_reason"] = "stop"
        elif ev_type == "item.completed":
            item = ev.get("item") if isinstance(ev.get("item"), dict) else {}
            item_type = item.get("type")
            if item_type in ("command_execution", "mcp_tool_call", "file_change", "web_search"):
                t["tool_calls"] += 1
                exit_code = item.get("exit_code")
                status = str(item.get("status") or "").lower()
                is_err = (
                    status == "failed"
                    or bool(item.get("error"))
                    or (isinstance(exit_code, int) and exit_code != 0)
                )
                if is_err:
                    t["tool_errors"] += 1
        elif ev_type == "turn.failed":
            t["stop_reason"] = "error"
    return finalize_telemetry(t)


def parse_fx_output(stdout: str) -> dict[str, Any]:
    """Parse `fx ask --json` JSON telemetry."""
    t = empty_telemetry()
    payload: dict[str, Any] | None = None
    try:
        parsed = json.loads(stdout)
        if isinstance(parsed, dict):
            payload = parsed
    except json.JSONDecodeError:
        objs = iter_json_objects(stdout)
        if objs:
            payload = objs[-1]

    if not payload:
        return finalize_telemetry(t)

    usage = payload.get("usage") if isinstance(payload.get("usage"), dict) else {}
    t["input_tokens"] = int(usage.get("input_tokens") or 0)
    t["output_tokens"] = int(usage.get("output_tokens") or 0)
    t["cache_read_tokens"] = int(usage.get("cache_read_tokens") or 0)
    t["cache_write_tokens"] = int(usage.get("cache_write_tokens") or 0)
    steps = int(payload.get("steps") or 0)
    t["turns"] = steps if steps > 0 else (1 if usage else 0)

    tool_calls = payload.get("tool_calls")
    if isinstance(tool_calls, list):
        t["tool_calls"] = len(tool_calls)
        errs = 0
        for tc in tool_calls:
            if not isinstance(tc, dict):
                continue
            res = tc.get("result") if isinstance(tc.get("result"), dict) else {}
            cmd_res = tc.get("command_result") if isinstance(tc.get("command_result"), dict) else {}
            status = str(tc.get("status") or res.get("status") or "").lower()
            exit_code = cmd_res.get("exit_code")
            if (
                bool(tc.get("error"))
                or bool(res.get("is_error"))
                or bool(res.get("error"))
                or status == "error"
                or (isinstance(exit_code, int) and exit_code != 0)
            ):
                errs += 1
        t["tool_errors"] = errs

    rc = payload.get("exit_code")
    if rc == 0:
        t["stop_reason"] = "stop"
    elif rc is not None:
        t["stop_reason"] = "error"
    return finalize_telemetry(t)


def merge_proxy_telemetry(
    harness_telemetry: dict[str, Any],
    proxy_metrics: dict[str, Any],
) -> dict[str, Any]:
    """Merge exact wire-level metrics from OpenCodeGoProxy into harness telemetry."""
    merged = dict(harness_telemetry)
    if int(proxy_metrics.get("turns") or 0) > 0:
        merged["turns"] = int(proxy_metrics["turns"])
        merged["input_tokens"] = int(proxy_metrics.get("input_tokens") or 0)
        merged["output_tokens"] = int(proxy_metrics.get("output_tokens") or 0)
        merged["cache_read_tokens"] = int(proxy_metrics.get("cache_read_tokens") or 0)
        merged["cache_write_tokens"] = int(proxy_metrics.get("cache_write_tokens") or 0)
        merged["tool_calls"] = int(proxy_metrics.get("tool_calls") or 0)
        if proxy_metrics.get("ttft_ms") is not None:
            merged["ttft_ms"] = proxy_metrics["ttft_ms"]
    merged["http_errors"] = int(proxy_metrics.get("http_errors") or 0)
    return finalize_telemetry(merged)


def parse_telemetry(harness: str, stdout: str) -> dict[str, Any]:
    if harness == "ruy":
        return parse_ruy_output(stdout)
    if harness == "pi":
        return parse_pi_output(stdout)
    if harness == "opencode":
        return parse_opencode_output(stdout)
    if harness == "codex":
        return parse_codex_output(stdout)
    if harness == "fx":
        return parse_fx_output(stdout)
    return empty_telemetry()


def capture_git_diff(ws_dir: Path) -> str:
    """Capture `git diff` from the harness workspace."""
    proc = run_cmd(["git", "diff"], cwd=ws_dir, timeout=60)
    if proc.returncode != 0:
        return ""
    return proc.stdout


def format_django_target(raw: str) -> str:
    """Convert SWE-bench Django test name to `./tests/runtests.py` label."""
    text = raw.strip()
    match = DJANGO_TEST_RE.match(text)
    if match:
        method = match.group("method")
        qual = match.group("qual")
        if qual.endswith(f".{method}"):
            return qual
        return f"{qual}.{method}"
    return text


def format_sympy_targets(fail_to_pass: list[str]) -> list[str]:
    """Convert SWE-bench SymPy FAIL_TO_PASS entries into `bin/test` arguments."""
    files: list[str] = []
    funcs: list[str] = []
    for raw in fail_to_pass:
        item = raw.strip()
        if not item:
            continue
        if "::" in item:
            fpath, fn = item.split("::", 1)
            if fpath and fpath not in files:
                files.append(fpath)
            if fn and fn not in funcs:
                funcs.append(fn)
        elif item.endswith(".py") or "/" in item:
            if item not in files:
                files.append(item)
        else:
            if item not in funcs:
                funcs.append(item)
    if files:
        if funcs:
            # Prefer running exact test functions when known to keep grading fast.
            return [*(f"-k {shlex.quote(fn)}" for fn in funcs), *(shlex.quote(f) for f in files)]
        return [shlex.quote(f) for f in files]
    return [shlex.quote(fn) for fn in funcs]


def build_test_command(task: dict[str, Any]) -> str:
    """Build the appropriate shell test command for `FAIL_TO_PASS` targets."""
    repo = task["repo"].lower()
    f2p = [str(x).strip() for x in task.get("FAIL_TO_PASS", []) if str(x).strip()]
    if not f2p:
        return "pytest --no-header -rA --tb=short -o addopts=\"\""

    if repo == "django/django":
        targets = " ".join(shlex.quote(format_django_target(t)) for t in f2p)
        return f"./tests/runtests.py --verbosity 2 --settings=test_sqlite --parallel 1 {targets}"

    if repo == "sympy/sympy":
        args = " ".join(format_sympy_targets(f2p))
        return f"PYTHONWARNINGS='ignore::UserWarning,ignore::SyntaxWarning' bin/test -C --verbose {args}"

    targets = " ".join(shlex.quote(t) for t in f2p)
    return f"pytest --no-header -rA --tb=short -o addopts=\"\" {targets}"


def grade_patch(
    task: dict[str, Any],
    image: str,
    platform_args: list[str],
    model_patch: str,
    timeout: int,
) -> tuple[bool, str, int | None, int]:
    """Apply model.patch + test.patch in a fresh container and run FAIL_TO_PASS tests.

    Returns `(resolved, grade_reason, exit_code, grade_duration_ms)`.
    """
    if not model_patch.strip():
        return False, "empty_patch", None, 0

    test_patch = task.get("test_patch", "")
    test_cmd = build_test_command(task)
    container_name = f"ruy-swebench-grade-{os.getpid()}-{int(time.time() * 1000)}"

    grade_script = (
        "set -eo pipefail\n"
        "cd /testbed\n"
        "git apply -v /patches/model.patch || exit 11\n"
        "git apply -v /patches/test.patch || exit 12\n"
        "source /opt/miniconda3/etc/profile.d/conda.sh && conda activate testbed\n"
        f"{test_cmd}\n"
    )

    patches_dir = Path(tempfile.mkdtemp(prefix="swebench_patches_"))
    start = time.monotonic()
    try:
        (patches_dir / "model.patch").write_text(model_patch, encoding="utf-8")
        (patches_dir / "test.patch").write_text(test_patch, encoding="utf-8")

        cmd = [
            "docker",
            "run",
            "--rm",
            "--name",
            container_name,
            *platform_args,
            "-v",
            f"{patches_dir}:/patches:ro",
            image,
            "bash",
            "-c",
            grade_script,
        ]
        try:
            proc = run_cmd(cmd, timeout=max(timeout, 300))
        except subprocess.TimeoutExpired:
            run_cmd(["docker", "rm", "-f", container_name], timeout=60)
            dur_ms = int(round((time.monotonic() - start) * 1000.0))
            return False, "grade_timeout", None, dur_ms

        dur_ms = int(round((time.monotonic() - start) * 1000.0))
        if proc.returncode == 0:
            return True, "passed", 0, dur_ms
        if proc.returncode == 11:
            return False, "model_patch_apply_failed", 11, dur_ms
        if proc.returncode == 12:
            return False, "test_patch_apply_failed", 12, dur_ms
        return False, "tests_failed", proc.returncode, dur_ms
    finally:
        remove_tree(patches_dir)


def load_existing_results(results_path: Path) -> list[dict[str, Any]]:
    """Load JSONL results, keeping the latest record for each `(instance_id, harness)`."""
    if not results_path.exists():
        return []
    latest: dict[tuple[str, str], dict[str, Any]] = {}
    order: list[tuple[str, str]] = []
    for raw_line in results_path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        iid = rec.get("instance_id")
        h = rec.get("harness")
        if not (isinstance(iid, str) and isinstance(h, str)):
            continue
        key = (iid, h)
        if key not in latest:
            order.append(key)
        latest[key] = rec
    return [latest[k] for k in order]


def append_result(results_path: Path, record: dict[str, Any]) -> None:
    """Append a single JSONL record immediately and flush to disk."""
    results_path.parent.mkdir(parents=True, exist_ok=True)
    with results_path.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(record) + "\n")
        fh.flush()
        os.fsync(fh.fileno())


def generate_report(
    report_path: Path,
    tasks: list[dict[str, Any]],
    harnesses: list[str],
    records: list[dict[str, Any]],
    model: str,
) -> None:
    """Regenerate `REPORT.md` with per-harness summary and per-task matrix."""
    by_key: dict[tuple[str, str], dict[str, Any]] = {
        (r["instance_id"], r["harness"]): r for r in records
    }
    now = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")

    lines: list[str] = [
        "# SWE-bench Verified Benchmark Report",
        "",
        f"- **Provider / Model:** `opencode-go` / `{model}`",
        f"- **Tasks:** {len(tasks)}",
        f"- **Harnesses:** {', '.join(f'`{h}`' for h in harnesses)}",
        f"- **Updated:** {now}",
        "",
        "## Per-Harness Summary",
        "",
        "| Harness | Resolved | Resolve Rate | Avg Duration | Avg Total Tokens | Cache Hit % | Tool Calls | Tool Error Rate |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]

    for h in harnesses:
        h_recs = [r for r in records if r.get("harness") == h]
        n = len(h_recs)
        if n == 0:
            lines.append(f"| `{h}` | 0/0 | — | — | — | — | 0 | — |")
            continue
        resolved_count = sum(1 for r in h_recs if r.get("resolved"))
        resolve_rate = resolved_count / n * 100.0
        avg_dur_s = sum(float(r.get("duration_ms") or 0) for r in h_recs) / n / 1000.0
        avg_tok = sum(float(r.get("total_tokens") or 0) for r in h_recs) / n
        tot_input = sum(
            int(r.get("input_tokens") or 0)
            + int(r.get("cache_read_tokens") or 0)
            + int(r.get("cache_write_tokens") or 0)
            for r in h_recs
        )
        tot_cache_read = sum(int(r.get("cache_read_tokens") or 0) for r in h_recs)
        cache_hit = (tot_cache_read / tot_input * 100.0) if tot_input > 0 else 0.0
        tot_calls = sum(int(r.get("tool_calls") or 0) for r in h_recs)
        tot_errors = sum(int(r.get("tool_errors") or 0) for r in h_recs)
        err_rate = (tot_errors / tot_calls * 100.0) if tot_calls > 0 else 0.0

        lines.append(
            f"| `{h}` | {resolved_count}/{n} | {resolve_rate:.1f}% | {avg_dur_s:.1f}s "
            f"| {fmt_tokens(avg_tok)} | {cache_hit:.1f}% | {tot_calls} | {err_rate:.1f}% |"
        )

    header_cols = ["#", "Instance ID", "Repo", *[f"`{h}`" for h in harnesses]]
    sep_cols = ["---:", "---", "---", *["---" for _ in harnesses]]
    lines.extend(
        [
            "",
            "## Per-Task Matrix",
            "",
            "| " + " | ".join(header_cols) + " |",
            "| " + " | ".join(sep_cols) + " |",
        ]
    )

    for idx, task in enumerate(tasks, start=1):
        iid = task["instance_id"]
        repo = task["repo"]
        cells = [str(idx), f"`{iid}`", repo]
        for h in harnesses:
            rec = by_key.get((iid, h))
            if not rec:
                cells.append("—")
                continue
            status = "PASS" if rec.get("resolved") else ("TIMEOUT" if rec.get("timed_out") else "FAIL")
            dur_s = float(rec.get("duration_ms") or 0) / 1000.0
            tok = fmt_tokens(int(rec.get("total_tokens") or 0))
            errs = int(rec.get("tool_errors") or 0)
            reason = rec.get("grade_reason") or ""
            if rec.get("resolved"):
                cells.append(f"**{status}** ({dur_s:.1f}s, {tok}, {errs} err)")
            else:
                suffix = f", {reason}" if reason and reason != "tests_failed" else ""
                cells.append(f"{status} ({dur_s:.1f}s, {tok}, {errs} err{suffix})")
        lines.append("| " + " | ".join(cells) + " |")

    lines.append("")
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text("\n".join(lines), encoding="utf-8")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Run sequential SWE-bench Verified evaluation.")
    parser.add_argument("--tasks", type=Path, default=DEFAULT_TASKS)
    parser.add_argument("--results", type=Path, default=DEFAULT_RESULTS)
    parser.add_argument("--report", type=Path, default=DEFAULT_REPORT)
    parser.add_argument("--harnesses", type=str, default=DEFAULT_HARNESSES)
    parser.add_argument("--model", type=str, default=DEFAULT_MODEL)
    parser.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT)
    parser.add_argument("--limit", type=int, default=None)
    parser.add_argument(
        "--resume",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="Skip (instance_id, harness) pairs already in results.jsonl (default: True)",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    harnesses = [h.strip() for h in args.harnesses.split(",") if h.strip()]
    if not harnesses:
        print("No harnesses specified.", file=sys.stderr)
        return 1

    if not args.tasks.exists():
        print(f"Tasks file not found: {args.tasks}", file=sys.stderr)
        return 1

    tasks: list[dict[str, Any]] = json.loads(args.tasks.read_text(encoding="utf-8"))
    if args.limit is not None:
        tasks = tasks[: max(args.limit, 0)]

    records = load_existing_results(args.results) if args.resume else []
    done_keys = {(r["instance_id"], r["harness"]) for r in records}

    # Always write initial report state when resuming.
    generate_report(args.report, tasks, harnesses, records, args.model)

    total_tasks = len(tasks)
    for task_idx, task in enumerate(tasks, start=1):
        iid = task["instance_id"]
        pending_harnesses = [h for h in harnesses if (iid, h) not in done_keys]
        if not pending_harnesses:
            print(f"[{task_idx}/{total_tasks}] {iid} | all harnesses complete (skipped)")
            continue

        try:
            image, platform_args = resolve_docker_image(iid)
        except Exception as exc:
            print(f"[{task_idx}/{total_tasks}] {iid} | IMAGE ERROR: {exc}", file=sys.stderr)
            for h in pending_harnesses:
                rec = {
                    "instance_id": iid,
                    "repo": task["repo"],
                    "harness": h,
                    "model": args.model,
                    "image": None,
                    "resolved": False,
                    "grade_reason": "image_pull_failed",
                    "grade_exit_code": None,
                    "grade_duration_ms": 0,
                    "timed_out": False,
                    "exit_code": None,
                    "duration_ms": 0,
                    "patch_bytes": 0,
                    "error": str(exc),
                    **empty_telemetry(),
                    "timestamp": datetime.now(timezone.utc).isoformat(),
                }
                append_result(args.results, rec)
                records.append(rec)
                done_keys.add((iid, h))
                generate_report(args.report, tasks, harnesses, records, args.model)
            continue

        prompt = build_prompt(task)
        task_tmp = Path(tempfile.mkdtemp(prefix=f"swebench_{iid}_"))
        base_dir = task_tmp / "base_testbed"
        try:
            extract_testbed(image, platform_args, base_dir)
            for h in pending_harnesses:
                ws_dir = task_tmp / f"ws_{h}"
                remove_tree(ws_dir)
                shutil.copytree(base_dir, ws_dir, symlinks=True)
                logs_dir = SCRIPT_DIR / "logs"
                logs_dir.mkdir(parents=True, exist_ok=True)
                cfg_home: Path | None = None
                try:
                    session_path = logs_dir / f"{iid}_ruy.jsonl" if h == "ruy" else None
                    if session_path is not None and session_path.exists():
                        session_path.unlink()
                    cmd = build_harness_command(
                        h,
                        args.model,
                        prompt,
                        session_path=session_path,
                        cwd=ws_dir,
                    )
                    if h in ("codex", "fx"):
                        cfg_home = Path(tempfile.mkdtemp(prefix=f"swebench_{h}_home_"))
                        proxy_session = f"{iid}-{h}-{int(time.time())}"
                        with OpenCodeGoProxy(
                            session_id=proxy_session,
                            timeout=max(args.timeout, 180),
                        ) as proxy:
                            env = dict(os.environ)
                            if h == "codex":
                                cfg_toml = (
                                    'model_provider = "opencode-go"\n'
                                    f'model = "{args.model}"\n\n'
                                    "[model_providers.opencode-go]\n"
                                    'name = "OpenCode Go"\n'
                                    f'base_url = "{proxy.base_url}"\n'
                                    'wire_api = "responses"\n'
                                    'env_key = "OPENAI_API_KEY"\n'
                                )
                                (cfg_home / "config.toml").write_text(cfg_toml, encoding="utf-8")
                                env["CODEX_HOME"] = str(cfg_home)
                                env["OPENAI_API_KEY"] = "proxy-handled"
                            else:
                                settings_json = {
                                    "provider": "opencode-go",
                                    "providers": {
                                        "opencode-go": {
                                            "protocol": "openai-chat-completions",
                                            "base_url": proxy.base_url,
                                            "auth": {"type": "none"},
                                        }
                                    },
                                }
                                (cfg_home / "settings.json").write_text(
                                    json.dumps(settings_json), encoding="utf-8"
                                )
                                env["FX_HOME"] = str(cfg_home)
                            rc, stdout, stderr, wall_ms, timed_out = run_with_timeout(
                                cmd,
                                cwd=ws_dir,
                                timeout=args.timeout,
                                env=env,
                            )
                            proxy_metrics = proxy.metrics()
                        (logs_dir / f"{iid}_{h}.out").write_text(stdout, encoding="utf-8")
                        (logs_dir / f"{iid}_{h}.err").write_text(stderr, encoding="utf-8")
                        telemetry = merge_proxy_telemetry(
                            parse_telemetry(h, stdout),
                            proxy_metrics,
                        )
                    else:
                        rc, stdout, stderr, wall_ms, timed_out = run_with_timeout(
                            cmd,
                            cwd=ws_dir,
                            timeout=args.timeout,
                        )
                        (logs_dir / f"{iid}_{h}.out").write_text(stdout, encoding="utf-8")
                        (logs_dir / f"{iid}_{h}.err").write_text(stderr, encoding="utf-8")
                        telemetry = parse_telemetry(h, stdout)
                    model_patch = capture_git_diff(ws_dir)
                    resolved, grade_reason, grade_rc, grade_ms = grade_patch(
                        task,
                        image,
                        platform_args,
                        model_patch,
                        args.timeout,
                    )
                finally:
                    if cfg_home is not None:
                        remove_tree(cfg_home)
                    remove_tree(ws_dir)

                rec = {
                    "instance_id": iid,
                    "repo": task["repo"],
                    "harness": h,
                    "model": args.model,
                    "image": image,
                    "resolved": resolved,
                    "grade_reason": grade_reason,
                    "grade_exit_code": grade_rc,
                    "grade_duration_ms": grade_ms,
                    "timed_out": timed_out,
                    "exit_code": rc,
                    "duration_ms": wall_ms,
                    "patch_bytes": len(model_patch.encode("utf-8")),
                    "stderr_tail": stderr[-500:] if stderr else "",
                    **telemetry,
                    "timestamp": datetime.now(timezone.utc).isoformat(),
                }
                append_result(args.results, rec)
                records.append(rec)
                done_keys.add((iid, h))
                generate_report(args.report, tasks, harnesses, records, args.model)

                status = "PASS" if resolved else ("TIMEOUT" if timed_out else "FAIL")
                dur_s = wall_ms / 1000.0
                tok_str = fmt_tokens(rec["total_tokens"])
                errs = rec["tool_errors"]
                print(
                    f"[{task_idx}/{total_tasks}] {iid} | {h}: {status} | "
                    f"{dur_s:.1f}s | {tok_str} tok | {errs} err"
                )
        finally:
            remove_tree(task_tmp)
            subprocess.run(
                ["docker", "rmi", "-f", image],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )

    generate_report(args.report, tasks, harnesses, records, args.model)
    print(f"\nReport written to {args.report}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
