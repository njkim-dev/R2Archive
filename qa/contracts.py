from concurrent.futures import ThreadPoolExecutor
import hashlib, json, os, sys, types, runpy, time
from http.cookies import SimpleCookie
import httpx
from fastapi import Response
from auth import issue_session_cookie
from native_core import core

base = 'http://127.0.0.1:3000'
mode = os.environ['R2_NATIVE']
assert (core is not None) == (mode == '1')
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

def catalog(p):
    rows = api(p,snapshot=True)
    assert len(rows)>2000 and all(not r['is_removed'] for r in rows)
    cols = api(p,compact=True,snapshot=True)['columns']
    assert cols=={k:[r[k] for r in rows] for k in rows[0]}
    item = row(rows)
    assert item['real_bpm'] is None and item['user_level_avg'] is None and item['is_change']
    assert all(type(item[k])==t for k,t in [('level',float),('id',int),('is_new',bool),('aliases',list)])
    d = api(p+'/75',snapshot=True)
    print('TIMELINE',p,d['bpm_timeline'])
    assert [v['bpm'] for v in d['bpm_timeline']] == [131.5,142.25,171.5,189.5,120.25]
    assert [v['time'] for v in d['bpm_timeline']] == [0,1,1,1,2]

def permissions(p):
    for suffix in ['/removed','/46']:
        for user,status in [(0,401),(2,403),(1,200)]:
            v=api(p+suffix,user,status,snapshot=True)
            if suffix=='/removed' and user==1: assert row(v,46)['is_removed']
    api(p+'/999999',status=404,snapshot=True)
    api(p+'/75/perceived',2,422,'POST',{'level':14},snapshot=True)

def visibility():
    mixed=api('songs?include_removed=true',snapshot=True)
    assert row(mixed,69)['is_removed'] and not any(r['id'] in (23,46) for r in mixed)
    def read(uid):
        items=api('xyx/songs',uid)
        s=row(items,23)
        assert (s['korea_name']=='PRIVATE-KR-CANARY')==(uid==1), (uid,s)
        assert ('HIDDEN-ALIAS-CANARY' in s['aliases'])==(uid==1)
    with ThreadPoolExecutor(4) as pool: list(pool.map(read,[1,0,2,1,2,0,1,2]*2))
    for uid in [0,1,2]:
        api('xyx/songs',uid,snapshot=True)
        api('xyx/songs/23',uid,snapshot=True)

def rank():
    for uid,gid in [(0,7),(2,7),(90,7),(2,999)]:
        rows=api('rankings/songs?group_id='+str(gid)+'&speed=normal',uid,snapshot=True)
        assert any(r['group_top'] for r in rows)==(uid==2 and gid==7),(uid,gid)
def pmang():
    items=api('pmang-songs',snapshot=True)
    assert row(items)['matched_song_id']==75,row(items)
    assert 'CANARY' not in str(items)
def favorite(prefix,p):
    url='users/me/'+prefix+'favorites/75'
    api(url,0,401,'POST')
    for method,n in [('POST',2),('POST',2),('DELETE',1)]:
        api(url,2,201 if method=='POST' else 200,method)
        assert row(api(p))['favorite_count']==n,(p,n,row(api(p)))

def votes():
    changes=[]
    for source,method,value in [('songs','POST',8.5),('xyx/songs','PUT',9.5),('songs','DELETE',None),('xyx/songs','POST',7.0),('songs','PUT',6.5),('xyx/songs','DELETE',None)]:
        paths=['songs','xyx/songs','songs?include_removed=true']
        before=[row(api(p))['user_level_avg'] for p in paths]
        t=time.monotonic()
        api(source+'/75/perceived',2,201 if method=='POST' else 200,method,{} if value is None else {'level':value})
        db=[api(p+'/75/perceived/stats',2)['avg'] for p in paths[:2]]
        seen=[row(api(p))['user_level_avg'] for p in paths]
        print('MIRROR',source,method,before,'stats',db,'catalogs',seen,round((time.monotonic()-t)*1000),'ms')
        changes.append(db+seen==[value]*5)
    assert all(changes),changes

def fallback():
    os.environ.pop('R2_NATIVE',None)
    for stub in [None,types.ModuleType('r2_texture_native')]:
        sys.modules['r2_texture_native']=stub
        assert runpy.run_path('native_core.py')['core'] is None
        os.environ['R2_NATIVE']='1'
        try: runpy.run_path('native_core.py')
        except ImportError: pass
        else: raise AssertionError('required module did not fail closed')
        os.environ.pop('R2_NATIVE')
    from bpm_timeline import parse_bpm_timeline
    assert parse_bpm_timeline('bad|60:122|x:8')[0].bpm==122

for p in ['songs','xyx/songs']:
    test(p,lambda:catalog(p))
    test(p+' private',lambda:permissions(p))
test('role separation',visibility)
test('rankings',rank)
test('pmang',pmang)
for prefix,p in [('','songs'),('xyx-','xyx/songs'),('pmang-','pmang-songs')]:
    test(p+' favorites',lambda:favorite(prefix,p))
test('mirrored votes',votes)
test('fallback',fallback)
print('FAILED',failures)
sys.exit(bool(failures))
