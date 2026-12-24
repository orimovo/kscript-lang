"""Copy the instrumented executables cargo names on stdin, so a later build with
other features does not replace them. binaries.py DIR LIST"""
import json
import pathlib
import shutil
import sys

folder, listing = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
folder.mkdir(parents=True, exist_ok=True)
names = set()
for line in sys.stdin:
    if not line.startswith("{"):
        continue
    data = json.loads(line)
    if data.get("reason") != "compiler-artifact" or not data.get("executable"):
        continue
    if data["target"]["name"] not in ("kscript", "kscript-fmt", "kscript-css", "kscript-meter", "kscript_meter", "it"):
        continue
    kind = "unit" if data["profile"]["test"] else "cli"
    dest = folder / f"{kind}-{data['target']['name']}"
    shutil.copy2(data["executable"], dest)
    names.add(str(dest))
listing.write_text("\n".join(sorted(names)) + "\n")
print(sorted(names))
