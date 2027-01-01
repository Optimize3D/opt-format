"""Package the standalone CLI for the current host. No local data is copied."""
import hashlib
from pathlib import Path
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import zipfile

system = {"Darwin":"macos","Windows":"windows","Linux":"linux"}[platform.system()]
cpu = {"arm64":"arm64","aarch64":"arm64","x86_64":"x64","amd64":"x64"}[platform.machine().lower()]
tool = "opt.exe" if system=="windows" else "opt"
version = subprocess.check_output(["target/release/"+tool,"--version"],text=True).split()[1]
name = "opt-v"+version+"-"+system+"-"+cpu
out = Path("dist")
out.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)/name
    folder.mkdir()
    binary = folder/tool
    shutil.copy2(Path("target/release")/tool, binary)
    b=binary.read_bytes()
    banned=[str(Path.cwd()),str(Path.home()),"/Users/","/home/runner","/home/linuxbrew","/private/" + "var/"+str(chr(116)),"/Volumes/","/opt/hostedtoolcache/"]
    for token in banned:
        for encoding in ("utf-8","utf-16le"):
            if token.encode(encoding) in b:
                raise ValueError("Local path in release executable. Remap build directories.")
    for f in ("LICENSE","NOTICE","README.md","README.ko.md","DEPENDENCIES.md"):
        shutil.copyfile(f,folder/f)
    subprocess.run([sys.executable,"tools/notices.py",folder/"THIRD-PARTY.txt"],check=True)
    with zipfile.ZipFile(out/(name+".zip"),"w",compression=zipfile.ZIP_DEFLATED) as z:
        for p in sorted(folder.iterdir()):
            z.write(p, name+"/"+p.name)
    print(name,hashlib.sha256((out/(name+".zip")).read_bytes()).hexdigest())
