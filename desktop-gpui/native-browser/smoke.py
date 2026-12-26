#!/usr/bin/env python3
import json, os, subprocess, tempfile, time, select, sys, base64
from pathlib import Path
with tempfile.TemporaryDirectory() as d:
 root=Path(d); p=root/'page'; p.mkdir(); (root/'secret.txt').write_text('secret'); (p/'ok.txt').write_text('allowed'); (p/'escape.txt').symlink_to(root/'secret.txt'); (p/'asset.css').write_text('h1 { color: rgb(1, 2, 3); }'); (p/'image.png').write_bytes(base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aE8AAAAASUVORK5CYII=')); (p/'test.html').write_text('<link rel="stylesheet" href="asset.css"><body style="background:#00ff00;height:3000px"><img id="image" src="image.png"><h1 id="heading">Hello</h1><input id="input" autofocus><button id="button" onclick="document.title=\'clicked\'">Click</button></body>')
 (p/'second.html').write_text('<body style="background:#0000ff"><h1>Second</h1></body>')
 # Keep DISPLAY present, as in a normal Wayland desktop launch. The helper
 # must isolate its offscreen renderer instead of relying on the test shell.
 env=dict(os.environ,QT_QPA_PLATFORM='offscreen',DISPLAY=os.environ.get('DISPLAY', ':0'))
 proc=subprocess.Popen([sys.argv[1] if len(sys.argv)>1 else str(Path(__file__).resolve().parent/'monitter-native-browser'),'--data-path',str(p/'data'),'--cache-path',str(p/'cache')],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,env=env,bufsize=0)
 def send(**obj): proc.stdin.write((json.dumps(obj)+'\n').encode()); proc.stdin.flush()
 def readexact(n):
  b=b''
  while len(b)<n:
   if not select.select([proc.stdout],[],[],10)[0]: raise TimeoutError('frame')
   part=os.read(proc.stdout.fileno(),n-len(b))
   if not part: raise EOFError()
   b+=part
  return b
 def event():
  line=b''
  while not line.endswith(b'\n'): line+=readexact(1)
  e=json.loads(line)
  if e['event']=='frame': e['pixels']=readexact(e['bytes'])
  return e
 def until(fn,limit=15):
  end=time.monotonic()+limit
  while time.monotonic()<end:
   e=event()
   if fn(e): return e
  raise TimeoutError('event')
 try:
  assert event()['event']=='ready'
  send(op='create',id=1,url=(p/'test.html').as_uri()); send(op='resize',id=1,width=320,height=200,scale=1); send(op='visible',id=1,value=True)
  until(lambda e:e['event']=='load' and not e['loading'])
  frame=until(lambda e:e['event']=='frame' and sum(1 for i in range(0,len(e['pixels']),4) if e['pixels'][i:i+3]==b'\x00\xff\x00')>1000)
  assert frame.get('format')==('bgra' if sys.byteorder=='little' else 'rgba'), frame.get('format')
  send(op='eval',id=1,request='huge',script='"\u2603".repeat(400000)')
  until(lambda e:e['event']=='error' and 'size limit' in e['message'])
  assert until(lambda e:e['event']=='eval' and e['request']=='huge')['value'] is None
  send(op='eval',id=1,request='after-huge',script='42')
  assert until(lambda e:e['event']=='eval' and e['request']=='after-huge')['value']==42
  send(op='eval',id=1,request='heading',script='document.querySelector("h1").textContent')
  assert until(lambda e:e['event']=='eval' and e['request']=='heading')['value']=='Hello'
  send(op='eval',id=1,request='image',script='document.querySelector("img").naturalWidth')
  assert until(lambda e:e['event']=='eval' and e['request']=='image')['value']==1
  send(op='eval',id=1,request='css',script='getComputedStyle(document.querySelector("h1")).color')
  assert until(lambda e:e['event']=='eval' and e['request']=='css')['value']=='rgb(1, 2, 3)'
  for name, expected in [('ok.txt', 'allowed'), ('../secret.txt', 'blocked'), ('escape.txt','blocked')]:
   script='(()=>{let x=new XMLHttpRequest();x.open("GET",'+json.dumps(name)+',false);try{x.send();return x.responseText || "blocked"}catch(e){return "blocked"}})()'
   send(op='eval',id=1,request=name,script=script)
   got=until(lambda e:e['event']=='eval' and e['request']==name)['value']
   assert got==expected, (name,got,expected)
  send(op='eval',id=1,request='scroll-reset',script='window.scrollTo(0,0); true')
  until(lambda e:e['event']=='eval' and e['request']=='scroll-reset')
  for _ in range(20): send(op='wheel',id=1,x=200,y=150,dx=0,dy=-0.6,modifiers=[])
  time.sleep(.2)
  send(op='eval',id=1,request='scrolled',script='window.scrollY')
  assert until(lambda e:e['event']=='eval' and e['request']=='scrolled')['value']>0
  send(op='eval',id=1,request='scroll-reset2',script='window.scrollTo(0,0); true')
  until(lambda e:e['event']=='eval' and e['request']=='scroll-reset2')
  send(op='focus',id=1,value=True); send(op='key',id=1,kind='press',key='x',text='x',modifiers=[]); send(op='key',id=1,kind='release',key='x',text='x',modifiers=[])
  send(op='text',id=1,text=' café ☃ 😀 longer committed text')
  send(op='eval',id=1,request='input',script='document.querySelector("input").value')
  assert until(lambda e:e['event']=='eval' and e['request']=='input')['value']=='x café ☃ 😀 longer committed text'
  send(op='eval',id=1,request='rect',script='(()=>{let r=document.querySelector("button").getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()')
  rect=until(lambda e:e['event']=='eval' and e['request']=='rect')['value']
  for kind,buttons in [('press',['left']),('release',[])]: send(op='mouse',id=1,kind=kind,x=rect['x'],y=rect['y'],button='left',buttons=buttons,modifiers=[])
  until(lambda e:e['event']=='title' and e['title']=='clicked')
  send(op='resize',id=1,width=320,height=200,scale=2)
  frame=until(lambda e:e['event']=='frame' and e['width']==640 and e['height']==400)
  send(op='eval',id=1,request='layout',script='window.innerWidth')
  assert abs(until(lambda e:e['event']=='eval' and e['request']=='layout')['value']-320)<5
  send(op='eval',id=1,request='focus',script='document.querySelector("input").focus(); document.querySelector("input").select(); true')
  until(lambda e:e['event']=='eval' and e['request']=='focus')
  send(op='edit',id=1,action='copy')
  assert until(lambda e:e['event']=='clipboard')['text']=='x café ☃ 😀 longer committed text'
  send(op='edit',id=1,action='paste',text='hello')
  send(op='eval',id=1,request='pasted',script='document.querySelector("input").value')
  assert until(lambda e:e['event']=='eval' and e['request']=='pasted')['value']=='hello'
  for script, kind in [('alert("x"); 7', 'alert'), ('confirm("x")', 'confirm'), ('prompt("x")', 'prompt')]:
   send(op='eval',id=1,request=kind,script=script)
   until(lambda e:e['event']=='error' and kind in e['message'])
   result=until(lambda e:e['event']=='eval' and e['request']==kind)
   if kind != 'alert': assert result['value'] in (False, None)
  send(op='create',id=2,url=(p/'second.html').as_uri())
  until(lambda e:e['event']=='load' and e['id']==2 and not e['loading'])
  send(op='eval',id=2,request='second',script='document.querySelector("h1").textContent')
  assert until(lambda e:e['event']=='eval' and e['request']=='second')['value']=='Second'
  for bad in ['javascript:alert(1)','data:text/html,hello','file://remote/tmp/x.html','https://user:pass@example.com/','file:///tmp/x.html?q=1']:
   send(op='load',id=1,url=bad)
   assert until(lambda e:e['event']=='error' and e['id']==1)['message']=='Invalid browser URL'
  send(op='load',id=1,url=(p/'second.html').as_uri())
  until(lambda e:e['event']=='load' and e['id']==1 and not e['loading'])
  send(op='back',id=1)
  until(lambda e:e['event']=='load' and e['id']==1 and not e['loading'])
  send(op='eval',id=1,request='back',script='document.querySelector("h1").textContent')
  assert until(lambda e:e['event']=='eval' and e['request']=='back')['value']=='Hello'
  send(op='forward',id=1)
  until(lambda e:e['event']=='load' and e['id']==1 and not e['loading'])
  send(op='eval',id=1,request='forward',script='document.querySelector("h1").textContent')
  assert until(lambda e:e['event']=='eval' and e['request']=='forward')['value']=='Second'
  send(op='visible',id=1,value=False)
  send(op='eval',id=1,request='hidden',script='document.body.style.background="red"; true')
  until(lambda e:e['event']=='eval' and e['request']=='hidden')
  time.sleep(.2)
  assert not select.select([proc.stdout],[],[],.3)[0], 'hidden page emitted output'
  print('PASS: pixels, HiDPI, JS, input, clipboard, views, navigation policy and history')
 finally:
  try: send(op='quit')
  except BrokenPipeError: pass
  try: proc.wait(timeout=5)
  except subprocess.TimeoutExpired: proc.kill(); proc.wait()
