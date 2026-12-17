"""Runs the scenarios against the running app and a headless Chromium;
`run.sh` (`just e2e`) starts those. Prints a pass/fail table; exit code 1 if
anything failed.

Usage: main.py --cdp-port N --app URL --out DIR [--tmp DIR] [scenario...]
"""

import argparse
import os
import sys
import tempfile
import time
import traceback
import urllib.parse
import urllib.request

from cdp import Browser
from scenarios import SCENARIOS


class Run:
    """What a scenario gets: app URL and pages in fresh browser contexts."""

    def __init__(self, browser, args):
        self.browser = browser
        self.app = args.app
        self.app_port = urllib.parse.urlparse(args.app).port
        self.tmp = args.tmp
        self.pages, self.contexts, self.cleanup = [], [], []
        # Console errors a scenario causes on purpose (regular expressions).
        self.expected_errors = []

    def page(self, downloads=False):
        """A new tab in a new context. With `downloads`, `page.downloads` is
        the (empty) folder its downloads go to."""
        folder = tempfile.mkdtemp(prefix="downloads-", dir=self.tmp) if downloads else None
        ctx = self.browser.new_context(downloads=folder)
        self.contexts.append(ctx)
        page = self.browser.new_page(ctx)
        page.downloads = folder
        self.pages.append(page)
        return page

    def close(self):
        for fn in [*reversed(self.cleanup), *(p.close for p in self.pages)]:
            try:
                fn()
            except OSError:
                pass
        for ctx in self.contexts:
            self.browser.dispose_context(ctx)


def wait_for_app(url, timeout=120):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=5) as response:
                if response.status == 200:
                    return
        except OSError:
            pass
        time.sleep(0.25)
    sys.exit(f"e2e: {url} did not come up in {timeout} s")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cdp-port", type=int, required=True)
    ap.add_argument("--app", required=True)
    ap.add_argument("--out", required=True, help="where failure screenshots and details go")
    ap.add_argument("--tmp", default=None, help="scratch space: fixtures, downloads (default: a new temp dir)")
    ap.add_argument("scenarios", nargs="*")
    args = ap.parse_args()
    args.tmp = args.tmp or tempfile.mkdtemp(prefix="meme-studio-e2e-")

    names = args.scenarios or list(SCENARIOS)
    unknown = [n for n in names if n not in SCENARIOS]
    if unknown:
        sys.exit(f"e2e: unknown scenario {', '.join(unknown)} (have: {', '.join(SCENARIOS)})")
    failures_dir = os.path.join(args.out, "failures")
    os.makedirs(failures_dir, exist_ok=True)
    for old in os.listdir(failures_dir):
        os.remove(os.path.join(failures_dir, old))

    wait_for_app(f"{args.app}/")
    browser = Browser(args.cdp_port)
    print(f"e2e: {browser.version}; app {args.app}\n", flush=True)

    results = []
    for name in names:
        run = Run(browser, args)
        t0 = time.monotonic()
        error, notes = None, ""
        try:
            notes = SCENARIOS[name](run) or ""
            console = [e for p in run.pages for e in p.errors(ignore=run.expected_errors)]
            if console:
                raise AssertionError("console errors: " + " | ".join(console))
        except Exception as e:  # noqa: BLE001 - every failure is reported the same way
            error = f"{type(e).__name__}: {e}"
            detail = traceback.format_exc()
            for i, page in enumerate(run.pages):
                path = os.path.join(failures_dir, f"{name}-{i}.png")
                try:
                    page.call("Page.bringToFront")  # background tabs don't paint
                    page.screenshot(path)
                    detail += f"screenshot: {path}\n"
                except Exception as shot_error:  # noqa: BLE001
                    detail += f"screenshot failed: {shot_error}\n"
            with open(os.path.join(failures_dir, f"{name}.txt"), "w") as f:
                f.write(detail)
        finally:
            run.close()
        took = time.monotonic() - t0
        results.append((name, error, took, notes))
        print(f"{'PASS' if error is None else 'FAIL'}  {name:<8} {took:5.1f} s  {error or notes}", flush=True)

    failed = [r for r in results if r[1]]
    print(f"\n{'scenario':<10}{'result':<8}{'time':>8}")
    for name, error, took, _ in results:
        print(f"{name:<10}{'FAIL' if error else 'pass':<8}{took:7.1f}s")
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed", end="")
    print(f"; details and screenshots in {failures_dir}" if failed else "")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
