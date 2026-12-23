"""Alerts that have to reach someone: messages the team wrote itself, reminders, the second channel, and a crash with
alerts still waiting.

    cargo build && python3 tests/alerts.py [path/to/nadi]    # about a minute, uses ports 3095 to 3098
"""
import os,sys; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from server import *
open(D+'.log','w').close(); p=start(); a=C()
try:
    a('POST','/api/auth/setup',{'name':'Ann','email':'ann@t.test','password':PW})
    a('POST','/api/users',{'name':'Vic','email':'v@t.test','password':PW,'role':'viewer'}); v=C(); v('POST','/api/auth/login',{'email':'v@t.test','password':PW})
    L=lambda i:a('GET',f'/api/monitors/{i}')[1]
    # messages written by the team
    tpl=lambda **k:a('POST','/api/channels/test',{'name':'x','kind':'webhook','config':{'url':T+'/own',**k}})
    state['own'].clear(); r=tpl(url=f'http://sid:key@127.0.0.1:{N+2}/own?t={{{{title}}}}',format='form',body='to=+62812\nmessage={{title}}\\n{{message}}')[1]
    pth,hd,b=state['own'][0]; ok('own form message',r['ok'] and urllib.parse.parse_qs(b)['to']==['+62812'] and '\n' in urllib.parse.parse_qs(b)['message'][0] and hd['content-type']=='application/x-www-form-urlencoded' and hd['authorization'].startswith('Basic ') and ' ' not in pth and len(state['own'])==1,(r,state['own']))
    r=tpl(format='json',body='{"text":"{{title}}: {{message}}"}',secret='k')[1]; pth,hd,b=state['own'][-1]
    ok('own JSON is signed',r['ok'] and ': ' in json.loads(b)['text'] and hd['x-nadi-signature']=='sha256='+hmac.new(b'k',(hd['x-nadi-timestamp']+'.'+b).encode(),hashlib.sha256).hexdigest(),(r,state['own'][-1]))
    state['answer']=b'{"Status": false, "reason":"token invalid"}'; r=tpl(format='text',body='x',expect='"status": true')[1]; ok('an OK that is not OK',r['ok'] is False and 'token invalid' in r['error'],r)
    state['answer']=b'{"detail":"queued","status":true}'; r=tpl(format='text',body='x',expect='"status": true')[1]; ok('the expected answer',r['ok'],r)
    ok('broken message is refused',a('POST','/api/channels',{'name':'x','kind':'webhook','config':{'url':T,'format':'json','body':'{"a":{{title}}}'}})[0]==400)
    # reminders and the second channel
    state['flaky']=0
    k1=a('POST','/api/channels',{'name':'first','kind':'webhook','config':{'url':T+'/hook'},'is_default':True})[1]['id']; k2=a('POST','/api/channels',{'name':'second','kind':'webhook','config':{'url':T+'/late'}})[1]['id']; state['late_ok']=True
    rem=lambda who=a,**k:who('PUT','/api/channels/reminders',k)[0]
    ok('viewers cannot change reminders',rem(v,remind_every_min=5)==403); ok('second channel is needed',rem(escalate_after_min=5)==400 and rem(remind_every_min=-1)==400)
    ok('reminders saved',rem(remind_every_min=5,escalate_after_min=10,escalate_channels=[k2,999])==200 and a('GET','/api/channels')[1]['reminders']['escalate_channels']==[k2])
    mk=lambda n:a('POST','/api/monitors',{'name':n,'kind':'http','target':T+'/'+n,'interval_s':10,'retries':0,'channel_ids':[k1]})[1]
    q=mk('quiet'); qid=q.get('id') or q['monitor']['id']; until(lambda:L(qid)['live']['status']==1); state['up']=False
    H1=lambda e:[x[0] for x in state['hooks'] if x[0]['event']==e]
    ok('first alert',until(lambda:H1('monitor.down'),15)); auto=lambda:[x['incident'] for x in a('GET','/api/incidents?status=open')[1]['incidents'] if x['incident']['source']=='auto']
    def age(minutes):
        d=sqlite3.connect(D+'/nadi.db',timeout=10); d.execute("UPDATE incidents SET created_at=created_at-?, reminded_at=reminded_at-? WHERE source='auto' AND status!='resolved'",(minutes*60000,)*2); d.commit(); d.close()
    age(6); ok('reminder after five minutes',until(lambda:H1('monitor.reminder'),20) and state['late']==[],state['hooks'][-1:])
    age(6); ok('second channel after ten',until(lambda:len(H1('monitor.reminder'))==2 and state['late']==['monitor.reminder'],20),(len(H1('monitor.reminder')),state['late']))
    x=H1('monitor.reminder')[0]; ok('same alert key',x['dedup_key']==H1('monitor.down')[0]['dedup_key'] and '/incidents/' in x['url'],x)
    a('POST',f"/api/incidents/{auto()[0]['id']}/ack"); age(30); time.sleep(17); ok('quiet once acknowledged',len(H1('monitor.reminder'))==2 and len(state['late'])==1,state['late'])
    state['up']=True; ok('the second channel hears that it is over',until(lambda:state['late']==['monitor.reminder','monitor.up'] and H1('monitor.up'),15),state['late'])
    # nothing is lost when nadi dies
    a('PUT',f'/api/channels/{k2}',{'name':'second','kind':'webhook','config':{'url':T+'/late'},'is_default':True,'enabled':True,'apply_to_all':True}); state['late'].clear(); state['late_ok']=False; w=mk('late'); wid=w.get('id') or w['monitor']['id']
    a('PUT',f'/api/monitors/{wid}',{'name':'late','kind':'http','target':T+'/late','interval_s':10,'retries':0,'channel_ids':[k2]}); a('DELETE',f'/api/monitors/{qid}'); until(lambda:L(wid)['live']['status']==1); state['up']=False
    wait=lambda:next(c['waiting'] for c in a('GET','/api/channels')[1]['channels'] if c['channel']['id']==k2)
    ok('alert waits',until(lambda:wait()==1,15),wait()); state['up']=True; ok('recovery waits behind it',until(lambda:wait()==2,15),wait())
    p.kill(); p.wait(); state['late_ok']=True; p=start(); ok('both arrive after a crash, in order',until(lambda:state['late']==['monitor.down','monitor.up'],12) and until(lambda:wait()==0,3),(state['late'],wait()))
finally:
    p.send_signal(signal.SIGTERM); p.wait(20)
log=open(D+'.log').read(); ok('no panics or lost checks','panick' not in log and 'lost' not in log,log[-1500:])
shutil.rmtree(TMP,ignore_errors=True)
print('FAILED:',fails or 'none'); sys.exit(bool(fails))
