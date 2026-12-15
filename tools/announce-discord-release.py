"""Post a published BattlePlan changelog to Discord without rereading source commits."""

import argparse
import json
import os
import re
import urllib.error
import urllib.request
from pathlib import Path

REPO = "https://github.com/Simcity400/BattlePlan"
COLORS = {"nightly": 0x2ECC71, "stable": 0x42474F}


def plain(value, limit):
    text = " ".join(str(value).split())
    if len(text) > limit:
        text = text[:limit - 1].rstrip() + "…"
    text = text.replace("@", "@\u200b")
    return re.sub(r"([\\\x60*_{}\[\]()<>~|#])", r"\\\1", text)


def payload_for(channel, tag, notes):
    version = notes["version"]
    if not isinstance(version, str) or not re.fullmatch(r"[0-9][0-9A-Za-z.+-]{0,79}", version) or tag != f"v{version}":
        raise ValueError("Release tag and notes version do not match.")
    url = f"{REPO}/releases/tag/{tag}"
    lines = [f"A new BattlePlan {channel} release is available.", ""]
    highlights = notes.get("highlights")
    pulls = notes.get("pulls") or []
    if highlights:
        lines.append("### What changed")
        for item in highlights[:6]:
            lines.append(f"- **{plain(item['label'], 64)}.** {plain(item['detail'], 270)}")
    elif pulls:
        lines.append("### What changed")
        for pull in pulls[:7]:
            number = int(pull["number"])
            lines.append(f"- [{plain(pull['title'], 160)}]({REPO}/pull/{number})")
    elif notes.get("changes"):
        lines.append("See the full changelog for changes in this release.")
    else:
        lines.append("No changes since the previous release." if notes.get("since") else "First release on this channel.")
    lines.extend(["", f"[Full changelog and downloads]({url})"])
    return {
        "username": "BattlePlan GitHub",
        "allowed_mentions": {"parse": [], "replied_user": False},
        "embeds": [{
            "title": f"BattlePlan {channel.capitalize()} {tag}",
            "url": url,
            "description": "\n".join(lines),
            "color": COLORS[channel],
            "footer": {"text": tag},
        }],
    }


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("channel", choices=COLORS)
    parser.add_argument("tag")
    parser.add_argument("notes", type=Path)
    args = parser.parse_args()
    url = os.environ.get("DISCORD_RELEASES_WEBHOOK_URL", "")
    if not re.fullmatch(r"https://discord\.com/api/webhooks/[0-9]+/[A-Za-z0-9_-]+", url):
        raise SystemExit("Missing or invalid Discord releases webhook secret.")
    try:
        payload = payload_for(args.channel, args.tag, json.loads(args.notes.read_text(encoding="utf-8")))
    except (OSError, KeyError, TypeError, ValueError):
        raise SystemExit("Invalid published release notes.") from None
    request = urllib.request.Request(
        url + "?wait=true",
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json", "User-Agent": "BattlePlan Discord releases"},
        method="POST",
    )
    try:
        with urllib.request.build_opener(NoRedirect()).open(request, timeout=15):
            pass
    except urllib.error.HTTPError as error:
        raise SystemExit(f"Discord rejected the release card (HTTP {error.code}).") from None
    except (OSError, ValueError):
        raise SystemExit("Could not confirm Discord release-card delivery.") from None


if __name__ == "__main__":
    main()
