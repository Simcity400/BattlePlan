"""What both sides of `sites` are asked: inputs.py OUT writes OUT/keys.txt, every key of the Rust table, and OUT/plan.txt,
40 bytes to change: which section, which place in it, which bits. The same each time."""
import pathlib, random, re, sys
out = pathlib.Path(sys.argv[1]); rust = pathlib.Path(__file__).parents[4] / 'crates/engine-sites/src/generated.rs'
(out / 'keys.txt').write_text(''.join(f'{key}\n' for key in re.findall(r'Key \{ rva: 0x([0-9a-f]+)', rust.read_text(encoding='utf8'))), newline='\n')
r = random.Random(20261224)
(out / 'plan.txt').write_text(''.join('%x %x %x\n' % (r.choice([0, 0, 0, 1, 1, 2, 3]), r.randrange(1 << 40), r.choice([1, 2, 0x10, 0x80, 0xff])) for _ in range(40)), newline='\n')
