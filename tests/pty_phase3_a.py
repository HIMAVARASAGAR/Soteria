"""Real POSIX PTY verification for Phase III Part A (A1-A12)."""
import codecs
import fcntl
import http.server
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import socketserver
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import unicodedata

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/soteria").resolve()


class MockSseHandler(http.server.BaseHTTPRequestHandler):
    call_count = 0
    lock = threading.Lock()

    def log_message(self, format, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length).decode("utf-8", "replace")
        body = json.loads(raw)
        with MockSseHandler.lock:
            MockSseHandler.call_count += 1
            call_idx = MockSseHandler.call_count

        model = body.get("model", "")
        if "retired" in model:
            self.send_response(410)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(
                json.dumps({"error": {"message": "Model retired-v1 has been retired and is no longer supported."}}).encode()
            )
            return

        last_user = ""
        for m in reversed(body.get("messages", [])):
            if m.get("role") == "user":
                last_user = m.get("content", "")
                break

        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()

        def emit(obj):
            self.wfile.write(f"data: {json.dumps(obj)}\n\n".encode())
            self.wfile.flush()

        if "first slow" in last_user:
            # Incremental reasoning + delayed text chunks + Edit tool call
            emit({"choices": [{"delta": {"reasoning_content": "Analyzing note.txt carefully..."}}]})
            time.sleep(0.15)
            emit({"choices": [{"delta": {"content": "STREAM_CHUNK_ALPHA "}}]})
            time.sleep(0.25)
            if "tool_calls" not in raw or call_idx == 1:
                emit({"choices": [{"delta": {"content": "STREAM_CHUNK_BETA"}}]})
                emit({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 50, "completion_tokens": 20}})
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
                return

        if "queued follow" in last_user:
            long_paras = "\n\n".join(
                f"Section {i}: " + ("wrapword " * 18) for i in range(14)
            )
            emit({"choices": [{"delta": {"content": f"{long_paras}\n\nBOTTOM_REACHABLE_SENTINEL"}}]})
            emit({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 80, "completion_tokens": 120}})
            self.wfile.write(b"data: [DONE]\n\n")
            self.wfile.flush()
            return

        if "edit file" in last_user:
            if not any(m.get("role") == "tool" for m in body.get("messages", [])):
                emit({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "tc_edit_1", "type": "function", "function": {"name": "Edit", "arguments": json.dumps({"file_path": "note.txt", "old_string": "old_line", "new_string": "new_line"})}}]}}]})
                emit({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]})
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
                return
            else:
                emit({"choices": [{"delta": {"content": "Updated note.txt cleanly."}}]})
                emit({"choices": [{"delta": {}, "finish_reason": "stop"}]})
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
                return

        emit({"choices": [{"delta": {"content": "OK"}}]})
        emit({"choices": [{"delta": {}, "finish_reason": "stop"}]})
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


class ReusableServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


class PtyTerminal:
    def __init__(self, root, base_url, *flags):
        self.w = 120
        self.h = 30
        self.rows = [[" "] * self.w for _ in range(self.h)]
        self.row = self.col = 0
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.partial = ""
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", self.h, self.w, 0, 0))

        def attach():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        env = {
            "HOME": str(root),
            "PATH": "/usr/bin:/bin",
            "TERM": "xterm-256color",
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
            "OPENAI_API_KEY": "fixture-key",
            "OPENAI_BASE_URL": f"{base_url}/v1",
            "OPENAI_MODEL": "mock-chat",
        }
        try:
            self.process = subprocess.Popen(
                [BINARY, "--cwd", root / "ws", "--config-dir", root / "config", *flags],
                stdin=slave,
                stdout=slave,
                stderr=slave,
                preexec_fn=attach,
                env=env,
            )
        finally:
            os.close(slave)

    def resize(self, w, h):
        self.w = w
        self.h = h
        self.rows = [[" "] * w for _ in range(h)]
        self.row = self.col = 0
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", h, w, 0, 0))
        os.kill(self.process.pid, signal.SIGWINCH)
        self.drain(0.25)

    def _feed(self, block):
        text = self.partial + self.decoder.decode(block)
        self.partial = ""
        pos = 0
        while pos < len(text):
            ch = text[pos]
            if ch == "\x1b":
                m = re.match(r"\x1b\[([?0-9;:]*)[ -/]*([@-~])", text[pos:])
                if not m:
                    if pos + 1 == len(text) or text[pos + 1] == "[":
                        self.partial = text[pos:]
                        break
                    pos += 2
                    continue
                args, op = m.groups()
                if op in ("H", "f"):
                    coords = [int(n or "1") - 1 for n in args.split(";")]
                    self.row = max(0, min(self.h - 1, coords[0] if coords else 0))
                    self.col = max(0, min(self.w - 1, coords[1] if len(coords) > 1 else 0))
                elif op == "J" and args == "2":
                    self.rows = [[" "] * self.w for _ in range(self.h)]
                elif op == "K":
                    for c in range(self.col, self.w):
                        self.rows[self.row][c] = " "
                pos += m.end()
                continue
            if ch == "\r":
                self.col = 0
            elif ch == "\n":
                self.row = min(self.h - 1, self.row + 1)
            elif ch.isprintable() and not unicodedata.combining(ch):
                dw = 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1
                if 0 <= self.row < self.h and 0 <= self.col < self.w:
                    self.rows[self.row][self.col] = ch
                    if dw == 2 and self.col + 1 < self.w:
                        self.rows[self.row][self.col + 1] = ""
                self.col += dw
            pos += 1

    def render_text(self):
        return "\n".join("".join(r) for r in self.rows)

    def drain(self, timeout=0.2):
        deadline = time.monotonic() + timeout
        while (rem := deadline - time.monotonic()) > 0:
            if not select.select([self.master], [], [], rem)[0]:
                break
            try:
                block = os.read(self.master, 65536)
            except OSError:
                break
            if not block:
                break
            self._feed(block)
        return self.render_text()

    def send_and_wait(self, keys=b"", expected=None, timeout=5.0):
        if keys:
            os.write(self.master, keys)
        deadline = time.monotonic() + (timeout if expected else 0.2)
        while (rem := deadline - time.monotonic()) > 0:
            if not select.select([self.master], [], [], rem)[0]:
                break
            try:
                block = os.read(self.master, 65536)
            except OSError:
                break
            if not block:
                break
            self._feed(block)
            screen = self.render_text()
            if expected and expected in screen:
                return screen
        screen = self.render_text()
        if expected:
            raise AssertionError(f"Expected {expected!r} on {self.w}x{self.h} screen.\nScreen:\n{screen}")
        return screen

    def find_row(self, needle):
        for idx, r in enumerate(self.rows):
            if needle in "".join(r):
                return idx
        return None

    def __enter__(self):
        return self

    def __exit__(self, exc, val, tb):
        try:
            if exc is None:
                self.send_and_wait(b"/quit\r")
                assert self.process.wait(timeout=3) == 0
        finally:
            os.close(self.master)
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait(timeout=3)


def main():
    srv = ReusableServer(("127.0.0.1", 0), MockSseHandler)
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    base_url = f"http://127.0.0.1:{port}"

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "ws").mkdir()
        (root / "ws" / "note.txt").write_text("alpha\nold_line\nomega\n")

        with PtyTerminal(root, base_url, "--trust-accept") as tui:
            tui.send_and_wait(expected="Welcome")

            # A2: Left/right arrow mid-string insertion + Unicode emoji + Home/End/Delete
            tui.send_and_wait(b"hi world")
            # Move left 6 (" world"), insert 🚀!
            tui.send_and_wait(b"\x1b[D" * 6 + "🚀!".encode("utf-8"), expected="hi🚀! world")
            # Clear via Ctrl+A then Ctrl+K
            tui.send_and_wait(b"\x01\x0b")

            # A1 + A5: Send slow streaming prompt, verify incremental chunk arrives,
            # and queue a follow-up prompt while active turn is streaming!
            tui.send_and_wait(b"first slow\r", expected="STREAM_CHUNK_ALPHA", timeout=4.0)
            tui.send_and_wait(b"queued follow\r", expected="Queued (1)", timeout=2.0)
            # Wait for queued turn to complete and reach bottom sentinel!
            tui.send_and_wait(expected="BOTTOM_REACHABLE_SENTINEL", timeout=5.0)

            # A3: Resize interactively across 80x24, 120x30, 160x45, 241x63;
            # bottom sentinel must remain reachable at every dimension.
            for (w, h) in [(80, 24), (160, 45), (241, 63), (120, 30)]:
                tui.resize(w, h)
                scr = tui.render_text()
                assert "BOTTOM_REACHABLE_SENTINEL" in scr, f"Bottom sentinel lost after resize to {w}x{h}"

            # Scroll up (PageUp) and verify we stay away from bottom
            tui.send_and_wait(b"\x1b[5~")
            scr_up = tui.render_text()
            assert "↑" in scr_up, "Scroll indicator missing after PageUp"
            # PageDown back to bottom
            tui.send_and_wait(b"\x1b[6~", expected="BOTTOM_REACHABLE_SENTINEL")

            # A7 + A4: Edit tool call (with real diff), then mouse-click tool row vs empty space!
            tui.send_and_wait(b"edit file\r", expected="Permission required", timeout=4.0)
            tui.send_and_wait(b"y", expected="Updated note.txt cleanly.", timeout=4.0)
            # Wait for turn completion (footer returns from "Esc interrupt" to idle hint)
            tui.send_and_wait(expected="Ctrl+P commands", timeout=3.0)
            tui.drain(0.15)
            assert (root / "ws" / "note.txt").read_text() == "alpha\nnew_line\nomega\n"

            edit_row = tui.find_row("Edit")
            assert edit_row is not None, "Edit tool row not found"
            # Click empty bottom-right area of conversation first — must NOT expand Edit diff!
            empty_y = max(3, edit_row - 1)
            tui.send_and_wait(f"\x1b[<0;100;{empty_y + 1}M\x1b[<0;100;{empty_y + 1}m".encode())
            assert "-old_line" not in tui.render_text(), "Empty space click toggled tool!"

            # Now click exact Edit tool row (1-based SGR coords) -> expands real diff!
            tui.send_and_wait(f"\x1b[<0;8;{edit_row + 1}M\x1b[<0;8;{edit_row + 1}m".encode(), expected="-old_line")
            assert "+new_line" in tui.render_text()

            # A7: /diff overlay shows real diff counts & hunks
            tui.send_and_wait(b"/diff\r", expected="Diff Review")
            scr_diff = tui.drain(0.15)
            assert "+new_line" in scr_diff, f"DIFF SCREEN:\n{scr_diff}"
            tui.send_and_wait(b"\x1b")

            # A9: /request-size structured overlay
            tui.send_and_wait(b"/request-size\r", expected="Composition by Category")
            tui.send_and_wait(b"\x1b")

            # A10: /capabilities overlay
            tui.send_and_wait(b"/capabilities\r", expected="Built-in Capabilities")
            tui.send_and_wait(b"\x1b")

            # A11: Retired model failure + recovery hint
            tui.send_and_wait(b"/model retired-v1\r", expected="Selected model retired-v1")
            tui.send_and_wait(b"hello\r", expected="Model retired or deprecated", timeout=4.0)
            assert "Hint:" in tui.render_text()

            # A12: Deterministic export without LLM
            tui.send_and_wait(b"/export md transcript.md\r", expected="Exported verbatim md transcript")
            exported_md = (root / "ws" / "transcript.md").read_text()
            assert "Soteria Verbatim Session Export" in exported_md
            assert "**Verbatim**: `true`" in exported_md
            assert "first slow" in exported_md
            assert "+new_line" in exported_md

            tui.send_and_wait(b"/export json transcript.json\r", expected="Exported verbatim json transcript")
            exported_json = json.loads((root / "ws" / "transcript.json").read_text())
            assert exported_json["verbatim"] is True
            assert len(exported_json["entries"]) >= 4

    srv.shutdown()
    print("Phase III Part A PTY verification passed")


if __name__ == "__main__":
    main()
