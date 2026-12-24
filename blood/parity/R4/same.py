"""Compares what `parity_r3 digests` says of a recording and of the treated one:   python blood/parity/R4/same.py A B

Left out of both is what a treatment leaves out: derived tables, the recorder's own columns, and how the file names and cuts things."""
import re, sys
def lines(path):
    out = []
    for l in open(path, encoding='utf-8', errors='replace'):
        l = l.rstrip('\n')
        if re.match(r'(file|named) ', l) or ' column Read ' in l or ' column Slot ' in l: continue
        m = re.match(r'run \d+ (form|carry) (\S+)', l)
        if m and not m[2].startswith('recorder.reads'): continue
        if l.startswith('form '): continue
        l = re.sub(r' epochs \d+', '', l); l = re.sub(r' tables \d+ ', ' ', l)
        if ' declared ' in l: l = re.sub(r'truncatable \w+', '', l); l = l.replace(' Read:Number:Hourly', '').replace(' Slot:Number:Rare', '')
        out.append(l)
    return out
a, b = lines(sys.argv[1]), lines(sys.argv[2])
sa, sb = set(a), set(b)
print(len(a), 'and', len(b), 'lines;', sum(' column ' in l for l in a), 'columns;', len(sa - sb), 'only in the first,', len(sb - sa), 'only in the second')
for l in [x for x in a if x not in sb][:5]: print('<', l[:220])
for l in [x for x in b if x not in sa][:5]: print('>', l[:220])
sys.exit(a != b)
