"""Check a stationary site source tree with a trusted CLI. Emit counts only.

Exit 0 means no static blockers were detected, 1 means blockers remain and
2 means the scan was incomplete. Application behaviour is never verified here.
"""

import argparse
import json
from pathlib import Path
import re
import stat
import subprocess


# These are migration leads, not a parser. Comments can match and indirect
# calls can be missed. Count a family at most once per source or view.
SERVICES = {
    "identity": r"@(?:is_signed_in|sign_in|sign_out|auth|user|current_user|session|oauth|require_auth|csrf_token)\b",
    "database": r"(?:@|->)(?:db|query|table|sql|model|find|save|insert|upsert|where|select|migrate|transaction)\b",
    "live": r"@(?:live|component|bind|emit|live_component)\b|\s(?:live-[\w-]+|on-(?:click|submit|input|drop|change))\s*=",
    "jobs": r"@(?:job|queue|schedule|worker|cron|dispatch|every)\b",
    "mail": r"@(?:mail|send_mail|send_email)\b",
    "cache": r"@(?:cache|cached|app_cache|redis|forget_cached)\b",
    "outboundHttp": r"@(?:http|http_get|http_post|fetch|webhook)\b",
    "uploads": r"@(?:storage|upload|file_upload|store_file)\b|\slive-upload\b",
}
VIEW = re.compile(r"(?<![\w@])@(?:\w+\s*\(|[({]|bind\b)|\$[a-zA-Z_]\w*|\slive-[\w-]+\b")


def metadata(path):
    info = path.lstat()
    if (stat.S_ISLNK(info.st_mode) or
            getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise ValueError
    return info


def checked_path(path):
    path = path.absolute()
    for parent in reversed(path.parents):
        metadata(parent)
    metadata(path)
    return path.resolve(strict=True)


def sources(root):
    # Preflight the complete tree before the CLI can open an import or manifest.
    pending = [root]
    while pending:
        for path in pending.pop().iterdir():
            info = metadata(path)
            if stat.S_ISDIR(info.st_mode):
                pending.append(path)
            elif not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                raise ValueError
            elif path.name.lower().endswith((".kscript", ".html", ".ks.xml")):
                yield path


def accepted(cli, source):
    run = subprocess.run(
        [cli, "check", source, "--json"], cwd=cli.parent, env={},
        stdin=subprocess.DEVNULL, capture_output=True, timeout=15,
    )
    reply = json.loads(run.stdout)
    if run.stderr or not isinstance(reply, dict) or reply.get("schemaVersion") != 1:
        raise ValueError
    if run.returncode == 0 and reply == {"schemaVersion": 1, "result": {"diagnostics": []}}:
        return True
    errors = reply.get("diagnostics")
    if (run.returncode == 3 and "result" not in reply and isinstance(errors, list)
            and errors and all(isinstance(e, dict) and isinstance(e.get("code"), str)
                               and e["code"].startswith("KS_") for e in errors)):
        return False
    raise ValueError


def inventory(root, cli):
    root, cli = checked_path(root), checked_path(cli)
    if (cli.is_relative_to(root) or not cli.is_file() or not root.is_dir()
            or cli.suffix.lower() in {".bat", ".cmd"}):
        raise ValueError
    scripts = rejected = views = legacy = 0
    hints = dict.fromkeys(SERVICES, 0)
    for path in sorted(sources(root)):
        text = path.read_text(encoding="utf-8")
        if path.suffix.lower() == ".kscript":
            scripts += 1
            rejected += not accepted(cli, path)
        else:
            views += 1
            legacy += path.suffix.lower() == ".xml" or bool(VIEW.search(text))
        for family, pattern in SERVICES.items():
            hints[family] += bool(re.search(pattern, text))
    if not scripts:
        raise ValueError
    return {
        "scripts": scripts, "accepted": scripts - rejected, "rejected": rejected,
        "views": views, "legacyViews": legacy, "serviceHints": hints,
        "staticBlockers": bool(rejected or legacy or any(hints.values())),
        "behaviourParity": "unverified",
    }


class PrivateParser(argparse.ArgumentParser):
    def error(self, message):
        # argparse normally repeats unexpected arguments, including source paths.
        self.exit(2, '{"error": "invalid arguments"}\n')


def main(argv=None):
    parser = PrivateParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--kscript", required=True, type=Path, help="Trusted KScript binary outside the site")
    parser.add_argument("site", type=Path)
    args = parser.parse_args(argv)
    try:
        report = inventory(args.site, args.kscript)
    except (OSError, ValueError, subprocess.SubprocessError, RecursionError):
        print(json.dumps({"error": "incomplete site check"}))
        return 2
    print(json.dumps(report, sort_keys=True))
    return int(report["staticBlockers"])


if __name__ == "__main__":
    raise SystemExit(main())
