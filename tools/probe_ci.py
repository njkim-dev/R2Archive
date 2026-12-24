import os, json, time, jwt, http.client, threading, http.server
from contextlib import suppress
hits=[]
class Sink(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        hits.append(1)
        self.send_response(204)
        self.end_headers()
    def log_message(self,*args):pass
server=http.server.HTTPServer(('127.0.0.1',8952),Sink)
threading.Thread(target=server.serve_forever,daemon=True).start()
def req(path,user=0,post=None,status=200,origin='https://r2archive.com'):
    c=http.client.HTTPConnection('127.0.0.1',8000,timeout=12)
    headers={'Host':'r2archive.com','Origin':origin,'X-R2Archive-Test':'1','Content-Type':'application/json'}
    if user:
        now=int(time.time())
        token=jwt.encode(dict(sub=str(abs(user)),iat=now-300,exp=now+(600 if user>0 else -60)),os.environ['SESSION_SECRET'],algorithm='HS256')
        headers['Cookie']='r2b_session='+token
    c.request('POST' if post is not None else 'GET','/api/'+path,json.dumps(post) if post is not None else None,headers)
    r=c.getresponse()
    data=r.read()
    print(path, r.status)
    assert r.status==status
    if path=='auth/logout' and status==200:
        cookies=r.headers.get_all('Set-Cookie')
        assert len(cookies)>=2 and all('Secure' in x and 'Max-Age=0' in x and 'HttpOnly' in x for x in cookies)
    return json.loads(data or 'null') if status<300 else None
assert req('health/live')['status']=='ok'
assert req('health/ready')['status']=='ready'
assert req('auth/me')['user']==None and req('auth/me',-1)['user']==None
assert req('auth/me',2)['user']['id']==2
assert req('auth/admin-status',2)['is_admin'] is False
assert req('auth/admin-status',1)['is_admin'] is True
req('admin/analytics/summary',status=401)
req('admin/analytics/summary',2,status=403)
assert req('admin/analytics/summary',1)['disabled']
req('auth/logout',2,{},403,'https://example.invalid')
req('auth/logout',2,{})
for p in ['','xyx/']:
    songs=req(p+'songs')
    assert songs and len(songs)==req(p+'meta')['total_count'] and all(isinstance(s['id'],int) for s in songs)
    assert 'PRIVATE-KR-CANARY' not in str(songs)
    assert req(p+'songs/75')['id']==75
    print(p,len(songs))
assert len(req('pmang-songs'))>0
req('rankings/songs',2)
req('feedback',2,dict(title='CANARY-title',type='ui',body='CANARY-body',tab='bug'),201)
req('songs/75/feedback',2,dict(type='bpm',body='CANARY-song'),201)
req('feedback',2,dict(title='CANARY-invalid',type='bad',body='CANARY-body',tab='bug'),422)
time.sleep(.5)
assert not hits
print('isolated: sessions, permissions, CSRF, guest catalogs, rankings, feedback OK. Webhooks=0')
from urllib.parse import urlparse,parse_qs
from http.cookies import SimpleCookie
def oauth(path, cookies=''):
    c=http.client.HTTPConnection('127.0.0.1',8000,timeout=16)
    c.request('GET','/api/auth/'+path,headers={'Host':'music.r2archive.com','X-R2Archive-Test':'1','Cookie':cookies})
    r=c.getresponse()
    r.read()
    return r
for p,issuer in [('naver','nid.naver.com'),('google','accounts.google.com'),('kakao','kauth.kakao.com'),('discord','discord.com')]:
    auth=oauth(p+'/login?return_origin=https%3A%2F%2Fr2archive.com%2Fmusic&remember=1')
    assert auth.status==302
    loc=urlparse(auth.headers['location'])
    assert loc.scheme=='https' and loc.hostname==issuer
    q=parse_qs(loc.query)
    state=q['state'][0]
    assert len(state)>=30 and q['redirect_uri']==['https://music.r2archive.com/api/auth/'+p+'/callback']
    if p in ('google','discord'):assert q['nonce']==[state]
    jar=SimpleCookie()
    for s in auth.headers.get_all('set-cookie'):
        assert 'HttpOnly' in s and 'Secure' in s and 'SameSite=lax' in s
        jar.load(s)
    assert jar['r2b_oauth_state'].value==state
    cookies='; '.join(k+'='+v.value for k,v in jar.items())
    assert oauth(p+'/callback?code=fixture&state=bad',cookies).status==400
    refused=oauth(p+'/callback?code=fixture&state='+state,cookies)
    assert refused.status==302 and refused.headers['location'].startswith('https://r2archive.com/music/?auth=fail')
    assert not any(x.startswith('r2b_session=') for x in refused.headers.get_all('set-cookie'))
    print('offline OAuth',p,'state, cookies, provider unavailable OK')
assert req('health/ready')['status']=='ready'
