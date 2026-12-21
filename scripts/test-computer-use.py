"""Opt-in macOS integration check. Uses an offscreen WKWebView and loopback only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
NATIVE = ROOT / "crates/soteria-agent-s/native"
MAIN = r"""
#define SOTERIA_FIXTURE 1
#include "macos_bridge.m"

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc != 2 || strcmp(argv[1], "--cu-browser")) return 1;
        NSString *file = [NSString stringWithUTF8String:SOTERIA_DOM_PATH];
        NSString *script = [NSString stringWithContentsOfFile:file encoding:NSUTF8StringEncoding error:NULL];
        if (!script) return 2;
        return soteria_web_window(script.UTF8String);
    }
}
"""


def run():
    if sys.platform != "darwin":
        sys.exit("The private WebKit fixture requires macOS")
    with tempfile.TemporaryDirectory(prefix="soteria-web-test-") as folder:
        temp = Path(folder)
        main = temp / "main.m"
        binary = temp / "soteria"
        # The child's environment is deliberately limited. Embed the absolute
        # script path at compile time instead of passing it through the bridge.
        main.write_text(MAIN.replace('SOTERIA_DOM_PATH', json.dumps(str(NATIVE / "dom.js"))))
        clang = ["clang", "-fobjc-arc", "-O2", "-Wno-deprecated-declarations", "-I", NATIVE, main]
        for name in ["WebKit", "AppKit", "ApplicationServices", "CoreGraphics", "Foundation", "ScreenCaptureKit"]:
            clang.extend(["-framework", name])
        subprocess.run([*clang, "-o", binary], check=True, cwd=ROOT)
        subprocess.run(
            ["cargo", "test", "--offline", "--locked", "-p", "soteria-runtime",
             "--lib", "computer::tests::local_webkit", "--", "--ignored", "--test-threads=1", "--nocapture"],
            env={**os.environ, "SOTERIA_FIXTURE_BIN": str(binary)}, cwd=ROOT, check=True,
        )


if __name__ == "__main__":
    run()
