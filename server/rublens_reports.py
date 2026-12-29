#!/usr/bin/env python3
"""Receives the reports sent by Rublens, and shows them.

One file, Python 3.11 or later, nothing to install. It listens in plain HTTP on
the local network: the reverse proxy in front of it does the HTTPS.

    POST /api/reports        a report (JSON, with a PNG picture in base64)
    GET  /healthz            "ok"
    GET  /                   the reports, behind a password

Settings, from the environment:
    REPORTS_PASSWORD   password of the pages (required, 12 characters or more)
    REPORTS_DIR        where the reports are kept (default: ./reports)
    REPORTS_LISTEN     address and port (default: 0.0.0.0:8095)
    REPORTS_PROXY      address of the reverse proxy: the only one whose
                       X-Real-IP is believed (default: none)

The address of the senders is only used in memory, to limit how much each one
sends. It is never written.
"""

import base64
import binascii
import collections
import datetime
import hmac
import html
import ipaddress
import json
import os
import pathlib
import re
import secrets
import shutil
import struct
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

MAX_BODY = 4 * 1024 * 1024
MAX_SIDE = 4096
MAX_STORED = 2 * 1024 * 1024 * 1024
PER_SENDER = (12, 3600)  # reports, seconds
IN_ALL = (400, 86400)
WRONG_PASSWORDS = (10, 900)
MAX_CONNECTIONS = 32
BODY_SECONDS = 60  # to receive a whole report
ID = re.compile(r"\d{8}-\d{6}-[0-9a-f]{8}")

# What a report may hold: anything else is refused. Longest text of each field.
TEXTS = {
    "version": 20,
    "game_language": 10,
    "interface_language": 10,
    "game_mode": 20,
    "reading": 4000,
    "comment": 1000,
}
# Lists of whole numbers, and how many.
NUMBERS = {"screen": 2, "game": 2, "cursor": 2}


class Refused(Exception):
    """A request that is not accepted: status, reason."""


def check_png(data):
    """Size of a PNG picture; refuses anything else."""
    if len(data) < 33 or data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise Refused(400, "picture: not a PNG")
    width, height = struct.unpack(">II", data[16:24])
    if not (0 < width <= MAX_SIDE and 0 < height <= MAX_SIDE):
        raise Refused(400, "picture: size")
    return width, height


def check_report(body):
    """The fields and the picture of a report, or `Refused`."""
    try:
        sent = json.loads(body)
    except (ValueError, RecursionError):
        raise Refused(400, "not JSON") from None
    if not isinstance(sent, dict):
        raise Refused(400, "not a report")
    unknown = set(sent) - set(TEXTS) - set(NUMBERS) - {"picture"}
    if unknown:
        raise Refused(400, "unknown field")
    report = {}
    for name, longest in TEXTS.items():
        value = sent.get(name, "")
        if not isinstance(value, str) or len(value) > longest:
            raise Refused(400, name)
        # Control characters have no place there, line ends aside.
        report[name] = "".join(c for c in value if c == "\n" or c.isprintable())
    for name, count in NUMBERS.items():
        value = sent.get(name)
        if value is None:
            continue
        whole = isinstance(value, list) and len(value) == count
        if not whole or not all(type(v) is int and abs(v) < 100_000 for v in value):
            raise Refused(400, name)
        report[name] = value
    if not report["version"]:
        raise Refused(400, "version")
    picture = sent.get("picture")
    if not isinstance(picture, str):
        raise Refused(400, "picture")
    try:
        data = base64.b64decode(picture, validate=True)
    except (binascii.Error, ValueError):
        raise Refused(400, "picture: not base64") from None
    check_png(data)
    return report, data


class Limit:
    """At most `count` events for each key over `seconds`."""

    def __init__(self, count, seconds):
        self.count, self.seconds = count, seconds
        self.events = collections.defaultdict(collections.deque)
        self.lock = threading.Lock()

    def _recent(self, key, now):
        events = self.events[key]
        while events and now - events[0] > self.seconds:
            events.popleft()
        return events

    def reached(self, key, now=None):
        now = time.monotonic() if now is None else now
        with self.lock:
            full = len(self._recent(key, now)) >= self.count
            if not self.events[key]:
                del self.events[key]
            return full

    def add(self, key, now=None):
        """Counts one more; `False` when there were too many already."""
        now = time.monotonic() if now is None else now
        with self.lock:
            if len(self.events) > 10_000:
                for old in [k for k, e in self.events.items() if not e or now - e[-1] > self.seconds]:
                    del self.events[old]
            events = self._recent(key, now)
            if len(events) >= self.count:
                return False
            events.append(now)
            return True


class Store:
    """One folder for each report: report.json, picture.png, done (marker)."""

    def __init__(self, folder):
        self.folder = pathlib.Path(folder)
        self.folder.mkdir(parents=True, exist_ok=True)
        self.lock = threading.Lock()
        self.size = sum(f.stat().st_size for f in self.folder.rglob("*") if f.is_file())

    def add(self, report, picture):
        text = json.dumps(report, ensure_ascii=False, indent=1).encode()
        added = len(text) + len(picture)
        now = datetime.datetime.now(datetime.timezone.utc)
        name = f"{now:%Y%m%d-%H%M%S}-{secrets.token_hex(4)}"
        with self.lock:
            # Room is made with the oldest reports marked as done.
            for old in sorted(f for f in self.folder.iterdir() if ID.fullmatch(f.name) and (f / "done").exists()):
                if self.size + added <= MAX_STORED:
                    break
                self._remove(old)
            if self.size + added > MAX_STORED:
                raise Refused(507, "full")
            # Never seen half written: the name comes last.
            new = self.folder / f".{name}"
            new.mkdir()
            (new / "report.json").write_bytes(text)
            (new / "picture.png").write_bytes(picture)
            new.rename(self.folder / name)
            self.size += added
        return name

    def names(self):
        return sorted((f.name for f in self.folder.iterdir() if ID.fullmatch(f.name)), reverse=True)

    def path(self, name):
        if not ID.fullmatch(name) or not (self.folder / name).is_dir():
            raise Refused(404, "no such report")
        return self.folder / name

    def report(self, name):
        return json.loads((self.path(name) / "report.json").read_bytes())

    def is_done(self, name):
        return (self.path(name) / "done").exists()

    def mark(self, name, done):
        marker = self.path(name) / "done"
        marker.touch() if done else marker.unlink(missing_ok=True)

    def delete(self, name):
        folder = self.path(name)
        with self.lock:
            self._remove(folder)

    def _remove(self, folder):
        size = sum(f.stat().st_size for f in folder.iterdir())
        shutil.rmtree(folder)
        self.size -= size


STYLE = """
body{margin:0;background:#0d121b;color:#d6dde8;font:15px/1.5 system-ui,sans-serif}
main{max-width:1100px;margin:auto;padding:24px}
a{color:#7db4ff}h1{font-size:22px}
article{border-top:1px solid #263145;padding:18px 0}
article.done{opacity:.5}
img{max-width:100%;border:1px solid #263145}
dl{display:grid;grid-template-columns:max-content 1fr;gap:2px 16px}
dt{color:#8c9ab0}dd{margin:0;white-space:pre-wrap;overflow-wrap:anywhere}
form{display:inline}button{background:#1b2536;color:inherit;border:1px solid #33415a;padding:6px 12px;border-radius:4px}
"""
PAGE = 20
LABELS = {
    "comment": "Comment",
    "reading": "Read",
    "version": "Rublens",
    "game_language": "Game language",
    "interface_language": "Interface",
    "game_mode": "Mode",
    "screen": "Screen",
    "game": "Game size",
    "cursor": "Cursor on the picture",
}


def show_page(store, token, start):
    names = store.names()
    out = [f"<h1>{len(names)} reports</h1>"]
    for name in names[start : start + PAGE]:
        try:
            report, done = store.report(name), store.is_done(name)
        except (Refused, OSError, ValueError):
            continue  # deleted meanwhile
        rows = []
        for field, label in LABELS.items():
            value = report.get(field)
            if value:
                text = " × ".join(map(str, value)) if isinstance(value, list) else value
                rows.append(f"<dt>{label}</dt><dd>{html.escape(text)}</dd>")
        buttons = "".join(
            f'<form method="post" action="/{action}"><input type="hidden" name="id" value="{name}">'
            f'<input type="hidden" name="token" value="{token}"><button>{label}</button></form> '
            for action, label in (("reopen", "Reopen") if done else ("done", "Done"), ("delete", "Delete"))
        )
        out.append(
            f'<article class="{"done" if done else ""}" id="{name}"><h2>{name}</h2>'
            f'<p><a href="/{name}.png"><img src="/{name}.png" loading="lazy" alt=""></a></p>'
            f'<dl>{"".join(rows)}</dl><p>{buttons}</p></article>'
        )
    if start:
        out.append(f'<a href="/?start={max(0, start - PAGE)}">Newer</a> ')
    if start + PAGE < len(names):
        out.append(f'<a href="/?start={start + PAGE}">Older</a>')
    return (
        '<!doctype html><html lang="en"><meta charset="utf-8"><title>Rublens reports</title>'
        '<meta name="viewport" content="width=device-width"><link rel="stylesheet" href="/style.css">'
        f"<main>{''.join(out)}</main></html>"
    ).encode()


class Handler(BaseHTTPRequestHandler):
    server_version = "reports"
    sys_version = ""
    timeout = 20

    def log_message(self, *_):
        pass  # no address in the logs

    def sender(self):
        address = self.client_address[0]
        if address == self.server.proxy:
            address = self.headers.get("X-Real-IP", address).strip()
        elif "X-Real-IP" in self.headers and not self.server.warned:
            self.server.warned = True
            print("X-Real-IP ignored: it does not come from REPORTS_PROXY", file=sys.stderr, flush=True)
        try:
            ip = ipaddress.ip_address(address)
        except ValueError:
            return "unknown"
        # A home may have a whole /56 of IPv6 addresses.
        return str(ipaddress.ip_network((ip, 56), strict=False)) if ip.version == 6 else str(ip)

    def answer(self, status, body=b"", kind="text/plain; charset=utf-8", **headers):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Robots-Tag", "noindex")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Cache-Control", "no-store")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'none'; img-src 'self'; style-src 'self'; form-action 'self'; frame-ancestors 'none'",
        )
        for name, value in headers.items():
            self.send_header(name.replace("_", "-"), value)
        # The rest of a refused request is not read.
        self.send_header("Connection", "close")
        self.close_connection = True
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def handle_request(self, work):
        try:
            work()
        except Refused as e:
            status, reason = e.args
            extra = {"WWW_Authenticate": 'Basic realm="reports"'} if status == 401 else {}
            self.answer(status, reason.encode(), **extra)
        except (ConnectionError, TimeoutError):
            self.close_connection = True
        except Exception as e:  # noqa: BLE001: one bad request must not say more
            print(f"error: {type(e).__name__}: {e}", file=sys.stderr, flush=True)
            self.answer(500, b"error")

    def body(self, longest):
        try:
            size = int(self.headers.get("Content-Length", ""))
        except ValueError:
            raise Refused(411, "length") from None
        if not 0 <= size <= longest:
            raise Refused(413, "too large")
        # The timeout of the connection is for each read, this one for them all.
        end = time.monotonic() + BODY_SECONDS
        data = bytearray()
        while len(data) < size:
            part = self.rfile.read1(min(65536, size - len(data)))
            if not part:
                raise Refused(400, "cut short")
            data += part
            if time.monotonic() > end:
                raise Refused(408, "too slow")
        return bytes(data)

    def check_password(self):
        sender = self.sender()
        if self.server.wrong.reached(sender):
            raise Refused(429, "too many attempts")
        sent = self.headers.get("Authorization", "")
        if not sent:
            raise Refused(401, "password")
        try:
            kind, value = sent.split(" ", 1)
            password = base64.b64decode(value, validate=True).split(b":", 1)[1]
        except (ValueError, IndexError):
            kind, password = "", b""
        if kind.lower() != "basic" or not hmac.compare_digest(password, self.server.password):
            self.server.wrong.add(sender)
            raise Refused(401, "password")

    def do_GET(self):
        self.handle_request(self.get)

    do_HEAD = do_GET

    def get(self):
        url = urlsplit(self.path)
        if url.path == "/healthz":
            return self.answer(200, b"ok")
        self.check_password()
        store = self.server.store
        if url.path == "/style.css":
            return self.answer(200, STYLE.encode(), "text/css")
        if url.path.endswith(".png"):
            picture = store.path(url.path[1:-4]) / "picture.png"
            return self.answer(200, picture.read_bytes(), "image/png")
        if url.path != "/":
            raise Refused(404, "nothing here")
        start = parse_qs(url.query).get("start", ["0"])[0]
        page = show_page(store, self.server.token, int(start) if start.isdecimal() and len(start) < 7 else 0)
        return self.answer(200, page, "text/html; charset=utf-8")

    def do_POST(self):
        self.handle_request(self.post)

    def post(self):
        path = urlsplit(self.path).path
        if path == "/api/reports":
            # Read before it is refused: an answer sent too early is lost.
            body = self.body(MAX_BODY)
            if not self.server.sent.add(self.sender()):
                raise Refused(429, "too many reports")
            # One at a time: 4 MB of JSON may take 100 MB once parsed.
            with self.server.parsing:
                report, picture = check_report(body)
            # Only real reports count: junk does not use up the day.
            if not self.server.total.add("all"):
                raise Refused(429, "too many reports")
            name = self.server.store.add(report, picture)
            print(f"report {name} ({len(picture) // 1024} KB)", flush=True)
            return self.answer(201, json.dumps({"id": name}).encode(), "application/json")
        self.check_password()
        form = parse_qs(self.body(1000).decode("ascii", "replace"))
        name, token = form.get("id", [""])[0], form.get("token", [""])[0]
        # The browser sends the password by itself: the form must be ours.
        if not hmac.compare_digest(token.encode(), self.server.token.encode()):
            raise Refused(403, "reload the page")
        if path == "/delete":
            self.server.store.delete(name)
        elif path in ("/done", "/reopen"):
            self.server.store.mark(name, path == "/done")
        else:
            raise Refused(404, "nothing here")
        return self.answer(303, Location="/")


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, folder, password, proxy=None):
        self.store = Store(folder)
        self.password = password.encode()
        self.proxy = proxy
        self.warned = False
        self.parsing = threading.Lock()
        self.token = secrets.token_urlsafe(24)
        self.sent, self.total, self.wrong = Limit(*PER_SENDER), Limit(*IN_ALL), Limit(*WRONG_PASSWORDS)
        self.slots = threading.BoundedSemaphore(MAX_CONNECTIONS)
        super().__init__(address, Handler)

    def process_request(self, request, client_address):
        if not self.slots.acquire(blocking=False):
            return self.shutdown_request(request)
        try:
            super().process_request(request, client_address)
        except BaseException:
            self.slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self.slots.release()

    def handle_error(self, request, client_address):
        print(f"connection dropped: {sys.exc_info()[0].__name__}", file=sys.stderr, flush=True)


def main():
    password = os.environ.get("REPORTS_PASSWORD", "")
    if len(password) < 12:
        sys.exit("REPORTS_PASSWORD: 12 characters or more")
    host, _, port = os.environ.get("REPORTS_LISTEN", "0.0.0.0:8095").rpartition(":")
    folder = os.environ.get("REPORTS_DIR", "reports")
    proxy = os.environ.get("REPORTS_PROXY", "").strip()
    try:
        proxy = str(ipaddress.ip_address(proxy)) if proxy else None
    except ValueError:
        sys.exit("REPORTS_PROXY: the IP address of the reverse proxy")
    with Server((host, int(port)), folder, password, proxy) as server:
        print(f"listening on {host}:{port}, {len(server.store.names())} reports", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
