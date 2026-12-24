"""What guards nadi itself, and the checks that ask someone else: the call every minute, a second location, JSON values,
domain names, subscribers across a crash, and status pages in Indonesian.

    cargo build && python3 tests/reliability.py [path/to/nadi]    # about a minute, uses ports 3116 to 3122
"""
import os,sys; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from server import *
import datetime,email,email.policy
# A debug build may check private addresses for another nadi, and reads the list of registries from here.
os.environ.update(NADI_TEST_PRIVATE_LOCATIONS='1',NADI_RDAP_LIST=f'http://127.0.0.1:{N+4}/list')
day=lambda d:(datetime.datetime.now(datetime.timezone.utc)+datetime.timedelta(days=d,hours=1)).strftime('%Y-%m-%dT%H:%M:%SZ')
seen={'calls':0,'json':{'status':'ok','queue':{'size':12}},'broken':False}
class W(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*a): pass
    def do_GET(self):
        c,b=200,b'{}'
        if self.path=='/list': b=json.dumps({'services':[[['test'],[f'http://127.0.0.1:{N+4}/rdap/']]]}).encode()
        elif self.path.startswith('/rdap/domain/'):
            n=self.path.split('/')[-1]; d={'soon.test':5,'late.test':300,'gone.test':-3}.get(n)
            if n=='free.test': c=404
            elif n!='nodate.test': b=json.dumps({'events':[{'eventAction':'expiration','eventDate':day(d)}],'entities':[{'roles':['registrar'],'vcardArray':['vcard',[['fn',{},'text','Test Registrar']]]}]}).encode()
        elif self.path=='/alive': seen['calls']+=1
        elif self.path=='/json': b=b'<html>' if seen['broken'] else json.dumps(seen['json']).encode()
        else: c=404
        self.send_response(c); self.send_header('content-length',str(len(b))); self.end_headers(); self.wfile.write(b)
web=TS(('127.0.0.1',N+4),W); threading.Thread(target=web.serve_forever,daemon=True).start()
def second():
    d=TMP+'/second'; os.makedirs(d,exist_ok=True)
    q=subprocess.Popen([BIN,'--data',d,'--listen',f'127.0.0.1:{N+5}'],stdout=open(D+'.2.log','a'),stderr=subprocess.STDOUT)
    until(lambda:up(f'http://127.0.0.1:{N+5}/healthz')); return q
def up(u):
    try: urllib.request.urlopen(u,timeout=1); return True
    except OSError: return False
open(D+'.log','w').close(); p=start(); q=second(); a=C(); b=C(); B=f'http://127.0.0.1:{N+5}'
try:
    for who,at in ((a,A),(b,B)): who('POST',at+'/api/auth/setup',{'name':'Ann','email':'ann@t.test','password':PW})
    test=lambda kind,target,**cfg:a('POST','/api/monitors/test',{'name':'x','kind':kind,'target':target,'timeout_s':5,'config':cfg})[1]
    # ---- JSON values
    J=f'http://127.0.0.1:{N+4}/json'; js=lambda path,rule='equals',want='':test('json',J,json_path=path,json_rule=rule,json_value=want)
    r=js('status','equals','ok'); ok('JSON value fits',r['ok'] and r['message'].endswith('status is ok'),r)
    r=js('queue.size','less','10'); ok('JSON value is off',not r['ok'] and 'queue.size is 12 (expected less than 10)' in r['message'],r)
    r=js('nope','exists'); ok('JSON value is missing',not r['ok'] and 'has no nope' in r['message'],r)
    seen['broken']=True; r=js('status','equals','ok'); ok('answer is not JSON',not r['ok'] and 'JSON' in r['message'],r); seen['broken']=False
    ok('a query is refused',a('POST','/api/monitors',{'name':'x','kind':'json','target':J,'config':{'json_path':'$count(a)','json_rule':'equals','json_value':'1'}})[0]==400)
    ok('nonsense status codes are refused',a('POST','/api/monitors',{'name':'x','kind':'http','target':J,'config':{'expected_status':'200-299, ok'}})[0]==400)
    # ---- domain names
    r=test('domain','https://www.late.test/shop'); ok('domain name',r['ok'] and r['domain']['registrar']=='Test Registrar' and 299<=(r['domain']['expires_at']/1000-time.time())/86400<=301,r)
    r=test('domain','gone.test'); ok('expired domain',not r['ok'] and 'expired' in r['message'],r)
    r=test('domain','free.test'); ok('nobody owns it',not r['ok'],r)
    r=test('domain','nodate.test'); ok('no date is not an outage',r['ok'] and not r['domain'],r)
    state['flaky']=0; ch=a('POST','/api/channels',{'name':'h','kind':'webhook','config':{'url':T+'/hook'},'is_default':True})[1]['id']
    H1=lambda e:[x[0] for x in state['hooks'] if x[0]['event']==e]
    m=a('POST','/api/monitors',{'name':'Shop name','kind':'domain','target':'soon.test','interval_s':60,'channel_ids':[ch]})[1]
    ok('not asked too often',m.get('interval_s',0)>=3600,m)
    ok('warned before it expires',until(lambda:H1('monitor.domain_expiring'),10) and '5 days' in H1('monitor.domain_expiring')[0]['title'],H1('monitor.domain_expiring'))
    # ---- a call every minute
    S=lambda **k:a('PUT','/api/settings',k)
    ok('own address is refused',S(heartbeat_url=A+'/api/push/x')[0]==400)
    ok('address is called at once',S(heartbeat_url=f'http://127.0.0.1:{N+4}/alive')[0]==200 and until(lambda:seen['calls']==1,5),seen['calls'])
    x=a('GET','/api/settings')[1]['last_sign_of_life']; ok('and shown',x and x['error'] is None,x)
    r=a('POST','/api/settings/test-heartbeat',{'url':f'http://127.0.0.1:{N+4}/gone'})[1]; ok('a bad address says why',not r['ok'] and '404' in r['error'],r)
    # ---- a second location
    k=b('POST',B+'/api/settings/location-key')[1]; ok('key made',k.get('key') and b('GET',B+'/api/settings')[1]['location_for_others_set'],list(k))
    try_=lambda key:a('POST','/api/settings/test-location',{'url':B,'key':key})[1]
    ok('key works, a wrong one does not',try_(k['key'])['ok'] and not try_('wrong')['ok'],try_('wrong'))
    ok('saved',S(location_url=B,location_name='Singapore',location_key=k['key'])[0]==200); s=json.dumps(a('GET','/api/settings')[1]); ok('key is never shown again',k['key'] not in s)
    state['up']=True; mk=lambda n,**c:a('POST','/api/monitors',{'name':n,'kind':'http','target':T+'/'+n,'interval_s':10,'retries':0,'channel_ids':[ch],'config':c})[1]['id']
    L=lambda i:a('GET',f'/api/monitors/{i}')[1]['live']
    one=mk('one'); alone=mk('alone',second_location='never'); until(lambda:L(one)['status']==1 and L(alone)['status']==1); state['up']=False
    ok('both see it: alert at once',until(lambda:[x for x in H1('monitor.down') if x['monitor']['id']==one],15) and "Singapore can't reach it either" in L(one)['message'],L(one))
    ok('not asked where it is turned off',until(lambda:L(alone)['status']==0,15) and 'Singapore' not in L(alone)['message'],L(alone))
    # Only this server has the problem.
    state['up']=True; until(lambda:L(one)['status']==1 and L(alone)['status']==1); real=H.do_GET; asked=[0]
    def picky(self):
        # The second nadi is asked right after the first one failed, so every other request is its own.
        if self.path!='/one': return real(self)
        asked[0]+=1; bad=asked[0]%2==1
        self.send_response(500 if bad else 200); self.send_header('content-length','2'); self.end_headers(); self.wfile.write(b'ok')
    n=len(H1('monitor.down')); H.do_GET=picky
    ok('works elsewhere: degraded, no alert',until(lambda:L(one)['message'].startswith('Works from Singapore, but not from here'),15) and L(one)['status']==2 and len(H1('monitor.down'))==n,L(one)); H.do_GET=real
    q.send_signal(signal.SIGTERM); q.wait(20); until(lambda:L(one)['status']==1); state['up']=False
    ok('a silent second location holds nothing up',until(lambda:len([x for x in H1('monitor.down') if x['monitor']['id']==one])==2,30),L(one))
    x=a('GET','/api/settings')[1]['last_second_opinion']; ok('and its problem is shown',x and x['error'],x)
    # ---- a status page in Indonesian, and subscribers across a crash
    pg=a('POST','/api/pages',{'slug':'toko','title':'Toko','is_public':True,'show_incidents':True,'allow_subscribe':True,'language':'id','monitors':[{'monitor_id':one,'section':''}]}); ok('page saved',pg[0]==200,pg)
    h=lambda:a('GET',P+'/status/toko',raw=True)[1]
    t=h(); ok('page is in Indonesian','<html lang="id"' in t and 'All systems' not in t and 'Subscribe' not in t,t[:300])
    j=a('GET',P+'/api/public/status/toko')[1]; ok('its JSON stays in English',j['page']['title']=='Toko' and 'status' in json.dumps(j),j)
    # No mail server answers yet, so the message has to wait.
    S(smtp_host='127.0.0.1',smtp_port=N+6,smtp_security='none',smtp_from='nadi@t.test',smtp_user='',public_url=P)
    db=sqlite3.connect(D+'/nadi.db',timeout=10); db.execute("INSERT INTO subscribers(page_id,kind,target,token,confirmed,created_at) VALUES((SELECT id FROM status_pages WHERE slug='toko'),'email','sari@t.test','tok',1,0)"); db.commit()
    waiting=lambda:db.execute('SELECT COUNT(*) FROM subscriber_outbox').fetchone()[0]
    a('POST','/api/incidents',{'title':'Kasir mati','severity':'major','status':'investigating','visibility':'public','body':'x','monitor_ids':[one]})
    ok('message to the subscriber is stored',until(lambda:waiting()==1,5),waiting()); p.kill(); p.wait()
    late=MS(('127.0.0.1',N+6),M); threading.Thread(target=late.serve_forever,daemon=True).start(); p=start()
    ok('and arrives once after a crash',until(lambda:mails,15) and until(lambda:waiting()==0,5) and len(mails)==1 and mails[0][0]=='sari@t.test',mails)
    t=email.message_from_string(mails[0][1],policy=email.policy.default).get_body(('plain',)).get_content(); ok('in the language of the page','Unsubscribe' not in t and 'Kasir mati' in t,t)
    db.close()
finally:
    p.send_signal(signal.SIGTERM); p.wait(20)
    if q.poll() is None: q.kill()
log=open(D+'.log').read()+open(D+'.2.log').read(); ok('no panics','panick' not in log,log[-1500:])
shutil.rmtree(TMP,ignore_errors=True)
print('FAILED:',fails or 'none'); sys.exit(bool(fails))
