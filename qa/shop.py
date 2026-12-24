import json,hashlib,struct,threading,os,io,shutil
from unittest.mock import patch
from pathlib import Path
import psycopg2
import numpy as np
from PIL import Image
import prepare_shop as shop
import shop_outfit_search as outfit
import shop_image_search as search
import httpx
from database import DB_CONFIG
from native_core import core

assert DB_CONFIG['host']=='127.0.0.1' and DB_CONFIG['dbname']=='perf'
version='ab'*10
builder=shop.Builder.__new__(shop.Builder)
builder.asset_root=Path('/app/shop/assets')/version
builder.lock=threading.RLock()
class Resolver:
    def texture(self,path,name):return None

def mesh(label,width,y,h,rgb):
    mat=struct.pack('<4f100x',*rgb,1)
    bone=struct.pack('<32s16f4i24x',label.encode(),*np.eye(4).ravel(),4,2,0,-1)
    vertices=np.array([[x,z,0,0,0,1,u,v] for x,z,u,v in [
        (-width,y,0,0),(width,y,1,0),(width,y+h,1,1),(-width,y+h,0,1)]],dtype='<f4')
    path=Path('/tmp')/(label+'.md9')
    path.write_bytes(b'\xff'*4+struct.pack('<I',1)+mat+struct.pack('<I',1)+bone+bytes(8)+vertices.tobytes()+struct.pack('<6H',0,1,2,0,2,3))
    def encode():
        model=shop.parse_md9(path,Resolver(),allow_solid_materials=True)
        return builder.encode_meshes(shop.posed_meshes(model))
    with patch.multiple(shop,_read_md9=None,_transform=None,_worlds=None):
        legacy=encode()
    assert shop._read_md9 and legacy==encode()
    print('MODEL',label,legacy)
    return legacy

base=mesh('Waist',22,0,245,(.9,.75,.5))
hair=mesh('Head',56,227,69,(.9,.1,.4))
shirt=mesh('Spine',70,95,105,(.1,.5,.95))
out=io.BytesIO()
Image.new('RGB',(96,96),(66,114,156)).save(out,'WEBP')
thumb=builder.asset('thumbnails',out.getvalue(),'.webp')
items=[dict(id=str(41000+i),sex='male',slot='hair' if i==0 else 'top',thumbnail=thumb) for i in range(122)]
with psycopg2.connect(**DB_CONFIG) as conn,conn.cursor() as cur:
    cur.execute("""
       CREATE TABLE shop_catalogs(revision text,bases jsonb,active bool,created_at timestamp);
       CREATE TABLE shop_items(revision text,item_id int,name text,category text,department text,slot text,sex text,description text,prices jsonb,thumbnail text,model text,preview_available bool,counterpart_id int,attributes jsonb,show bool,sort_order int,name_key text);
       INSERT INTO shop_catalogs VALUES(%s,%s,true,now());
    """,(version,json.dumps(dict(male=base,female=base))))
    for i,row in enumerate(items):
        cur.execute("""INSERT INTO shop_items VALUES(%s,%s,%s,%s,'wearable',%s,'male','', '[]',%s,%s,true,NULL,'{}',true,%s,'test')""",
                    (version,row['id'],'Test Hair' if not i else 'Test Top '+str(i),'301' if not i else '302',row['slot'],thumb,hair if not i else shirt,300-i))
index=search.SEARCH_DIR
index.mkdir(parents=True,exist_ok=True)
shutil.copyfile('/qa/encoder.onnx',index/'encoder.onnx')
(index/'items.json').write_text(json.dumps(items))
features=np.zeros((len(items),384),dtype=np.float32)
features[:,0]=.5
np.save(index/'features.npy',features)
hashes={f:hashlib.sha256((index/f).read_bytes()).hexdigest() for f in ['encoder.onnx','features.npy','items.json']}
(index/'manifest.json').write_text(json.dumps(dict(schema=search.SCHEMA,dimension=384,count=len(items),sha256=hashes)))
engine=outfit.OutfitSearch.__new__(outfit.OutfitSearch)
engine.model=search.engine()
engine.encoder_sha256=hashes['encoder.onnx']
engine.rows=items
engine.features=features
engine.by_id={v['id']:i for i,v in enumerate(items)}
info=dict(bbox_xyxy=[0,0,1000,1000],polygon_xy=[[0,0],[1000,0],[1000,1000],[0,1000]])
image=Image.new('RGB',(120,120),(56,129,74))
examples=[]
for strength in [.6,.95,.1]:
    vector=np.zeros(384,dtype=np.float32)
    vector[0]=strength
    examples.append(dict(item_id=items[-1]['id'],sex='male',slot='top',encoder_sha256=engine.encoder_sha256,thumbnail=thumb,feature=vector))
for total in [0,1,119,120,121]:
    allowed={v['id']:v for v in reversed(items[1:total+1])}
    for learned in [[],examples]:
        def check():return engine.shortlist(image,info,'male','top',allowed,learned)[2]
        with patch.object(outfit,'core',None):old=check()
        got=check()
        assert old==got and len(got)==min(total,120)
        if total and not learned:assert got[0]['id']=='41001'
        if total==121 and learned:assert got[0]=={'id':'41121','score':.95}
print('PASS shortlist ordered ties and duplicate examples 0/1/119/120/121')
with patch.dict(os.environ,OPENAI_API_KEY='fixture-only'):
    for failure in [httpx.ReadTimeout('fixture'),httpx.Response(503),httpx.Response(200,json={'status':'incomplete'})]:
        with patch.object(outfit._client,'post') as send:
            if isinstance(failure,Exception):send.side_effect=failure
            else:send.return_value=failure
            try:outfit.call('fixture',[],25)
            except outfit.SearchUnavailable:pass
            else:raise AssertionError()
        with patch.object(outfit._client,'post',return_value=httpx.Response(200,json={'status':'completed','output':[{'content':[{'type':'output_text','text':'{"ok":true}'}]}]})):
            assert outfit.call('fixture',[],25)[0]=={'ok':True}
print('PASS controlled dependency timeout, 503, incomplete and recovery')
