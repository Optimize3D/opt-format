"""Collect the license texts of the exact Cargo graph for a CLI archive."""
from pathlib import Path
import json
import subprocess
import sys

metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--format-version","1"]))
output=[]
for entry in sorted(metadata['packages'], key=lambda x:(x["name"], x["version"])):
    if entry['id']==metadata["resolve"]["root"]:
        continue
    name=entry["name"]
    root=Path(entry["manifest_path"]).parent
    assert entry['source'].startswith("registry+https://github.com/rust-lang/crates.io-index")
    output.append(f"\n--- {name} {entry['version']} • {entry['license']} ---\n")
    eligible=["license","licence","copying","notice","copyright","authors"]
    legal=sorted(x for x in root.iterdir() if x.is_file() and x.name.lower().startswith(tuple(eligible)))
    if name=="zstd-sys":
        legal+=[root/"zstd/LICENSE",root/"zstd/COPYING"]
        # Embedded third-party notices originating in the compression library.
        for f in sorted((root/"zstd/lib").rglob("*")):
            if f.suffix not in (".c",".h",".S"): continue
            top=f.read_text(encoding="utf-8", errors="replace").lstrip()
            if top.startswith("/*") and "*/" in top:
                notice=top.split("*/",1)[0]+"*/"
                if "copyright" in notice.lower() and notice not in output:
                    output.append(notice)
    if not legal and name in ("crc32c","r-efi"):
        output.append("Apache-2.0 option • see accompanying LICENSE")
        output.append("Authors: "+", ".join(entry["authors"]))
    elif not legal:
        raise RuntimeError("Check license of "+name)
    for f in legal:
        output.append(f.relative_to(root).as_posix())
        output.append(f.read_text(encoding="utf-8",errors="replace").strip())
text="\n".join(output)
if any(x in text for x in (str(Path.home()),str(Path.cwd()))):
    raise ValueError("Build path in notices")
Path(sys.argv[1]).write_text(text+"\n",encoding="utf-8")
