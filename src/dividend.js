(function(){
  'use strict';
  var D=null;
  var $=function(id){ return document.getElementById(id); };
  function el(tag,cls,text){ var e=document.createElement(tag); if(cls) e.className=cls; if(text!=null) e.textContent=text; return e; }
  function usd(x){ if(x==null||!isFinite(Number(x))) return '—'; return Number(x).toLocaleString('en-US',{style:'currency',currency:'USD',maximumFractionDigits:2}); }
  function pct(x){ if(x==null||!isFinite(Number(x))) return '—'; return Number(x).toFixed(2)+'%'; }
  function num(v){ var x=Number(String(v||'').replace(/[$,]/g,'')); return isFinite(x)?x:0; }
  function setMsg(el,text,err){ if(!el) return; el.className='db-msg'+(err?' err':''); el.textContent=text||''; }
  function showError(e){ var b=$('db-error'); if(!b) return; if(!e){ b.hidden=true; b.textContent=''; } else { b.hidden=false; b.textContent=e; } }
  var MONTHS=['Jan','Feb','Mar','Apr','May','Jun','Jul','Aug','Sep','Oct','Nov','Dec'];
  var SIM_PRESET={'SCHD':1,'VYM':1,'JEPQ':1,'DIVO':1,'O':1,'JNJ':1};

  async function loadData(showMsg){
    try{
      showError('');
      if(showMsg) setMsg($('db-settings-msg'),'Refreshing dividends and Robinhood positions…',false);
      var r=await fetch('/api/dividends'), j=await r.json();
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Could not load dividends ('+r.status+')'));
      D=j; renderAll();
      if(showMsg) setMsg($('db-settings-msg'),'Updated '+j.as_of_et+'.',false);
    }catch(e){ showError(e.message||'Could not load dividend data.'); }
  }
  function renderAll(){
    if(!D) return;
    renderSummary(); renderSettings(); renderBank(); renderCalendar(); renderProjection(); renderAccounts(); renderRestrictions();
  }
  function stat(root,k,v,s,cls){
    var d=el('div','db-stat'); d.appendChild(el('div','k',k)); d.appendChild(el('div','v'+(cls?' '+cls:''),v)); if(s) d.appendChild(el('div','s',s)); root.appendChild(d);
  }
  function renderSummary(){
    var root=$('db-summary'); if(!root) return; root.textContent='';
    var b=D.bank||{}, list=(D.accounts||[]).filter(function(a){ return a.trailing_yield_pct>0; });
    var minY=0,maxY=0;
    if(list.length){ minY=Math.min.apply(null,list.map(function(a){return a.trailing_yield_pct;})); maxY=Math.max.apply(null,list.map(function(a){return a.trailing_yield_pct;})); }
    stat(root,'Invested tracked',usd(b.total_invested),(b.holdings||[]).length+' account'+((b.holdings||[]).length===1?'':'s'),'blue');
    stat(root,'Projected annual dividends',usd(b.projected_annual_income),'trailing 12-month distributions','green');
    stat(root,'Average monthly',usd(b.avg_monthly_income),'actual months vary', 'green');
    stat(root,'DRIP',b.drip?'ON':'OFF',b.monthly_contribution>0?('+ '+usd(b.monthly_contribution)+'/mo contribution'):'no monthly contribution set',b.drip?'green':'amber');
    stat(root,'Top 20 trailing yield range',list.length?pct(minY)+' – '+pct(maxY):'—',list.length+' accounts with trailing distributions','amber');
    var rb=D.robinhood||{}, syncCount=Object.keys(rb.holdings||{}).length, rbOn=!!(rb.signed_in||rb.connected);
    stat(root,'Robinhood sync',rbOn?(syncCount+' held'):'Not connected',rbOn?(syncCount?'positions prefilled automatically via read-only MCP':'no top-20 positions found in Robinhood'):'manual amounts only',syncCount?'green':'amber');
  }
  function renderSettings(){
    if(!D) return; var s=D.state||{};
    var m=$('db-monthly'); if(m && document.activeElement!==m) m.value=s.monthly_contribution||'';
    var d=$('db-drip'); if(d) d.checked=s.drip!==false;
    var sa=$('db-sim-drip'); if(sa && !sa.dataset.touched) sa.checked=true;
  }
  function renderBank(){
    var root=$('db-bank'); if(!root) return; root.textContent='';
    var hs=(D.bank&&D.bank.holdings)||[];
    if(!hs.length){
      root.appendChild(el('div','db-empty','No dividend accounts tracked yet. Enter an amount in dollars on any account below (or use the simulator) and click Save. Amounts are dollars invested, not share prices.'));
      return;
    }
    var t=el('table','db-table'), thead=el('thead'), tr=el('tr');
    ['Account','Shares','Invested','Yield','Est. annual','Monthly avg','Pays','Next month',''].forEach(function(h){ tr.appendChild(el('th','',h)); });
    thead.appendChild(tr); t.appendChild(thead);
    var tb=el('tbody');
    hs.forEach(function(h){
      var r=el('tr');
      var synced=h.source==='robinhood';
      r.appendChild(el('td','',h.ticker+' · '+h.name+(synced?' · Robinhood':' · manual')));
      r.appendChild(el('td','num',Number(h.shares_now||h.shares||0).toLocaleString('en-US',{maximumFractionDigits:4})));
      r.appendChild(el('td','num',usd(h.amount_invested)));
      r.appendChild(el('td','num',pct(h.trailing_yield_pct)));
      r.appendChild(el('td','num',usd(h.annual_income)));
      r.appendChild(el('td','num',usd(h.monthly_average_income)));
      r.appendChild(el('td','',(h.payout_month_labels||[]).join(' ')));
      r.appendChild(el('td','',h.next_expected_month?MONTHS[Number(h.next_expected_month)-1]:'—'));
      var td=el('td','');
      if(synced){ td.appendChild(el('span','db-note','synced')); }
      else { var b=el('button','','Remove'); b.type='button'; b.onclick=function(){ saveHolding(h.ticker,'shares',0); }; td.appendChild(b); }
      r.appendChild(td);
      tb.appendChild(r);
    });
    t.appendChild(tb); root.appendChild(t);
  }
  function renderCalendar(){
    var root=$('db-calendar'); if(!root) return; root.textContent='';
    var cal=(D.bank&&D.bank.monthly_calendar)||[];
    if(!(D.bank&&D.bank.holdings&&D.bank.holdings.length)){
      root.appendChild(el('div','db-empty','Your payout calendar appears here once you add a dollar amount to one or more accounts. It spreads each account\'s trailing 12-month distributions across the months it actually paid.'));
      return;
    }
    var max=Math.max.apply(null,cal.map(function(x){return Number(x.amount)||0;}).concat([1]));
    var wrap=el('div','db-cal');
    cal.forEach(function(c){
      var col=el('div','db-cal-col');
      var amt=el('div','db-cal-amt',c.amount>0?usd(c.amount):'');
      var bar=el('div','db-cal-bar'); bar.style.height=Math.max(3,Math.round((Number(c.amount)||0)/max*90))+'px'; bar.title=(c.label||'')+': '+usd(c.amount);
      col.appendChild(amt); col.appendChild(bar); col.appendChild(el('div','db-cal-label',c.label||''));
      wrap.appendChild(col);
    });
    root.appendChild(wrap);
  }
  function projectionTable(rows,contributedLabel){
    var t=el('table','db-table'), thead=el('thead'), tr=el('tr');
    ['Horizon',contributedLabel||'Contributed','Projected value','Dividends collected','Annual income at end'].forEach(function(h){ tr.appendChild(el('th','',h)); });
    thead.appendChild(tr); t.appendChild(thead);
    var tb=el('tbody');
    (rows||[]).forEach(function(p){
      var r=el('tr');
      r.appendChild(el('td','',p.months+' months'));
      r.appendChild(el('td','num',usd(p.contributed)));
      r.appendChild(el('td','num',usd(p.value)));
      r.appendChild(el('td','num',usd(p.dividends_collected)));
      r.appendChild(el('td','num',usd(p.annual_income)));
      tb.appendChild(r);
    });
    t.appendChild(tb); return t;
  }
  function renderProjection(){
    var root=$('db-projection'); if(!root) return; root.textContent='';
    var b=D.bank||{};
    if(!(b.holdings&&b.holdings.length)){
      root.appendChild(el('div','db-empty','Add holdings to see the 6 / 12 / 24-month DRIP snowball projection. The model assumes constant price and trailing yield, reinvests monthly, and splits a monthly contribution across current holdings by value. It is an estimate, not a promise.'));
      return;
    }
    root.appendChild(projectionTable(b.projection||[],'Contributed'));
    root.appendChild(el('p','db-note','Projection assumes constant price and trailing yield, reinvests distributions monthly (DRIP), and adds any monthly contribution split across holdings by current amount. Actual dividends vary, can be cut, and prices move.'));
  }
  function renderCardProjection(h){
    var pr=h&&h.drip_projection; if(!pr) return null;
    var box=el('div','db-drip-box');
    var title=el('div','db-drip-title'); title.appendChild(el('b','','DRIP snowball projection')); title.appendChild(el('span','',' · flat price & trailing yield')); box.appendChild(title);
    var grid=el('div','db-metrics');
    function pm(k,v){ var d=el('div','db-metric'); d.appendChild(el('div','k',k)); d.appendChild(el('div','v',v)); grid.appendChild(d); }
    pm('Shares now',Number(pr.shares_now||0).toLocaleString('en-US',{maximumFractionDigits:4}));
    pm(pr.drip?'Avg shares / month (yr 1)':'DRIP','' + (pr.drip?(Number(pr.monthly_share_growth_avg_12m||0)>=0?'+':'')+Number(pr.monthly_share_growth_avg_12m||0).toFixed(3):'OFF'));
    pm('Shares after 12 mo',Number(pr.shares_after_12m||0).toLocaleString('en-US',{maximumFractionDigits:4}));
    pm('Monthly dividends now',usd(pr.monthly_dividend_now));
    pm('Annual dividends now',usd(pr.annual_dividend_now));
    pm('Year-1 annual dividends',usd(pr.annual_income_after_12m));
    box.appendChild(grid);
    var line=el('div','db-drip-line');
    (pr.months||[]).forEach(function(m){
      var seg=el('span');
      seg.textContent=(m.months+' mo: '+Number(m.shares||0).toLocaleString('en-US',{maximumFractionDigits:2})+' sh · '+usd(m.annual_income||0)+'/yr income · value '+usd(m.total_value||0)+(Number(m.cash_collected||0)>0?(' · cash '+usd(m.cash_collected)):''));
      line.appendChild(seg);
    });
    box.appendChild(line);
    if(pr.drip) box.appendChild(el('div','db-note','Assumes dividends are automatically reinvested (DRIP) monthly at today\'s reference price and trailing yield; fractional shares assumed; not a forecast. Actual distributions vary and can be cut.'));
    else box.appendChild(el('div','db-note','DRIP is OFF: dividends collect as cash; shares stay at '+Number(pr.shares_now||0).toLocaleString('en-US',{maximumFractionDigits:4})+'. Turn DRIP on in Bank settings above to project share growth.'));
    return box;
  }
  function renderRocBox(a){
    var box=el('div','db-roc-box '+(a.lifecycle_tone||'off'));
    var head=el('div','db-roc-head');
    head.appendChild(el('b','','ROC & lifecycle health'));
    var score=Number(a.lifecycle_score);
    if(a.lifecycle_stage && a.lifecycle_stage!=='No data'){
      head.appendChild(el('span','db-roc-stage '+(a.lifecycle_tone||''),(a.lifecycle_stage||'')+' · '+Math.round(score)+'/100'));
    } else {
      head.appendChild(el('span','db-roc-stage off','No price history'));
    }
    box.appendChild(head);
    var line=el('div','db-roc-line');
    line.appendChild(el('span','db-roc-tag','ROC risk: '+(a.roc_risk||'—')));
    if(a.lifecycle_stage && a.lifecycle_stage!=='No data'){
      line.appendChild(el('span','','Est. ROC/erosion: '+pct(a.estimated_roc_pct)+' of trailing distribution'));
      line.appendChild(el('span','','1y total return est '+pct(a.total_return_1y_pct)));
      line.appendChild(el('span','','1y price '+pct(a.price_change_1y_pct)+' · 3y '+pct(a.price_change_3y_pct)+' · 5y '+pct(a.price_change_5y_pct)));
    }
    box.appendChild(line);
    if(a.lifecycle_stage && a.lifecycle_stage!=='No data'){
      var track=el('div','db-roc-track'); var fill=el('div','db-roc-fill'); fill.style.width=Math.max(0,Math.min(100,score))+'%'; track.appendChild(fill); box.appendChild(track);
    }
    box.appendChild(el('div','db-note','ROC risk is the fund-type tendency. Lifecycle health is an estimate from trailing yield vs 1y total return and 1–5y price trend — not official tax ROC; check the fund\'s 19a/1099-DIV.'));
    return box;
  }
  function renderAccounts(){
    var root=$('db-accounts'); if(!root) return; root.textContent='';
    var state=(D.state&&D.state.holdings)||{};
    var manualShares=(D.state&&D.state.shares)||{};
    var rbHold=(D.robinhood&&D.robinhood.holdings)||{};
    var heldMap={}; (D.bank&&D.bank.holdings||[]).forEach(function(h){ heldMap[h.ticker]=h; });
    var grid=el('div','db-account-grid');
    (D.accounts||[]).forEach(function(a){
      var rb=rbHold[a.ticker]||null;
      var held=heldMap[a.ticker]||null;
      var manualUnit=manualShares[a.ticker]!=null?'shares':(state[a.ticker]!=null?'amount':'shares');
      var manualVal=manualShares[a.ticker]!=null?manualShares[a.ticker]:(state[a.ticker]!=null?state[a.ticker]:'');
      var owned=rb?Number(rb.market_value||0):(held?Number(held.amount_invested||0):0);
      var card=el('div','db-acct'+(owned>0?' owned':''));
      var head=el('div','db-acct-head');
      head.appendChild(el('span','db-rank','#'+a.rank));
      head.appendChild(el('span','db-ticker',a.ticker));
      head.appendChild(el('span','db-name',a.name));
      head.appendChild(el('span','db-badge '+(a.cadence==='monthly'?'monthly':'quarterly'),a.cadence||'—'));
      head.appendChild(el('span','db-badge'+(a.kind&&a.kind!=='Dividend ETF'&&a.kind!=='Dividend stock'?' income':''),a.kind||''));
      if(rb) head.appendChild(el('span','db-badge income','Robinhood synced'));
      card.appendChild(head);
      if(a.error){ card.appendChild(el('div','db-note','Data unavailable: '+a.error)); }
      var m=el('div','db-metrics');
      function metric(k,v,cls){ var d=el('div','db-metric'); d.appendChild(el('div','k',k)); d.appendChild(el('div','v'+(cls?' '+cls:''),v)); m.appendChild(d); }
      metric('Trailing yield (annual)',pct(a.trailing_yield_pct),'green');
      metric('Trailing dividend / share',usd(a.ttm_dividend));
      metric('Annual income / $1,000',usd(a.income_per_1000));
      metric('Last payout',a.last_ex_date?a.last_ex_date+' · '+usd(a.last_amount):'—');
      metric('Next expected',a.next_expected_month?MONTHS[Number(a.next_expected_month)-1]:'—');
      metric('Monthly avg / $1,000',usd(Number(a.income_per_1000||0)/12));
      metric('Payments / 12m',a.observed_payments_12m!=null?a.observed_payments_12m:'—');
      card.appendChild(m);
      var months=el('div','db-months');
      var pays=a.payout_months||[];
      for(var i=1;i<=12;i++){ var on=pays.indexOf(i)>=0; months.appendChild(el('span','db-month'+(on?' pay':''),MONTHS[i-1])); }
      card.appendChild(months);
      card.appendChild(el('div','db-desc',a.summary||''));
      var note=el('div','db-note'); note.appendChild(el('b','','Payout: ')); note.appendChild(document.createTextNode(a.schedule_note||a.expected_cadence||'')); card.appendChild(note);
      var risk=el('div','db-note'); risk.appendChild(el('b','','Risk: ')); risk.appendChild(document.createTextNode(a.risk_note||'')); card.appendChild(risk);
      var tax=el('div','db-note'); tax.appendChild(el('b','','Tax: ')); tax.appendChild(document.createTextNode(a.tax_note||'')); card.appendChild(tax);
      card.appendChild(renderRocBox(a));
      var ul=el('ul','db-restrict');
      (a.restrictions||[]).forEach(function(x){ ul.appendChild(el('li','',x)); });
      card.appendChild(ul);
      var proj=renderCardProjection(held);
      if(proj) card.appendChild(proj);
      var own=el('div','db-own');
      var chk=document.createElement('input'); chk.type='checkbox'; chk.className='db-sim-check'; chk.value=a.ticker; chk.id='db-sim-'+a.ticker; if(SIM_PRESET[a.ticker]) chk.checked=true;
      var chklab=el('label',''); chklab.appendChild(chk); chklab.appendChild(document.createTextNode(' Sim'));
      if(rb){
        var syncNote=el('div','db-note');
        syncNote.appendChild(el('b','','Robinhood sync: '));
        syncNote.appendChild(document.createTextNode((rb.shares!=null?rb.shares:'—')+' shares · avg '+usd(rb.average_buy_price)+' · market value '+usd(rb.market_value)+(rb.account_label?(' · '+rb.account_label):'')+' — filled automatically from your Robinhood MCP position (read-only). Refresh dividends to update.'));
        own.appendChild(syncNote); own.appendChild(chklab);
      } else {
        var priceRef=Number(a.price_reference||0);
        var unitSel=document.createElement('select'); unitSel.className='db-unit'; unitSel.setAttribute('aria-label','Entry unit for '+a.ticker);
        [['shares','Shares'],['amount','Dollars ($)']].forEach(function(u){ var o=document.createElement('option'); o.value=u[0]; o.textContent=u[1]; unitSel.appendChild(o); });
        unitSel.value=manualUnit;
        var lab=el('label','');
        lab.appendChild(document.createTextNode(manualUnit==='shares'?'Shares owned':'Amount invested ($)'));
        var inp=el('input'); inp.type='number'; inp.min='0'; inp.step=manualUnit==='shares'?'1':'50'; inp.placeholder=manualUnit==='shares'?'0 shares':'0'; inp.value=manualVal!==''?String(manualVal):'';
        inp.setAttribute('aria-label','Holdings for '+a.ticker);
        lab.appendChild(inp);
        var updateUnitLabel=function(){ var sh=unitSel.value==='shares'; lab.firstChild.textContent=sh?'Shares owned':'Amount invested ($)'; inp.step=sh?'1':'50'; inp.placeholder=sh?'0 shares':'0'; };
        unitSel.onchange=function(){
          var cur=num(inp.value), old=inp.dataset.unit||manualUnit;
          if(inp.value && old!==unitSel.value && priceRef>0){
            inp.value=unitSel.value==='shares'?(cur/priceRef).toFixed(6):(cur*priceRef).toFixed(2);
          }
          inp.dataset.unit=unitSel.value; updateUnitLabel();
        };
        inp.dataset.unit=manualUnit;
        var btn=el('button','primary','Save'); btn.type='button'; btn.onclick=function(){ saveHolding(a.ticker,unitSel.value,inp.value); };
        own.appendChild(unitSel); own.appendChild(lab); own.appendChild(btn); own.appendChild(chklab);
        if(held) own.appendChild(el('span','db-note','≈ '+usd(owned)+' · '+usd(held.annual_income)+'/yr'));
      }
      card.appendChild(own);
      grid.appendChild(card);
    });
    root.appendChild(grid);
  }
  function renderRestrictions(){
    var root=$('db-restrictions'); if(!root) return; root.textContent='';
    var wrap=el('div','db-restrictions');
    (D.restrictions||[]).forEach(function(x){
      var d=el('div','db-rule'); d.appendChild(el('b','',x.topic||'')); d.appendChild(el('span','',x.rule||'')); wrap.appendChild(d);
    });
    root.appendChild(wrap);
  }
  async function saveHolding(ticker, unit, valueRaw){
    var v=num(valueRaw);
    if(v<0){ setMsg($('db-settings-msg'),'Value must be 0 or more.',true); return; }
    var payload={ticker:ticker};
    if(unit==='shares') payload.shares=v; else payload.amount=v;
    try{
      var r=await fetch('/api/dividends/holdings',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
      var j=await r.json();
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Could not save ('+r.status+')'));
      D=j; renderAll();
      var msg=v<=0?('Removed '+ticker+' from the tracker.'):(unit==='shares'?('Saved '+ticker+': '+v.toLocaleString('en-US',{maximumFractionDigits:6})+' shares.'):('Saved '+ticker+': '+usd(v)+' invested.'));
      setMsg($('db-settings-msg'),msg,false);
    }catch(e){ showError(e.message||'Could not save holding.'); }
  }
  async function saveSettings(ev){
    if(ev) ev.preventDefault();
    try{
      var payload={monthly_contribution:num(($('db-monthly')||{}).value),drip:!!(($('db-drip')||{}).checked)};
      var r=await fetch('/api/dividends/settings',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
      var j=await r.json();
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Could not save settings ('+r.status+')'));
      D=j; renderAll(); setMsg($('db-settings-msg'),'Saved bank settings.',false);
    }catch(e){ showError(e.message||'Could not save settings.'); }
  }
  function renderSimResult(sim){
    var root=$('db-sim-results'); if(!root) return; root.textContent='';
    var box=el('div','db-sim-result');
    box.appendChild(el('h3','','Simulation: '+usd(sim.amount)+' split equally across '+sim.tickers.length+' account'+(sim.tickers.length===1?'':'s')));
    box.appendChild(el('p','db-note','Allocation: '+usd(sim.allocation_each)+' each in '+sim.tickers.join(', ')+'. Starting annual income '+usd(sim.annual_income_now)+' (~'+usd(sim.avg_monthly_income_now)+'/month).'+(sim.monthly_contribution>0?(' Plus '+usd(sim.monthly_contribution)+'/month contribution.'):'')+(sim.drip?' DRIP on.':' DRIP off (dividends held as cash).')));
    box.appendChild(projectionTable(sim.projection||[],'Contributed'));
    var notes=el('ul','db-restrict'); (sim.notes||[]).forEach(function(n){ notes.appendChild(el('li','',n)); }); box.appendChild(notes);
    root.appendChild(box);
  }
  async function runSim(ev){
    if(ev) ev.preventDefault();
    var tickers=[]; document.querySelectorAll('.db-sim-check:checked').forEach(function(c){ tickers.push(c.value); });
    var msg=$('db-sim-msg');
    if(!tickers.length){ setMsg(msg,'Check at least one account below to include in the simulation.',true); return; }
    try{
      setMsg(msg,'Simulating from trailing dividends…',false);
      var payload={amount:num(($('db-sim-amount')||{}).value),monthly_contribution:num(($('db-sim-monthly')||{}).value),drip:!!(($('db-sim-drip')||{}).checked),tickers:tickers};
      var r=await fetch('/api/dividends/simulate',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
      var j=await r.json();
      if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('Simulation failed ('+r.status+')'));
      setMsg(msg,'',false); renderSimResult(j);
    }catch(e){ setMsg(msg,e.message||'Simulation failed.',true); }
  }
  if($('db-settings-form')) $('db-settings-form').onsubmit=saveSettings;
  if($('db-sim-form')) $('db-sim-form').onsubmit=runSim;
  if($('db-refresh')) $('db-refresh').onclick=function(){ loadData(true); };
  if($('db-sim-drip')) $('db-sim-drip').addEventListener('change',function(){ this.dataset.touched='1'; });
  loadData(false);
})();
