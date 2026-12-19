"""Grades the Haiku extraction against the syntax-tree answer key. Usage: grade_haiku.py <haiku folder>"""
import json,sys,os,re,collections
R=sys.argv[1]; norm=lambda s: re.sub(r',}','}',re.sub(r'\s+','',str(s))).strip('"') if s not in (None,'null') else None
truth=[json.loads(l) for l in open(R+'/truth.jsonl')]; T=collections.defaultdict(list)
for t in truth: T[(t['file'][:-3],t['kind'])].append(t)
tot=collections.Counter()
for (f,k),ts in sorted(T.items()):
    got=[json.loads(l) for l in open(f'{R}/out/{f}.jsonl') if l.strip()]; got=[g for g in got if g['kind']==k]
    g={x['line']:x for x in got}; hit=[t for t in ts if t['line'] in g]; extra=[x for x in got if x['line'] not in {t['line'] for t in ts}]
    ok=0; bad=[]
    for t in hit:
        x=g[t['line']]
        if k=='force_new': good=norm(x['attr'])==norm(t['attr']); why=(x['attr'],t['attr'])
        elif k=='waiter': fs=('pending','target','timeout','delay','mintimeout'); w=[(a,x.get(a),t.get(a)) for a in fs if norm(x.get(a))!=norm(t.get(a))]; good=not w and x['func']==t['func']; why=w
        else:
            # codes may sit in type parameters or in the closure: look for every word of each in the source of that call
            src=open(f'{R}/in/{f}.go').read().split('\n'); d=0; e=t['line']-1
            while True:
                d+=src[e].count('(')-src[e].count(')'); e+=1
                if d<=0: break
            a=' '.join(src[t['line']-1:e]); codes=x.get('codes') or []; miss=[c for c in codes if any(norm(w) not in norm(a) for w in re.split(r': ',c))]; every=set(re.findall(r'"([^"]{6,})"',a)); miss+=['NOT REPORTED '+q for q in every if not any(q in c for c in codes)]; good=x['func']==t['func'] and norm(x['call'])==norm(t['call']) and not miss; why=(x['call'],miss)
        ok+=good
        if not good: bad.append((t['line'],why))
    tot[k,'truth']+=len(ts); tot[k,'found']+=len(hit); tot[k,'exact']+=ok; tot[k,'invented']+=len(extra)
    print(f'{f:<32}{k:<10} truth {len(ts):>3} found {len(hit):>3} exact {ok:>3} invented {len(extra)}')
    for b in bad: print('     line',b[0],str(b[1])[:330])
print({f'{a} {b}':c for (a,b),c in tot.items()})
