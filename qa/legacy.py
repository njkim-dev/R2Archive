from concurrent.futures import ThreadPoolExecutor
import hashlib, json, os, sys, types, runpy, time
from http.cookies import SimpleCookie
import httpx
from fastapi import Response
from auth import issue_session_cookie


base = 'http://127.0.0.1:3000'
mode = os.environ['R2_NATIVE']

tokens = {}
for user in [1,2,90]:
    response = Response()
    issue_session_cookie(response, user)
    tokens[user] = SimpleCookie(response.headers['set-cookie'])['r2b_session'].value
client = httpx.Client(base_url=base, timeout=10, headers={'X-R2Archive-Test':'1','Origin':base})
failures = []
def test(name, f):
    try:
        f()
        print("PASS", name)
    except Exception as e:
        print("FAIL", name, type(e).__name__, str(e)[:270])
        failures.append(name)

def api(url, user=0, status=200, method='GET', data=None, compact=False, snapshot=False):
    headers = {}
    if user: headers['Cookie'] = 'r2b_session='+tokens[user]
    if compact: headers['Accept'] = 'application/json; format=columns'
    r = client.request(method,'/api/'+url,headers=headers,json=data)
    assert r.status_code==status,(url,user,status,r.status_code,r.text[:120])
    value = r.json()
    if snapshot:
        canonical = json.dumps(value,sort_keys=True,separators=(',',':')).encode()
        print('CONTRACT',url,user,status,compact,len(value),hashlib.sha256(canonical).hexdigest())
    return value

def row(rows, id=75):
    return next(s for s in rows if s['id']==id)


import pathlib
latest=sys.argv[1]
pathlib.Path('/tmp/comparison').mkdir(exist_ok=True)
def sample(paths):
    for url,user,status in paths:
        values=[]
        for _ in range(3):
            t=time.perf_counter()
            data=api(url,user,status)
            values.append(round(1000*(time.perf_counter()-t),2))
        path=pathlib.Path('/tmp/comparison')/(hashlib.sha256((url+' '+str(user)).encode()).hexdigest()+'.json')
        body=json.dumps(data,sort_keys=True,separators=(',',':'))
        if latest=='before':
            path.write_text(body)
        else:
            previous=path.read_text()
            if url=='pmang-songs':
                import psycopg2
                from database import DB_CONFIG
                old=json.loads(previous)
                assert [x['id'] for x in old]==[x['id'] for x in data]
                with psycopg2.connect(**DB_CONFIG) as con,con.cursor() as cur:
                    cur.execute("SELECT id,name,artist,is_removed IS TRUE AND game_release_date IS NULL FROM songs ORDER BY file_order DESC,id DESC")
                    sources=cur.fetchall()
                    cur.execute("SELECT song_id,alias FROM song_aliases ORDER BY alias")
                    aliases={}
                    for i,a in cur.fetchall():aliases.setdefault(i,[]).append(a)
                hidden={i for i,n,ar,private in sources if private}
                changed=[]
                def norm(v):return ''.join(v.casefold().split())
                exact={}
                alternate={}
                for i,n,ar,private in sources:
                    if private: continue
                    exact.setdefault((norm(n),norm(ar)),i)
                    for a in aliases.get(i,[]):alternate.setdefault((norm(a),norm(ar)),i)
                for a,b in zip(old,data,strict=True):
                    k=norm(b['name']),norm(b['artist'])
                    target=exact.get(k,alternate.get(k))
                    assert b['matched_song_id']==target and b['aliases']==aliases.get(target,[]),(a,b,target)
                    assert b['matched_song_id'] not in hidden
                    if a==b:continue
                    assert a['matched_song_id'] in hidden,(a,b)
                    assert {k for k in a if a[k]!=b[k]} <= {'matched_song_id','aliases'}
                    changed.append([a['id'],a['matched_song_id'],target])
                print('PMANG ALL SOURCES VALIDATED',len(data),'PRIVATE FIX ONLY',len(changed),changed)
                assert changed
            elif previous!=body:
                i=next((i for i,(a,b) in enumerate(zip(previous,body)) if a!=b),0)
                print('DIFFERENCE',url,user,previous[max(i-45,0):i+40],body[max(i-45,0):i+40])
                failures.append(url)
        print(latest,url,user,status,len(data),values,hashlib.sha256(body.encode()).hexdigest()[:16])
sample([(p+s,u,code) for p in ('songs','xyx/songs') for s,u,code in [
    ('',0,200),('',1,200),('',2,200),('/removed',0,401),('/removed',2,403),('/removed',1,200),
    ('/75',0,200),('/46',2,403),('/46',1,200),('/999999',0,404)]]+
    [('songs?include_removed=true',0,200),('pmang-songs',0,200)]+
    [('rankings/songs?speed='+speed+group,u,200) for speed in ('normal','all') for group,u in [('',0),('&group_id=7',2),('&group_id=7',90)]])
import psycopg2
from database import DB_CONFIG
assert DB_CONFIG['dbname']=='perf' and DB_CONFIG['host']=='127.0.0.1'
with psycopg2.connect(**DB_CONFIG) as con,con.cursor() as cur:
    cur.execute("UPDATE pmang_songs SET name='alias23' WHERE id=23")
    con.commit()
    try:
        testrow=row(api('pmang-songs'),23)
        print('PMANG privacy alias-only match',latest,testrow)
        if latest=='after':assert 'CANARY' not in str(testrow) and testrow['matched_song_id'] is None
    finally:
        cur.execute("UPDATE pmang_songs SET name='Song 7' WHERE id=23")
        con.commit()
print('cumulative differences',failures)
sys.exit(bool(failures))
