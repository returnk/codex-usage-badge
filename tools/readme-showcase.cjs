// Render documentation scenes with the released frontend, without changing its CSS.
// Run: node tools/readme-showcase.cjs; capture the printed URL with agent-browser.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const {pathToFileURL}=require('node:url');
const root=path.resolve(__dirname,'..'),web=path.join(root,'CodexBadge.Tauri/web');
const out=path.join(root,'CodexBadge.Tauri/artifacts/readme-showcase');
fs.mkdirSync(out,{recursive:true});
const names=['index.html','style.css','liquid-material.css','main.js','glass.js','liquid-heightfield.js','liquid-material.js'];
const sources=Object.fromEntries(names.map(n=>[n,fs.readFileSync(path.join(web,n),'utf8')]));
const textures=Object.fromEntries(['panel','capsule','circle'].map(n=>[n,'data:image/svg+xml;base64,'+fs.readFileSync(path.join(web,'assets/glass',n+'.svg')).toString('base64')]));
const inputs=[...names,...Object.keys(textures).map(n=>'assets/glass/'+n+'.svg')];
fs.writeFileSync(path.join(out,'inputs.json'),JSON.stringify({version:'0.3.6',files:Object.fromEntries(inputs.map(n=>[n,crypto.createHash('sha256').update(fs.readFileSync(path.join(web,n))).digest('hex')]))},null,2));
function mock(state,dark){
  const listeners={};window.showcaseState=state;window.showcaseListeners=listeners;
  window.LiquidStudyTextures=parent.showcaseTextures;
  const media=window.matchMedia.bind(window);
  window.matchMedia=q=>q==='(prefers-color-scheme: dark)'?{matches:dark,addEventListener(){}}:media(q);
  window.addEventListener('error',e=>parent.showcaseErrors.push(e.message));
  window.addEventListener('unhandledrejection',e=>parent.showcaseErrors.push(String(e.reason)));
  window.fetch=()=>Promise.reject(new Error('Documentation scenes block network access'));
  window.__TAURI__={core:{invoke:async(command,args={})=>{
    if(command==='get_state')return state;
    if(command==='report_detail_height')frameElement.style.height=args.height+'px';
    if(command==='toggle_credit'){state.creditOpen=!state.creditOpen;listeners['state-updated']?.();parent.showcaseCredit?.(state.creditOpen);}
    return true;
  }},event:{listen:async(name,fn)=>{listeners[name]=fn;return()=>{};}}};
}
function scene(){
 const mode=new URLSearchParams(location.search).get('mode')||'hero';document.body.dataset.mode=mode;
 window.showcaseErrors=[];const root=document.getElementById('scene');
 function frame(host,id,view,theme='liquid',dark=false){
  const el=document.createElement('iframe');el.dataset.view=view;el.dataset.id=id;el.title=id;
  const [w,h]=view==='capsule'?(id.includes('circle')?[28.8,28.8]:[72,34]):view==='credit'?[205,54]:[270,199];
  el.style.width=w+'px';el.style.height=h+'px';host.append(el);
  const state={theme,capsule:'86%',fiveHour:86,weekly:38,fiveReset:'将于 21:25 重置',weekReset:'11/4 17:36 重置',quotaMode:'five-hour',weeklyExhausted:false,freshness:'fresh',progressBand:'green',credits:[{expiresAt:1793808000},{expiresAt:1793894400}],creditCount:2,creditOpen:false,topmost:!id.includes('circle'),planLabel:'PLUS',hintMessages:[],hintLevel:'none',detailSession:1,menuRequestId:1};
  let page=showcaseSources['index.html'];
  page=page.replace('<head>','<head><base href="'+showcaseBase+'"><script>('+showcaseMock+')('+JSON.stringify(state)+','+dark+');<\/script>');
  page=page.replace(/<link rel="stylesheet" href="([^"]+)">/g,(_,name)=>'<style>'+showcaseSources[name]+'</style>');
  page=page.replace(/<script src="([^"]+)"[^>]*><\/script>/g,(_,name)=>'<script>'+showcaseSources[name].replace('location.search',JSON.stringify('?view='+view))+'<\/script>');
  el.srcdoc=page;return el;
 }
 const footer='<div class="foot">v0.3.6 实际界面渲染 · 演示额度与工作区背景 / Rendered UI · demo data & workspace</div>';
 const label=(tag,title,sub)=>'<div class="heading"><span>'+tag+'</span><h1>'+title+'</h1><p>'+sub+'</p></div>';
 if(mode==='hero'||mode==='motion'){
  root.innerHTML='<div class="hero-copy"><div class="eyebrow">余量 / CODEX BADGE</div><h1>额度留在侧边，<br>专注眼前的工作。</h1><p>悬停查看 5 小时与本周额度，<br>重置时间和可用机会也一目了然。</p><div class="chips"><span>贴合侧栏</span><span>悬停展开</span><span>三档主题</span></div></div><div class="workspace"><div class="window-top"><i></i><i></i><i></i><span>工作区 / Workspace</span></div><div class="rail"><div class="rail-mark">◈</div><div id="badge-slot"></div><div class="host-update">↓</div><div class="host-avatar">DE</div></div><div class="sidebar"><div class="sidebar-title">最近项目</div><div class="project active">界面细节整理</div><div class="work-line long"></div><div class="work-line"></div><div class="work-line short"></div></div><div class="work-content"><div class="work-title">继续你的工作</div><div class="work-line long"></div><div class="work-line"></div><div class="work-card"><div class="work-line long"></div><div class="work-line"></div><div class="work-line short"></div></div></div><div id="popover"></div><div class="scene-note">工作区背景示意 / Illustrative workspace</div></div><div class="hero-caption"><span class="status-dot"></span><span id="interaction-caption">悬停查看额度 / Hover to see your quota</span></div>'+footer;
  const badge=frame(document.getElementById('badge-slot'),'hero-circle','capsule');
  frame(document.getElementById('popover'),'hero-detail','detail');
  window.setShowcaseOpen=open=>{root.classList.toggle('open',open);document.getElementById('interaction-caption').textContent=open?'悬停查看额度 / Hover to see your quota':'轻量圆形徽章 / Compact sidebar badge';};
  window.bindShowcaseHover=()=>{
   const d=badge.contentDocument;
   d.querySelector('.capsule').addEventListener('pointerenter',()=>setShowcaseOpen(true));
   root.querySelector('.workspace').addEventListener('pointerleave',()=>setShowcaseOpen(false));
  };
  setShowcaseOpen(mode==='hero');
 }else if(mode==='themes'){
  root.innerHTML=label('APPEARANCE / 主题','三档主题，同一份余量。','冰澜、暖雾与跟随系统；系统主题自动适配明暗。')+'<div class="theme-grid"></div>'+footer;
  for(const [title,sub,theme,dark]of [['冰澜','Binglan · 默认 / Default','liquid',false],['暖雾','Warm Fog','frost',false],['跟随系统 · 浅色','System · Light','system',false],['跟随系统 · 深色','System · Dark','system',true]]){
   const tile=document.createElement('div');tile.className='theme-tile'+(dark?' dark':'');
   tile.innerHTML='<div class="theme-name">'+title+'<small>'+sub+'</small></div><div class="theme-badges"></div><div class="theme-detail"></div>';
   root.querySelector('.theme-grid').append(tile);
   frame(tile.querySelector('.theme-badges'),title+'-circle','capsule',theme,dark);
   frame(tile.querySelector('.theme-badges'),title+'-pill','capsule',theme,dark);
   frame(tile.querySelector('.theme-detail'),title+'-detail','detail',theme,dark);
  }
 }else if(mode==='details'){
  root.innerHTML=label('AT A GLANCE / 功能细节','额度与重置，一次看清。','保持工作节奏，所需信息就在旁边。')+'<div class="detail-scene"><div id="detail-main"></div><div class="credits-label">点击「查看」展开到期明细 / Reset-credit expiry details</div><div id="detail-credits"></div></div><div class="feature-copy"><div><b>01</b><section><h2>五小时与本周额度</h2><p>独立进度条，各自显示重置时间。<br>Separate limits and reset times.</p></section></div><div><b>02</b><section><h2>重置机会明细</h2><p>可用次数与每次到期时间，一眼看清。<br>See available credits and their expiry.</p></section></div><div><b>03</b><section><h2>置顶模式</h2><p>Codex 最小化后仍可查看额度。<br>Keep quota visible while Codex is minimized.</p><div id="detail-pill"></div></section></div></div>'+footer;
  const main=frame(document.getElementById('detail-main'),'feature-detail','detail');
  frame(document.getElementById('detail-credits'),'feature-credits','credit');
  frame(document.getElementById('detail-pill'),'feature-pill','capsule');
  main.addEventListener('load',()=>{main.contentWindow.showcaseState.creditOpen=true;main.contentWindow.showcaseListeners['state-updated']?.();});
 }
 window.waitForShowcase=async()=>{
  for(let i=0;i<200;i++){
   const frames=[...document.querySelectorAll('iframe')];
   if(frames.length&&frames.every(f=>f.contentDocument?.documentElement.dataset.theme&&(!['capsule','detail'].includes(f.dataset.view)||f.contentDocument.documentElement.dataset.theme!=='liquid'||f.contentWindow.BadgeLiquid?.stats?.status==='ready'))){
    await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));return frames.map(f=>({id:f.dataset.id,view:f.dataset.view,theme:f.contentDocument.documentElement.dataset.theme,size:[f.clientWidth,f.clientHeight],live:f.contentWindow.BadgeLiquid?.stats?.status||false}));
   }
   await new Promise(r=>setTimeout(r,30));
  }throw Error('Scene did not become ready');
 };
 window.waitForShowcase().then(()=>window.bindShowcaseHover?.());
}
const css=`
*{box-sizing:border-box}body{margin:0;font:16px 'Segoe UI','Microsoft YaHei',sans-serif;color:#233b48;background:#edf3f5}#scene{position:relative;width:1280px;height:660px;overflow:hidden;background:linear-gradient(120deg,#f3f7f8,#e9f0f3)}iframe{display:block;border:0;background:transparent;transform-origin:top left}h1,h2,p{margin:0}.foot{position:absolute;bottom:15px;left:42px;color:#738791;font-size:12px;letter-spacing:.15px}.hero-copy{position:absolute;left:52px;top:125px;width:420px}.eyebrow{font-size:14px;letter-spacing:2px;color:#687e88;margin-bottom:28px}.hero-copy h1{font-size:42px;line-height:1.45;font-weight:600;letter-spacing:-1px}.hero-copy p{font-size:19px;line-height:1.9;color:#607682;margin-top:25px}.chips{display:flex;gap:10px;margin-top:28px}.chips span{font-size:13px;padding:7px 12px;border:1px solid #d5e0e5;border-radius:20px;color:#58717d}.workspace{position:absolute;left:494px;top:65px;width:738px;height:504px;overflow:hidden;background:#f9fbfc;border:1px solid #d5dfe4;border-radius:20px;box-shadow:0 18px 36px #3a566315}.window-top{height:43px;border-bottom:1px solid #e0e7eb;display:flex;align-items:center;gap:6px;padding:0 17px}.window-top i{width:7px;height:7px;border:1px solid #a6b6bf;border-radius:50%}.window-top span{margin-left:11px;font-size:12px;color:#778b96}.rail{position:absolute;left:0;top:43px;bottom:0;width:70px;background:#edf4f5;border-right:1px solid #e0e8eb}.rail-mark{position:absolute;top:18px;left:26px;font-size:21px;color:#7c939e}#badge-slot{position:absolute;left:15px;top:260px;transform:scale(1.42);transform-origin:top left;width:29px;height:29px}.host-update,.host-avatar{position:absolute;width:36px;height:36px;left:18px;display:grid;place-items:center;border-radius:50%;color:white}.host-update{top:318px;background:#3884f4;font-size:27px;line-height:1}.host-avatar{top:373px;background:#2dc86c;font-size:12px}.sidebar{position:absolute;left:70px;top:43px;bottom:0;width:220px;padding:26px 16px;background:#f6f9fa;border-right:1px solid #e3e9ed}.sidebar-title{font-size:12px;color:#8b9da6;margin:0 0 14px 9px}.sidebar-title.second{margin-top:28px}.project{font-size:13px;padding:10px;color:#5c7380}.project.active{background:#e8eff2;border-radius:7px;color:#304c5c}.work-content{position:absolute;left:320px;top:83px;width:370px}.work-title{font-size:18px;color:#748992;margin-bottom:30px}.work-line{height:8px;width:76%;background:#e9eef1;border-radius:4px;margin:13px 0}.work-line.long{width:100%}.work-line.short{width:49%}.work-card{margin-top:35px;padding:22px;border:1px solid #e4ebef;border-radius:14px;background:#fff8}.scene-note{position:absolute;right:18px;bottom:14px;font-size:10px;color:#98a8af}#popover{position:absolute;left:80px;top:150px;transform:scale(1.42);transform-origin:top left;visibility:hidden;z-index:3}.open #popover{visibility:visible}.hero-caption{position:absolute;left:515px;top:594px;display:flex;gap:9px;align-items:center;font-size:14px;color:#5b7480}.status-dot{width:6px;height:6px;border-radius:50%;background:#4ba67d}.heading{position:absolute;left:46px;top:32px}.heading>span{font-size:12px;color:#82949e;letter-spacing:1.6px}.heading h1{font-size:31px;font-weight:600;margin-top:10px}.heading p{font-size:15px;color:#738894;margin-top:8px}body[data-mode=themes] #scene{height:940px}.theme-grid{position:absolute;left:40px;right:40px;top:150px;display:grid;grid-template-columns:1fr 1fr;gap:20px}.theme-tile{height:365px;border:1px solid #dbe4e8;border-radius:18px;background:#f8fbfc;position:relative}.theme-name{position:absolute;left:24px;top:18px;font-size:19px;font-weight:600}.theme-name small{display:block;font-size:12px;color:#7c909b;font-weight:400;margin-top:4px}.theme-badges{position:absolute;left:386px;top:20px;display:flex;gap:12px;align-items:center;transform:scale(1.35);transform-origin:top left}.theme-detail{position:absolute;left:108px;top:73px;transform:scale(1.38);transform-origin:top left}.theme-tile.dark{background:#1e2932;border-color:#35444e;color:#e2e9ee}.dark .theme-name small{color:#a2b1bc}.detail-scene{position:absolute;left:42px;top:150px;width:560px;height:440px;background:#f7fafb;border:1px solid #dae4e9;border-radius:20px}#detail-main{position:absolute;left:40px;top:23px;transform:scale(1.72);transform-origin:top left}.credits-label{position:absolute;left:52px;top:366px;font-size:12px;color:#718994}#detail-credits{position:absolute;left:52px;top:386px;transform:scale(1.6);transform-origin:top left}.feature-copy{position:absolute;left:650px;top:165px;right:36px}.feature-copy>div{display:flex;gap:22px;margin-bottom:25px}.feature-copy b{font-size:16px;font-weight:400;color:#9aaeb8;letter-spacing:1px;margin-top:4px}.feature-copy h2{font-size:22px;font-weight:600;line-height:1.4}.feature-copy p{font-size:14px;line-height:1.75;color:#758a95;margin-top:8px}#detail-pill{margin-top:12px;transform:scale(1.6);transform-origin:top left}body[data-mode=details] #scene{height:720px}body[data-mode=details] .detail-scene{height:504px}body[data-mode=motion] #scene{width:960px;height:580px}body[data-mode=motion] .hero-copy{display:none}body[data-mode=motion] .workspace{left:110px;top:25px}body[data-mode=motion] .hero-caption{left:130px;top:545px}body[data-mode=motion] .foot{display:none}
`;
const json=value=>JSON.stringify(value).replaceAll('<',String.fromCharCode(92)+'u003c');
fs.writeFileSync(path.join(out,'index.html'),'<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>余量 · 0.3.6 展示素材</title><style>'+css+'</style><main id="scene"></main><script>window.showcaseSources='+json(sources)+';window.showcaseTextures='+json(textures)+';window.showcaseBase='+json(pathToFileURL(web+path.sep).href)+';window.showcaseMock='+json(mock.toString())+';('+scene.toString()+')();</script></html>');
console.log(pathToFileURL(path.join(out,'index.html')).href);
