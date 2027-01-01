"""Audit the public source and download set from a fresh checkout."""
import hashlib
import json
from pathlib import Path
import re
import subprocess


def run(*cmd):
    return subprocess.check_output(cmd)


def check(condition, message):
    if not condition:
        raise ValueError(message)


snapshots = {
    "samples/sculpture-base.png": "3987ca8b39ee467bbf4beb988ddc537b7c45fffec198c788ae0306559d5693c1",
    "samples/sculpture-front.png": "7e0b58db4e487f876571b6e5c5f4769bb6929716bb27df0db814bb4b3b7da348",
    "samples/sculpture-side.png": "30ff40843a961df68a73b11a5db137a4ff879f5fb4f046e9a4cde47a3bc0445f",
}


def review(path, b):
    if path in snapshots:
        check(hashlib.sha256(b).hexdigest() == snapshots[path], path)
        return
    if path == 'samples/rtc360-campus.opt':
        check(hashlib.sha256(b).hexdigest() == compact['fileSha256'], "campus vector changed")
        return
    check(len(b) < 600_000 and b'\0' not in b, path)
    raw = b.decode('utf8')
    if path == '.gitignore':
        raw = '\n'.join(l for l in raw.splitlines() if not l.startswith('*.rs'))
    if path == 'tools/inspect_release.py':
        raw = '\n'.join(l for l in raw.splitlines() if 're.search(' not in l)
    check(not re.search(r'(?i)\b(?:gh[pousr]_|github_pat_|AKIA|ASIA)[\w-]{14,}|-----BEGIN [A-Z ]*PRIVATE KEY-----',raw), path)
    check(not re.search(r'(?i)(?:/Users/|/Volumes/)[a-z0-9_.%+-]+|\b[A-Z]:\\Users\\[\w-]+|/private/var/[^| \n]+|/sdcard/[\w.-]+|file://[a-z/]|\.rs[23]\b',raw),path)
    check(not re.search(r'(?i)\b(?:\w+[-.])+\w+@\w+[.]\w+\b',raw),path)
    if path.endswith('.json'):
        json.loads(raw)
    if path.endswith('.md'):
        for link in re.findall(r'\]\(([^()\n]+)\)',raw):
            if link.startswith(('https://','http://','#')): continue
            target=(Path(path).parent/link.partition('#')[0]).resolve()
            check(target.is_relative_to(Path.cwd()) and target.exists(),path+' broken link '+link)


compact=json.loads(Path('samples/rtc360-campus.json').read_text(encoding='utf8'))
large=json.loads(Path('samples/campus-surface.json').read_text(encoding='utf8'))
files=run('git','ls-files','-z').decode().strip('\x00').split('\x00')
check(set(files)==set(Path('DISTRIBUTION.txt').read_text().splitlines()),'review file list')
for f in files:
    path=Path(f)
    check(not path.is_symlink() and path.is_file(),f)
    review(f,path.read_bytes())
assert set(x for x in files if x.endswith('.opt'))=={'samples/rtc360-campus.opt'}
assert len(Path('samples/SHA256SUMS').read_text().splitlines())==2
assert [k.split('  ')[0]for k in Path('samples/SHA256SUMS').read_text().splitlines()]==[large['fileSha256'],compact['fileSha256']]
assert large["stationCounts"]==[int(x) for x in large["stationCounts"]]
assert len(large["stationCounts"])==6 and sum(large["stationCounts"])==large["pointCount"]
assert json.load(open("benchmarks/scale.json"))['pointsPerTile']==large["pointCount"]
print(len(files),"paths audited; exactly one OPT test vector")
