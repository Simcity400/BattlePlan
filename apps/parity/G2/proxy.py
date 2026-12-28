"""Exercise WinHTTP through parity_g2's real updater and its dummy install host.

Only loopback servers listen. The feed redirects to a TEST-NET address, so
WinHTTP cannot silently bypass CONNECT for localhost. The proxy accepts just
that target and always relays it to our loopback origin. No trust store writes.
In a disposable Windows VM also pass --trusted-cert and --trusted-key for a
test certificate already trusted there (IP SANs 127.0.0.1 and 192.0.2.1).
"""
import argparse
import contextlib
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import socket
import ssl
import subprocess
import threading

from signing import Key, wrapped

LOOP = "127.0.0.1"
TARGET = "192.0.2.1:3443"
VERSION = "0.1.1-nightly.20261224.1"
PACKAGE = bytes(range(256)) * 900
FEED = "/download/nightly/latest.json"


def need(condition, why):
    if not condition:
        raise RuntimeError(why)


def feed(base, key):
    item = {"url": base + "/package", "bytes": len(PACKAGE),
            "sha256": hashlib.sha256(PACKAGE).hexdigest(),
            "signature": wrapped(key.signed(PACKAGE, f"timestamp:1\tfile:x\tversion:{VERSION}"))}
    return json.dumps({"version": VERSION, "releases": [], "platforms": {"windows-x86_64": item}}).encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, status, body=b"", location=None):
        self.send_response(status)
        if location:
            self.send_header("Location", location)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.server.seen.append(self.path)
        status, body, redirect = self.server.answers.get(self.path, (404, b"", None))
        self.reply(status, body, redirect)

    def do_CONNECT(self):
        self.server.seen.append(self.path)
        if self.path != TARGET or not self.server.origin:
            self.reply(self.server.refusal if self.path == TARGET else 403)
            return
        with socket.create_connection(self.server.origin, timeout=30) as origin:
            self.send_response_only(200, "Connection established")
            self.end_headers()
            receiving = threading.Thread(target=relay, args=(self.connection, origin), daemon=True)
            receiving.start()
            relay(origin, self.connection)


def relay(source, destination):
    with contextlib.suppress(OSError):
        while data := source.recv(65536):
            destination.sendall(data)
    with contextlib.suppress(OSError):
        destination.shutdown(socket.SHUT_WR)


class Server(ThreadingHTTPServer):
    def __init__(self, pair=None):
        self.seen, self.answers, self.origin, self.refusal = [], {}, None, 407
        self.attempts = 0
        self.context = None
        if pair:
            self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            self.context.load_cert_chain(*pair)
        super().__init__((LOOP, 0), Handler)

    def get_request(self):
        sock, address = super().get_request()
        self.attempts += 1
        sock.settimeout(30)
        if self.context:
            sock = self.context.wrap_socket(sock, server_side=True)
        return sock, address

    def url(self):
        return f"{'https' if self.context else 'http'}://{LOOP}:{self.server_port}"


@contextlib.contextmanager
def running(pair=None):
    with Server(pair) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


def expired_pair(openssl, work):
    cert, key, request = (work / name for name in ("expired.pem", "expired.key", "test.csr"))
    subprocess.run([openssl, "req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=127.0.0.1",
                    "-keyout", key, "-out", request], check=True, capture_output=True)
    subprocess.run([openssl, "x509", "-req", "-in", request, "-signkey", key,
                    "-not_before", "20000101000000Z", "-not_after", "20000102000000Z",
                    "-out", cert], check=True, capture_output=True)
    need(subprocess.run([openssl, "x509", "-in", cert, "-checkend", "0", "-noout"],
                        capture_output=True).returncode == 1, "The test certificate has not expired")
    return cert, key


def exercise(program, work, openssl, trusted):
    maker, forger = Key(b"fixture"), Key(b"different signer")
    with running() as start:
        def run(name, expect, proxy=None):
            folder = work / name
            folder.mkdir()
            env = {key: value for key, value in os.environ.items() if not key.upper().endswith("_PROXY")}
            env.update(USERPROFILE=str(folder), LOCALAPPDATA=str(folder), APPDATA=str(folder),
                       BATTLEPLAN_CACHE=str(folder / "cache"), BATTLEPLAN_TEST_UPDATE_FEED=start.url(),
                       BATTLEPLAN_TEST_UPDATE_KEY=wrapped(maker.text()), NO_PROXY=LOOP)
            if proxy:
                env["HTTPS_PROXY"] = proxy
            start.seen.clear()
            result = subprocess.run([program, "updates", folder, "check", "download", "install", "state"],
                                    cwd=folder, env=env, timeout=120, capture_output=True)
            output = (result.stdout + result.stderr).decode("utf-8", "replace")
            installed = "host: install" in output
            need(result.returncode == 0 and FEED in start.seen and expect in output and
                 installed == (expect == "host: install"), f"{name} expected {expect}\n{output[-3000:]}")
            print(f"PASS {name}: {expect}", flush=True)

        def packages(origin, proxy=None):
            base = "https://" + TARGET if proxy else origin.url()
            prefix = "tls" if proxy else "direct"
            for name, signer, package, expect in (
                ("signed", maker, PACKAGE, "host: install"),
                ("changed", maker, b"x" + PACKAGE[1:], "SHA-256"),
                ("wrong-key", forger, PACKAGE, "signature verification"),
                ("origin", maker, None, "it answered HTTP 502"),
            ):
                origin.seen.clear()
                if proxy:
                    proxy.seen.clear()
                origin.answers = {FEED: (200 if package else 502, feed(base, signer), None),
                                  "/package": (200, package, None)}
                run(f"{prefix}-{name}", expect, proxy.url() if proxy else None)
                expected = [FEED, "/package"] if package else [FEED]
                need(origin.seen == expected, f"Unexpected origin requests {origin.seen}")
                if proxy:
                    need(proxy.seen == [TARGET] * len(expected), f"Unexpected tunnels {proxy.seen}")

        packages(start)
        start.answers = {FEED: (302, b"", "https://" + TARGET + FEED)}
        with socket.socket() as closed:
            closed.bind((LOOP, 0))
            run("refused", "no connection could be made", f"https://{LOOP}:{closed.getsockname()[1]}")
        with running(expired_pair(openssl, work)) as invalid:
            run("expired-untrusted", "the secure connection to the proxy failed", invalid.url())
            need(invalid.attempts and not invalid.seen, "The proxy did not reject TLS before CONNECT")
        for kind, pair in [("http", None), ("tls", trusted)]:
            if kind == "tls" and not pair:
                print("UNTESTED trusted TLS proxy and tunnel. Supply disposable VM certificates.")
                continue
            with running(pair) as proxy:
                for code in (407, 502):
                    proxy.refusal = code
                    proxy.seen.clear()
                    run(f"{kind}-proxy-{code}", f"the proxy answered {code}", proxy.url())
                    need(proxy.seen and set(proxy.seen) == {TARGET}, f"Unexpected CONNECT {proxy.seen}")
                if pair:
                    with running(pair) as origin:
                        proxy.origin = origin.server_address
                        packages(origin, proxy)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("program", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--openssl", default=shutil.which("openssl"))
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--local-only", action="store_true", help="Run cases needing no trusted local test certificate")
    mode.add_argument("--trusted-cert", type=Path)
    parser.add_argument("--trusted-key", type=Path)
    args = parser.parse_args()
    need(os.name == "nt" and args.openssl, "Use Windows with OpenSSL 3.5 or later, pass --openssl if needed")
    need(bool(args.trusted_cert) == bool(args.trusted_key), "Provide both test certificate paths")
    work = args.out.resolve()
    work.mkdir(parents=True)
    trusted = (args.trusted_cert, args.trusted_key) if args.trusted_cert else None
    exercise(args.program.resolve(), work, args.openssl, trusted)


if __name__ == "__main__":
    main()
