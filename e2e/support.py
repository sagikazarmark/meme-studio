"""Helpers for the scenarios: image headers, plain HTTP, and a TCP proxy that
can be cut to take a site offline for real (service workers included)."""

import socket
import struct
import threading


class CheckFailed(AssertionError):
    pass


def check(cond, message):
    if not cond:
        raise CheckFailed(message)


# ---- Images ------------------------------------------------------------------


def image_info(data):
    """(format, width, height) from the file header, or raise CheckFailed."""
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        check(data[12:16] == b"IHDR", "PNG without IHDR")
        w, h = struct.unpack(">II", data[16:24])
        check(data[-12:-4] == b"\0\0\0\0IEND", "PNG is truncated (no IEND)")
        return "png", w, h
    if data[:3] == b"\xff\xd8\xff":
        i = 2
        while i + 9 < len(data):
            check(data[i] == 0xFF, f"JPEG marker expected at {i}")
            marker = data[i + 1]
            if marker in (0xD8, 0x01) or 0xD0 <= marker <= 0xD7:
                i += 2
                continue
            (length,) = struct.unpack(">H", data[i + 2 : i + 4])
            if marker in (0xC0, 0xC1, 0xC2):
                h, w = struct.unpack(">HH", data[i + 5 : i + 9])
                check(data[-2:] == b"\xff\xd9", "JPEG is truncated (no EOI)")
                return "jpeg", w, h
            i += 2 + length
        raise CheckFailed("JPEG without a frame header")
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        (riff_len,) = struct.unpack("<I", data[4:8])
        check(riff_len + 8 == len(data), f"WebP RIFF size {riff_len + 8} != file size {len(data)}")
        chunk = data[12:16]
        if chunk == b"VP8 ":
            check(data[23:26] == b"\x9d\x01\x2a", "VP8 start code missing")
            w, h = struct.unpack("<HH", data[26:30])
            return "webp", w & 0x3FFF, h & 0x3FFF
        if chunk == b"VP8L":
            b = int.from_bytes(data[21:25], "little")
            return "webp", (b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1
        if chunk == b"VP8X":
            w = int.from_bytes(data[24:27], "little") + 1
            h = int.from_bytes(data[27:30], "little") + 1
            return "webp", w, h
        raise CheckFailed(f"unknown WebP chunk {chunk!r}")
    raise CheckFailed(f"not a PNG, JPEG or WebP (starts {data[:12]!r})")


def make_png(width, height):
    """An opaque RGB PNG with a gradient (stdlib only)."""
    import zlib

    reds = bytes(x * 255 // width for x in range(width))
    rows = bytearray()
    for y in range(height):
        row = bytearray(width * 3)
        row[0::3], row[1::3], row[2::3] = reds, bytes([y * 255 // height]) * width, b"\x80" * width
        rows += b"\0" + row

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b"")


# The smallest GIF: one transparent pixel.
GIF = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;"


def decode_in_browser(page, data):
    """Decode `data` with the browser's own decoder; returns [width, height]."""
    import base64

    b64 = base64.b64encode(data).decode()
    return page.eval(
        f"""(async () => {{
            const bytes = Uint8Array.from(atob("{b64}"), c => c.charCodeAt(0));
            const bmp = await createImageBitmap(new Blob([bytes]));
            return [bmp.width, bmp.height];
        }})()"""
    )


# ---- A proxy that can go offline -------------------------------------------------


class CuttableProxy:
    """Forwards 127.0.0.1:<port> to an upstream port until `cut()`.

    After the cut, open connections are closed and new ones are refused at
    once, so the browser sees the network as gone (as when the device is
    offline) for every requester, the service worker included, which CDP's
    per-tab offline emulation does not reach.
    """

    def __init__(self, upstream_port):
        self.upstream = upstream_port
        self.online = True
        self.conns = set()
        self.lock = threading.Lock()
        self.server = socket.socket()
        self.server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.server.bind(("127.0.0.1", 0))
        self.server.listen(64)
        self.port = self.server.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                client, _ = self.server.accept()
            except OSError:
                return
            if not self.online:
                client.close()
                continue
            try:
                upstream = socket.create_connection(("127.0.0.1", self.upstream))
            except OSError:
                client.close()
                continue
            with self.lock:
                self.conns.update((client, upstream))
            for a, b in ((client, upstream), (upstream, client)):
                threading.Thread(target=self._pump, args=(a, b), daemon=True).start()

    def _pump(self, src, dst):
        try:
            while chunk := src.recv(1 << 16):
                dst.sendall(chunk)
        except OSError:
            pass
        for s in (src, dst):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            s.close()
            with self.lock:
                self.conns.discard(s)

    def cut(self):
        self.online = False
        with self.lock:
            conns = list(self.conns)
        for s in conns:
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def close(self):
        self.cut()
        self.server.close()
