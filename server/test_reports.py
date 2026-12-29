"""python -m unittest test_reports"""

import base64
import http.client
import json
import struct
import tempfile
import threading
import unittest
import zlib

import rublens_reports as reports

PASSWORD = "a long password"


def png(width=2, height=2):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + b"\x50\x60\x70" * width for _ in range(height))
    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def report(**changes):
    sent = {"version": "0.17.0", "reading": "FMJ", "screen": [3840, 2160], "picture": base64.b64encode(png()).decode()}
    return {k: v for k, v in {**sent, **changes}.items() if v is not None}


class Reports(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.server = reports.Server(("127.0.0.1", 0), self.folder.name, PASSWORD, proxy="127.0.0.1")
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.folder.cleanup()

    def ask(self, method, path, body=None, ip="203.0.113.5", password=None, **headers):
        connection = http.client.HTTPConnection(*self.server.server_address, timeout=5)
        headers = {"X-Real-IP": ip, **headers}
        if password is not None:
            headers["Authorization"] = "Basic " + base64.b64encode(f"me:{password}".encode()).decode()
        connection.request(method, path, body, headers)
        answer = connection.getresponse()
        status, data = answer.status, answer.read()
        connection.close()
        return status, data

    def send(self, ip="203.0.113.5", **changes):
        return self.ask("POST", "/api/reports", json.dumps(report(**changes)), ip)

    def test_a_report_is_kept_and_shown(self):
        status, data = self.send(comment="<script>alert(1)</script>")
        self.assertEqual(status, 201)
        name = json.loads(data)["id"]
        status, page = self.ask("GET", "/", password=PASSWORD)
        self.assertEqual(status, 200)
        self.assertIn(name.encode(), page)
        self.assertIn(b"&lt;script&gt;", page)
        self.assertNotIn(b"<script>", page)
        self.assertEqual(self.ask("GET", f"/{name}.png", password=PASSWORD), (200, png()))

    def test_nothing_is_shown_without_the_password(self):
        name = json.loads(self.send()[1])["id"]
        for path in ("/", f"/{name}.png", "/style.css", "/nothing"):
            self.assertEqual(self.ask("GET", path)[0], 401, path)
        self.assertEqual(self.ask("POST", "/delete", f"id={name}")[0], 401)
        for _ in range(reports.WRONG_PASSWORDS[0]):
            self.assertEqual(self.ask("GET", "/", password="wrong")[0], 401)
        self.assertEqual(self.ask("GET", "/", password=PASSWORD)[0], 429)
        self.assertEqual(self.ask("GET", "/", password=PASSWORD, ip="198.51.100.7")[0], 200)

    def test_what_is_not_a_report_is_refused(self):
        big = base64.b64encode(png()[:16] + struct.pack(">II", 9000, 9000) + png()[24:]).decode()
        wrong = [
            {"picture": None},
            {"picture": "%%%"},
            {"picture": base64.b64encode(b"GIF89a" + b"." * 60).decode()},
            {"picture": big},
            {"version": ""},
            {"comment": "x" * 1001},
            {"comment": 3},
            {"screen": [1, 2, 3]},
            {"screen": [True, 2]},
            {"name": "someone"},
        ]
        for i, changes in enumerate(wrong):
            self.assertEqual(self.send(ip=f"203.0.113.{i}", **changes)[0], 400, changes)
        for i, body in enumerate((b"", b"[]", b"{", b"[" * 100_000)):
            self.assertEqual(self.ask("POST", "/api/reports", body, ip=f"203.0.114.{i}")[0], 400)
        self.assertEqual(self.server.store.names(), [])

    def test_too_large_is_refused_before_it_is_read(self):
        headers = {"Content-Length": str(reports.MAX_BODY + 1)}
        self.assertEqual(self.ask("POST", "/api/reports", b"", **headers)[0], 413)

    def test_each_sender_has_a_limit(self):
        for _ in range(reports.PER_SENDER[0]):
            self.assertEqual(self.send()[0], 201)
        self.assertEqual(self.send()[0], 429)
        self.assertEqual(self.send(ip="198.51.100.7")[0], 201)
        # The same home, another IPv6 address.
        for i in range(reports.PER_SENDER[0]):
            self.send(ip=f"2001:db8::{i + 1:x}")
        self.assertEqual(self.send(ip="2001:db8::ffff")[0], 429)

    def test_only_the_proxy_says_who_sends(self):
        self.server.proxy = "192.0.2.1"
        for i in range(reports.PER_SENDER[0]):
            self.send(ip=f"203.0.113.{i}")
        self.assertEqual(self.send(ip="203.0.113.200")[0], 429)

    def test_a_limit_ends(self):
        limit = reports.Limit(1, 10)
        self.assertTrue(limit.add("a", 0))
        self.assertFalse(limit.add("a", 5))
        self.assertTrue(limit.add("a", 11))

    def test_done_reopened_deleted(self):
        name = json.loads(self.send()[1])["id"]
        form = f"id={name}&token={self.server.token}"
        self.assertEqual(self.ask("POST", "/done", f"id={name}&token=x", password=PASSWORD)[0], 403)
        self.assertEqual(self.ask("POST", "/done", form, password=PASSWORD)[0], 303)
        self.assertTrue(self.server.store.is_done(name))
        self.ask("POST", "/reopen", form, password=PASSWORD)
        self.assertFalse(self.server.store.is_done(name))
        self.assertEqual(self.ask("POST", "/delete", form, password=PASSWORD)[0], 303)
        self.assertEqual((self.server.store.names(), self.server.store.size), ([], 0))
        for bad in ("..", "../x", ".", ""):
            form = f"id={bad}&token={self.server.token}"
            self.assertEqual(self.ask("POST", "/delete", form, password=PASSWORD)[0], 404)

    def test_junk_does_not_use_up_the_day(self):
        self.server.total = reports.Limit(1, 100)
        for i in range(3):
            self.assertEqual(self.ask("POST", "/api/reports", b"{}", ip=f"203.0.113.{i}")[0], 400)
        self.assertEqual(self.send()[0], 201)
        self.assertEqual(self.send(ip="198.51.100.7")[0], 429)

    def test_a_large_report_over_the_limit_gets_its_answer(self):
        self.server.sent = reports.Limit(0, 100)
        self.assertEqual(self.ask("POST", "/api/reports", b"x" * reports.MAX_BODY)[0], 429)

    def test_reports_are_parsed_one_at_a_time(self):
        with self.server.parsing:
            answers = []
            sender = threading.Thread(target=lambda: answers.append(self.send()[0]))
            sender.start()
            sender.join(0.3)
            self.assertEqual(answers, [])
        sender.join(5)
        self.assertEqual(answers, [201])

    def test_done_reports_make_room(self):
        old, new = (json.loads(self.send()[1])["id"] for _ in range(2))
        self.server.store.mark(old, True)
        self.server.store.size = reports.MAX_STORED
        self.assertEqual(self.send()[0], 201)
        self.assertNotIn(old, self.server.store.names())
        self.assertIn(new, self.server.store.names())

    def test_a_full_disk_refuses(self):
        self.server.store.size = reports.MAX_STORED
        self.assertEqual(self.send()[0], 507)

    def test_the_address_of_the_sender_is_not_written(self):
        self.send()
        for f in self.server.store.folder.rglob("*"):
            if f.is_file():
                self.assertNotIn(b"203.0.113", f.read_bytes())


if __name__ == "__main__":
    unittest.main()
