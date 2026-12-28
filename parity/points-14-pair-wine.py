"""As points-14-pair.py, on a sandbox with Wine: python3 points-14-pair-wine.py APP COMMAND_LINE NAME, the libraries beside it. Counts the programs that start in a folder of its own and ends all of them
at the ninth. PASS only when the first one ended by itself, in time, with the refusal by name."""
import os,shutil,subprocess,sys,time,signal,json
app,cli=sys.argv[1:3]; here=os.path.abspath('pair-'+sys.argv[3]); os.makedirs(here)
for f in os.listdir('.'):
    if f.endswith('.dll'): shutil.copy(f,here)
shutil.copy(app,here+'/battleplan.exe'); shutil.copy(cli,here+'/battleplan-cli.exe')
def mine():
    out=[]
    for p in os.listdir('/proc'):
        if p.isdigit():
            try:
                if os.readlink(f'/proc/{p}/cwd')==here:
                    line=open(f'/proc/{p}/cmdline','rb').read().replace(b'\0',b' ')
                    if b'battleplan' in line: out.append((int(p),line.decode('utf8','replace')[:120]))
            except OSError: pass
    return out
env={k:v for k,v in os.environ.items() if not k.startswith('BATTLEPLAN_')}
c=subprocess.Popen(['wine','battleplan-cli.exe','dev','finalize','none'],cwd=here,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
seen={}; end=time.monotonic()+45; over=False
while c.poll() is None and time.monotonic()<end:
    for p,l in mine(): seen.setdefault(p,l)
    if len(seen)>8: over=True; break
    time.sleep(0.01)
ended=c.poll() is not None
for p,_ in mine():
    try: os.kill(p,9)
    except OSError: pass
try: said=c.communicate(timeout=10)[0].decode('utf8','replace')
except Exception as e: said=str(e)
for p,_ in mine():
    try: os.kill(p,9)
    except OSError: pass
fine=ended and not over and c.returncode not in (0,None) and len(seen)<=8 and 'belongs to another version' in said
print('PASS' if fine else 'FAIL',sys.argv[3],'without end' if over else 'ended' if ended else 'stood still for 45 s',c.returncode,len(seen),'programs',said.strip()[-420:]); [print('   ',l) for l in seen.values()]
sys.exit(0 if fine else 1)
