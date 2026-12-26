// Run against the production web build. All requests are intercepted in-process.
import { chromium, expect } from '@playwright/test';
import { readFile, mkdir } from 'node:fs/promises';
import { resolve, extname } from 'node:path';
import assert from 'node:assert/strict';

const now = Date.now();
const agent = {id:'a',name:'Atlas',provider:'codex',hostId:'local',color:'#457fee',cwd:'/tmp',skills:[],expertise:[],responsibilities:[],instructions:'',description:''};
const task = {id:'t',nativeSessionId:null,title:'Browser toolbar',provider:'codex',agentId:'a',hostId:'local',status:'running',createdAt:now-120000,updatedAt:now,archived:false,cwd:'/tmp',model:'',sandbox:'read-only',channelId:null,projectId:null,parentTaskId:null};
const snapshot = {
  hosts:[{id:'local',kind:'local',name:'Desktop'}], agents:[agent,{...agent,id:'hidden',internal:true}],
  tasks:[task,{...task,id:'t2',title:'Mobile layout'}, {...task,id:'t3',archived:true,title:'Archived'}, {...task,id:'secret',title:'Private',agentId:'hidden'}],
  settings:{theme:'dark',interfaceScale:100,accent:'#ff9f0a',sidebarView:'standard',busyMessageMode:'queue'},
  events:[{id:'e',taskId:'t',kind:'agent_progress',title:'Checking zoom controls',createdAt:now-61000},
    {id:'old',taskId:'t2',kind:'agent_progress',title:'Previous turn',createdAt:now-90000}],
  messages:['t','t2'].map(taskId=>({taskId,role:'user',createdAt:now-65000})),channels:[],projects:[],collaborations:[],queuedMessages:[],
  approvalRequests:[{id:'req',taskId:'t2',status:'pending',summary:'Secret instruction',createdAt:now-6000,provider:'codex',risk:'high',tool:'shell',detail:JSON.stringify({command:'x'.repeat(800)})}],
  workPlans:[{taskId:'t',status:'active',updatedAt:now,items:[
    {title:'Verified fixed header',status:'completed',updatedAt:now},
    {title:'Check browser resizing',status:'in_progress',updatedAt:now-1},
    {title:'Run layout tests',status:'pending',updatedAt:now},
    {title:'Publish changes',status:'pending',updatedAt:now}]}]
};
const usage = {subscriptions:[{provider:'codex',hostId:'local',source:'test',state:'available',windows:[{key:'primary',label:'5h',usedPercent:42},{key:'weekly',label:'Week',usedPercent:22}]}],
  recentRuns:[{taskId:'t',startedAt:now-60000,final:false,tokens:{total:500},costUsd:1},{taskId:'t',startedAt:now-180000,finishedAt:now-120000,final:true,tokens:{total:1000},costUsd:0.25}]};
usage.subscriptions.push({provider:'gemini',hostId:'local',source:'gemini-cli',state:'available',windows:[{key:'primary',label:'Daily',usedPercent:36}]});
usage.subscriptions.push({...usage.subscriptions[0],codexHome:'second',accountLabel:'Second',windows:[{key:'primary',label:'5h',usedPercent:15}]});
const out='artifacts/gpui/dashboard';
await mkdir(out,{recursive:true});
const browser = await chromium.launch();
try {
  const page = await browser.newPage({viewport:{width:1440,height:1000}});
  const failures = [];
  page.on('pageerror', e => {console.error(e.message); failures.push(e.message)});
  let revision='1', sample=0, unchanged=0, fail=false, expired=false;
  const calls=[], decisions=[];
  const request=snapshot.approvalRequests[0];
  await page.route('**/*',async route=>{
    const url=new URL(route.request().url());
    if(url.origin!=='http://127.0.0.1:19436') return route.abort();
    if(url.pathname==='/desktop-appearance.json') return route.fulfill({json:{dark:true,scale:100,motion:true,controlRadius:3,palette:{
      paper:'#1c1c1e',sidebar:'#161618',panel:'#2c2c2e',soft:'#3a3a3c',line:'#565658',code:'#0e0e10',ink:'#f5f5f7',muted:'#98989d',accent:'#ff9f0a'
    }}});
    if(url.pathname==='/api/access') return route.fulfill({json:{required:true}});
    if(url.pathname==='/api/invoke'){
      if(expired || route.request().headers().authorization!=='Bearer 123456') return route.fulfill({status:401,json:{}});
      const {command,args}=route.request().postDataJSON();
      calls.push(command);
      let result;
      if(command==='get_command_capabilities') result={protocolVersion:1,commands:['invoke_ui_mutation','get_ui_delta','get_process_metrics','get_usage_overview']};
      else if(command==='invoke_ui_mutation'){
        decisions.push(args);
        snapshot.approvalRequests=[];
        revision+='a';
        result=null;
      }else if(command==='get_ui_delta'){
        if(fail)return route.fulfill({status:503,json:{ok:false}});
        if(args.revision===revision)unchanged++;
        result={revision,snapshot:args.revision===revision?null:snapshot};
      }else if(command==='get_usage_overview')result=args?.footerTaskId ? {...usage,sessionCost:{
        taskId:args.footerTaskId,nativeSessionId:null,clearedAt:null,usd:args.footerTaskId==='t'?2.75:null,
        totalTokens:args.footerTaskId==='t'?3200:4500,source:'Estimated API price'}} : usage;
      else if(command==='get_process_metrics'){
        sample++;
        result={sampledAt:now+sample*2000,rootPid:12,processes:[],logicalCpuCount:4,cpuTimeMs:sample*1600,residentMemoryBytes:(500+sample)*1048576};
      }else return route.fulfill({status:400,json:{ok:false}});
      return route.fulfill({json:{ok:true,result}});
    }
    const file=resolve('build','.'+(url.pathname==='/'?'/index.html':url.pathname));
    if(!file.startsWith(resolve('build')+'/'))return route.abort();
    let body;
    try{body=await readFile(file)}catch{return route.fulfill({status:404})}
    if(url.pathname==='/')body=body.toString().replace('<head>','<head><meta name="monitter-lan" content="1">');
    return route.fulfill({body,contentType:({'.html':'text/html','.js':'application/javascript','.css':'text/css','.woff2':'font/woff2','.png':'image/png'})[extname(file)]??'application/octet-stream'});
  });
  await page.goto('http://127.0.0.1:19436/?dashboard=1');
  await expect(page.locator('.receiver')).toHaveCount(0);
  await page.getByLabel('LAN access code',{exact:true}).fill('123456');
  await page.getByRole('button',{name:'Connect',exact:true}).click();
  await expect(page.locator('.receiver')).toBeVisible();
  const cookie=(await page.context().cookies()).find(c=>c.name==='monitter-pairing-19436');
  assert(cookie?.value==='lan' && cookie.sameSite==='Strict' && cookie.expires>now/1000);
  await page.evaluate(()=>sessionStorage.clear());
  await page.reload();
  const view=page.locator('.receiver');
  await expect(view.locator('.card')).toHaveCount(2);
  await expect(view.locator('h1')).toHaveText('Agents');
  await expect(view).not.toContainText('Times use the latest 50 runs');
  await expect(view.locator('h1 img')).toHaveCSS('width','20px');
  const dot=view.locator('header .sync');
  await expect(dot).toHaveText('');
  await expect(dot).toHaveAccessibleName('Connected');
  await expect(view).toContainText('Checking zoom controls');
  await expect(view).toContainText('Verified fixed header');
  await expect(view).not.toContainText('Secret instruction');
  const meter=view.locator('.card:not(.waiting) .meter');
  await expect(meter).toContainText('$2.75');
  await expect(view.locator('.waiting .meter')).toContainText('4.5K');
  await expect(view.locator('button.meter')).toHaveCount(0);
  await meter.hover();
  await expect(meter).toHaveCSS('background-color','rgba(0, 0, 0, 0)');
  await expect(meter).toHaveCSS('box-shadow','none');
  await meter.click();
  await expect(meter).toContainText('3.2K');
  await meter.getByRole('checkbox').press('Space');
  await expect(meter).toContainText('$2.75');
  await expect(view.locator('header')).not.toContainText('Workspace');
  // Only Codex is running, but the workspace row includes every provider.
  const rings=view.locator('.harness-usage .usage-ring');
  const expectWorkspaceRings=async()=>{
    await expect(rings).toHaveCount(5);
    assert.deepEqual(await rings.evaluateAll(nodes=>nodes.map(el=>el.getAttribute('aria-label').split(':')[0])),
      ['Codex','Claude','Gemini','MiniMax','OpenCode Go']);
    await expect(rings.nth(2)).toHaveAccessibleName('Gemini: 36% used in Daily');
    await expect(view.locator('.usage-provider.unavailable')).toHaveCount(3);
  };
  await expect(rings.first()).toHaveAccessibleName('Codex: 42% used in 5h');
  await expectWorkspaceRings();
  await expect(rings.first().locator('.ring-weekly')).toHaveAttribute('stroke-dashoffset','78');
  await view.getByRole('button',{name:'Next Codex account'}).click();
  await expect(rings.first()).toHaveAccessibleName('Codex: 15% used in 5h');
  await view.getByRole('button',{name:'Previous Codex account'}).click();
  await view.locator('.usage-ring-wrap').first().click();
  const usageDialog=page.getByRole('dialog',{name:'Codex usage'});
  await expect(usageDialog).toContainText('42%');
  await expect(usageDialog).toContainText('22%');
  await page.keyboard.press('Escape');
  await expect(usageDialog).toHaveCount(0);
  await expect(view).toContainText('20%',{timeout:8000});
  assert(unchanged>0);
  await expect(view.locator('.frame')).toHaveCSS('background-color','rgb(28, 28, 30)');
  await expect(view.locator('.card .sparkle-field[data-effect="sparkles"]')).toHaveCount(1);
  const expectAnimationHeight = async (field, percent) => {
    await expect(field).toHaveCSS('--pane-extent',percent+'%');
    const height = await field.evaluate(el => 100 * el.offsetHeight / el.parentElement.clientHeight);
    assert(Math.abs(height-percent)<1, `Expected ${percent}% animation height, got ${height}%`);
  };
  const frontField = view.locator('.card .sparkle-field');
  await expectAnimationHeight(frontField,20);
  snapshot.settings.activityAnimationExtent=65;
  revision='height';
  await expectAnimationHeight(frontField,65);
  const spinner = view.locator('.running .spinner');
  await expect(spinner).toHaveCount(1);
  await expect(view.locator('.waiting .spinner')).toHaveCount(0);
  assert.equal(await spinner.evaluate(el=>el.getAnimations().length),1);
  await expect(view.locator('.waiting .sparkle-field')).toHaveCount(0);
  const plan=view.locator('.back .plan');
  const flip=view.locator('.flip-toggle');
  await expect(flip).toHaveCount(1);
  await expect(flip).toHaveAccessibleName('Show work plan for Browser toolbar');
  await expect(view.locator('.back')).toHaveAttribute('inert','');
  await flip.click();
  await expect(flip).toHaveAccessibleName('Show status for Browser toolbar');
  await expect(view.locator('.back')).toHaveCSS('transform','matrix(1, 0, 0, 1, 0, 0)');
  await expect(view.locator('.back strong')).toHaveText('Browser toolbar');
  const back=view.locator('.back');
  await expect(back.locator('.sparkle-field[data-effect="sparkles"]')).toHaveCount(1);
  await expect(view.locator('.flipped .card .sparkle-field')).toHaveCount(0);
  await expectAnimationHeight(back.locator('.sparkle-field'),65);
  snapshot.settings.activityAnimationExtent=90;
  revision='height-max';
  await expectAnimationHeight(back.locator('.sparkle-field'),90);
  await expect(back).toHaveCSS('border-radius','3px');
  const checkFaces=async()=>back.evaluate(el=>{
    const bar=el.querySelector('.track').getBoundingClientRect();
    const count=el.querySelector('small').getBoundingClientRect();
    const list=el.querySelector('.plan').getBoundingClientRect();
    return getComputedStyle(el).backgroundColor!==getComputedStyle(el.parentElement.querySelector('.card')).backgroundColor
      && bar.right<count.left && Math.abs(bar.y+bar.height/2-count.y-count.height/2)<1
      && list.height>0 && list.bottom<=count.top && list.top>=el.querySelector('strong').getBoundingClientRect().bottom;
  });
  assert(await checkFaces());
  const palette=await view.getAttribute('style');
  await view.evaluate(el=>el.style.cssText+=';--tile:white;--fg:#191919;--highlight:#2460df;--edge:#aaa;--ok:#167044;--base:#eee;');
  assert(await checkFaces());
  await page.screenshot({path:out+'/plan-light.png'});
  await view.evaluate((el,palette)=>el.setAttribute('style',palette),palette);
  await expect(plan.locator('li')).toHaveCount(4);
  await expect(view.locator('.card:not(.waiting)')).toHaveAttribute('inert','');
  await expect(plan).toHaveCount(1);
  await expect(plan.locator('.focus')).toContainText('Check browser resizing');
  await expect(view.locator('.back small')).toHaveText('2/4');
  await expect(plan).toContainText('Run layout tests');
  await expect(plan).toContainText('Publish changes');
  await expect(plan).toHaveCSS('mask-image',/linear-gradient/);
  await page.screenshot({path:out+'/plan.png'});
  await page.clock.install();
  await page.mouse.move(1,1);
  await page.clock.fastForward(29000);
  await expect(flip).toHaveAccessibleName('Show status for Browser toolbar');
  await flip.hover();
  await page.clock.fastForward(31000);
  await expect(flip).toHaveAccessibleName('Show status for Browser toolbar');
  await page.mouse.move(1,1);
  await page.clock.fastForward(30000);
  await expect(flip).toHaveAccessibleName('Show work plan for Browser toolbar');
  await flip.click();
  await flip.press('Enter');
  await expect(view.locator('.card:not(.waiting)')).toHaveCSS('transform','none');
  await expect(view.locator('.card .detail').last()).toContainText('Checking zoom controls');
  const expectAlignedBottoms=async()=>{
    const cards=await view.locator('.flip').last().boundingBox();
    const milestones=await view.locator('.milestones').boundingBox();
    assert(Math.abs(cards.y+cards.height-milestones.y-milestones.height)<1,'Card and Milestones bottoms differ');
  };
  await expectAlignedBottoms();
  const stack = await view.locator('.cards').boundingBox();
  const tile = await view.locator('.card').first().boundingBox();
  assert(Math.abs(stack.y+stack.height-tile.y-tile.height)<2);
  await page.screenshot({path:out+'/desktop.png'});
  const dialog=view.getByRole('dialog');
  await view.locator('.request').click();
  await expect(dialog).toContainText('Secret instruction');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  assert(calls.every(c=>c.startsWith('get_')));
  await view.locator('.waiting').click();
  await dialog.locator('.approve').click();
  await expect(dialog).toHaveCount(0);
  await expect(view.locator('.request')).toHaveCount(0);
  snapshot.approvalRequests=[{...request,id:'second'}];
  revision='second';
  await expect(view.locator('.request')).toHaveCount(1);
  for(const width of [1440,1341,1340,1280,1024,768,430,390,320]){
    await page.setViewportSize({width,height:844});
    const frame=view.locator('.frame');
    const boxed=width>1340;
    await expect(frame).toHaveCSS('border-top-width',boxed?'1px':'0px');
    await expect(frame).toHaveCSS('box-shadow',boxed?/ \/ 0\.4\) 0px 0px 200px 0px$/:'none');
    await expect(frame).toHaveCSS('padding-left',boxed?'24px':'0px');
    await expect(frame).toHaveCSS('border-radius',boxed?'3px':'0px');
    await expect(view.locator('.card').first()).toHaveCSS('border-radius','3px');
    const box=await frame.boundingBox();
    assert.equal(box.width,boxed?1292:width-48);
    assert.equal(box.x,(width-box.width)/2);
    if(!boxed) assert.equal(box.y,24);
  }
  for(const [width,height] of [[320,480],[390,844],[768,650],[1024,360],[1280,900]]){
    await page.setViewportSize({width,height});
    await expect(view.locator('.frame')).toHaveCSS('border-top-width','0px');
    const {gap,scrolls}=await view.evaluate(el=>{
      el.scrollTop=el.scrollHeight;
      const gap=el.getBoundingClientRect().bottom-el.querySelector('.columns').getBoundingClientRect().bottom;
      const scrolls=el.scrollTop>0;
      el.scrollTop=0;
      return {gap,scrolls};
    });
    assert(scrolls ? Math.abs(gap-24)<1 : gap>=23.5, `Bottom gap at ${width}×${height} was ${gap}px`);
  }
  for(const width of [320,390,430,768,1024]){
    await page.setViewportSize({width,height:844});
    assert(await view.evaluate(el=>el.scrollWidth<=el.clientWidth));
    await view.locator('.request').click();
    await expect(dialog).toBeVisible();
    assert(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().bottom<=innerHeight));
    await dialog.getByText('Close',{exact:true}).click();
    if(width===390)await page.screenshot({path:out+'/iphone.png'});
  }
  await page.setViewportSize({width:320,height:480});
  await view.locator('.request').click();
  await dialog.locator('.deny').click();
  await expect(view.locator('.request')).toHaveCount(0);
  snapshot.approvalRequests=[{...request,id:'form',input:{kind:'form',schema:{properties:{name:{type:'string'}}}}}];
  revision='form';
  await view.locator('.waiting').click({timeout:6000});
  await dialog.getByRole('textbox').fill('Test');
  await dialog.getByText('Submit response').click();
  await expect(view.locator('.request')).toHaveCount(0);
  assert.deepEqual(decisions,[
    {command:'resolve_approval',args:{approvalId:'req',decision:'approve_once'}},
    {command:'resolve_approval',args:{approvalId:'second',decision:'deny'}},
    {command:'resolve_input',args:{approvalId:'form',response:{name:'Test'}}}
  ]);
  assert.equal(page.url(),'http://127.0.0.1:19436/?dashboard=1');
  snapshot.approvalRequests=[{...request,id:'external'}];
  revision='external';
  await view.locator('.request').click({timeout:6000});
  await expect(dialog).toBeVisible();
  snapshot.settings.activityAnimation='grid';
  snapshot.approvalRequests=[];
  snapshot.events[0].title='Zoom checks passed';
  snapshot.workPlans[0].items[1].status='completed';
  snapshot.workPlans[0].items[2].status='in_progress';
  snapshot.agents.push({...agent,id:'g',provider:'acp',acp:{command:'/usr/bin/agy',args:['acp']}});
  snapshot.tasks.push({...task,id:'g1',agentId:'g',provider:'acp',title:'Gemini check'},
    {...task,id:'m1',agentId:'g',provider:'acp',acp:{command:'mcode',args:[]},title:'MiniMax check'});
  snapshot.tasks.push({...task,id:'done',status:'completed',title:'Release checks'},
    {...task,id:'fallback',status:'completed',title:'Tablet layout'});
  snapshot.messages.push(
    {taskId:'done',role:'assistant',phase:'final_answer',text:'**Passed** all 12 checks.\nVerified the mobile layout.',createdAt:now-100},
    {taskId:'done',role:'assistant',phase:'commentary',text:'Still checking',createdAt:now},
    {taskId:'fallback',role:'assistant',text:'Previous turn',createdAt:now-5000},
    {taskId:'fallback',role:'user',text:'Check again',createdAt:now-4000});
  snapshot.events.push({taskId:'fallback',kind:'agent_progress',title:'Tablet checks passed',createdAt:now});
  revision='2';
  await expect(view.locator('.request')).toHaveCount(0);
  await expect(dialog).toHaveCount(0);
  await expect(view.locator('.card .detail')).toContainText(['Zoom checks passed','Working…']);
  await expect(view).not.toContainText('Previous turn');
  await expect(view.locator('.card .sparkle-field[data-effect="grid"]')).toHaveCount(4);
  await expectAnimationHeight(frontField.first(),90);
  await page.emulateMedia({reducedMotion:'reduce'});
  await expect(spinner).toHaveCount(4);
  assert.equal(await spinner.first().evaluate(el=>el.getAnimations().length),0);
  const completed = view.locator('.card[data-outcome="completed"]');
  await expect(completed.locator('.detail')).toHaveText(['Passed all 12 checks. Verified the mobile layout.', 'Tablet checks passed']);
  const expectCompactCards=async()=>{
    const full=await view.locator('.flip:has(.running)').first().boundingBox();
    const heights=await completed.evaluateAll(cards=>cards.map(card=>card.parentElement.getBoundingClientRect().height));
    assert(heights.length && heights.every(h=>Math.abs(h-full.height*.6)<1),
      'Expected 60% of '+full.height+', got '+heights);
    assert(await completed.evaluateAll(cards=>cards.every(card=>card.scrollHeight<=card.clientHeight+1 && card.scrollWidth<=card.clientWidth+1)));
  };
  await expectCompactCards();
  await expect(completed.locator('.spinner')).toHaveCount(0);
  await expect(completed.locator('.outcome-corner .lucide-check')).toHaveCount(2);
  await expect(completed.first().locator('.detail')).toHaveCSS('opacity','0.5');
  await flip.click();
  await expect(view.locator('.back')).toHaveCSS('transition-duration','0s');
  assert(await checkFaces());
  await expect(view.locator('.back small')).toHaveText('3/4');
  await expect(plan.locator('.focus')).toContainText('Run layout tests');
  await expectWorkspaceRings();
  await expect(view.locator('.card').filter({hasText:'Gemini check'})).toContainText('Atlas · Gemini');
  await page.setViewportSize({width:1440,height:1000});
  await expectCompactCards();
  await expectAlignedBottoms();
  await page.screenshot({path:out+'/mixed.png',fullPage:true});
  // Transition an existing card to error and give it a plan button in the same corner.
  snapshot.tasks.find(t=>t.id==='fallback').status='error';
  snapshot.workPlans.push({...snapshot.workPlans[0],taskId:'fallback',status:'closed'});
  revision='3';
  const failed=view.locator('.card[data-outcome="error"]');
  await expect(failed.locator('.outcome-corner .lucide-x')).toHaveCount(1);
  await expect(failed.locator('.detail')).toHaveText('Turn failed');
  await expect(completed).toHaveCount(1);
  await expect(view.locator('.outcome-corner')).toHaveCount(2);
  for(const width of [320,1024,1440]){
    await page.setViewportSize({width,height:1000});
    await expectCompactCards();
    if(width>980)await expectAlignedBottoms();
    assert(await rings.evaluateAll(nodes=>{
      const row=nodes[0].closest('.usage-rings').getBoundingClientRect();
      let right=row.left;
      return nodes.every(node=>{
        const box=node.getBoundingClientRect();
        const fits=box.left>=right && box.right<=row.right && box.width>0;
        right=box.right;
        return fits;
      });
    }), 'Usage rings overlap or clip at '+width);
    for(const [card,color] of [[completed,'rgb(25, 135, 84)'],[failed,'rgb(209, 48, 66)']]){
      await expect(card.locator('.outcome-corner')).toHaveCSS('background-color',color);
      const tint=await card.evaluate(el=>{
        const overlay=getComputedStyle(el,'::before');
        return [overlay.backgroundColor,overlay.opacity,overlay.inset,overlay.pointerEvents];
      });
      assert.deepEqual(tint,[color,'0.05','0px','none']);
      assert(await card.evaluate(el=>{
        const box=el.getBoundingClientRect();
        const mark=el.querySelector('.outcome-corner svg').getBoundingClientRect();
        const toggle=el.parentElement.querySelector('.flip-toggle')?.getBoundingClientRect();
        const label=el.querySelector('.title b').getBoundingClientRect();
        return mark.top>box.top && mark.right<box.right && mark.top-box.top<10 && box.right-mark.right<10
          && label.right<(toggle?.left ?? mark.left) && (!toggle || toggle.right<mark.left);
      }), 'Corner icon overlaps the status or work plan button at '+width);
    }
  }
  await failed.screenshot({path:out+'/error.png'});
  const completedTitle=completed.first().locator(".open-card");
  await completedTitle.hover();
  await expect(completedTitle).toHaveCSS("background-color","rgba(0, 0, 0, 0)");
  await completed.first().screenshot({path:out+'/completed.png'});
  // A finished task with a plan stays compact on both faces.
  snapshot.tasks.find(t=>t.id==='fallback').status='completed';
  revision='closed';
  await expect(completed).toHaveCount(2);
  const closedPlan=view.getByRole('button',{name:'Show work plan for Tablet layout'});
  await closedPlan.click();
  await expectCompactCards();
  await expectAlignedBottoms();
  await expect(view.locator('.compact.flipped .plan')).toBeVisible();
  await view.getByRole('button',{name:'Show status for Tablet layout'}).click();
  fail=true;
  await expect(dot).toHaveAccessibleName(/Offline/,{timeout:6000});
  await expect(view.locator('.open-card').first()).toBeDisabled();
  await expect(view.locator('.sparkle-field')).toHaveCount(0);
  fail=false;
  await expect(dot).toHaveAccessibleName('Connected',{timeout:8000});
  assert.deepEqual(calls.filter(c=>!c.startsWith('get_')),Array(3).fill('invoke_ui_mutation'));
  await page.goto('http://127.0.0.1:19436/');
  const launch=page.getByRole('button',{name:'Agent dashboard',exact:true});
  await expect(launch).toBeVisible();
  await expect(launch).toHaveText('');
  await expect(page.locator('.sidebar-statistics .dashboard-launch')).toHaveCount(0);
  const logo=page.locator('.brand-logo-button');
  const iconBox=await launch.boundingBox(), logoBox=await logo.boundingBox();
  assert(iconBox.x+iconBox.width<=logoBox.x && iconBox.y<60);
  await page.locator('.brand').screenshot({path:out+'/header.png'});
  await launch.click();
  await expect(view).toBeVisible();
  await expectAnimationHeight(frontField.first(),90);
  await page.goto('http://127.0.0.1:19436/?dashboard=1');
  await expect(view).toBeVisible();
  expired=true;
  await expect(view).toHaveCount(0,{timeout:6000});
  await expect(page.getByLabel('LAN access code',{exact:true})).toBeVisible();
  assert(!(await page.context().cookies()).some(c=>c.name==='monitter-pairing-19436'));
  // The marker alone grants no access. Missing device keys require pairing.
  await page.context().addCookies([{url:page.url(),name:'monitter-pairing-19436',value:'owner'}]);
  await page.route('**/mobile?**',route=>route.fulfill({contentType:'text/html',body:'Pair'}));
  await page.reload({waitUntil:'commit'});
  await page.waitForURL('**/mobile?owner=1&dashboard=1',{timeout:6000});
  assert(!(await page.context().cookies()).some(c=>c.name==='monitter-pairing-19436'));
  assert.deepEqual(failures,[]);
  console.log('Dashboard gate, modal approvals and input, revisions, metrics, usage, exclusions, phone widths, disconnect and revocation passed.');
} finally { await browser.close(); }
