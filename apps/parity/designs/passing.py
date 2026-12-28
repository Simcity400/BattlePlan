"""passing.py SOURCE.cases OUT.cases FIRST LAST: windows that stay open while time passes. Of each window two hours to warm up (names w..), then hours, days, months and jumps; no hour is asked twice of one window."""
import random, sys
from urllib.parse import unquote
src=[l.rstrip('\n').split(' ') for l in open(sys.argv[1],encoding='utf-8') if l.strip()]
first,last=int(sys.argv[3]),int(sys.argv[4])
def pick(kind,pred): return next((w for w in src if w[1]==kind and pred(w)),None)
sub=lambda w:unquote(w[5])
want={'plain':pick('division',lambda w:w[5]=='~' and w[7]=='0'),'names':pick('division',lambda w:sub(w)=='{"menu":"Names"}'),
 'hq':pick('division',lambda w:False),
 'traits':pick('organisation',lambda w:w[5]=='~'),'policy':pick('organisation',lambda w:w[5]=='policy'),'history':pick('organisation',lambda w:w[5]=='history'),
 'design':pick('designer',lambda w:w[5]=='~' and w[7]=='0'),'teams':pick('designer',lambda w:'"menu":{"Teams"' in sub(w))}
from urllib.parse import quote
def other(w,sub):
    w=list(w); w[5]=sub; return w
if want['names'] is None and want['plain']: want['names']=other(want['plain'],'%7b%22menu%22:%22Names%22%7d')
for tab in('policy','history'):
    if want[tab] is None and want['traits']: want[tab]=other(want['traits'],tab)
random.seed(7); out=[]
for kind,w in want.items():
    if w is None: print('no',kind); continue
    base=int(w[2]); base=min(max(base,first+2000),last-9000)
    hours=[('w',base-24),('w',base-1)]
    hours+=[('h',base+i) for i in range(8)]
    hours+=[('d',base+24*(i+1)) for i in range(8)]
    hours+=[('m',base+720*(i+1)) for i in range(8)]
    at=base+240
    for i in range(8):
        at+=random.choice([-1,1,1])*random.randint(3,900); at=min(max(at,first+50),last-50); hours.append(('j',at+i))
    for i,(how,h) in enumerate(hours): out.append(' '.join([f'{kind}-{how}{i:02}',w[1],str(h),*w[3:]]))
open(sys.argv[2],'w',encoding='utf-8',newline='\n').write('\n'.join(out)+'\n'); print(len(out),'cases')
