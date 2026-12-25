"""logs.py RUNS SCENE ..: the two logs of a scene line by line"""
import pathlib,re,sys,difflib
runs=pathlib.Path(sys.argv[1])
for s in sys.argv[2:]:
    t=[]
    for k in('rust','ours'):
        x=(runs/f'out-{s}-{k}'/'log.txt').read_text(encoding='utf-8',errors='replace')
        x=re.sub(r'run-\d+-\d+','RUN',x); t.append(x.replace('too late: ','').splitlines())
    d=[l for l in difflib.unified_diff(*t,'rust','ours',lineterm='',n=0)]
    print('####',s,len(d)); print('\n'.join(l[:700] for l in d))
