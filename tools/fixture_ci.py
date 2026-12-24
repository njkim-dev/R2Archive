import ast
from pathlib import Path
class Statements:
    def execute(self,s):
        print(s.rstrip().rstrip(';')+';')
cur=Statements()
class Fixture:
    def execute(self, sql):
        cur.execute(sql.replace('CREATE TEMP TABLE', 'CREATE TABLE'))

for file in ('benchmark_api', 'benchmark_cold_catalog'):
    for node in ast.parse(Path('tools/'+file+'.py').read_text()).body:
        if isinstance(node, ast.FunctionDef) and node.name in ('populate','populate_videos','populate_pmang'):
            ns = {}
            exec(compile(ast.Module([node], []),file,'exec'),ns)
            ns[node.name](Fixture())
for p in ('','xyx_'):
    cur.execute(f"""
      ALTER TABLE {p}songs ADD game_index int, ADD game_delete_date date, ADD korea_name text;
      UPDATE {p}songs SET game_index=id,image='rnr_image/album/'||(id/3)::text||'.jpg',youtube_url='';
      UPDATE {p}songs SET name='한글 星河 リズム C++ & (A)',level=8,stat=TRUE,change_bpm='59:142.25|60:171.5|61:189.5|120:120.25' WHERE id=75;
      ALTER TABLE {p}play_logs ADD played_at timestamp DEFAULT now(), ADD session_id text;
      ALTER TABLE {p}perceived_difficulty ALTER COLUMN level TYPE numeric, ADD id serial, ADD user_id int, ADD anon_id text,
        ADD opinion text, ADD updated_at timestamptz DEFAULT now(), ADD created_at timestamptz DEFAULT now();
      DELETE FROM {p}perceived_difficulty WHERE song_id=75;
      CREATE TABLE {p}user_plays(user_id int,song_id int,play_count int,last_played_at timestamp, UNIQUE(user_id,song_id));
      CREATE TABLE {p}comments(id serial,song_id int, user_id int, nickname text, content text, created_at timestamp);
    """)
for t in ('user_favorites','xyx_user_favorites','pmang_favorites'):
    cur.execute(f'ALTER TABLE {t} ADD user_id int, ADD created_at timestamp DEFAULT now(), ADD UNIQUE(user_id,song_id)')
cur.execute("""
  UPDATE songs SET name='PRIVATE-KR-CANARY',game_release_date=NULL WHERE id=23;
  INSERT INTO song_aliases VALUES (23,'HIDDEN-ALIAS-CANARY');
  UPDATE pmang_songs p SET name=CASE WHEN p.id%3=0 THEN ' ALIAS '||p.id WHEN p.id%13=0 THEN 'unknown' ELSE 'Song '||(p.id/3) END;
  UPDATE pmang_songs SET name='한글 星河 リズム C++ & (A)',level=8 WHERE id=75;
  UPDATE pmang_songs SET youtube_url='', level=level*2,image='pmang_image/album/'||(id/3)::text||'.jpg';
  CREATE TABLE personal_categories(id int,name text,is_public bool,category_code text,created_at timestamp,owner_id int,allow_contributions bool,allow_edits bool);
  CREATE TABLE xyx_categories AS SELECT * FROM personal_categories;
  CREATE TABLE personal_category_songs(category_id int,song_id int,added_at timestamp);
  CREATE TABLE xyx_category_songs AS SELECT * FROM personal_category_songs;
  CREATE TABLE personal_category_members(category_id int,user_id int,role text);
  CREATE TABLE xyx_category_members AS SELECT * FROM personal_category_members;
  CREATE TABLE song_practice_sections(id int,song_id int,start_seconds float,end_seconds float,description text,is_recommended bool,user_id int,created_at timestamp,recommended_at timestamp);
  ALTER TABLE records ADD youtube_url text,ADD youtube_title text,ADD memo text,ADD screenshot_filename text,ADD memo_public bool DEFAULT false,ADD is_play_video bool DEFAULT false;
  CREATE TABLE xyx_play_videos AS SELECT NULL::text AS description,* FROM records WHERE false;
  ALTER TABLE song_server_links ADD match_source text, ADD updated_at timestamp;
  ALTER TABLE users ADD provider text DEFAULT 'naver', ADD default_visibility text DEFAULT 'public', ADD onboarded boolean DEFAULT TRUE,
      ADD created_at timestamptz DEFAULT now(), ADD show_screenshot bool DEFAULT false, ADD searchable text DEFAULT 'public';
  CREATE TABLE groups(id int,name text,description text,owner_id int,auto_accept bool,join_code text,code_revoked bool,created_at timestamptz);
  INSERT INTO groups VALUES(7,'Fixture Seven','Example',2,true,'test',false,now());
  ALTER TABLE group_members ADD id serial, ADD role text DEFAULT 'member', ADD joined_at timestamptz DEFAULT now();
  CREATE TABLE group_applications(group_id int,user_id int,status text);
  CREATE TABLE shop_couple_members(character_id int,relationship_id int);
  CREATE TABLE shop_characters(id int,user_id int,name text,sex text);
  CREATE TABLE shop_couple_relationships(id int,sender_id int,recipient_id int,status text,created_at timestamptz);
  CREATE TABLE xyx_records AS SELECT * FROM records WHERE false;
  CREATE TABLE pmang_comments AS SELECT * FROM comments;
  CREATE TABLE song_youtube_candidates(id int,song_id int,name text,artist text,youtube_url text,status text,video_title text,rank int,score float,song_count int,created_at timestamp);
  CREATE TABLE shop_image_search_history(user_id int,diagnostics jsonb,status text,result jsonb);
  CREATE TABLE pmang_achievements(id int,user_id int,song_id int,nickname text,youtube_url text,youtube_title text,memo text,created_at timestamp,visibility text,memo_public bool);
  CREATE TABLE pmang_records AS SELECT * FROM records WHERE false;
""")

cur.execute("""create table if not exists feedback(id serial primary key,song_id integer,anon_id text not null,type text,body text,status text default 'received',created_at timestamp default now(),resolved_at timestamp,admin_note text);
          create table if not exists feedback_items(id serial primary key,user_id int,author_nick text,tab text,type text,title text,body text,severity text,song_id int,song_title text,status text default 'open',votes int default 0,created_at timestamp default now());
          create table if not exists feedback_votes(feedback_id int references feedback_items(id),user_id int,unique(feedback_id,user_id));
alter table users add column provider_uid text;
alter table shop_image_search_history add column id uuid;
update users set nickname='CANARY-nick' where id=2;
""")
