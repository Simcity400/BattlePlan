"""Asks x7 to fetch from a server on this computer: python fetch.py PROGRAM

The server answers whole, in pieces, with an error, with a detour, with a detour that is not allowed, and with less than it
promised. What x7 must say follows from what the server sent."""
import http.server
from pathlib import Path
import subprocess
import sys
import threading

CONTENT = bytes((i * 7 + i // 256) & 255 for i in range(200_000))


def summed(content):
    value = 0
    for byte in content:
        value = (value * 31 + byte) & 0xFFFFFFFF
    return f"{len(content)} bytes, sum {value}"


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
        elif self.path == "/short":
            self.send_response(200), self.send_header("Content-Length", "5000"), self.end_headers(), self.wfile.write(CONTENT[:1000])
            self.close_connection = True
        elif self.path == "/empty":
            self.send_response(200), self.send_header("Content-Length", "0"), self.end_headers()

    def log_message(self, *_):
        pass


def main(program):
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
    ]
    differ = 0
    for address, wanted in cases:
        said = subprocess.run([program, "fetch", address], capture_output=True, text=True, timeout=60).stdout.splitlines()
        if wanted == ["unreachable"]:
            said = [line.split(":")[0] for line in said]
        shown = address.replace(base, "")
        if "short" in address and said[-1:] and said[-1].split(" ")[0].isdigit():
            # How much of a broken answer still counts is up to the system; that it is broken is not.
            said, wanted = said[:-1], wanted[:-1]
        if said != wanted:
            differ += 1
            print(f"{shown}\n  wanted {wanted}\n  said   {said}")
    if any(agent != "x7-test/1" or accept != "application/json" for _, agent, accept in Server.heard):
        differ += 1
        print("the server was told something else than asked:", Server.heard)
    print(f"fetch: {len(cases)} addresses, {differ} differ")
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
