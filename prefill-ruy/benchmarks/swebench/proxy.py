#!/usr/bin/env python3
"""Local OpenAI-compatible SSE proxy for OpenCode Go with wire-level telemetry.

Forwards any POST request (e.g. /chat/completions or /v1/chat/completions) to
https://opencode.ai/zen/go/v1/chat/completions, injecting Authorization and a
stable x-opencode-session header while streaming SSE chunks live without
buffering the full response.

Uses only Python 3 standard library modules.
"""

from __future__ import annotations

import http.client
import json
import os
import ssl
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

UPSTREAM_HOST = "opencode.ai"
UPSTREAM_PORT = 443
UPSTREAM_CHAT_PATH = "/zen/go/v1/chat/completions"
UPSTREAM_RESPONSES_PATH = "/zen/go/v1/responses"
DOTENV_PATH = Path.home() / ".config" / "ruy" / ".env"
MACOS_CA_BUNDLE = Path("/etc/ssl/cert.pem")


def _strip_quotes(value: str) -> str:
    if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
        return value[1:-1]
    return value


def load_opencode_api_key() -> str:
    """Read OPENCODE_API_KEY from environment or ~/.config/ruy/.env."""
    env_val = os.environ.get("OPENCODE_API_KEY", "").strip()
    if env_val:
        return env_val

    if DOTENV_PATH.exists():
        for raw_line in DOTENV_PATH.read_text(encoding="utf-8", errors="replace").splitlines():
            line = raw_line.strip()
            if not line or line.startswith("#"):
                continue
            if line.startswith("export "):
                line = line[len("export ") :].strip()
            if "=" not in line:
                continue
            key, val = line.split("=", 1)
            if key.strip() == "OPENCODE_API_KEY":
                cleaned = _strip_quotes(val.strip())
                if cleaned:
                    return cleaned

    raise RuntimeError(
        "OPENCODE_API_KEY not found in environment or ~/.config/ruy/.env"
    )


def build_ssl_context() -> ssl.SSLContext:
    """Build an SSL context with macOS /etc/ssl/cert.pem fallback."""
    if MACOS_CA_BUNDLE.exists():
        try:
            return ssl.create_default_context(cafile=str(MACOS_CA_BUNDLE))
        except (OSError, ssl.SSLError):
            pass
    return ssl.create_default_context()


class _MetricsStore:
    """Thread-safe accumulator for exact wire-level request/token/tool metrics."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.turns = 0
        self.input_tokens = 0
        self.output_tokens = 0
        self.cache_read_tokens = 0
        self.cache_write_tokens = 0
        self.tool_calls = 0
        self.ttft_ms: int | None = None
        self.http_errors = 0
        self._seen_first_turn_ttft = False

    def next_turn(self) -> int:
        with self._lock:
            self.turns += 1
            return self.turns

    def record_error(self) -> None:
        with self._lock:
            self.http_errors += 1

    def record_ttft(self, turn_index: int, elapsed_ms: int) -> None:
        with self._lock:
            if turn_index == 1 and not self._seen_first_turn_ttft:
                self._seen_first_turn_ttft = True
                self.ttft_ms = elapsed_ms

    def record_usage(self, usage: dict[str, Any]) -> None:
        if not isinstance(usage, dict):
            return
        prompt_tokens = int(usage.get("prompt_tokens") or usage.get("input_tokens") or 0)
        completion_tokens = int(
            usage.get("completion_tokens") or usage.get("output_tokens") or 0
        )

        details = usage.get("prompt_tokens_details") or usage.get("input_tokens_details")
        cached = 0
        if isinstance(details, dict):
            cached = int(details.get("cached_tokens") or 0)
        if cached == 0:
            cached = int(
                usage.get("prompt_cache_hit_tokens")
                or usage.get("cache_read_input_tokens")
                or usage.get("cache_read_tokens")
                or 0
            )
        cache_write = int(
            usage.get("cache_creation_input_tokens")
            or usage.get("cache_write_tokens")
            or 0
        )

        uncached_input = max(0, prompt_tokens - cached)
        with self._lock:
            self.input_tokens += uncached_input
            self.output_tokens += completion_tokens
            self.cache_read_tokens += cached
            self.cache_write_tokens += cache_write

    def record_tool_calls(self, count: int) -> None:
        if count <= 0:
            return
        with self._lock:
            self.tool_calls += count

    def snapshot(self) -> dict[str, Any]:
        with self._lock:
            total = (
                self.input_tokens
                + self.output_tokens
                + self.cache_read_tokens
                + self.cache_write_tokens
            )
            return {
                "turns": self.turns,
                "input_tokens": self.input_tokens,
                "output_tokens": self.output_tokens,
                "cache_read_tokens": self.cache_read_tokens,
                "cache_write_tokens": self.cache_write_tokens,
                "total_tokens": total,
                "tool_calls": self.tool_calls,
                "ttft_ms": self.ttft_ms,
                "http_errors": self.http_errors,
            }


def _extract_non_stream_metrics(
    metrics: _MetricsStore,
    turn_index: int,
    elapsed_ms: int,
    payload_bytes: bytes,
    *,
    is_responses: bool = False,
) -> None:
    metrics.record_ttft(turn_index, elapsed_ms)
    try:
        obj = json.loads(payload_bytes.decode("utf-8", errors="replace"))
    except json.JSONDecodeError:
        return
    if not isinstance(obj, dict):
        return
    usage = obj.get("usage")
    if isinstance(usage, dict):
        metrics.record_usage(usage)
    if is_responses:
        output = obj.get("output")
        if isinstance(output, list):
            calls = sum(
                1
                for item in output
                if isinstance(item, dict)
                and item.get("type") in ("function_call", "custom_tool_call", "local_shell_call")
            )
            metrics.record_tool_calls(calls)
        return
    choices = obj.get("choices")
    if isinstance(choices, list) and choices:
        first = choices[0]
        if isinstance(first, dict):
            msg = first.get("message")
            if isinstance(msg, dict) and isinstance(msg.get("tool_calls"), list):
                metrics.record_tool_calls(len(msg["tool_calls"]))


class _SseMetricsTracker:
    """Incrementally parses SSE data lines without buffering the full response."""

    def __init__(
        self,
        metrics: _MetricsStore,
        turn_index: int,
        start_time: float,
        *,
        is_responses: bool = False,
    ) -> None:
        self._metrics = metrics
        self._turn_index = turn_index
        self._start_time = start_time
        self._is_responses = is_responses
        self._buf = b""
        self._tool_ids: set[str] = set()
        self._tool_indices: set[int] = set()
        self._usage_recorded = False
        self._last_usage: dict[str, Any] | None = None
        self._ttft_recorded = False

    def push(self, chunk: bytes) -> None:
        self._buf += chunk
        while b"\n" in self._buf:
            raw_line, self._buf = self._buf.split(b"\n", 1)
            self._handle_line(raw_line)

    def finish(self) -> None:
        if self._buf.strip():
            self._handle_line(self._buf)
        self._buf = b""
        if self._last_usage is not None and not self._usage_recorded:
            self._metrics.record_usage(self._last_usage)
            self._usage_recorded = True
        self._metrics.record_tool_calls(self.count_tool_calls())

    def _record_ttft_once(self) -> None:
        if not self._ttft_recorded:
            self._ttft_recorded = True
            elapsed_ms = int(round((time.monotonic() - self._start_time) * 1000.0))
            self._metrics.record_ttft(self._turn_index, elapsed_ms)

    def _handle_line(self, raw_line: bytes) -> None:
        line = raw_line.rstrip(b"\r").decode("utf-8", errors="replace")
        if not line.startswith("data:"):
            return
        data = line[5:].strip()
        if not data or data == "[DONE]":
            return
        try:
            obj = json.loads(data)
        except json.JSONDecodeError:
            return
        if not isinstance(obj, dict):
            return

        if self._is_responses:
            ev_type = str(obj.get("type") or "")
            if ev_type in (
                "response.output_text.delta",
                "response.reasoning_summary_text.delta",
                "response.reasoning_text.delta",
                "response.function_call_arguments.delta",
            ):
                if obj.get("delta"):
                    self._record_ttft_once()
            elif ev_type == "response.output_item.added":
                item = obj.get("item")
                if isinstance(item, dict) and item.get("type") in (
                    "function_call",
                    "custom_tool_call",
                    "local_shell_call",
                ):
                    self._record_ttft_once()
                    item_id = item.get("call_id") or item.get("id")
                    if isinstance(item_id, str) and item_id:
                        self._tool_ids.add(item_id)
            elif ev_type in ("response.completed", "response.done"):
                resp = obj.get("response")
                if isinstance(resp, dict):
                    usage = resp.get("usage")
                    if isinstance(usage, dict) and usage:
                        self._last_usage = usage
                    output = resp.get("output")
                    if isinstance(output, list) and not self._tool_ids:
                        for item in output:
                            if isinstance(item, dict) and item.get("type") in (
                                "function_call",
                                "custom_tool_call",
                                "local_shell_call",
                            ):
                                item_id = item.get("call_id") or item.get("id")
                                if isinstance(item_id, str) and item_id:
                                    self._tool_ids.add(item_id)
            return

        if not self._ttft_recorded:
            choices = obj.get("choices")
            if isinstance(choices, list) and choices:
                delta = choices[0].get("delta") if isinstance(choices[0], dict) else None
                if isinstance(delta, dict) and (
                    delta.get("content")
                    or delta.get("reasoning_content")
                    or delta.get("reasoning")
                    or delta.get("tool_calls")
                ):
                    self._record_ttft_once()

        choices = obj.get("choices")
        if isinstance(choices, list) and choices and isinstance(choices[0], dict):
            delta = choices[0].get("delta")
            if isinstance(delta, dict):
                tcs = delta.get("tool_calls")
                if isinstance(tcs, list):
                    for tc in tcs:
                        if not isinstance(tc, dict):
                            continue
                        tc_id = tc.get("id")
                        if isinstance(tc_id, str) and tc_id:
                            self._tool_ids.add(tc_id)
                        if tc.get("index") is not None:
                            self._tool_indices.add(int(tc["index"]))

        usage = obj.get("usage")
        if isinstance(usage, dict) and usage:
            self._last_usage = usage

    def count_tool_calls(self) -> int:
        if self._tool_ids:
            return len(self._tool_ids)
        return len(self._tool_indices)


def _prepare_request_body(raw_body: bytes, *, is_responses: bool = False) -> tuple[bytes, bool]:
    """Ensure stream_options.include_usage=True for streaming chat/completions requests."""
    if not raw_body:
        return raw_body, False
    try:
        payload = json.loads(raw_body.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return raw_body, False
    if not isinstance(payload, dict):
        return raw_body, False

    is_stream = bool(payload.get("stream"))
    if is_stream and not is_responses:
        stream_opts = payload.get("stream_options")
        if not isinstance(stream_opts, dict):
            payload["stream_options"] = {"include_usage": True}
            raw_body = json.dumps(payload).encode("utf-8")
        elif "include_usage" not in stream_opts:
            stream_opts["include_usage"] = True
            raw_body = json.dumps(payload).encode("utf-8")
    return raw_body, is_stream


class _OpenCodeProxyServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(
        self,
        server_address: tuple[str, int],
        handler_cls: type[BaseHTTPRequestHandler],
        *,
        api_key: str,
        session_id: str,
        ssl_context: ssl.SSLContext,
        metrics: _MetricsStore,
        timeout: float,
    ) -> None:
        super().__init__(server_address, handler_cls)
        self.api_key = api_key
        self.session_id = session_id
        self.ssl_context = ssl_context
        self.metrics = metrics
        self.upstream_timeout = timeout


class _OpenCodeProxyHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args: Any) -> None:
        # Suppress default stderr HTTP access logs during benchmark runs.
        return

    def _send_json_error(self, status: int, message: str) -> None:
        body = json.dumps({"error": {"message": message, "type": "proxy_error"}}).encode("utf-8")
        try:
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError, OSError):
            pass

    def _write_chunk(self, data: bytes) -> None:
        if not data:
            return
        self.wfile.write(f"{len(data):x}\r\n".encode("ascii"))
        self.wfile.write(data)
        self.wfile.write(b"\r\n")
        self.wfile.flush()

    def _finish_chunked(self) -> None:
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def do_POST(self) -> None:
        server: _OpenCodeProxyServer = self.server  # type: ignore[assignment]
        content_len_raw = self.headers.get("Content-Length")
        try:
            content_len = int(content_len_raw) if content_len_raw else 0
        except ValueError:
            content_len = 0

        if content_len > 0:
            raw_body = self.rfile.read(content_len)
        elif self.headers.get("Transfer-Encoding", "").lower() == "chunked":
            chunks: list[bytes] = []
            while True:
                size_line = self.rfile.readline().strip()
                if not size_line:
                    break
                size = int(size_line.split(b";", 1)[0], 16)
                if size == 0:
                    self.rfile.readline()
                    break
                chunks.append(self.rfile.read(size))
                self.rfile.readline()
            raw_body = b"".join(chunks)
        else:
            raw_body = b""

        clean_path = self.path.split("?", 1)[0].rstrip("/")
        is_responses = clean_path.endswith("/responses")
        upstream_path = UPSTREAM_RESPONSES_PATH if is_responses else UPSTREAM_CHAT_PATH
        body, _ = _prepare_request_body(raw_body, is_responses=is_responses)
        start = time.monotonic()
        conn: http.client.HTTPSConnection | None = None

        try:
            conn = http.client.HTTPSConnection(
                UPSTREAM_HOST,
                UPSTREAM_PORT,
                timeout=server.upstream_timeout,
                context=server.ssl_context,
            )
            headers = {
                "Authorization": f"Bearer {server.api_key}",
                "x-opencode-session": server.session_id,
                "Content-Type": "application/json",
                "Accept-Encoding": "identity",
                "Content-Length": str(len(body)),
            }
            conn.request("POST", upstream_path, body=body, headers=headers)
            resp = conn.getresponse()
            status = resp.status
            content_type = resp.getheader("Content-Type") or "application/json"

            if status >= 400:
                server.metrics.record_error()
                err_body = resp.read()
                self.send_response(status, resp.reason)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(err_body)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(err_body)
                self.wfile.flush()
                return

            turn_index = server.metrics.next_turn()
            is_sse = "text/event-stream" in content_type.lower()

            if is_sse:
                tracker = _SseMetricsTracker(
                    server.metrics,
                    turn_index,
                    start,
                    is_responses=is_responses,
                )
                self.send_response(status, resp.reason)
                self.send_header("Content-Type", content_type)
                self.send_header("Cache-Control", "no-cache")
                self.send_header("Transfer-Encoding", "chunked")
                self.send_header("Connection", "close")
                self.end_headers()

                try:
                    while True:
                        chunk = resp.read1(4096)
                        if not chunk:
                            break
                        tracker.push(chunk)
                        self._write_chunk(chunk)
                    self._finish_chunked()
                finally:
                    tracker.finish()
            else:
                payload = resp.read()
                elapsed_ms = int(round((time.monotonic() - start) * 1000.0))
                _extract_non_stream_metrics(
                    server.metrics,
                    turn_index,
                    elapsed_ms,
                    payload,
                    is_responses=is_responses,
                )
                self.send_response(status, resp.reason)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(payload)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(payload)
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as exc:
            server.metrics.record_error()
            self._send_json_error(502, f"upstream request failed: {exc}")
        finally:
            self.close_connection = True
            if conn is not None:
                try:
                    conn.close()
                except OSError:
                    pass


class OpenCodeGoProxy:
    """Context manager running a loopback OpenCode Go proxy in a daemon thread."""

    def __init__(
        self,
        session_id: str | None = None,
        *,
        api_key: str | None = None,
        timeout: float = 180.0,
    ) -> None:
        self.session_id = session_id or f"swebench-{uuid.uuid4().hex}"
        self._api_key = api_key if api_key is not None else load_opencode_api_key()
        self._timeout = timeout
        self._ssl_context = build_ssl_context()
        self._metrics = _MetricsStore()
        self._server: _OpenCodeProxyServer | None = None
        self._thread: threading.Thread | None = None
        self.port: int = 0

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}/v1"

    def start(self) -> OpenCodeGoProxy:
        if self._server is not None:
            return self
        self._server = _OpenCodeProxyServer(
            ("127.0.0.1", 0),
            _OpenCodeProxyHandler,
            api_key=self._api_key,
            session_id=self.session_id,
            ssl_context=self._ssl_context,
            metrics=self._metrics,
            timeout=self._timeout,
        )
        self.port = int(self._server.server_address[1])
        self._thread = threading.Thread(
            target=self._server.serve_forever,
            kwargs={"poll_interval": 0.1},
            daemon=True,
        )
        self._thread.start()
        return self

    def stop(self) -> None:
        server = self._server
        thread = self._thread
        self._server = None
        self._thread = None
        if server is not None:
            server.shutdown()
            server.server_close()
        if thread is not None:
            thread.join(timeout=2.0)

    def metrics(self) -> dict[str, Any]:
        return self._metrics.snapshot()

    def __enter__(self) -> OpenCodeGoProxy:
        return self.start()

    def __exit__(self, _exc_type: Any, _exc: Any, _tb: Any) -> None:
        self.stop()


if __name__ == "__main__":
    with OpenCodeGoProxy() as proxy:
        print(f"OpenCode Go proxy listening on {proxy.base_url} (session={proxy.session_id})")
        try:
            while True:
                time.sleep(1)
        except KeyboardInterrupt:
            pass
