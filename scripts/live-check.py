"""Run one real URL through the CLI. Store receipts and artifacts only in /tmp."""

import argparse
import json
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlsplit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("adapter", choices=["bilibili-manga", "manhuagui", "wnacg", "hitomi", "copymanga"])
    parser.add_argument("url")
    parser.add_argument("--pages", type=int, default=1)
    args = parser.parse_args()
    url = urlsplit(args.url)
    if url.scheme != "https" or url.username or url.password or url.query or url.fragment or args.pages < 1:
        parser.error("Provide an HTTPS work or chapter URL without credentials, query or fragment and a positive page limit")
    root = Path(tempfile.mkdtemp(dir="/tmp", prefix=f"xxx-comic-{args.adapter}-"))
    report = {"adapter": args.adapter, "source": args.url, "limit": args.pages, "stages": {}}
    stages = report["stages"]
    path = root / "report.json"
    print(path, flush=True)

    def save():
        path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")

    def run(stage, *params):
        command = [str(args.cli.resolve()), *map(str, params), "--json"]
        result = subprocess.run(command, capture_output=True, text=True, check=False)
        data = json.loads(result.stdout)
        stages[stage] = {"command": command, "exit": result.returncode, "result": data}
        save()
        return result.returncode == 0

    source = ["--adapter", args.adapter, "--url", args.url]
    for operation in ("discover", "info", "chapters"):
        run(operation, operation, *source)
    ok = run("download", "download", *source, "--network", "--max-pages", args.pages, "--output", root)
    manifest = root / "manifest.json"
    if ok:
        ok = run("verify", "verify", "--manifest", manifest)
    if ok:
        for fmt in ("cbz", "epub", "pdf"):
            run("export-" + fmt, "export", "--manifest", manifest, "--format", fmt,
                "--output", root / ("sample." + fmt))
    for stage in ("verify", "export-cbz", "export-epub", "export-pdf"):
        stages.setdefault(stage, {"skipped": "Requires a successful download and valid manifest"})
    report["success"] = all(stage.get("exit") == 0 for stage in stages.values())
    save()
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
