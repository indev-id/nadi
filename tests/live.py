"""Runs a real nadi against a fake website, webhook receiver and mail server, and checks what unit tests can't:
secrets, alert order and retries, public pages, subscriptions, restarts during an outage and abuse limits.

    cargo build && python3 tests/live.py [path/to/nadi]      # about 40 seconds, uses ports 3085 to 3088
"""
import json,os,re,tempfile,signal,socket,subprocess,sys,threading,time,urllib.request,urllib.parse,http.cookiejar,http.server,hmac,hashlib,shutil,socketserver
BIN=os.path.abspath(sys.argv[1] if len(sys.argv)>1 else 'target/debug/nadi'); TMP=tempfile.mkdtemp(prefix='nadi-test-'); D=TMP+'/data'
A='http://127.0.0.1:3085'; P='http://127.0.0.1:3086'; T='http://127.0.0.1:3087'
PW='Test-'+os.urandom(9).hex(); PW2='Next-'+os.urandom(9).hex()
fails=[]
def ok(name,c,extra=''):
    print(('ok   ' if c else 'FAIL ')+name+('' if c else f'  {extra}'),flush=True)
    if not c: fails.append(name)
# ---- target and receiver
state={'up':True,'flaky':2,'hooks':[],'ct':None}
class H(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*a): pass
    def do_GET(self):
        if self.path.startswith('/big'):
            self.send_response(200); self.end_headers()
            try:
                while True: self.wfile.write(b'x'*65536)
            except OSError: return
        c=200 if state['up'] else 500
        self.send_response(c); self.send_header('content-length','2'); self.end_headers(); self.wfile.write(b'ok')
    def do_POST(self):
        b=self.rfile.read(int(self.headers.get('content-length',0)))
        if self.path=='/ct':
            state['ct']=self.headers.get_all('content-type')
        if self.path=='/endless':
            self.send_response(500); self.end_headers()
            try:
                while True: self.wfile.write(b'y'*65536)
            except OSError: return
        if self.path=='/moved':
            self.send_response(301); self.send_header('location','/ct'); self.send_header('content-length','0'); self.end_headers(); return
        code=200
        if self.path=='/hook':
            if state['flaky']>0: state['flaky']-=1; code=503
            else: state['hooks'].append((json.loads(b),dict(self.headers),b))
        self.send_response(code); self.send_header('content-length','0'); self.end_headers()
class TS(http.server.ThreadingHTTPServer):
    def handle_error(self,*a): pass
    daemon_threads=True; request_queue_size=128
srv=TS(('127.0.0.1',3087),H); threading.Thread(target=srv.serve_forever,daemon=True).start()
# ---- mail server
mails=[]; conns=[0,0]
class M(socketserver.StreamRequestHandler):
    def handle(self):
        conns[0]+=1; conns[1]=max(conns)
        w=lambda s:self.wfile.write(s.encode()+b'\r\n')
        w('220 x'); rc=None
        try:
            while True:
                l=self.rfile.readline().decode().strip(); u=l.upper()
                if not l and not u: break
                if u.startswith('EHLO'): w('250 x')
                elif u.startswith('RCPT'):
                    rc=re.search('<(.*)>',l).group(1)
                    w('550 no such user' if rc.startswith('bad') else '250 ok')
                elif u=='DATA':
                    w('354 go'); d=b''
                    while not d.endswith(b'\r\n.\r\n'): d+=self.rfile.readline()
                    mails.append((rc,d.decode())); w('250 ok')
                elif u=='QUIT': w('221 bye'); break
                else: w('250 ok')
        except OSError: pass
        conns[0]-=1
class MS(socketserver.ThreadingTCPServer): daemon_threads=True; allow_reuse_address=True
ms=MS(('127.0.0.1',3088),M); threading.Thread(target=ms.serve_forever,daemon=True).start()
# ---- client
class NoR(urllib.request.HTTPRedirectHandler):
    def redirect_request(self,*a): return None
class C:
    def __init__(s): s.j=http.cookiejar.CookieJar(); s.o=urllib.request.build_opener(urllib.request.HTTPCookieProcessor(s.j),NoR)
    def __call__(s,m,u,b=None,h={},form=False,raw=False):
        d=None
        if b is not None: d=urllib.parse.urlencode(b).encode() if form else json.dumps(b).encode()
        q=urllib.request.Request(u if u.startswith('http') else A+u,data=d,method=m,headers={**({'content-type':'application/x-www-form-urlencoded' if form else 'application/json'} if b is not None else {}),**h})
        try: r=s.o.open(q,timeout=20)
        except urllib.error.HTTPError as e: r=e
        t=r.read().decode(errors='replace')
        if raw: return r.status,t,r.headers
        try: return r.status,json.loads(t)
        except ValueError: return r.status,t
def start():
    p=subprocess.Popen([BIN,'--data',D,'--listen','127.0.0.1:3085','--public-listen','127.0.0.1:3086','--dev-assets',os.getcwd()+'/web'],stdout=open(D+'.log','a'),stderr=subprocess.STDOUT)
    for _ in range(100):
        try: urllib.request.urlopen(A+'/healthz',timeout=1); return p
        except OSError: time.sleep(.05)
    sys.exit('did not start')
def rss(p): return int(subprocess.check_output(['ps','-o','rss=','-p',str(p.pid)]))//1024
def until(f,s=15):
    e=time.time()+s
    while time.time()<e:
        if f(): return True
        time.sleep(.1)
    return False
open(D+'.log','w').close(); p=start(); a=C()
try:
    ok('setup',a('POST','/api/auth/setup',{'name':'Ann','email':'ann@t.test','password':PW})[0]==200)
    ok('setup only once',C()('POST','/api/auth/setup',{'name':'Eve','email':'e@t.test','password':PW})[0]==409)
    a('POST','/api/users',{'name':'Vic','email':'v@t.test','password':PW,'role':'viewer'})
    v=C(); v('POST','/api/auth/login',{'email':'v@t.test','password':PW})
    # secrets
    sec={'auth_user':'u','auth_pass':'S3CRETPASS','headers':'Authorization: S3CRETHDR','body':'{"k":"S3CRETBODY"}'}
    s,m=a('POST','/api/monitors',{'name':'API','kind':'http','target':'http://bob:S3CRETURL@127.0.0.1:3087/x','interval_s':10,'retries':0,'config':sec}); mid=(m.get('id') or m['monitor']['id'])
    s,h=a('POST','/api/monitors',{'name':'job','kind':'push','target':'','interval_s':3600,'retries':1}); jid=(h.get('id') or h['monitor']['id'])
    s,x=a('POST','/api/monitors',{'name':'hidden-db','kind':'http','target':T+'/y','interval_s':60}); hid=(x.get('id') or x['monitor']['id'])
    push=a('GET',f'/api/monitors/{jid}')[1]['push_url']; tok=push.rsplit('/',1)[1]
    blob=json.dumps([v('GET','/api/monitors'),v('GET',f'/api/monitors/{mid}'),v('GET',f'/api/monitors/{jid}')])
    ok('viewers see no secrets','S3CRET' not in blob and tok not in blob)
    ok('editors still see them','S3CRETPASS' in json.dumps(a('GET',f'/api/monitors/{mid}')))
    t=a('POST','/api/tokens',{'name':'x'})[1]['token']
    r=C()('POST','/mcp',{'jsonrpc':'2.0','id':1,'method':'tools/call','params':{'name':'get_monitor','arguments':{'id':mid}}},{'authorization':'Bearer '+t})
    ok('mcp hides secrets','S3CRET' not in json.dumps(r) and '"API' in json.dumps(r).replace('\\',''),str(r)[:200])
    # channels
    c1=a('POST','/api/channels',{'name':'hook','kind':'webhook','config':{'url':T+'/hook','secret':'k'},'is_default':True,'apply_to_all':True})[1]['id']
    r=a('POST','/api/channels/test',{'name':'x','kind':'webhook','config':{'url':T+'/moved'}})[1]; ok('redirect is an error',r['ok'] is False and '301' in r['error'],r)
    a('POST','/api/channels/test',{'name':'x','kind':'webhook','config':{'url':T+'/ct','headers':'Content-Type: application/x-own'}}); ok('one content type',state['ct']==['application/x-own'],state['ct'])
    b0=rss(p); r=a('POST','/api/channels/test',{'name':'x','kind':'webhook','config':{'url':T+'/endless'}})[1]; ok('endless answer stays small',rss(p)-b0<15,rss(p)-b0)
    r=a('POST','/api/channels/test',{'name':'x','kind':'slack','config':{'webhook_url':'http://127.0.0.1:1/SECRETHOOK'}})[1]; ok('errors hide the address','SECRETHOOK' not in r['error'] and 'connect' in r['error'].lower(),r)
    b0=rss(p); r=a('POST','/api/monitors/test',{'name':'k','kind':'keyword','target':T+'/big','config':{'keyword':'zzz'}}); ok('endless page stays small',rss(p)-b0<30 and r[0]==200,(rss(p)-b0,r))
    # import and export
    ok('viewers can neither import nor export',v('POST','/api/import',{'data':[{'url':T}]})[0]==403 and v('GET','/api/export?secrets=true')[0]==403)
    plain=a('GET','/api/export')[1]; full=a('GET','/api/export?secrets=true')[1]
    ok('an export has no secrets unless asked','S3CRET' not in json.dumps(plain) and tok not in json.dumps(plain) and not plain['channels'] and 'S3CRETPASS' in json.dumps(full) and tok in json.dumps(full))
    r=a('POST','/api/import',{'data':full})[1]; ok('its own export adds nothing',r['added']=={'monitors':0,'channels':0,'pages':0},r)
    r=a('POST','/api/import',{'data':'{"broken'}); ok('broken JSON is a clear error',r[0]==400 and 'JSON' in r[1]['error'],r)
    many=[{'name':f'bulk {i}','url':f'{T}/{i}','group':'Bulk','config':{'body':'x'*8000}} for i in range(500)]
    t0=time.time(); s,r=a('POST','/api/import',{'data':many,'dry_run':True}); ok('a preview changes nothing',s==200 and len(r['plan']['monitors'])==500 and len(a('GET','/api/monitors')[1]['monitors'])==3,(s,str(r)[:200]))
    s,r=a('POST','/api/import',{'data':many}); ok('500 monitors in one 4 MB file',s==200 and r['added']['monitors']==500 and time.time()-t0<8,(s,str(r)[:200],time.time()-t0))
    bulk=lambda:[m for m in a('GET','/api/monitors')[1]['monitors'] if m['monitor']['group_name']=='Bulk']
    ok('imported monitors start by themselves',until(lambda:sum(m['live']['status']==1 for m in bulk())==500,45),sum(m['live']['status']==1 for m in bulk()))
    ok('too large a file is refused',a('POST','/api/import',{'data':'x'*(11<<20)})[0]==413)
    for m in bulk(): a('DELETE',f"/api/monitors/{m['monitor']['id']}")
    # push
    s,_=C()('GET',f'{P}/api/push/{tok}?ping=99999999999999999'); s2,_=a('GET',f'/api/monitors/{jid}'); ok('huge ping is harmless',s==200 and s2==200,(s,s2))
    state['hooks'].clear(); C()('GET',f'{P}/api/push/{tok}?status=down&msg=disk+full')
    ok('reported down alerts at once',until(lambda:any(x[0]['event']=='monitor.down' for x in state['hooks']),25),state)
    C()('GET',f'{P}/api/push/{tok}'); until(lambda:any(x[0]['event']=='monitor.up' for x in state['hooks']))
    ev=[x[0]['event'] for x in state['hooks']]; ok('a flaky receiver gets everything in order',ev==['monitor.down','monitor.up'],ev)
    j,hd,raw=state['hooks'][0]; hd={k.lower():v for k,v in hd.items()}
    ok('signature',hd['x-nadi-signature']=='sha256='+hmac.new(b'k',hd['x-nadi-timestamp'].encode()+b'.'+raw,hashlib.sha256).hexdigest())
    # pages and incidents
    pg=a('POST','/api/pages',{'title':'Acme','slug':'acme','monitors':[{'monitor_id':mid,'section':''}]}); ok('page',pg[0]==200,pg)
    n=C(); inc=lambda **k:a('POST','/api/incidents',{'severity':'major','visibility':'public',**k})[1]['id']
    i1=inc(title='Both',monitor_ids=[mid,hid]); i2=inc(title='Elsewhere',monitor_ids=[hid]); 
    a('POST',f'/api/incidents/{i1}/ack')
    s,t1,_=n('GET',f'{P}/status/acme/incidents/{i1}',raw=True); s2,t2,_=n('GET',f'{P}/status/acme/incidents/{i2}',raw=True)
    ok('incident on the page',s==200 and 'Both' in t1 and 'hidden-db' not in t1 and 'Ann' not in t1); ok('incident of another page is 404',s2==404 and 'Elsewhere' not in t2)
    s,js,_=n('GET',f'{P}/api/public/status/acme?strict=1',raw=True); ok('open incident shows, strict is 503',s==503 and json.loads(js)['status']['indicator']=='degraded' and 'Ann' not in js,js[:300])
    ok('strict=0 is not strict',n('GET',f'{P}/api/public/status/acme?strict=0')[0]==200)
    s,b,hh=n('GET',f'{P}/status/acme',h={'accept-encoding':'gzip'},raw=True); ok('gzip',hh.get('content-encoding')=='gzip',dict(hh))
    a('POST',f'/api/incidents/{i1}/updates',{'status':'resolved','body':'done'}); ra=a('GET',f'/api/incidents/{i1}')[1]['incident']['resolved_at']; time.sleep(.02)
    a('POST',f'/api/incidents/{i1}/updates',{'status':'resolved','body':'postmortem'}); ok('postmortem keeps the resolve time',a('GET',f'/api/incidents/{i1}')[1]['incident']['resolved_at']==ra)
    ok('page updates at once',json.loads(n('GET',f'{P}/api/public/status/acme',raw=True)[1])['incidents']==[])
    ok('unknown page',n('GET',f'{P}/status/nope')[0]==404)
    # subscribe
    r=n('POST',f'{P}/status/acme/subscribe',{'kind':'webhook','webhook':'https://10.0.0.1/x'},form=True); ok('private webhook refused','Check that URL' in r[1])
    r=n('POST',f'{P}/status/acme/subscribe',{'kind':'webhook','webhook':'https://localhost./x'},form=True); ok('name that points inside refused',"didn't answer" in r[1] or 'answer' in r[1],r[1][-400:])
    a('PUT','/api/settings',{'smtp_host':'127.0.0.1','smtp_port':3088,'smtp_security':'none','smtp_from':'nadi@t.test','smtp_user':'','public_url':P})
    st=a('GET','/api/settings')[1]['settings']; ok('partial settings keep the rest',st['smtp_port']==3088 and st['retention_days']>1 and st['site_name']!='' ,st)
    for _ in range(3): n('POST',f'{P}/status/acme/subscribe',{'kind':'email','email':'Sub@t.test'},form=True)
    until(lambda:len(mails)>=2,5); time.sleep(.5); ok('at most two confirmations',1<=len(mails)<=2,len(mails))
    link=re.search(r'http://[^\s"]+/subscribe/confirm/\w+',mails[0][1].replace('=\r\n','')).group(0)
    g=n('GET',link); ok('opening the link only asks','<form' in g[1]); ok('button confirms','confirmed' in n('POST',link,{},form=True)[1])
    codes=[n('POST',f'{P}/status/acme/subscribe',{'kind':'email','email':f'x{i}@t.test'},form=True)[0] for i in range(12)]; ok('subscribe limit',429 in codes,codes)
    until(lambda:False,1); mails.clear()
    c2=a('POST','/api/channels',{'name':'mail','kind':'email','config':{'to':'one@t.test, bad@t.test, three@t.test'},'is_default':True,'apply_to_all':True})[1]['id']
    # outage
    state['hooks'].clear(); state['up']=False; a('PUT','/api/settings',{'auto_incidents':True}); 
    ok('outage alert',until(lambda:any(x[0]['event']=='monitor.down' for x in state['hooks']),14))
    ok('one bad recipient does not stop the rest',until(lambda:sorted(x[0] for x in mails if 'sub@' not in x[0])==['one@t.test','three@t.test'],6),[x[0] for x in mails])
    sub=[x[1] for x in mails if x[0]=='sub@t.test']; until(lambda:[x for x in mails if x[0]=='sub@t.test'],5); sub=[x[1] for x in mails if x[0]=='sub@t.test']
    ok('subscriber mail',len(sub)==1 and 'List-Unsubscribe-Post' in sub[0] and '127.0.0.1:3087' not in sub[0] and 'HTTP 500' not in sub[0],sub[:1])
    un=re.search(r'List-Unsubscribe: <([^>]+)>',sub[0].replace('\r\n ','')).group(1); n('GET',un); 
    ok('opening unsubscribe keeps it',a('GET',f"/api/pages/{pg[1]['id']}/subscribers")[1]['subscribers'].__len__()>=1)
    s,t1=n('POST',un,{'List-Unsubscribe':'One-Click'},form=True); ok('one-click unsubscribe',s==200 and 'sub@t.test' not in json.dumps(a('GET',f"/api/pages/{pg[1]['id']}/subscribers")[1]))
    # restart in the outage
    sse=socket.create_connection(('127.0.0.1',3085)); ck='; '.join(f'{c.name}={c.value}' for c in a.j); sse.sendall(f'GET /api/events HTTP/1.1\r\nHost: x\r\nCookie: {ck}\r\n\r\n'.encode()); l=sse.recv(200); ok('live stream open',b'200' in l,l)
    t0=time.time(); p.send_signal(signal.SIGTERM); p.wait(20); dt=time.time()-t0; ok('stops with a dashboard open',dt<4 and p.returncode==0,(dt,p.returncode))
    state['hooks'].clear(); p=start(); L=lambda i:a('GET',f'/api/monitors/{i}')[1]
    ok('still down after a restart',until(lambda:L(mid)['status']==0,12)); time.sleep(1); ok('no second alert after a restart',not [x for x in state['hooks'] if x[0]['event']=='monitor.down'],state['hooks'][:1])
    au=[x['incident'] for x in a('GET','/api/incidents?status=open')[1]['incidents'] if x['incident']['source']=='auto']; ok('automatic incident',len(au)==1,au)
    a('DELETE',f'/api/monitors/{mid}'); ok('deleting the monitor closes its incident',a('GET',f"/api/incidents/{au[0]['id']}")[1]['incident']['status']=='resolved')
    ok('its public incident does not spread',n('GET',f'{P}/status/acme/incidents/{i1}')[0]==404)
    # maintenance
    f=int(time.time()*1000); mm=a('POST','/api/maintenance',{'title':'later','starts_at':f+3600000,'ends_at':f+7200000,'monitor_ids':[hid]}); ok('future maintenance cannot be ended',a('POST',f"/api/maintenance/{mm[1]['id']}/end")[0]==409,mm)
    # channel log
    a('DELETE',f'/api/channels/{c2}'); c3=a('POST','/api/channels',{'name':'new','kind':'webhook','config':{'url':T+'/ct'}})[1]['id']; ok('new channel starts clean',a('GET',f'/api/channels/{c3}/log')[1]['log']==[])
    # users
    ok('unknown user 404',a('PUT','/api/users/999',{'name':'x','email':'x@t.test','role':'viewer'})[0]==404); ok('duplicate email',a('PUT','/api/me',{'email':'v@t.test'})[0]==409)
    a2=C(); a2('POST','/api/auth/login',{'email':'ann@t.test','password':PW}); r=a('PUT','/api/me',{'current_password':PW,'new_password':PW2}); ok('password change ends other sessions',r[0]==200 and a2('GET','/api/monitors')[0]==401 and a('GET','/api/monitors')[0]==200,r)
    raw=socket.create_connection(('127.0.0.1',3085)); raw.sendall(b'GET /assets//etc/hosts HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n'); g=raw.recv(4000); ok('assets stay inside',b'404' in g.split(b'\r\n')[0],g[:200])
    codes=[C()('POST','/api/auth/login',{'email':'v@t.test','password':'wrong-one'})[0] for _ in range(12)]; ok('guessing is stopped',codes[:10]==[400]*10 and codes[11]==429,codes)
    ok('others can still sign in',C()('POST','/api/auth/login',{'email':'ann@t.test','password':PW2})[0]==200)
    # flood of sign-ins
    b0=rss(p); th=[threading.Thread(target=lambda i=i:C()('POST','/api/auth/login',{'email':f'n{i}@t.test','password':'x'})) for i in range(60)]; [t.start() for t in th]; t0=time.time(); urllib.request.urlopen(A+'/healthz',timeout=5); lat=time.time()-t0; pk=0
    while any(t.is_alive() for t in th): pk=max(pk,rss(p)); time.sleep(.05)
    ok('sign-in flood stays small',pk-b0<120 and lat<1,(pk-b0,lat))
    ok('counts',set(a('GET','/api/counts')[1])=={'status','open_incidents'})
    print('rss',rss(p),'MB')
finally:
    p.send_signal(signal.SIGTERM); p.wait(20)
log=open(D+'.log').read(); ok('no panics or lost checks','panick' not in log and 'lost' not in log,log[-1500:])
shutil.rmtree(TMP,ignore_errors=True)
print('FAILED:',fails or 'none'); sys.exit(bool(fails))
