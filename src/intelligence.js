(function(){
  'use strict';
  var MAP=JSON.parse(document.getElementById('ti-data').textContent), marks={}, notes={};
  var $=function(id){ return document.getElementById(id); };
  // All dynamic text goes through textContent, so web research can never
  // inject markup into this page.
  function el(tag,cls,text){ var e=document.createElement(tag); if(cls) e.className=cls; if(text!=null) e.textContent=text; return e; }
  function usd(x){ return x==null?'—':Number(x).toLocaleString('en-US',{style:'currency',currency:'USD'}); }
  function link(title,url){ if(!/^https?:\/\//i.test(url||'')) return el('span','',title); var a=el('a','',title||url); a.href=url; a.target='_blank'; a.rel='noopener noreferrer'; return a; }
  function sources(list){ var d=el('div','ti-src'); list.forEach(function(s){ var p=el('div'); p.appendChild(link(s.title||s.url,s.url)); d.appendChild(p); }); return d; }

  // ---------- mind map ----------
  var groups=MAP.branches.map(function(b){ return {id:b.id,label:b.label,items:MAP.nodes.filter(function(n){ return n.branch===b.id; })}; });
  groups.push({id:'setups',label:'Strategies',items:MAP.strategies.map(function(s){ return {id:s.id,label:s.label,strategy:s}; })});
  groups=groups.filter(function(g){ return g.items.length; });
  function leaf(n){
    var b=el('button','mm-leaf'+(n.rule||n.strategy?'':' info')+(marks[n.id]?' '+marks[n.id]:''),n.label);
    b.type='button'; b.onclick=function(){ show(n); };
    if(marks[n.id]) b.setAttribute('aria-label',n.label+({pass:', passed',fail:', failed',warn:', caution'}[marks[n.id]]||''));
    return b;
  }
  function place(e,x,y,w,h){ e.style.left=x+'px'; e.style.top=y+'px'; e.style.width=w+'px'; e.style.height=h+'px'; return e; }
  function draw(){
    var c=$('ti-canvas'), W=c.clientWidth; c.textContent=''; c.style.height='';
    c.className=W<1130?'mm-narrow':'';
    if(W<1130){
      groups.forEach(function(g){ var d=el('div','mm-group'), l=el('div','mm-leaves'); d.appendChild(el('div','mm-branch',g.label)); g.items.forEach(function(n){ l.appendChild(leaf(n)); }); d.appendChild(l); c.appendChild(d); });
      return;
    }
    var ROW=36,GAP=20,LW=276,BW=150,RW=150, left=[],right=[], count=function(s){ return s.reduce(function(a,g){ return a+g.items.length*ROW+GAP; },0); };
    groups.slice().sort(function(a,b){ return b.items.length-a.items.length; }).forEach(function(g){ (count(right)<=count(left)?right:left).push(g); });
    [left,right].forEach(function(s){ s.sort(function(a,b){ return groups.indexOf(a)-groups.indexOf(b); }); });
    var H=Math.max(count(left),count(right)), cx=W/2, cy=H/2; c.style.height=H+'px';
    var svg=document.createElementNS('http://www.w3.org/2000/svg','svg'); svg.setAttribute('aria-hidden','true'); c.appendChild(svg);
    function line(x1,y1,x2,y2,cls){ var p=document.createElementNS('http://www.w3.org/2000/svg','path'), m=(x1+x2)/2; p.setAttribute('d','M'+x1+' '+y1+' C'+m+' '+y1+' '+m+' '+y2+' '+x2+' '+y2); if(cls) p.setAttribute('class',cls); svg.appendChild(p); }
    c.appendChild(place(el('div','mm-root','Should I take this trade?'),cx-RW/2,cy-34,RW,68));
    [[left,-1],[right,1]].forEach(function(side){
      var dir=side[1], y=(H-count(side[0]))/2+GAP/2;
      // Leaves hug the outer edge; the branch sits midway to the root.
      var lx=dir>0?W-LW:0, inner=dir>0?lx:lx+LW, bx=(inner+cx+dir*RW/2)/2-BW/2;
      side[0].forEach(function(g){
        var h=g.items.length*ROW, by=y+h/2, state=g.items.some(function(n){ return marks[n.id]==='fail'; })?'fail':g.items.some(function(n){ return marks[n.id]==='pass'; })?'pass':'';
        line(cx+dir*RW/2,cy,dir>0?bx:bx+BW,by,state);
        c.appendChild(place(el('div','mm-branch',g.label),bx,by-18,BW,36));
        g.items.forEach(function(n,i){ var ly=y+i*ROW+ROW/2; line(dir>0?bx+BW:bx,by,inner,ly,marks[n.id]); c.appendChild(place(leaf(n),lx,ly-15,LW,30)); });
        y+=h+GAP;
      });
    });
  }
  var BASIS={research:'Published research',practitioner:'Trader practice',math:'Arithmetic',regulation:'Regulation'};
  function show(n){
    var s=$('ti-sheet'), st=n.strategy, d=st||n; s.textContent='';
    var x=el('button','close','Close'); x.type='button'; x.onclick=function(){ s.hidden=true; }; s.appendChild(x);
    s.appendChild(el('h3','',n.label)); s.appendChild(el('div','ti-tag',BASIS[d.basis]||d.basis));
    if(notes[n.id]) { var r=el('p','',notes[n.id]); r.style.fontWeight='700'; s.appendChild(r); }
    if(st){
      s.appendChild(el('p','',st.summary)); s.appendChild(el('p','','Why: '+st.why_better));
      s.appendChild(el('p','','Live when a stock is '+st.when.map(function(c){ return c.label; }).join(', ')+'.'));
      s.appendChild(el('p','','Plan: stop '+st.plan.stop_atr+' and target '+st.plan.target_atr+' average daily ranges from entry, out within '+st.plan.hold+' sessions.'));
    } else {
      s.appendChild(el('p','',n.claim)); if(n.why) s.appendChild(el('p','',n.why));
      s.appendChild(el('p','ti-tag',n.rule?({block:'Failing this makes the answer no.',warn:'Failing this means the plan needs a change.',info:'Shown for context. It does not change the answer.'})[n.rule.severity]:'Guidance only. The app does not score this one.'));
    }
    if(d.caveat) s.appendChild(el('p','','Keep in mind: '+d.caveat));
    if((d.sources||[]).length) s.appendChild(sources(d.sources));
    s.hidden=false;
  }
  document.addEventListener('keydown',function(e){ if(e.key==='Escape') $('ti-sheet').hidden=true; });
  var last=0; window.addEventListener('resize',function(){ var w=$('ti-canvas').clientWidth; if(w!==last){ last=w; draw(); } });
  function light(res){
    marks={}; notes={};
    (res.checks||[]).forEach(function(c){ notes[c.node]=c.message; if(c.status!=='UNKNOWN') marks[c.node]=c.status.toLowerCase(); });
    var r=res.research||{}; if(r.status==='ok'){ marks['live-research']=r.verdict==='CONFIRM'?'pass':(r.verdict==='CAUTION'?'warn':'fail'); notes['live-research']=r.summary; }
    if(res.mode==='symbol_scan' && Array.isArray(res.strategies)){
      res.strategies.forEach(function(s){
        marks[s.id]=s.lines_up?'pass':(s.active?'warn':'fail');
        notes[s.id]=s.lines_up?('Lines up on '+res.symbol+' now.'):(s.active?('Conditions are live on '+res.symbol+' but the own-history replay did not confirm it.'):('Not live on '+res.symbol+' now — conditions do not line up for this strategy.'));
      });
    } else {
      var live=(res.strategies_live_now||(res.strategy?[res.strategy]:[])), liveIds={};
      live.forEach(function(s){ liveIds[s.id]=true; marks[s.id]='pass'; notes[s.id]='Conditions are met on '+res.symbol+' now.'; });
      if(res.symbol){ (MAP.strategies||[]).forEach(function(s){ if(!liveIds[s.id]){ marks[s.id]='fail'; notes[s.id]='Conditions are not met on '+res.symbol+' now.'; } }); }
    }
    $('ti-map-title').textContent='How '+res.symbol+' scored on the map'; draw();
  }
  draw(); last=$('ti-canvas').clientWidth;
  if(!$('ti-check')) return; // saved copy: map only

  // ---------- results ----------
  function ticket(p){
    var t=el('table','ti-ticket'), b=el('tbody'); t.appendChild(b);
    [[p.order,usd(p.entry)],['Sell at',usd(p.target)],['Stop loss',usd(p.stop)],['Out by',p.exit_by],
     ['Shares',p.shares==null?'Add account size':p.shares===0?'Account too small for this risk':p.shares],
     ['If it works',p.shares?'+'+usd(p.gain_at_target)+(p.gain_pct_account!=null?' ('+p.gain_pct_account+'% of account)':''):'+'+usd(p.gain_per_share)+' a share'],
     ['If it stops out','−'+(p.shares?usd(p.loss_at_stop):usd(p.loss_per_share)+' a share')]
    ].forEach(function(r){ var tr=el('tr'); tr.appendChild(el('td','',r[0])); tr.appendChild(el('td','',r[1])); b.appendChild(tr); });
    return t;
  }
  function history(r){
    var d=el('div'), e=r.evidence||{}; d.appendChild(el('h3','','What history says'));
    d.appendChild(el('p','ti-text',r.evidence_text));
    if(r.edge_text) d.appendChild(el('p','ti-text',r.edge_text));
    if(e.target_hit_pct!=null) d.appendChild(el('p','ti-text','Hit the target '+e.target_hit_pct+'% of the time and the stop '+e.stop_hit_pct+'%. The rest closed when time ran out.'));
    return d;
  }
  function checks(list){
    var d=el('div'), bad=list.filter(function(c){ return c.status==='FAIL'; }), unk=list.filter(function(c){ return c.status==='UNKNOWN'; }), ok=list.filter(function(c){ return c.status==='PASS'; });
    d.appendChild(el('h3','',bad.length?'What needs work':'Every check that could run passed'));
    var ul=el('ul','ti-list'); bad.forEach(function(c){ ul.appendChild(el('li',c.severity==='info'?'note':'fail',c.message)); }); unk.forEach(function(c){ ul.appendChild(el('li','unknown',c.message)); }); d.appendChild(ul);
    var det=el('details'), u2=el('ul','ti-list'); det.appendChild(el('summary','',ok.length+' checks passed')); ok.forEach(function(c){ u2.appendChild(el('li','pass',c.message)); }); det.appendChild(u2); d.appendChild(det);
    return d;
  }
  function research(r,heads){
    var d=el('div'); d.appendChild(el('h3','','Live research'));
    if(r.status!=='ok'){ d.appendChild(el('p','ti-text',r.message)); }
    else {
      d.appendChild(el('p','ti-text',r.summary)); var ul=el('ul','ti-list');
      r.events.forEach(function(e){ ul.appendChild(el('li','note',[e.date,e.event,e.impact].filter(Boolean).join(' · '))); });
      r.risks.forEach(function(x){ ul.appendChild(el('li','fail',x)); }); r.supports.forEach(function(x){ ul.appendChild(el('li','pass',x)); });
      d.appendChild(ul); if(r.watch) d.appendChild(el('p','ti-text','Watch for: '+r.watch));
    }
    if((r.citations||[]).length){ var det=el('details'); det.appendChild(el('summary','',r.citations.length+(r.citations.length===1?' source':' sources'))); det.appendChild(sources(r.citations.map(function(u){ return {title:u,url:u}; }))); d.appendChild(det); }
    if((heads||[]).length){ var h=el('details'), u=el('ul','ti-list'); h.appendChild(el('summary','','Recent headlines')); heads.forEach(function(x){ u.appendChild(el('li','unknown',x.title+(x.source?' ('+x.source+')':''))); }); h.appendChild(u); d.appendChild(h); }
    return d;
  }
  function panel(list){
    var d=el('div'); d.appendChild(el('h3','','Blind second opinions')); d.appendChild(el('p','ti-text','These models saw the numbers but not the ticker, so they could not favor a famous name.'));
    var ul=el('ul','ti-list'); list.forEach(function(o){ ul.appendChild(el('li',o.status!=='ok'?'unknown':({CONFIRM:'pass',AVOID:'fail'}[o.verdict]||'note'),o.name+': '+(o.status==='ok'?o.summary:o.message))); }); d.appendChild(ul); return d;
  }
  function suggestion(s,mine){
    var d=el('div'); d.appendChild(el('h3','',s.found?'A version that tested better':'Suggestion')); d.appendChild(el('p','ti-text',s.text));
    if((s.changes||[]).length){ if(!s.found) d.appendChild(el('p','ti-text','These changes would fix its structure, but the fixed version did not test well enough either:')); var ul=el('ul','ti-list'); s.changes.forEach(function(c){ ul.appendChild(el('li','note',c)); }); d.appendChild(ul); }
    if(s.found){
      d.appendChild(ticket(s.plan)); var p=el('p','ti-text',s.evidence_text); p.style.marginTop='10px'; d.appendChild(p);
      if(s.verdict!=='GO') d.appendChild(el('p','ti-text','Better than the original, but it still has open issues: '+s.checks.filter(function(c){ return c.status==='FAIL'&&c.severity!=='info'||c.status==='UNKNOWN'&&c.required; }).map(function(c){ return c.message; }).join(' ')));
    }
    return d;
  }
  function aiState(status,verdict){
    var st=String(status||''), v=String(verdict||'').toUpperCase();
    if(st==='ok'){
      if(v==='CONFIRM') return {tone:'ok',mark:'✓',label:'CONFIRM'};
      if(v==='AVOID') return {tone:'bad',mark:'✗',label:'AVOID'};
      return {tone:'warn',mark:'!',label:'CAUTION'};
    }
    if(st==='off') return {tone:'off',mark:'–',label:'AI off'};
    if(st==='no_key') return {tone:'off',mark:'–',label:'no key'};
    if(st==='missing') return {tone:'off',mark:'–',label:'not used'};
    if(st==='error'||st==='unreadable') return {tone:'warn',mark:'!',label:'not checked'};
    return {tone:'off',mark:'–',label:'not checked'};
  }
  function aiTile(name,sub,status,verdict,detail){
    var st=aiState(status,verdict);
    var tile=el('div','ti-ai-tile '+st.tone);
    if(detail) tile.title=detail;
    var top=el('div','ti-ai-top');
    top.appendChild(el('span','ti-ai-mark',st.mark));
    top.appendChild(el('span','ti-ai-name',name));
    tile.appendChild(top);
    tile.appendChild(el('div','ti-ai-verdict',sub+' · '+st.label));
    return tile;
  }
  function guidance(r){
    var v=String(r.verdict||'').toUpperCase();
    var tone=v==='GO'?'go':(v==='NO_GO'?'no':'warn');
    var mark=v==='GO'?'✓':(v==='NO_GO'?'✗':'!');
    var label=v==='GO'?'GO':(v==='NO_GO'?'NO_GO':'ADJUST');
    var desc=v==='GO'?'Green light — rules and history pass.'
      :(v==='NO_GO'?'No — not right for this strategy right now.'
      :'Caution — not a green light; wait or change the plan.');
    var box=el('div','ti-guide '+tone);
    var left=el('div','ti-guide-left');
    left.appendChild(el('div','ti-guide-title','Trade mind verdict'));
    var vb=el('div','ti-verdict-block');
    vb.appendChild(el('div','ti-big-mark',mark));
    var vt=el('div');
    vt.appendChild(el('div','ti-guide-verdict',label));
    vt.appendChild(el('div','ti-guide-desc',desc));
    vb.appendChild(vt); left.appendChild(vb);
    var score=Number(r.score);
    if(r.score!==null&&r.score!==undefined&&isFinite(score)){
      var track=el('div','ti-bar-track');
      var fill=el('div','ti-bar-fill');
      fill.style.width=Math.max(0,Math.min(100,score))+'%';
      track.appendChild(fill); left.appendChild(track);
      left.appendChild(el('div','ti-guide-caption','Rules score '+Math.round(score)+'/100'));
    }
    if(r.mode==='symbol_scan'){
      var n=Number(r.lines_up_count||0), a=Number(r.active_count||0);
      left.appendChild(el('div','ti-guide-counts', n? (n+' strateg'+(n===1?'y':'ies')+' line'+(n===1?'s':'')+' up') : ('No strategy lines up'+(a?(' · '+a+' condition'+(a===1?'':'s')+' live, not confirmed'):'')) ));
    }
    box.appendChild(left);
    var right=el('div','ti-guide-right');
    right.appendChild(el('div','ti-guide-title','AI panel — each provider'));
    var grid=el('div','ti-ai-grid'), seen=[];
    var res=r.research||{};
    grid.appendChild(aiTile('Perplexity','Live news',res.status,res.verdict,res.summary||res.message||''));
    (r.second_opinions||[]).forEach(function(o){
      var nm=o.name||'Blind reviewer';
      seen.push(nm.toLowerCase());
      grid.appendChild(aiTile(nm,'Blind review',o.status,o.verdict,o.summary||o.message||''));
    });
    [['Muse 1.1','muse'],['xAI (Grok)','xai'],['OpenCode Go','opencode']].forEach(function(w){
      if(!seen.some(function(k){ return k.indexOf(w[1])>=0; })) grid.appendChild(aiTile(w[0],'Blind review','missing','',''));
    });
    right.appendChild(grid);
    box.appendChild(right);
    return box;
  }
  function strategyScan(r){
    var d=el('div');
    d.appendChild(el('h3','','Which strategies line up'));
    var list=el('div','ti-strat-list');
    (r.strategies||[]).forEach(function(s){
      var val=String(s.verdict||'');
      var tone=s.lines_up?'go':(s.active?'warn':(val==='NO_GO'?'no':'off'));
      var mark=s.lines_up?'✓':(s.active?'!':(val==='NO_GO'?'✗':'–'));
      var tag=s.lines_up?'LINES UP':(s.active?'CAUTION · conditions live, history not confirmed':(val==='NO_GO'?'NO · not right for this strategy':'not live now'));
      var row=el('div','ti-strat-row '+tone);
      var head=el('div','ti-strat-head');
      head.appendChild(el('span','ti-strat-mark',mark));
      head.appendChild(el('span','ti-strat-name',s.label));
      head.appendChild(el('span','ti-strat-tag',tag));
      var sc=Number(s.score);
      if(s.score!==null&&s.score!==undefined&&isFinite(sc)) head.appendChild(el('span','ti-strat-score',Math.round(sc)+'/100'));
      row.appendChild(head);
      if(s.score!==null&&s.score!==undefined&&isFinite(sc)){
        var track=el('div','ti-bar-track'), fill=el('div','ti-bar-fill');
        fill.style.width=Math.max(0,Math.min(100,sc))+'%'; track.appendChild(fill); row.appendChild(track);
      }
      var p=s.plan||{};
      row.appendChild(el('div','ti-strat-detail','Verdict '+val+'. '+(s.summary||'')+' Plan: '+(p.order||'')+' at '+usd(p.entry)+', target '+usd(p.target)+', stop '+usd(p.stop)+', out by '+(p.exit_by||'—')+'.'));
      list.appendChild(row);
    });
    d.appendChild(list);
    var saved=r.saved_plays||[];
    if(saved.length){
      d.appendChild(el('h3','','Saved slate plays mentioning '+r.symbol));
      var u2=el('ul','ti-list');
      saved.forEach(function(p){
        var tone=p.mind_verdict==='GO'?'pass':(p.mind_verdict==='NO_GO'?'fail':'note');
        var txt=p.strategy_name+' · '+p.style+' · grade '+p.grade+' · mind '+(p.mind_verdict||'not reviewed')+(p.mind_headline?' — '+p.mind_headline:'')+' · entry '+usd(p.entry)+', stop '+usd(p.stop)+', T1 '+usd(p.target_1)+', exit '+(p.exit_by||'—')+'.';
        u2.appendChild(el('li',tone,txt));
      });
      d.appendChild(u2);
    }
    return d;
  }
  function card(r){
    var c=el('article','ti-card ti-res '+({GO:'go',NO_GO:'no'}[r.verdict]||''));
    c.appendChild(el('p','ti-verdict',r.headline));
    c.appendChild(el('p','ti-sub',r.symbol+' last '+usd(r.last_price)+'. It moves about '+usd(r.average_daily_range)+' on an average day.'+(r.earnings?' Next earnings: '+r.earnings+'.':'')));
    c.appendChild(guidance(r));
    if((r.notes||[]).length){ var ul=el('ul','ti-list'); r.notes.forEach(function(n){ ul.appendChild(el('li','note',n)); }); c.appendChild(ul); }
    if(r.mode==='symbol_scan') c.appendChild(strategyScan(r));
    var g=el('div','ti-cols'), a=el('div'), b=el('div'); g.appendChild(a); g.appendChild(b); c.appendChild(g);
    a.appendChild(el('h3','',r.mode==='symbol_scan'&&!r.strategy?'Candidate plan from live data':(r.strategy?r.strategy.label+' plan':'Your plan'))); a.appendChild(ticket(r.plan));
    if(r.strategy){ var w=el('div'); w.appendChild(el('h3','','Why this trade')); w.appendChild(el('p','ti-text',r.strategy.summary+' '+r.strategy.why_better)); w.appendChild(el('p','ti-text',r.symbol+' qualifies because it is '+r.strategy.because.join(', ')+'.')); b.appendChild(w); }
    if(r.suggestion) b.appendChild(suggestion(r.suggestion,r));
    a.appendChild(history(r)); b.appendChild(checks(r.checks)); b.appendChild(research(r.research||{},r.headlines)); if((r.second_opinions||[]).length) b.appendChild(panel(r.second_opinions));
    var acts=el('div','ti-actions'), m=el('button','','Show on the map'); m.type='button'; m.onclick=function(){ light(r); $('ti-map').scrollIntoView({behavior:'smooth'}); }; acts.appendChild(m); c.appendChild(acts);
    return c;
  }

  // ---------- forms ----------
  function val(id){ var v=$(id).value.trim(); return v===''?undefined:v; }
  function num(id){ var v=val(id); if(v===undefined) return undefined; var x=Number(v.replace(/[$,]/g,'')); if(!isFinite(x)) throw new Error('"'+v+'" is not a number.'); return x; }
  try{ var saved=localStorage.getItem('ti-account'); if(saved) $('ti-account').value=saved; }catch(e){}
  async function run(btn,msg,wait,path,build,done){
    var label=btn.textContent; msg.className='ti-msg';
    try{
      var payload=build(); payload.account=num('ti-account'); payload.risk_pct=num('ti-risk'); payload.ai=$('ti-ai').checked;
      try{ localStorage.setItem('ti-account',$('ti-account').value); }catch(e){}
      document.querySelectorAll('.ti-go').forEach(function(b){ b.disabled=true; }); btn.textContent='Working…'; msg.textContent=wait;
      var r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)}), j=null;
      try{ j=await r.json(); }catch(e){}
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('The app returned an error ('+r.status+').'));
      msg.textContent=''; done(j);
    }catch(e){ msg.className='ti-msg err'; msg.textContent=e instanceof TypeError?'Could not reach the app. Is the dashboard still running?':e.message; }
    finally{ document.querySelectorAll('.ti-go').forEach(function(b){ b.disabled=false; }); btn.textContent=label; }
  }
  function setCheckMsg(msg,err){ var m=$('ti-check-msg'); if(!m) return; m.className='ti-msg'+(err?' err':''); m.textContent=msg||''; }
  function verdictTone(v){ return v==='GO'?'go':(v==='NO_GO'?'no':'warn'); }
  function savedTime(e){
    var t=e.saved_at_et||e.saved_at||'';
    return String(t).replace('T',' ').replace(/\.\d+Z?$/,'').replace(/Z$/,'').slice(0,19);
  }
  async function loadHistory(){
    var o=$('ti-results'), h=el('div','ti-card');
    var btn=$('ti-history-btn'); if(btn) btn.disabled=true;
    setCheckMsg('Loading saved checks (local read, no AI calls)…',false);
    try{
      var r=await fetch('/api/trade-check/history'), j=await r.json();
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Could not load history ('+r.status+')'));
      setCheckMsg('',false);
      h.appendChild(el('h2','','Check history'));
      h.appendChild(el('p','ti-sub','Saved runs on this computer. Click one to review it again — reading history is local and never calls the AI providers.'));
      var list=el('div','ti-history-list');
      var hist=j.history||[];
      if(!hist.length){ h.appendChild(el('p','ti-text','No saved checks yet. Run a ticker or trade check and it will appear here.')); }
      hist.forEach(function(e){
        var row=el('button','ti-history-row');
        row.type='button';
        row.setAttribute('aria-label','Review saved check '+(e.input_label||e.symbol||''));
        var top=el('div','ti-history-top');
        top.appendChild(el('span','ti-history-badge '+verdictTone(e.verdict),e.verdict||'—'));
        if(e.symbol) top.appendChild(el('span','ti-history-sym',e.symbol));
        if(e.saved_at_et||e.saved_at) top.appendChild(el('span','ti-history-time',savedTime(e)));
        row.appendChild(top);
        row.appendChild(el('div','ti-history-label',e.input_label||(e.mode==='symbol_scan'?'ticker scan':'trade check')));
        if(e.headline) row.appendChild(el('div','ti-history-headline',e.headline));
        row.onclick=function(){ openHistoryEntry(e.id); };
        list.appendChild(row);
      });
      h.appendChild(list);
      o.textContent=''; o.appendChild(h); o.scrollIntoView({behavior:'smooth',block:'start'});
    }catch(e){ setCheckMsg(e.message||'Could not load history.',true); }
    finally{ if(btn) btn.disabled=false; }
  }
  async function openHistoryEntry(id){
    var o=$('ti-results');
    setCheckMsg('Opening saved check (local read, no AI calls)…',false);
    try{
      var r=await fetch('/api/trade-check/history/get',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({id:id})});
      var j=null; try{ j=await r.json(); }catch(e){}
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Could not open saved check ('+r.status+')'));
      setCheckMsg('',false);
      var res=j.result||j.entry&&j.entry.result;
      o.textContent='';
      var bar=el('div','ti-actions');
      var back=el('button','','← History'); back.type='button'; back.onclick=loadHistory; bar.appendChild(back);
      var savedLabel=j.saved_at_et?('Saved '+j.saved_at_et+' · review only — no AI calls made.'):'Saved check · review only — no AI calls made.';
      bar.appendChild(el('span','ti-msg',savedLabel));
      o.appendChild(bar);
      if(res){ o.appendChild(card(res)); light(res); }
      o.scrollIntoView({behavior:'smooth',block:'start'});
    }catch(e){ setCheckMsg(e.message||'Could not open saved check.',true); }
  }
  if($('ti-history-btn')) $('ti-history-btn').onclick=loadHistory;
  $('ti-check').onsubmit=function(ev){
    ev.preventDefault();
    run($('ti-check-btn'),$('ti-check-msg'),'Checking rules, history and news. This can take up to a minute.','/api/trade-check',function(){
      var manual=$('ti-manual').open;
      return manual?{symbol:val('ti-symbol'),shares:num('ti-shares'),entry:num('ti-entry'),target:num('ti-target'),stop:num('ti-stop'),hold_sessions:Number($('ti-hold').value)}:{text:val('ti-text')};
    },function(j){ var o=$('ti-results'); o.textContent=''; o.appendChild(card(j)); light(j); o.scrollIntoView({behavior:'smooth',block:'start'}); });
  };
  $('ti-ideas').onsubmit=function(ev){
    ev.preventDefault();
    run($('ti-ideas-btn'),$('ti-ideas-msg'),'Scanning stocks and replaying their history. This can take a minute or two.','/api/trade-ideas',function(){
      return {min_move:num('ti-min'),max_move:num('ti-max'),max_hold_sessions:Number($('ti-maxhold').value),max_price:num('ti-maxprice')};
    },function(j){
      var o=$('ti-results'), h=el('div','ti-card'), f=j.funnel; o.textContent='';
      h.appendChild(el('p','ti-verdict',j.headline));
      h.appendChild(el('p','ti-text','Scanned '+f.stocks_scanned+' stocks and found '+f.setups_live+' live setups. '+f.outside_your_range+' did not fit your move or holding time, and '+f.made_money_in_replay+' of the remaining '+f.priced+' had made money on enough past trades.'));
      if(f.too_expensive) h.appendChild(el('p','ti-text','Skipped '+f.too_expensive+' stocks priced above '+usd(f.max_price)+(num('ti-maxprice')?'.':', because your account could not hold at least 5 shares safely.')));
      if(j.errors.length) h.appendChild(el('p','ti-text',j.errors.length+' stocks could not be loaded.'));
      o.appendChild(h); j.ideas.forEach(function(i){ o.appendChild(card(i)); }); if(j.ideas[0]) light(j.ideas[0]); o.scrollIntoView({behavior:'smooth',block:'start'});
    });
  };
})();
