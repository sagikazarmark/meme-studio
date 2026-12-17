"""A small, synchronous Chrome DevTools Protocol client (Python stdlib only).

`Browser` talks to the browser target: isolated contexts (each scenario gets
its own storage, service workers and downloads) and pages. `Page` talks to one
tab: commands, JavaScript evaluation, polling, screenshots and the console
errors seen so far.
"""

import base64
import json
import os
import re
import socket
import struct
import time
import urllib.parse
import urllib.request


class WebSocket:
    """Just enough of RFC 6455 for CDP: text frames, ping, close."""

    def __init__(self, url, timeout=60.0):
        u = urllib.parse.urlparse(url)
        self.sock = socket.create_connection((u.hostname, u.port), timeout=timeout)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(
            (
                f"GET {u.path} HTTP/1.1\r\nHost: {u.hostname}:{u.port}\r\n"
                "Upgrade: websocket\r\nConnection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            ).encode()
        )
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError(f"{url}: closed during the handshake")
            head += chunk
        head, self.buf = head.split(b"\r\n\r\n", 1)
        if b" 101 " not in head.split(b"\r\n", 1)[0]:
            raise ConnectionError(f"{url}: {head.decode(errors='replace')}")

    def _read(self, n):
        while len(self.buf) < n:
            chunk = self.sock.recv(1 << 16)
            if not chunk:
                raise ConnectionError("websocket closed")
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def _send_frame(self, opcode, payload):
        n = len(payload)
        if n < 126:
            header = struct.pack("!BB", 0x80 | opcode, 0x80 | n)
        elif n < 1 << 16:
            header = struct.pack("!BBH", 0x80 | opcode, 0x80 | 126, n)
        else:
            header = struct.pack("!BBQ", 0x80 | opcode, 0x80 | 127, n)
        mask = os.urandom(4)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.sock.sendall(header + mask + masked)

    def send(self, text):
        self._send_frame(0x1, text.encode())

    def recv(self, timeout):
        """The next text message, or None after `timeout` seconds."""
        self.sock.settimeout(timeout)
        message = b""
        try:
            while True:
                b0, b1 = self._read(2)
                n = b1 & 0x7F
                if n == 126:
                    (n,) = struct.unpack("!H", self._read(2))
                elif n == 127:
                    (n,) = struct.unpack("!Q", self._read(8))
                payload = self._read(n)  # servers don't mask
                opcode = b0 & 0x0F
                if opcode == 0x9:  # ping
                    self._send_frame(0xA, payload)
                elif opcode == 0x8:
                    raise ConnectionError("websocket closed by the browser")
                elif opcode in (0x0, 0x1, 0x2):
                    message += payload
                    if b0 & 0x80:
                        return message.decode()
        except socket.timeout:
            if message:
                raise
            return None

    def close(self):
        try:
            self._send_frame(0x8, b"")
        except OSError:
            pass
        self.sock.close()


class CdpError(RuntimeError):
    pass


class Session:
    """Commands and events over one CDP websocket."""

    def __init__(self, ws_url):
        self.ws = WebSocket(ws_url)
        self.next_id = 0
        self.events = []

    def call(self, method, timeout=60.0, **params):
        self.next_id += 1
        my_id = self.next_id
        self.ws.send(json.dumps({"id": my_id, "method": method, "params": params}))
        deadline = time.monotonic() + timeout
        while True:
            left = deadline - time.monotonic()
            raw = self.ws.recv(max(left, 0.01))
            if raw is None:
                raise TimeoutError(f"{method}: no answer in {timeout:.0f} s")
            msg = json.loads(raw)
            if msg.get("id") == my_id:
                if "error" in msg:
                    raise CdpError(f"{method}: {msg['error']}")
                return msg.get("result", {})
            if "method" in msg:
                self.events.append(msg)

    def pump(self, seconds):
        """Collect events for `seconds`."""
        deadline = time.monotonic() + seconds
        while (left := deadline - time.monotonic()) > 0:
            raw = self.ws.recv(left)
            if raw is None:
                return
            msg = json.loads(raw)
            if "method" in msg:
                self.events.append(msg)

    def close(self):
        self.ws.close()


class Browser:
    def __init__(self, port):
        self.port = port
        version = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version"))
        self.session = Session(version["webSocketDebuggerUrl"])
        self.version = version.get("Browser", "?")

    def new_context(self, downloads=None):
        """A fresh, isolated browser context (like a new incognito window)."""
        ctx = self.session.call("Target.createBrowserContext", disposeOnDetach=True)["browserContextId"]
        if downloads:
            self.session.call(
                "Browser.setDownloadBehavior", behavior="allow", downloadPath=downloads, browserContextId=ctx
            )
        return ctx

    def dispose_context(self, ctx):
        try:
            self.session.call("Target.disposeBrowserContext", browserContextId=ctx, timeout=15)
        except (CdpError, TimeoutError):
            pass

    def new_page(self, ctx):
        target = self.session.call("Target.createTarget", url="about:blank", browserContextId=ctx)["targetId"]
        return Page(f"ws://127.0.0.1:{self.port}/devtools/page/{target}")


class Page(Session):
    """One tab, set up as a phone: 390 x 844 at DPR 3, touch."""

    def __init__(self, ws_url):
        super().__init__(ws_url)
        for domain in ("Page", "Runtime", "Log", "DOM", "Network"):
            self.call(f"{domain}.enable")
        self.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=3, mobile=True)
        self.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)

    def goto(self, url):
        self.call("Page.navigate", url=url)

    def reload(self):
        self.call("Page.reload")

    def eval(self, expr, timeout=60.0):
        r = self.call(
            "Runtime.evaluate", timeout=timeout, expression=expr, awaitPromise=True, returnByValue=True
        )
        if "exceptionDetails" in r:
            d = r["exceptionDetails"]
            text = d.get("exception", {}).get("description") or d.get("text")
            raise CdpError(f"eval {expr[:120]!r}: {text}")
        return r["result"].get("value")

    def wait(self, expr, timeout=20.0, what=None):
        """Poll `expr` until it is truthy; returns its value."""
        deadline = time.monotonic() + timeout
        last_error = None
        while time.monotonic() < deadline:
            try:
                v = self.eval(expr)
                if v:
                    return v
            except CdpError as e:  # e.g. mid-navigation
                last_error = e
            time.sleep(0.05)
        raise TimeoutError(f"waited {timeout:.0f} s for {what or expr}" + (f" (last error: {last_error})" if last_error else ""))

    def click(self, selector):
        """A DOM click on the first match (fails if there is none)."""
        self.eval(f"(() => {{ const e = document.querySelector({json.dumps(selector)}); if (!e) throw new Error('no ' + {json.dumps(selector)}); e.click(); }})()")

    def tap(self, selector):
        """A real touch at the centre of the first match (a user gesture, unlike `click`)."""
        x, y = self.eval(
            f"(() => {{ const e = document.querySelector({json.dumps(selector)}); if (!e) throw new Error('no ' + {json.dumps(selector)}); e.scrollIntoView({{ block: 'center' }}); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
        )
        self.call("Input.dispatchTouchEvent", type="touchStart", touchPoints=[{"x": x, "y": y}])
        self.call("Input.dispatchTouchEvent", type="touchEnd", touchPoints=[])

    def type(self, selector, text):
        """Focus `selector` and type into it as a keyboard would (input events)."""
        self.eval(f"(() => {{ const e = document.querySelector({json.dumps(selector)}); if (!e) throw new Error('no ' + {json.dumps(selector)}); e.focus(); }})()")
        for ch in text:
            self.call("Input.insertText", text=ch)

    def set_files(self, selector, paths):
        """Choose `paths` in the file input `selector` (fires its change event)."""
        root = self.call("DOM.getDocument")["root"]["nodeId"]
        node = self.call("DOM.querySelector", nodeId=root, selector=selector)["nodeId"]
        if not node:
            raise CdpError(f"no {selector}")
        self.call("DOM.setFileInputFiles", files=list(paths), nodeId=node)

    def blur(self):
        self.eval("document.activeElement && document.activeElement.blur(); 1")

    def text(self, selector):
        return self.eval(f"document.querySelector({json.dumps(selector)})?.textContent ?? null")

    def screenshot(self, path):
        data = self.call("Page.captureScreenshot", format="png", timeout=20)["data"]
        with open(path, "wb") as f:
            f.write(base64.b64decode(data))

    def errors(self, ignore=()):
        """Uncaught exceptions and console/log errors seen so far, except
        those matching a regular expression in `ignore`."""
        self.pump(0.05)
        out = []
        for e in self.events:
            m, p = e["method"], e["params"]
            if m == "Runtime.exceptionThrown":
                d = p["exceptionDetails"]
                text = d.get("exception", {}).get("description") or d.get("text", "")
            elif m == "Runtime.consoleAPICalled" and p["type"] == "error":
                text = " ".join(str(a.get("value", a.get("description", ""))) for a in p["args"])
            elif m == "Log.entryAdded" and p["entry"]["level"] == "error":
                text = f"{p['entry']['text']} {p['entry'].get('url', '')}".strip()
            else:
                continue
            if not any(re.search(pattern, text) for pattern in ignore):
                out.append(text[:300])
        return out
