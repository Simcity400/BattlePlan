"""passed.py OURS.log RUST.log [OURS2 RUST2 ..]: a new hour in an open window, ours whole (reading and writing) and Rust, medians by window and step; how many hours were slower than Rust's."""
import collections,re,statistics as s,sys
from pathlib import Path
def ours(p): return {m[1]:int(m[2])/1000 for m in re.finditer(r'^(\S+-\w\d\d) \w+: \d+ lines, (\d+) us',Path(p).read_text('utf-8','replace'),re.M)}
def rust(p): return {m[1]:float(m[2]) for m in re.finditer(r'^(\S+-\w\d\d) .*composed in ([\d.]+) ms',Path(p).read_text('utf-8','replace'),re.M)}
for a,b in zip(sys.argv[1::2],sys.argv[2::2]):
    o,r=ours(a),rust(b); rows=collections.defaultdict(list)
    for k in o:
        if k in r and '-w' not in k: rows[k[:-2]].append((o[k],r[k])); rows['ALL'].append((o[k],r[k]))
    for k,v in rows.items(): print(f"{k:12} {len(v):3}  ours {s.median(x for x,_ in v):7.2f} (most {max(x for x,_ in v):7.2f})  Rust {s.median(y for _,y in v):7.2f} (least {min(y for _,y in v):7.2f})  {s.median(y/x for x,y in v):5.1f} times  slower {sum(x>=y for x,y in v)}")
