"""python compare.py RUST OURS: compares the answers of both sides to one case, line by line, by hour and table. For each table that
differs it shows the first lines that do. Ends with 1 when something differs or Rust said nothing."""
import collections, sys


def read(path):
    rows, last = collections.OrderedDict(), None
    seen = collections.Counter()
    for line in open(path, encoding='utf-8', errors='replace'):
        line = line.rstrip('\n')
        if line.startswith('  '):
            rows[last].append(line)
            continue
        words = line.split(' ')
        key = ' '.join(words[:3] if words[0] == 'all' else words[:2])
        seen[key] += 1
        last = f'{key} #{seen[key]}'
        rows[last] = [line]
    return rows


rust, ours = read(sys.argv[1]), read(sys.argv[2])
count = collections.Counter(key.split(' ')[-2] for key in rust)
bad = collections.OrderedDict()
for key in list(rust) + [key for key in ours if key not in rust]:
    if rust.get(key) != ours.get(key):
        bad.setdefault(key.split(' ')[-2], []).append(key)
print(f"{len(rust)} answers of Rust, {len(ours)} of ours, {sum(map(len, bad.values()))} differ; " + ' '.join(f'{name}:{n}' for name, n in count.items()))
for name, keys in bad.items():
    print(f'-- {name}: {len(keys)} differ, first {keys[0]}')
    a, b = rust.get(keys[0]), ours.get(keys[0])
    if a is None or b is None:
        print('   rust', a and a[0], '\n   ours', b and b[0])
        continue
    n = 0
    for x in range(max(len(a), len(b))):
        l, m = a[x] if x < len(a) else None, b[x] if x < len(b) else None
        if l != m:
            print('   rust', l, '\n   ours', m)
            n += 1
            if n > 6:
                break
sys.exit(1 if bad or not rust else 0)
