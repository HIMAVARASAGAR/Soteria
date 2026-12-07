"""Exercise the native executable in a disposable POSIX pseudo-terminal."""
import codecs
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import sqlite3
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unicodedata

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/soteria").resolve()


class Terminal:
    def __init__(self, root, *flags, provider_env=None):
        self.rows = [[" "] * 120 for _ in range(35)]
        self.row = self.col = 0
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.partial = ""
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 35, 120, 0, 0))

        def attach():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        try:
            self.process = subprocess.Popen(
                [BINARY, "--cwd", root / "ws", "--config-dir", root / "config", *flags],
                stdin=slave, stdout=slave, stderr=slave, preexec_fn=attach,
                env={"HOME": str(root), "PATH": "/usr/bin:/bin", "TERM": "xterm-256color", **(provider_env or {})},
            )
        finally:
            os.close(slave)

    def screen(self, block):
        # Ratatui emits absolute cursor positions and updates only changed cells.
        text = self.partial + self.decoder.decode(block)
        self.partial = ""
        pos = 0
        while pos < len(text):
            char = text[pos]
            if char == "\x1b":
                control = re.match(r"\x1b\[([?0-9;:]*)[ -/]*([@-~])", text[pos:])
                if not control:
                    if pos + 1 == len(text) or text[pos + 1] == "[":
                        self.partial = text[pos:]
                        break
                    pos += 2
                    continue
                args, op = control.groups()
                if op in ("H", "f"):
                    coords = [int(n or "1") - 1 for n in args.split(";")]
                    self.row, self.col = (coords + [0])[:2]
                elif op == "J" and args == "2":
                    self.rows = [[" "] * 120 for _ in range(35)]
                pos += control.end()
                continue
            if char == "\r":
                self.col = 0
            elif char == "\n":
                self.row += 1
            elif char.isprintable() and not unicodedata.combining(char):
                if 0 <= self.row < 35 and 0 <= self.col < 120:
                    self.rows[self.row][self.col] = char
                self.col += 2 if unicodedata.east_asian_width(char) in ("W", "F") else 1
            pos += 1
        return "\n".join("".join(row) for row in self.rows)

    def input(self, keys=b"", expected=None):
        if keys:
            os.write(self.master, keys)
        data = bytearray()
        deadline = time.monotonic() + (4 if expected else 0.15)
        while (remaining := deadline - time.monotonic()) > 0:
            if not select.select([self.master], [], [], remaining)[0]:
                break
            try:
                block = os.read(self.master, 65536)
            except OSError:
                break
            if not block:
                break
            data.extend(block)
            screen = self.screen(block)
            if expected and expected.decode() in screen:
                return
        if expected:
            raise AssertionError(f"Terminal did not display {expected!r}. Last output {data[-1800:]!r}")

    def __enter__(self):
        return self

    def __exit__(self, exc, value, tb):
        try:
            if exc is None:
                self.input(b"/quit\r")
                assert self.process.wait(timeout=3) == 0
        finally:
            os.close(self.master)
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait(timeout=3)


def run():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        (root / "ws").mkdir()
        with Terminal(root) as tui:
            tui.input(expected=b"Trust this workspace?")
            tui.input(b"\r")
            tui.input(b"/commands theme\r", b"Command Palette")
            tui.input(b"\r", b"Theme Studio")
            tui.input(b"\x1b")
            tui.input(b"/them\t")
            tui.input(b"paper\r")
            assert json.loads((root / "config/preferences.json").read_text())["theme"] == "paper"
            tui.input(b"/request-size\r", b"Estimated context load")
            tui.input(b"\x1b")
            tui.input(b"/unregistered\r", b"Unknown command")

        with Terminal(root) as tui:
            tui.input(expected=b"Welcome")
            with sqlite3.connect(root / "config/soteria.db") as db:
                old_session = db.execute("SELECT id FROM sessions ORDER BY created_at LIMIT 1").fetchone()[0]
                db.execute("INSERT INTO messages(id, session_id, seq, role, content, created_at) VALUES ('fixture', ?, 1, 'user', 'Restored fixture conversation', 'now')", (old_session,))
            tui.input(b"/new\r")
            tui.input(f"/continue {old_session}\r".encode(), b"Restored fixture conversation")
            tui.input(b"/provider\r", b"Provider profiles")
            tui.input(b"a", b"Add provider")
            tui.input(b"\x1b[A\r", b"Configure provider")  # Last route is custom.
            tui.input(b"\x15fixture\r\x15http://127.0.0.1:11434/v1\r\x15fixture-model\r\r")
            tui.input(b"/model alternate\r", b"Selected model")
            tui.input(b"/security revoke\r", b"Workspace trust revoked")

        with Terminal(root) as tui:
            tui.input(expected=b"Trust this workspace?")
            tui.input(b"\r")
            tui.input(b"/model current\r", b"Current model: alternate")
            tui.input(b"/provider\r", b"Provider profiles")
            tui.input(b"d", b"Remove provider")
            tui.input(b"\x1b[B\r")
            tui.input(b"\x1b")
            tui.input(b"/model current\r", b"Current model: none")

        # Selecting an explicit model and effort never invokes the chat endpoint.
        reasoning_root = root / "effort"
        (reasoning_root / "ws").mkdir(parents=True)
        environment = {"OPENAI_API_KEY": "fixture", "OPENAI_MODEL": "o3"}
        with Terminal(reasoning_root, "--trust-read-only", provider_env=environment) as tui:
            tui.input(expected=b"Welcome")
            tui.input(b"/effort\r", b"Reasoning effort")
            tui.input(b"\x1b[B\r", b"Reasoning for o3: low")
            tui.input(b"/model gpt-4o\r", b"Selected model")
            tui.input(b"/effort status\r", b"Reasoning for gpt-4o:")
            tui.input(b"/thinking status\r", b"unavailable for the selected provider")
        with sqlite3.connect(root / "config/soteria.db") as db:
            assert db.execute("SELECT count(*) FROM provider_profiles").fetchone() == (0,)
            assert db.execute("SELECT count(*) FROM messages").fetchone() == (1,)


if __name__ == "__main__":
    run()
    print("Terminal interaction checks passed")
