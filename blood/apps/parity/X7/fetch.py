"""Asks x7 to fetch from a server on this computer: python fetch.py PROGRAM [RUST]

The server answers whole, in pieces, with an error, with detours, with a detour that is not allowed, and with less than it
promised. What x7 must say follows from what the server sent. With RUST, `window-oracle`, it also compares what a proxy on this
computer is asked by both for each setting of the environment."""
import http.server
import os
from pathlib import Path
import subprocess
import sys
import threading

WANTED = ["fetch: 21 addresses, 0 differ", "through a proxy: 9 settings, 0 differ"]
CONTENT = bytes((i * 7 + i // 256) & 255 for i in range(200_000))


def summed(content):
    value = 0
    for byte in content:
        value = (value * 31 + byte) & 0xFFFFFFFF
    return f"{len(content)} bytes, sum {value}"


DETOURS = {
    "/a/b/relative": (301, "../../whole?a=b%20c"), "/a/beside": (307, "./next"), "/a/next": (308, "/whole?a=b%20c"), "/above": (302, "../whole?a=b%20c"),
    "/server": (303, "//localhost:PORT/whole?a=b%20c"), "/other": (302, "HTTP://LOCALHOST:PORT/whole?a=b%20c"), "/nowhere": (302, None),
    "/round": (302, "/round"), "/out": (302, "http://example.com/"), "/away": (302, "ftp://127.0.0.1/"),
}
# What stands in the environment. The host asked for exists nowhere. `proxies` compares the rule itself in every detail.
SETTINGS = [
    {"HTTPS_PROXY": "http://PROXY"}, {"ALL_PROXY": "PROXY", "HTTPS_PROXY": "http://127.0.0.1:1"}, {"ALL_PROXY": "bad proxy", "HTTP_PROXY": "http://PROXY"},
    {"HTTPS_PROXY": "http://na%40me:w%C3%B6rd@PROXY"}, {"HTTPS_PROXY": "http://name@PROXY"},
    *[{"HTTPS_PROXY": "http://PROXY", "NO_PROXY": past} for past in ("*.INVALID", "other, no-such-host.invalid")],
    {"ALL_PROXY": "socks5://PROXY"}, {"ALL_PROXY": "socks5h://PROXY"},
]


class Proxy(http.server.BaseHTTPRequestHandler):
    """Writes down whom it is asked for and by whom, and refuses."""
    protocol_version = "HTTP/1.1"
    heard = []

    def do_CONNECT(self):
        known = self.headers["Proxy-Authorization"]
        self.heard.append((self.path.rpartition(":")[0], known))
        self.send_response(502 if known else 407)
        if not known:
            self.send_header("Proxy-Authenticate", 'Basic realm="x7"')
        self.send_header("Content-Length", "0"), self.end_headers()

    def log_message(self, *_):
        pass


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    heard = []

    def do_GET(self):
        self.heard.append((self.path, self.headers["User-Agent"], self.headers["Accept"]))
        if self.path == "/whole?a=b%20c":
            self.send_response(200), self.send_header("Content-Length", str(len(CONTENT))), self.end_headers(), self.wfile.write(CONTENT)
        elif self.path == "/pieces":
            self.send_response(200), self.send_header("Transfer-Encoding", "chunked"), self.end_headers()
            for at in range(0, len(CONTENT), 7000):
                piece = CONTENT[at:at + 7000]
                self.wfile.write(b"%x\r\n" % len(piece) + piece + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
        elif self.path == "/missing":
            self.send_response(404), self.send_header("Content-Length", "4"), self.end_headers(), self.wfile.write(b"gone")
        elif self.path == "/detour":
            self.send_response(302), self.send_header("Location", "/whole?a=b%20c"), self.send_header("Content-Length", "0"), self.end_headers()
        elif self.path in DETOURS:
            self.send_response(DETOURS[self.path][0])
            if DETOURS[self.path][1] is not None:
                self.send_header("Location", DETOURS[self.path][1].replace("PORT", str(self.server.server_address[1])))
            self.send_header("Content-Length", "0"), self.end_headers()
        elif self.path == "/kept":
            self.send_response(304), self.end_headers()
        elif self.path == "/short":
            self.send_response(200), self.send_header("Content-Length", "5000"), self.end_headers(), self.wfile.write(CONTENT[:1000])
            self.close_connection = True
        elif self.path == "/empty":
            self.send_response(200), self.send_header("Content-Length", "0"), self.end_headers()

    def log_message(self, *_):
        pass


def bare():
    return {name: value for name, value in os.environ.items() if not name.upper().endswith("_PROXY")}


def through(program, rust):
    """What the proxy hears from both programs in each setting."""
    proxy = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Proxy)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    differ = 0
    for setting in SETTINGS:
        given = {name: value.replace("PROXY", f"127.0.0.1:{proxy.server_address[1]}") for name, value in setting.items()}
        heard = []
        for command in ([str(Path(rust).resolve()), "through", "http://no-such-host.invalid/"], [program, "fetch", "https://no-such-host.invalid/"]):
            Proxy.heard.clear()
            said = subprocess.run(command, capture_output=True, text=True, timeout=60, env=bare() | given).stdout.splitlines()[-1].split(":")[0].strip()
            # Ours names itself when it is asked to, Rust's at once.
            heard.append((said, Proxy.heard[-1:]))
        if heard[0] != heard[1]:
            differ += 1
            print(f"{setting}\n  rust  {heard[0]}\n  blood {heard[1]}")
    print(f"through a proxy: {len(SETTINGS)} settings, {differ} differ")
    return differ


def main(program, rust=None):
    program = str(Path(program).resolve())
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
    # A client that hangs up in the middle is part of the test.
    server.handle_error = lambda *_: None
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    whole = ["status 200 length 200000", summed(CONTENT)]
    cases = [
        (f"{base}/whole?a=b%20c", whole), (f"{base}/pieces", ["status 200 length unknown", summed(CONTENT)]),
        (f"{base}/missing", ["status 404 length 4", summed(b"gone")]), (f"{base}/detour", whole), (f"{base}/empty", ["status 200 length 0", summed(b"")]),
        (f"{base}/short", ["status 200 length 5000", "cut off", summed(CONTENT[:1000])]),
        ("http://127.0.0.1:1/", ["unreachable"]), ("http://example.com/", ["unreachable: only HTTPS is allowed"]),
        ("https://user@127.0.0.1/", ["unreachable: https://user@127.0.0.1/ is no address"]), ("ftp://127.0.0.1/", ["unreachable: ftp://127.0.0.1/ is no address"]),
        ("https://no-such-host.invalid/", ["unreachable"]),
        *[(f"{base}{path}", whole) for path in ("/a/b/relative", "/a/beside", "/above", "/server", "/other")], (f"{base}/kept", ["status 304 length unknown", summed(b"")]),
        (f"{base}/nowhere", ["unreachable: it answered 302 without saying where to go"]),
        (f"{base}/round", ["unreachable: it sends us on and on"]), (f"{base}/out", ["unreachable: only HTTPS is allowed"]), (f"{base}/away", ["unreachable: ftp://127.0.0.1/ is no address"]),
    ]
    # One program for all of them, because starting one takes long.
    said = subprocess.run([program, "fetch", *(address for address, _ in cases)], capture_output=True, text=True, timeout=300, env=bare()).stdout.split("-- ")[1:]
    differ = 0 if len(said) == len(cases) else 1
    for (address, wanted), (_, *said) in zip(cases, map(str.splitlines, said)):
        if wanted == ["unreachable"]:
            said = [line.split(":")[0] for line in said]
        shown = address.replace(base, "")
        if "short" in address and said[-1:] and said[-1].split(" ")[0].isdigit():
            # How much of a broken answer still counts is up to the system; that it is broken is not.
            said, wanted = said[:-1], wanted[:-1]
        if "kept" in address:
            # An answer without content may name a length or not.
            said, wanted = [said[0][:10]], [wanted[0][:10]]
        if said != wanted:
            differ += 1
            print(f"{shown}\n  wanted {wanted}\n  said   {said}")
    if any(agent != "x7-test/1" or accept != "application/json" for _, agent, accept in Server.heard):
        differ += 1
        print("the server was told something else than asked:", Server.heard)
    print(f"fetch: {len(cases)} addresses, {differ} differ")
    if rust:
        differ += through(program, rust)
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
