"""Exercise the stdio server through both launchers, using the A6 recordings and reply judge."""

import argparse
import base64
from copy import deepcopy
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import time
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent / "A6"))
from compare import GROUPS, RECORDINGS, Run, Server, arguments_for_windows, envelope, examples, local
from judge import compare, first


INFO = "io.modelcontextprotocol/serverInfo"
META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def request(ident, method, **params):
    return {"jsonrpc": "2.0", "id": ident, "method": method, "params": {"_meta": META, **params}}


def call(ident, name, arguments, token=None):
    packet = request(ident, "tools/call", name=name, arguments=arguments)
    if token is not None:
        packet["params"]["_meta"] = dict(META, progressToken=token)
    return packet


def packet(*messages):
    return b"".join(json.dumps(message).encode() + b"\n" for message in messages)


def send(server, *messages):
    server.process.stdin.write(packet(*messages))
    server.process.stdin.flush()


def default_tools(run):
    # No group selection, a notification between calls and a last line without a newline.
    data = packet(request(1, "tools/list"), {"method": "notifications/initialized"},
                  call(2, "dev_features", {}), call(3, "session_list", {}))
    result = subprocess.run([*run.cli, "mcp"], cwd=run.root, env=run.env, input=data.rstrip(),
                            capture_output=True, timeout=run.remaining(), check=True)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    assert [r["id"] for r in replies] == [1, 2, 3]
    assert all(reply["error"]["code"] == -32602 for reply in replies[1:])
    run.keep("default tools", replies)
    run.keep("default stderr", result.stderr.decode())


def exercise_tools(run, args):
    names = run.begin(GROUPS)
    assert run.replies["mcp initialize"]["error"]["code"] == -32022
    assert run.server.ask("mcp ping", "ping", {})["error"]["code"] == -32601
    run.server.process.stdin.write(b"{broken\n")
    run.server.process.stdin.flush()
    error = run.server.receive()
    assert error["id"] is None and error["error"]["code"] == -32700
    run.keep("malformed", error)
    send(run.server, request("old", "tools/list", _meta={**META, "io.modelcontextprotocol/protocolVersion": "2025-03-26"}))
    error = run.server.receive()
    assert error["id"] == "old" and error["error"]["code"] == -32022
    run.keep("old protocol", error)
    assert len(names) == len(set(names)) and set(names) == {command.replace(" ", "_") for command in args}
    tools = run.replies["mcp tools/list"]["result"]["tools"]
    for tool in tools:
        name = tool["name"]
        schema = tool["inputSchema"]
        assert "noSettle" not in schema["properties"]
        # Check argument rejection before dispatch, including commands with side effects.
        reply = run.call("unknown " + name, name, {"unknown": True})
        assert reply["result"]["isError"] and envelope(reply)["error"]["code"] == "args.unknown"
        if schema.get("required"):
            reply = run.call("missing " + name, name, {})
            assert reply["result"]["isError"]
    run.call("wrong shape", "data_read", ["x"])
    run.call("unknown tool", "recording_branche", {})
    run.call("typed", "data_read", {"limit": True})


def interleaved(run, args):
    # A cancelled numeric id must not cancel the concurrent string id. A second process
    # uses the same id in its own group with the same profile.
    peer = SimpleNamespace(root=run.root / "peer", cli=run.cli, env=run.env, data_args=run.data_args, remaining=run.remaining,
                           deadline=run.deadline, keep=lambda key, *args: run.keep("second " + key, *args))
    peer.root.mkdir()
    other = Server(peer, "data")
    try:
        values = arguments_for_windows(args["data read"], run.root)
        cancelled = dict(values, **{"from": values["hour"], "to": values["hour"] + 1})
        del cancelled["hour"]
        send(run.server, call(70, "data_read", cancelled),
             {"method": "notifications/cancelled", "params": {"requestId": 70}},
             call("70", "data_read", values, "reading"), request("next", "server/discover"))
        send(other, call(70, "data_read", values, 0), call("hidden", "library_list", {}))
        for server, expected in ((run.server, ["70", "next"]), (other, [70, "hidden"])):
            answers, progress = {}, []
            while len(answers) != len(expected):
                reply = server.receive()
                if "id" in reply:
                    ident = reply["id"]
                    assert ident in expected and ident not in answers, reply
                    answers[ident] = reply
                else:
                    assert reply["method"] == "notifications/progress" and expected[0] not in answers
                    progress.append(reply)
            assert envelope(answers[expected[0]])["ok"]
            # Both readers report an hour when starting it, including hour zero.
            assert [p["params"]["progress"] for p in progress] == [0], progress
            assert progress[0]["params"]["total"] == 1
            assert progress[0]["params"]["progressToken"] == ("reading" if server is run.server else 0)
            run.keep("client " + expected[1], [*progress, *(answers[i] for i in expected)])
    finally:
        other.close()
    assert other.inbox.get_nowait() is None


def exercise(run, fixture):
    path = run.root / "library" / fixture.name
    shutil.copyfile(fixture, path)
    args = examples(run.root, str(path), RECORDINGS["fixture8"])
    default_tools(run)
    exercise_tools(run, args)
    interleaved(run, args)
    run.call("warm", "data read", args["data read"])
    export = args["data export"]
    output = Path(export["out"])
    assert not output.exists()
    result = run.call("export", "data export", export)
    written = output.read_bytes()
    assert len(written) == envelope(result)["result"]["bytes"]
    run.keep("csv", written.decode())
    assert run.call("overwrite", "data export", export)["result"]["isError"]
    assert output.read_bytes() == written
    assert path.read_bytes() == fixture.read_bytes()


def session(run, fixture):
    args = examples(run.root, str(fixture), RECORDINGS["fixture8"])
    run.begin("session,app")
    started = envelope(run.call("start", "session start", args["session start"]))
    assert started["ok"], started
    ident = started["result"]["id"]
    assert ident == args["session start"]["id"]
    folder = run.root / "agent" / "sessions" / ident
    assert folder.is_dir()
    reply = run.call("shot", "app shot", dict(args["app shot"], session=ident, inline=True))
    shot = envelope(reply)
    assert shot["ok"] and shot["session"] == ident and "png" not in shot["result"], shot
    text, image = reply["result"]["content"]
    assert text["type"] == "text" and image["type"] == "image" and image["mimeType"] == "image/png"
    png = base64.b64decode(image["data"], validate=True)
    saved = folder / "out" / "shot-0001.png"
    assert png == saved.read_bytes() and len(png) == shot["result"]["bytes"]
    assert png.startswith(b"\x89PNG\r\n\x1a\n") and list(struct.unpack(">II", png[16:24])) == shot["result"]["size"]
    # Compare what the transport owes. Start time, program build and rendered pixels
    # belong to each app. The raw replies and both PNGs stay in answers.jsonl.
    details = run.replies["mcp start"]["result"]["content"][0]["text"]["result"]
    assert details["started"] and details["build"]
    del details["started"], details["build"]
    content = run.replies["mcp shot"]["result"]["content"]
    content[0]["text"]["result"]["bytes"] = "<PNG length>"
    content[1]["data"] = "<saved PNG>"
    return folder


def check_build(value, version):
    # Compare the complete server identity on every frame. The two executables have
    # distinct release numbers, each of which must match its own discover response.
    if isinstance(value, list):
        for item in value:
            check_build(item, version)
    elif isinstance(value, dict) and "result" in value:
        info = value["result"]["_meta"][INFO]
        assert info["version"] == version and version
        info["version"] = "<server version>"


def planted(replies):
    tools = replies["mcp tools/list"]["result"]["tools"]
    wrong = deepcopy(tools)
    wrong[0]["annotations"]["readOnlyHint"] = not wrong[0]["annotations"]["readOnlyHint"]
    schema = next(tool["inputSchema"] for tool in tools if tool["name"] == "data_read")
    client = replies["client next"]
    error = replies["mcp unknown data_read"]["result"]["content"][0]["text"]["error"]
    changes = [(tools, wrong), (tools, tools[:-1]), (schema, dict(schema, required=[])),
               (client, client[1:]), (client, client + [{"id": 70}]),
               (client[-2], dict(client[-2], id=70)), (error, dict(error, code="args.missing")),
               (client[0]["params"], dict(client[0]["params"], progressToken=0)),
               (replies["malformed"]["error"], {"code": -32600}),
               (replies["csv"], replies["csv"][:-1])]
    assert all(first(left, right) for left, right in changes)
    return len(changes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("rust", "ours", "fixture", "work"):
        parser.add_argument(name, type=lambda text: local(Path(text)))
    parser.add_argument("--session", action="store_true", help="check inline PNGs and session cleanup on EOF")
    parser.add_argument("--profile", type=Path)
    options = parser.parse_args()
    options.lane = "session" if options.session else "offline"
    deadline = time.monotonic() + 120
    results = []
    for side, program in (("rust", options.rust), ("ours", options.ours)):
        run = Run(options, side, program, options.work.resolve(), deadline)
        try:
            if options.session:
                folder = session(run, options.fixture)
            else:
                exercise(run, options.fixture)
        finally:
            if run.server:
                run.server.close()
        assert run.server.inbox.get_nowait() is None
        assert run.replies["mcp exit"]["exit"] == 0
        if options.session:
            assert not folder.exists(), f"session folder left after EOF: {folder}"
        version = run.replies["mcp discover"]["result"]["_meta"][INFO]["version"]
        print(side, "server version", version)
        for reply in run.replies.values():
            check_build(reply, version)
        results.append(run.replies)
    differences = compare(*results)
    if not options.session:
        print(planted(results[0]), "planted differences detected")
    print(len(results[0]), "cases,", len(differences), "differences")
    for row in differences:
        print(*row)
    return int(bool(differences))


if __name__ == "__main__":
    raise SystemExit(main())
