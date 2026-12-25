#!/usr/bin/env python3
"""Fetch a deterministic, repo-stratified 20-task slice of SWE-bench Verified.

Uses only Python 3 standard library modules.
"""

from __future__ import annotations

import argparse
import ast
import json
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any

API_URL = "https://datasets-server.huggingface.co/rows"
DATASET = "princeton-nlp/SWE-bench_Verified"
CONFIG = "default"
SPLIT = "test"
PAGE_SIZE = 100
TOTAL_ROWS = 300
TARGET_COUNT = 20

DEFAULT_OUTPUT = Path(__file__).resolve().parent / "tasks_20.json"

DIFFICULTY_RANK = {
    "15 min - 1 hour": 0,
    "<15 min fix": 1,
    "1-4 hours": 2,
    ">4 hours": 3,
}


def build_ssl_context() -> ssl.SSLContext:
    """Create a verified SSL context, using macOS system CA bundle if Python lacks one."""
    paths = ssl.get_default_verify_paths()
    if paths.cafile or paths.capath:
        return ssl.create_default_context()
    for candidate in ("/etc/ssl/cert.pem", "/opt/homebrew/etc/openssl@3/cert.pem"):
        if Path(candidate).is_file():
            return ssl.create_default_context(cafile=candidate)
    return ssl.create_default_context()


def fetch_page(
    offset: int,
    length: int = PAGE_SIZE,
    retries: int = 3,
    ssl_context: ssl.SSLContext | None = None,
) -> list[dict[str, Any]]:
    """Fetch a single page of rows from the Hugging Face Datasets Server API."""
    params = urllib.parse.urlencode(
        {
            "dataset": DATASET,
            "config": CONFIG,
            "split": SPLIT,
            "offset": offset,
            "length": length,
        }
    )
    url = f"{API_URL}?{params}"
    headers = {"User-Agent": "prefill-ruy-swebench/1.0"}
    ctx = ssl_context or build_ssl_context()

    last_err: Exception | None = None
    for attempt in range(1, retries + 1):
        try:
            req = urllib.request.Request(url, headers=headers)
            with urllib.request.urlopen(req, timeout=60, context=ctx) as resp:
                payload = json.loads(resp.read().decode("utf-8"))
            rows = payload.get("rows", [])
            return [item["row"] for item in rows if isinstance(item, dict) and "row" in item]
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, KeyError) as exc:
            last_err = exc
            if attempt < retries:
                time.sleep(2 * attempt)
    raise RuntimeError(f"Failed to fetch offset={offset} after {retries} attempts: {last_err}")


def parse_test_list(value: Any) -> list[str]:
    """Parse FAIL_TO_PASS / PASS_TO_PASS into a clean list of strings."""
    if isinstance(value, list):
        return [str(x).strip() for x in value if str(x).strip()]
    if not isinstance(value, str):
        return []
    text = value.strip()
    if not text:
        return []
    for parser in (json.loads, ast.literal_eval):
        try:
            parsed = parser(text)
        except (ValueError, SyntaxError, json.JSONDecodeError):
            continue
        if isinstance(parsed, list):
            return [str(x).strip() for x in parsed if str(x).strip()]
    return []


def score_task(row: dict[str, Any], f2p: list[str]) -> tuple[Any, ...]:
    """Return a deterministic sort key favoring clean, medium-sized tasks."""
    difficulty = str(row.get("difficulty", "")).strip()
    diff_rank = DIFFICULTY_RANK.get(difficulty, 2)

    problem_len = len(str(row.get("problem_statement", "")))
    test_patch_len = len(str(row.get("test_patch", "")))

    in_sweet_problem = 0 if 250 <= problem_len <= 3500 else 1
    in_sweet_patch = 0 if 150 <= test_patch_len <= 6000 else 1
    in_sweet_f2p = 0 if 1 <= len(f2p) <= 6 else 1

    # Penalize issues referencing external screenshots/images slightly.
    prob_lower = str(row.get("problem_statement", "")).lower()
    has_image = 1 if ("<img" in prob_lower or "user-images.githubusercontent.com" in prob_lower) else 0

    return (
        in_sweet_problem,
        in_sweet_patch,
        in_sweet_f2p,
        has_image,
        diff_rank,
        abs(problem_len - 1000) // 100,
        abs(test_patch_len - 1200) // 100,
        len(f2p),
        str(row.get("instance_id", "")),
    )


def normalize_row(row: dict[str, Any]) -> dict[str, Any] | None:
    """Validate and normalize a SWE-bench row, or return None if unusable."""
    instance_id = str(row.get("instance_id", "")).strip()
    repo = str(row.get("repo", "")).strip()
    base_commit = str(row.get("base_commit", "")).strip()
    problem_statement = str(row.get("problem_statement", "")).strip()
    test_patch = str(row.get("test_patch", ""))
    version = str(row.get("version", "")).strip()

    f2p = parse_test_list(row.get("FAIL_TO_PASS"))
    p2p = parse_test_list(row.get("PASS_TO_PASS"))

    if not (instance_id and repo and base_commit and problem_statement and test_patch.strip() and f2p):
        return None

    return {
        "instance_id": instance_id,
        "repo": repo,
        "base_commit": base_commit,
        "problem_statement": problem_statement,
        "test_patch": test_patch,
        "FAIL_TO_PASS": f2p,
        "PASS_TO_PASS": p2p,
        "version": version,
    }


def select_stratified_tasks(
    rows: list[dict[str, Any]],
    target: int = TARGET_COUNT,
    max_per_repo: int = 3,
) -> list[dict[str, Any]]:
    """Deterministically select tasks stratified across repos."""
    by_repo: dict[str, list[tuple[tuple[Any, ...], dict[str, Any]]]] = defaultdict(list)
    seen_ids: set[str] = set()

    for row in rows:
        normalized = normalize_row(row)
        if normalized is None:
            continue
        iid = normalized["instance_id"]
        if iid in seen_ids:
            continue
        seen_ids.add(iid)
        key = score_task(row, normalized["FAIL_TO_PASS"])
        by_repo[normalized["repo"]].append((key, normalized))

    for repo in by_repo:
        by_repo[repo].sort(key=lambda pair: pair[0])

    repo_names = sorted(by_repo.keys())
    selected: list[dict[str, Any]] = []
    repo_counts: Counter[str] = Counter()

    # Round-robin across repos so coverage is spread evenly, honoring max_per_repo.
    for round_idx in range(max_per_repo):
        if len(selected) >= target:
            break
        for repo in repo_names:
            if len(selected) >= target:
                break
            candidates = by_repo[repo]
            if round_idx < len(candidates) and repo_counts[repo] < max_per_repo:
                selected.append(candidates[round_idx][1])
                repo_counts[repo] += 1

    # Fallback if the fetched slice has too few distinct repos to reach `target`.
    if len(selected) < target:
        round_idx = max_per_repo
        while len(selected) < target:
            added = False
            for repo in repo_names:
                if len(selected) >= target:
                    break
                candidates = by_repo[repo]
                if round_idx < len(candidates):
                    selected.append(candidates[round_idx][1])
                    repo_counts[repo] += 1
                    added = True
            if not added:
                break
            round_idx += 1

    selected.sort(key=lambda t: (t["repo"], t["instance_id"]))
    return selected


def main() -> int:
    parser = argparse.ArgumentParser(description="Fetch 20 stratified SWE-bench Verified tasks.")
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help=f"Output JSON path (default: {DEFAULT_OUTPUT})",
    )
    parser.add_argument(
        "--count",
        type=int,
        default=TARGET_COUNT,
        help=f"Number of tasks to select (default: {TARGET_COUNT})",
    )
    parser.add_argument(
        "--max-per-repo",
        type=int,
        default=3,
        help="Preferred maximum tasks per repo (default: 3)",
    )
    args = parser.parse_args()

    ssl_ctx = build_ssl_context()
    all_rows: list[dict[str, Any]] = []
    for offset in range(0, TOTAL_ROWS, PAGE_SIZE):
        print(f"Fetching rows {offset}..{offset + PAGE_SIZE - 1} ...", file=sys.stderr)
        page = fetch_page(offset=offset, length=PAGE_SIZE, ssl_context=ssl_ctx)
        all_rows.extend(page)
        print(f"  received {len(page)} rows (total {len(all_rows)})", file=sys.stderr)

    available_repos = Counter(str(r.get("repo", "")).strip() for r in all_rows if r.get("repo"))
    print(f"Repos present in first {len(all_rows)} rows: {dict(sorted(available_repos.items()))}", file=sys.stderr)

    selected = select_stratified_tasks(
        all_rows,
        target=args.count,
        max_per_repo=args.max_per_repo,
    )

    if len(selected) < args.count:
        print(
            f"WARNING: only selected {len(selected)} tasks (requested {args.count})",
            file=sys.stderr,
        )

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(selected, indent=2) + "\n", encoding="utf-8")

    selected_repos = Counter(t["repo"] for t in selected)
    print(f"\nSaved {len(selected)} tasks to {args.output}")
    print("\nSelected instance_ids:")
    for idx, task in enumerate(selected, start=1):
        print(f"  {idx:2d}. {task['instance_id']} ({task['repo']}, v{task['version']}, {len(task['FAIL_TO_PASS'])} f2p)")
    print("\nRepo counts:")
    for repo, count in sorted(selected_repos.items()):
        print(f"  {repo}: {count}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
