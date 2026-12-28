"""pair.py A.exe B.exe ROUNDS ROOM ..: both programs in turn over the same journals; the writer's thread, ms; whether the recordings are the same bytes."""
import subprocess,sys,re,os,hashlib,pathlib,statistics
a,b,n,*rooms=sys.argv[1:]; os.environ["HERE"]="timing"
def one(exe,room):
    s=pathlib.Path(room)/"session-1"; j=next(x for x in s.iterdir() if x.is_dir() and x.name!="bin"); out="pair.battleplan"
    if os.path.exists(out): os.remove(out)
    t=subprocess.run([os.path.abspath(exe),str(j),out,str(s/"facts.bin")],capture_output=True,text=True,encoding="utf-8",errors="replace").stdout
    g=lambda p:[float(x) for x in re.findall(p+r": ([\d.]+) ms of the writer",t)]
    hours=re.findall(r"hours (\d+) to (\d+): ([\d.]+) ms",t); steady=sum(float(x[2]) for x in hours)/max(1,sum(int(x[1])-int(x[0])+1 for x in hours))
    all_=sum(float(x) for x in re.findall(r"; ([\d.]+) of the program",t))
    return g("the first hour")[0],steady,all_,hashlib.sha256(open(out,"rb").read()).hexdigest()[:16],os.path.getsize(out)
for r in rooms:
    rows={a:[],b:[]}
    for k in range(int(n)):
        for e in ((a,b) if k%2==0 else (b,a)): rows[e].append(one(e,r))
    print(r,"SAME BYTES" if len({x[3] for v in rows.values() for x in v})==1 else f"DIFFERENT {[ (x[3],x[4]) for v in rows.values() for x in v]}")
    for e,v in rows.items(): print(f"   {e:24} first hour {' '.join(f'{x[0]:.0f}' for x in v)}; an hour behind it {' '.join(f'{x[1]:.2f}' for x in v)}; the whole program {' '.join(f'{x[2]:.0f}' for x in v)}")
