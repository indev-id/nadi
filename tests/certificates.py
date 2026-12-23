"""SSL certificates against real servers: good, expired and self-signed ones, redirects, mail servers and databases.

    cargo build && python3 tests/certificates.py [path/to/nadi]    # a few seconds, needs openssl, uses ports 3105 to 3115
"""
import os,sys; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from server import *
import ssl
# ---- certificates, made on the spot
def sh(*c): subprocess.run(c,cwd=TMP,check=True,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
def cert(n,days,cn): sh('openssl','req','-x509','-newkey','rsa:2048','-nodes','-keyout',n+'.key','-out',n+'.pem','-days',str(days),'-subj','/O=Test '+n+'/CN='+cn,'-addext','subjectAltName=DNS:localhost,IP:127.0.0.1')
cert('short',5,'short.test'); cert('long',100,'long.test')
open(TMP+'/ca.cnf','w').write('[ca]\ndefault_ca=d\n[d]\ndatabase=index.txt\nnew_certs_dir=.\nserial=serial\ndefault_md=sha256\npolicy=p\n[p]\ncommonName=supplied\n')
open(TMP+'/index.txt','w').close(); open(TMP+'/serial','w').write('01\n')
sh('openssl','req','-new','-newkey','rsa:2048','-nodes','-keyout','old.key','-out','old.csr','-subj','/CN=old.test')
sh('openssl','ca','-batch','-selfsign','-config','ca.cnf','-in','old.csr','-keyfile','old.key','-out','old.pem','-startdate','20200101000000Z','-enddate','20210101000000Z','-notext')
def ctx(n): c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(f'{TMP}/{n}.pem',f'{TMP}/{n}.key'); return c
# ---- servers
class R(H):
    def do_GET(self):
        self.send_response(302); self.send_header('location',f'https://localhost:{N+5}/'); self.send_header('content-length','0'); self.end_headers()
def serve(port,handler,n):
    s=TS(('127.0.0.1',port),handler); s.socket=ctx(n).wrap_socket(s.socket,server_side=True,do_handshake_on_connect=False); threading.Thread(target=s.serve_forever,daemon=True).start()
serve(N+4,R,'short'); serve(N+5,H,'long'); serve(N+6,H,'old')
def talk(port,hello,steps):
    """A server that starts in plain text: says hello, then answers each request in turn, and continues with SSL."""
    class S(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                self.request.sendall(hello)
                for want,say in steps:
                    got=self.request.recv(500)
                    if not got.startswith(want): return self.request.sendall(b'500 what?\r\n')
                    self.request.sendall(say)
                ctx('long').wrap_socket(self.request,server_side=True).close()
            except OSError: pass
    s=socketserver.ThreadingTCPServer(('127.0.0.1',port),S); s.daemon_threads=True; threading.Thread(target=s.serve_forever,daemon=True).start()
socketserver.ThreadingTCPServer.allow_reuse_address=True
talk(N+7,b'220-mail\r\n220 ready\r\n',[(b'EHLO',b'250-mail\r\n250-STARTTLS\r\n250 SIZE 1\r\n'),(b'STARTTLS',b'220 go\r\n')])
talk(N+8,b'* OK imap\r\n',[(b'n1 STARTTLS',b'* note\r\nn1 OK go\r\n')])
talk(N+9,b'+OK pop\r\n',[(b'STLS',b'+OK go\r\n')])
talk(N+10,b'',[(b'\0\0\0\x08\x04\xd2\x16\x2f',b'S')])
quiet=socket.create_server(('127.0.0.1',0)); QP=quiet.getsockname()[1]
open(D+'.log','w').close(); p=start(); a=C()
try:
    a('POST','/api/auth/setup',{'name':'Ann','email':'ann@t.test','password':PW})
    def test(target,kind='tls',timeout_s=5,**cfg): return a('POST','/api/monitors/test',{'name':'x','kind':kind,'target':target,'timeout_s':timeout_s,'config':cfg})[1]
    me='127.0.0.1:'
    r=test(me+str(N+5)); ok('self-signed is down, and still shown',not r['ok'] and r['message']=="The SSL certificate of 127.0.0.1 is self-signed, so browsers don't trust it" and r['certs'][0]['issuer']=='Test long' and 'localhost' in r['certs'][0]['names'],r)
    r=test(me+str(N+5),ignore_tls=True); ok('accepted when allowed',r['ok'] and r['message'].startswith('Valid until ') and 98<(r['cert_expires_at']/1000-time.time())/86400<101,r)
    r=test(me+str(N+6)); ok('expired',not r['ok'] and r['certs'][0]['expires_at']<time.time()*1000,r)
    r=test(me+str(N+6),ignore_tls=True); ok('an SSL monitor always minds the end',not r['ok'] and r['message']=='The SSL certificate expired on Jan 1, 2021',r)
    r=test(f'https://127.0.0.1:{N+5}/','http'); ok('website with a bad certificate',not r['ok'] and 'self-signed' in r['message'],r)
    r=test(f'https://127.0.0.1:{N+4}/','http',ignore_tls=True); ok('redirect: both certificates',r['ok'] and [c['host'] for c in r['certs']]==['127.0.0.1','localhost'] and (r['cert_expires_at']/1000-time.time())/86400<6,r)
    r=test(f'https://127.0.0.1:{N+4}/','keyword',ignore_tls=True,keyword='ok'); ok('keyword too',r['ok'] and len(r['certs'])==2,r)
    r=test(f'https://127.0.0.1:{N+4}/','http',ignore_tls=True,follow_redirects=False,expected_status='302'); ok('redirect not followed',r['ok'] and len(r['certs'])==1,r)
    for port,how in ((7,'smtp'),(8,'imap'),(9,'pop3'),(10,'postgres')):
        r=test(me+str(N+port),ignore_tls=True,starttls=how); ok('after plain text: '+how,r['ok'] and r['certs'][0]['issuer']=='Test long',r)
    r=test(me+str(N+7),starttls='imap'); ok('wrong protocol is explained',not r['ok'] and "didn't switch to SSL" in r['message'],r)
    for k,t in (('tls',me+str(N+2)),('http',f'https://127.0.0.1:{N+2}/')):
        r=test(t,k); ok('no SSL on the port: '+k,not r['ok'] and r['message']=="The server doesn't answer with SSL on this port",r)
    t0=time.time(); r=test(me+str(QP),timeout_s=1); ok('silent server',r['message']=='Timed out after 1s' and time.time()-t0<3,r)
    # saving and warning
    state['flaky']=0; ch=a('POST','/api/channels',{'name':'h','kind':'webhook','config':{'url':T+'/hook'}})[1]['id']
    mk=lambda **k:a('POST','/api/monitors',{'name':'Shop','interval_s':10,'retries':0,'channel_ids':[ch],**k})
    ok('bad address',mk(kind='tls',target='a b')[0]==400 and mk(kind='tls',target='x.test:0')[0]==400 and mk(kind='tls',target='x.test',config={'starttls':'ftp'})[0]==400)
    m=mk(kind='tls',target=f'https://127.0.0.1:{N+4}/shop?x=1',config={'ignore_tls':True})[1]; ok('a pasted web address works',m.get('target')==me+str(N+4),m)
    w=mk(kind='http',target=f'https://127.0.0.1:{N+4}/',config={'ignore_tls':True})[1]
    warn=lambda i:[x[0] for x in state['hooks'] if x[0]['event']=='monitor.cert_expiring' and x[0]['monitor']['id']==i]
    ok('both warn',until(lambda:warn(m['id']) and warn(w['id']),15),state['hooks'])
    x=warn(w['id'])[0]; ok('the warning names address and issuer','SSL certificate for Shop expires in 4 days'==x['title'] and x['message'].startswith('The certificate of 127.0.0.1 is valid until ') and 'issued by Test short' in x['message'],x)
    l=a('GET',f"/api/monitors/{w['id']}")[1]['live']; ok('certificates of a monitor',len(l['certs'])==2 and l['cert_expires_at']==min(c['expires_at'] for c in l['certs']),l)
    ls=a('GET','/api/monitors')[1]['monitors']; ok('the list stays small',all('certs' not in x['live'] and x['live']['cert_expires_at'] for x in ls),ls[0]['live'])
    n=len(warn(w['id'])); time.sleep(11); ok('warned once',len(warn(w['id']))==n==1,n)
finally:
    p.send_signal(signal.SIGTERM); p.wait(20)
log=open(D+'.log').read(); ok('no panics','panick' not in log,log[-1500:])
shutil.rmtree(TMP,ignore_errors=True)
print('FAILED:',fails or 'none'); sys.exit(bool(fails))
