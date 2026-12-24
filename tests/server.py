"""What the live tests share: a fake website, webhook receiver and mail server, and a real nadi to try them on."""
import json,os,re,sqlite3,tempfile,signal,socket,subprocess,sys,threading,time,urllib.request,urllib.parse,http.cookiejar,http.server,hmac,hashlib,shutil,socketserver
BIN=os.path.abspath(sys.argv[1] if len(sys.argv)>1 else 'target/debug/nadi'); TMP=tempfile.mkdtemp(prefix='nadi-test-'); D=TMP+'/data'
N={'alerts':3095,'certificates':3105,'reliability':3116}.get(os.path.basename(sys.argv[0])[:-3],3085)  # each test has its own four ports, so they can run side by side
A,P,T=(f'http://127.0.0.1:{N+i}' for i in range(3))
PW='Test-'+os.urandom(9).hex(); PW2='Next-'+os.urandom(9).hex()
fails=[]
def ok(name,c,extra=''):
    print(('ok   ' if c else 'FAIL ')+name+('' if c else f'  {extra}'),flush=True)
    if not c: fails.append(name)
# ---- target and receiver
state={'up':True,'flaky':2,'hooks':[],'ct':None,'own':[],'late':[],'late_ok':False,'answer':b''}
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
        if self.path.startswith('/own'):
            state['own'].append((self.path,dict(self.headers),b.decode())); a=state['answer']
            self.send_response(200); self.send_header('content-length',str(len(a))); self.end_headers(); self.wfile.write(a); return
        code=200
        if self.path=='/late':
            if state['late_ok']: state['late'].append(json.loads(b)['event'])
            else: code=503
        if self.path=='/hook':
            if state['flaky']>0: state['flaky']-=1; code=503
            else: state['hooks'].append((json.loads(b),dict(self.headers),b))
        self.send_response(code); self.send_header('content-length','0'); self.end_headers()
class TS(http.server.ThreadingHTTPServer):
    def handle_error(self,*a): pass
    daemon_threads=True; request_queue_size=128
srv=TS(('127.0.0.1',N+2),H); threading.Thread(target=srv.serve_forever,daemon=True).start()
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
ms=MS(('127.0.0.1',N+3),M); threading.Thread(target=ms.serve_forever,daemon=True).start()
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
    p=subprocess.Popen([BIN,'--data',D,'--listen',f'127.0.0.1:{N}','--public-listen',f'127.0.0.1:{N+1}','--dev-assets',os.getcwd()+'/web'],stdout=open(D+'.log','a'),stderr=subprocess.STDOUT)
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
