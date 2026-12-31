//! Standalone HTML renderer for the daily 7 Plays slate (no external assets or
//! CDN dependencies; works as a saved file or behind the local dashboard).

use crate::playbook::{price_str, session_status_label, Slot};
use crate::util::{truncate_chars, urlencode};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) const CSS: &str = r#"
:root{--bg:#070b14;--panel:#0e1728;--panel2:#121e34;--line:rgba(148,163,184,.16);--text:#e8effc;--muted:#8ea3c2;--green:#34d399;--red:#fb7185;--amber:#fbbf24;--blue:#60a5fa;--violet:#a78bfa}
*{box-sizing:border-box}
html{scroll-behavior:smooth}
body{margin:0;color:var(--text);font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Inter,Roboto,Helvetica,Arial,sans-serif;line-height:1.45;-webkit-font-smoothing:antialiased;background:radial-gradient(1100px 600px at 10% -10%,rgba(52,211,153,.11),transparent 60%),radial-gradient(900px 500px at 100% 0%,rgba(96,165,250,.13),transparent 55%),var(--bg)}
.wrap{max-width:1520px;margin:0 auto;padding:24px 20px 56px}
a{color:var(--blue)}
.hero{border:1px solid var(--line);border-radius:22px;padding:20px 22px 18px;background:linear-gradient(135deg,rgba(18,30,52,.92),rgba(9,14,26,.82));box-shadow:0 24px 70px rgba(0,0,0,.35)}
.topline{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:14px}
.brand{font-size:11px;letter-spacing:.18em;font-weight:800;color:#9fb3d1}
.brand span{color:var(--green);margin:0 5px}
.brand em{font-style:normal;color:var(--blue);background:rgba(96,165,250,.1);border:1px solid rgba(96,165,250,.3);padding:3px 8px;border-radius:999px;margin-left:6px}
.hero-actions{display:flex;gap:8px;flex-wrap:wrap}
.hero-actions button{display:inline-flex;align-items:center}
.sdot{display:inline-block;width:8px;height:8px;border-radius:50%;margin-right:6px;flex:0 0 8px;background:#64748b;box-shadow:0 0 0 2px rgba(100,116,139,.22)}
.sdot-green{background:#34d399;box-shadow:0 0 0 2px rgba(52,211,153,.22),0 0 8px rgba(52,211,153,.65)}
.sdot-yellow{background:#fbbf24;box-shadow:0 0 0 2px rgba(251,191,36,.22),0 0 8px rgba(251,191,36,.55)}
.sdot-red{background:#f87171;box-shadow:0 0 0 2px rgba(248,113,113,.22),0 0 8px rgba(248,113,113,.55)}
.sdot-grey{background:#64748b}
button{font:inherit;cursor:pointer;border-radius:999px;border:1px solid var(--line);background:rgba(148,163,184,.08);color:var(--text);font-size:12px;font-weight:700;padding:8px 13px;transition:.15s ease}
button:hover{background:rgba(148,163,184,.16);border-color:rgba(148,163,184,.35)}
button.primary{background:linear-gradient(135deg,#34d399,#22d3ee);color:#04221a;border:none}
button.primary:hover{filter:brightness(1.07);background:linear-gradient(135deg,#34d399,#22d3ee)}
button:disabled{opacity:.6;cursor:wait}
.hero-main{display:flex;justify-content:space-between;gap:20px;flex-wrap:wrap;align-items:flex-end}
.eyebrow{font-size:11px;letter-spacing:.13em;text-transform:uppercase;color:var(--muted);margin:0 0 6px;font-weight:700}
h1{font-size:clamp(28px,4.2vw,46px);line-height:1.04;margin:0 0 10px;letter-spacing:-.025em;font-weight:850}
h1 span{background:linear-gradient(90deg,#34d399,#60a5fa);-webkit-background-clip:text;background-clip:text;color:transparent}
.lede{max-width:760px;margin:0;color:#b8c7e0;font-size:14px}
.regime{min-width:220px;border:1px solid var(--line);border-radius:14px;padding:11px 14px;background:rgba(255,255,255,.03);display:flex;flex-direction:column;gap:2px}
.regime-k{font-size:10px;letter-spacing:.12em;text-transform:uppercase;color:var(--muted);font-weight:700}
.regime b{font-size:20px;letter-spacing:.02em}
.regime small{font-size:11px;color:var(--muted)}
.regime-risk_on{border-color:rgba(52,211,153,.45);box-shadow:inset 0 0 0 1px rgba(52,211,153,.1)}
.regime-risk_on b{color:var(--green)}
.regime-cautious{border-color:rgba(251,191,36,.4)}
.regime-cautious b{color:var(--amber)}
.regime-risk_off{border-color:rgba(251,113,133,.45)}
.regime-risk_off b{color:var(--red)}
.chips{display:flex;flex-wrap:wrap;gap:8px;margin-top:14px}
.chip{display:inline-flex;align-items:center;gap:6px;border:1px solid var(--line);background:rgba(148,163,184,.07);border-radius:999px;padding:5px 10px;font-size:11px;color:#c3d2ea}
.chip b{color:var(--text);font-weight:700}
.pill-green{color:var(--green);border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.09)}
.pill-amber{color:var(--amber);border-color:rgba(251,191,36,.35);background:rgba(251,191,36,.08)}
.pill-blue{color:var(--blue);border-color:rgba(96,165,250,.4);background:rgba(96,165,250,.09)}
.pill-muted{color:var(--muted)}
.pill-red{color:var(--red);border-color:rgba(251,113,133,.4);background:rgba(251,113,133,.09)}
.timeline{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px;margin-top:14px}
.tl{border:1px solid var(--line);border-radius:13px;padding:10px 12px;background:rgba(7,11,20,.45);display:flex;justify-content:space-between;align-items:center;gap:10px}
.tl-main b{display:block;font-size:13px}
.tl-main span{font-size:11px;color:var(--muted)}
.tl-count{font-size:11px;font-weight:800;color:var(--blue);white-space:nowrap;border:1px solid rgba(96,165,250,.35);background:rgba(96,165,250,.08);border-radius:999px;padding:4px 8px}
.banner{margin:14px 0 0;border-radius:14px;padding:11px 14px;font-size:12.5px;border:1px solid rgba(96,165,250,.3);background:rgba(96,165,250,.08);color:#cfe0fb}
.banner b{color:#fff}
.banner.amber{border-color:rgba(251,191,36,.35);background:rgba(251,191,36,.07);color:#f6e3b0}
.board{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px;align-items:start;margin-top:18px}
.col{background:linear-gradient(180deg,rgba(15,23,42,.72),rgba(9,14,26,.5));border:1px solid var(--line);border-radius:20px;padding:11px}
.colhead{padding:6px 8px 12px;display:flex;justify-content:space-between;align-items:flex-start;gap:10px}
.colhead h2{margin:0;font-size:17px;letter-spacing:-.01em}
.colhead p{margin:2px 0 0;font-size:11px;color:var(--muted)}
.colnum{font-size:11px;font-weight:800;color:var(--blue);background:rgba(96,165,250,.1);border:1px solid rgba(96,165,250,.3);border-radius:999px;padding:4px 9px;white-space:nowrap}
.play{background:linear-gradient(180deg,var(--panel2),var(--panel));border:1px solid var(--line);border-radius:16px;padding:13px 13px 11px;margin-bottom:11px;position:relative;overflow:hidden}
.play:last-child{margin-bottom:0}
.play:before{content:"";position:absolute;left:0;top:0;bottom:0;width:3px;background:var(--blue)}
.play.grade-a:before{background:var(--green)}
.play.grade-b:before{background:var(--blue)}
.play.grade-c:before{background:var(--amber)}
.playtop{display:flex;align-items:flex-start;gap:9px}
.rank{font-size:11px;font-weight:800;color:var(--muted);background:rgba(148,163,184,.1);border:1px solid var(--line);border-radius:9px;padding:4px 7px;min-width:30px;text-align:center;margin-top:3px}
.symwrap{flex:1;min-width:0}
.sym{font-size:24px;font-weight:850;letter-spacing:.3px;line-height:1.05}
.badges{display:flex;flex-wrap:wrap;gap:4px;margin-top:5px}
.badge{font-size:9px;font-weight:800;letter-spacing:.07em;border-radius:999px;padding:3px 7px;border:1px solid var(--line);color:#c4d3ea;background:rgba(148,163,184,.08);white-space:nowrap}
.badge.style{color:#d8c9ff;border-color:rgba(167,139,250,.35);background:rgba(167,139,250,.09)}
.badge.long{color:var(--green);border-color:rgba(52,211,153,.35);background:rgba(52,211,153,.08)}
.badge.hedge{color:var(--amber);border-color:rgba(251,191,36,.4);background:rgba(251,191,36,.09)}
.scorebox{text-align:right;flex-shrink:0}
.gradeletter{display:inline-flex;align-items:center;justify-content:center;width:27px;height:27px;border-radius:9px;font-size:13px;font-weight:850;border:1px solid var(--line)}
.grade-a .gradeletter{color:#052e21;background:linear-gradient(135deg,#34d399,#6ee7b7);border:none}
.grade-b .gradeletter{color:#10233f;background:linear-gradient(135deg,#60a5fa,#93c5fd);border:none}
.grade-c .gradeletter{color:#33240a;background:linear-gradient(135deg,#fbbf24,#fcd34d);border:none}
.conv{font-size:10px;color:var(--muted);margin-top:3px;font-weight:700}
.live{display:flex;align-items:center;flex-wrap:wrap;gap:6px;margin:10px 0 8px;border:1px solid var(--line);border-radius:10px;padding:6px 8px;font-size:11px;background:rgba(148,163,184,.05);color:#c7d5ea}
.live .dot{width:7px;height:7px;border-radius:50%;background:currentColor;box-shadow:0 0 8px currentColor;flex-shrink:0}
.live .lstatus{font-weight:800;letter-spacing:.02em}
.live .lp{margin-left:auto;font-variant-numeric:tabular-nums;color:#e3edfc;font-weight:700}
.live .lp small{color:var(--muted);font-weight:500}
.live-go{color:var(--green);border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.09)}
.live-win{color:var(--blue);border-color:rgba(96,165,250,.4);background:rgba(96,165,250,.09)}
.live-stop{color:var(--red);border-color:rgba(251,113,133,.4);background:rgba(251,113,133,.09)}
.live-wait{color:var(--amber);border-color:rgba(251,191,36,.35);background:rgba(251,191,36,.07)}
.live-muted{color:var(--muted)}
.action{font-size:12px;line-height:1.4;border-radius:10px;padding:8px 9px;margin-bottom:9px;border:1px solid rgba(96,165,250,.25);background:rgba(96,165,250,.07);color:#d2e2fb}
.action b{color:#fff;letter-spacing:.02em}
.action.go{border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.09);color:#d6fbee}
.action.stop{border-color:rgba(251,113,133,.4);background:rgba(251,113,133,.09);color:#ffe0e6}
.action.wait{border-color:rgba(251,191,36,.3);background:rgba(251,191,36,.06);color:#f5e7c1}
.action.muted{border-color:var(--line);background:rgba(148,163,184,.06);color:#c3d1e7}
.thesis{font-size:12.5px;color:#c6d4ea;margin:0 0 10px}
.levels{display:grid;grid-template-columns:1fr 1fr;gap:6px;margin-bottom:8px}
.lvl{border:1px solid var(--line);border-radius:10px;padding:6px 8px;background:rgba(255,255,255,.025);display:flex;flex-direction:column;gap:1px;min-width:0}
.lvl span{font-size:9px;letter-spacing:.09em;text-transform:uppercase;color:var(--muted);font-weight:800}
.lvl b{font-size:15px;font-variant-numeric:tabular-nums;letter-spacing:.01em;line-height:1.18}
.lvl small{font-size:10px;color:var(--muted);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.lvl.stop b{color:var(--red)}
.lvl.t1 b{color:var(--green)}
.lvl.t2 b{color:var(--blue)}
.facts{display:grid;grid-template-columns:1fr 1fr;gap:5px 10px;font-size:11px;color:var(--muted);margin-bottom:8px}
.facts div{display:flex;flex-direction:column;min-width:0}
.facts span{font-size:9px;letter-spacing:.08em;text-transform:uppercase;font-weight:800;color:#7388a6}
.facts b{color:#d9e5f7;font-weight:650;font-size:11.5px}
details{border-top:1px dashed var(--line);padding-top:7px;margin-top:7px;font-size:11.5px;color:#c4d2e8}
summary{cursor:pointer;color:#b9c9e2;font-weight:700;font-size:11px;letter-spacing:.02em;list-style-position:outside}
summary:hover{color:#fff}
.dbody{padding:6px 2px 2px;color:#bccbe2;font-size:11.5px}
.dbody p{margin:0 0 6px}
.dbody ol,.dbody ul{margin:4px 0 4px 16px;padding:0}
.dbody li{margin:0 0 4px}
.tag{display:inline-block;font-size:9px;font-weight:800;letter-spacing:.05em;border-radius:6px;padding:2px 5px;margin:0 3px 3px 0;border:1px solid var(--line);color:#bcd0ee;background:rgba(148,163,184,.08)}
.tag.pos{color:var(--green);border-color:rgba(52,211,153,.35)}
.tag.neg{color:var(--red);border-color:rgba(251,113,133,.35)}
.trade-row{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin:8px 0 2px}
.trade-btn{display:inline-flex;align-items:center;gap:5px;padding:6px 11px;border-radius:999px;border:1px solid rgba(52,211,153,.55);background:rgba(52,211,153,.14);color:#d1fae5;font-size:11px;font-weight:850;text-decoration:none;letter-spacing:.02em;white-space:nowrap}
.trade-btn.trade-ok{border-color:rgba(52,211,153,.55);background:rgba(52,211,153,.14);color:#d1fae5}
.trade-btn.trade-ok:hover{background:rgba(52,211,153,.24);border-color:rgba(52,211,153,.8)}
.trade-btn.trade-caution{border-color:rgba(251,191,36,.65);background:rgba(251,191,36,.16);color:#fde68a}
.trade-btn.trade-caution:hover{background:rgba(251,191,36,.27);border-color:rgba(251,191,36,.9)}
.trade-btn.trade-warn{border-color:rgba(248,113,113,.75);background:rgba(248,113,113,.17);color:#fecaca}
.trade-btn.trade-warn:hover{background:rgba(248,113,113,.28);border-color:rgba(248,113,113,.95)}
.trade-note{font-size:10.5px;color:var(--muted);line-height:1.35}
.ai-check{margin-top:9px;border:1px solid rgba(167,139,250,.35);border-radius:10px;padding:8px 9px;background:rgba(167,139,250,.06)}
.ai-check-row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.ai-check-btn{padding:5px 10px;font-size:10.5px;border-radius:999px;border:1px solid rgba(167,139,250,.55);background:rgba(167,139,250,.15);color:#e9d5ff;font-weight:800}
.ai-check-btn:hover{background:rgba(167,139,250,.26);border-color:rgba(167,139,250,.85)}
.ai-check-status{font-size:10.5px;color:var(--muted)}
.ai-check-result{margin-top:8px}
.ai-check-head{display:flex;justify-content:space-between;gap:8px;flex-wrap:wrap;font-size:11px;margin-bottom:4px}
.ai-check-meta{font-size:10px;color:var(--muted)}
.ai-check-answer{border:1px solid var(--line);border-radius:9px;padding:7px 8px;margin-top:6px;background:rgba(7,11,20,.42)}
.ai-check-answer.fail{border-color:rgba(248,113,113,.4)}
.ai-check-content{font-size:11px;line-height:1.5;color:#d8e4f5;white-space:pre-wrap}
.ai-check-cites{font-size:10px;margin-top:4px;word-break:break-word}
.ai-check-cites a{color:#7dd3fc}
.ai-check-note{font-size:10px;color:var(--muted);line-height:1.45;margin-top:5px}
.hint{border:1px dashed var(--line);border-radius:10px;padding:7px 8px;background:rgba(7,11,20,.45);margin-top:8px;font-size:10.5px;color:var(--muted);display:flex;gap:8px;align-items:flex-start;justify-content:space-between}
.hint code{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:10px;color:#b9cbe6;word-break:break-all;line-height:1.4}
.copy{flex-shrink:0;padding:4px 8px;font-size:10px;border-radius:8px}
.checks{display:flex;flex-wrap:wrap;gap:11px;align-items:center;margin-top:9px;padding-top:8px;border-top:1px solid var(--line);font-size:11px;color:var(--muted)}
.checks label{display:inline-flex;align-items:center;gap:5px;cursor:pointer;user-select:none}
.checks input{accent-color:var(--green);width:14px;height:14px;margin:0}
.foot{margin-top:24px;padding-top:14px;border-top:1px solid var(--line);font-size:11.5px;color:var(--muted);display:flex;flex-direction:column;gap:6px}
.foot b{color:#c9d7ee}
.foot code{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;background:rgba(148,163,184,.1);border-radius:5px;padding:1px 5px;color:#b9cbe6}
.empty{padding:30px;text-align:center;color:var(--muted)}
.toast{position:fixed;left:50%;bottom:22px;transform:translate(-50%,20px);opacity:0;pointer-events:none;background:#0b1526;border:1px solid var(--line);color:#fff;padding:9px 14px;border-radius:999px;font-size:12px;transition:.2s ease;z-index:50}
.toast.show{opacity:1;transform:translate(-50%,0)}
@media(max-width:1120px){.board{grid-template-columns:1fr}.timeline{grid-template-columns:1fr}.wrap{padding:16px 13px 44px}.hero{padding:16px}}
@media(max-width:520px){.levels{grid-template-columns:1fr 1fr}.facts{grid-template-columns:1fr 1fr}.sym{font-size:22px}.hero-actions{width:100%}}
.ai-panel{margin-top:16px;border:1px solid rgba(167,139,250,.28);border-radius:20px;background:linear-gradient(180deg,rgba(24,22,48,.72),rgba(9,14,26,.55));padding:14px 16px}
.ai-panel .panel-head{display:flex;justify-content:space-between;gap:12px;align-items:flex-start;flex-wrap:wrap;margin-bottom:10px}
.ai-panel h2{margin:0;font-size:17px;letter-spacing:-.01em}
.ai-panel .panel-head p{margin:3px 0 0;font-size:11.5px;color:var(--muted);max-width:900px}
.ai-models{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px}
.ai-model{border:1px solid var(--line);border-radius:13px;padding:10px 11px;background:rgba(7,11,20,.45);min-width:0}
.ai-model.failed{border-color:rgba(251,113,133,.35)}
.ai-model-head{display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin-bottom:6px;font-size:11.5px}
.ai-model-head b{font-size:12.5px}
.ai-model-id{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:9.5px;color:var(--muted);word-break:break-all}
.ai-model p{margin:0 0 6px;font-size:11.5px;color:#cbd8ec}
.ai-model .err{color:#ffc7d0}
.ai-strategy{border:1px solid rgba(167,139,250,.35);background:rgba(167,139,250,.09);border-radius:10px;padding:7px 8px;margin:6px 0;font-size:11px;color:#e6deff;line-height:1.42}
.ai-strategy span{display:block;font-size:9px;letter-spacing:.1em;text-transform:uppercase;font-weight:850;color:#c4b5fd;margin-bottom:2px}
.ai-cites{margin-top:5px;font-size:10px;color:var(--muted);line-height:1.6}
.ai-cites a{color:#9ec5ff;text-decoration:none;margin-right:7px}
.verdict{display:inline-block;font-size:9.5px;font-weight:850;letter-spacing:.06em;border-radius:999px;padding:3px 7px;border:1px solid var(--line);white-space:nowrap}
.verdict.v-confirm{color:var(--green);border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.1)}
.verdict.v-caution{color:var(--amber);border-color:rgba(251,191,36,.4);background:rgba(251,191,36,.1)}
.verdict.v-avoid{color:var(--red);border-color:rgba(251,113,133,.45);background:rgba(251,113,133,.1)}
.verdict.v-unknown,.verdict.v-error{color:var(--muted)}
.airesearch{margin:9px 0 9px;border:1px solid rgba(167,139,250,.28);background:rgba(167,139,250,.055);border-radius:11px;padding:8px 9px}
.ai-head{display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin-bottom:5px}
.ai-title{font-size:9.5px;letter-spacing:.11em;text-transform:uppercase;font-weight:850;color:#c4b5fd}
.ai-avg{font-size:10px;color:var(--muted)}
.ai-row{padding:6px 0;border-top:1px dashed rgba(148,163,184,.16);font-size:11px}
.ai-row:first-of-type{border-top:none;padding-top:0}
.ai-row-head{display:flex;flex-wrap:wrap;align-items:center;gap:5px;margin-bottom:3px}
.ai-row-head b{font-size:11px}
.ai-row .ai-model{color:var(--muted);font-size:9.5px;font-family:ui-monospace,Menlo,monospace}
.ai-conf{margin-left:auto;color:#c7d5eb;font-weight:700;font-size:10.5px}
.ai-row p{margin:2px 0 3px;color:#c7d5ec;font-size:11px;line-height:1.42}
.ai-list{font-size:10.5px;color:var(--muted);margin:3px 0 0}
.ai-list span{font-size:8.5px;letter-spacing:.09em;text-transform:uppercase;font-weight:850;color:#7c91b0;margin-right:4px}
.ai-list ul{margin:2px 0 0 14px;padding:0}
.ai-list li{margin:1px 0;color:#bccbe2}
@media(max-width:1120px){.ai-models{grid-template-columns:1fr}}

.modal{position:fixed;inset:0;background:rgba(2,6,16,.76);display:flex;align-items:flex-start;justify-content:center;padding:34px 16px;overflow:auto;z-index:60;backdrop-filter:blur(4px)}
.modal[hidden]{display:none!important}
.modal-card{max-width:880px;width:100%;background:linear-gradient(180deg,#121f37,#0b1322);border:1px solid var(--line);border-radius:20px;padding:20px 20px 16px;box-shadow:0 30px 90px rgba(0,0,0,.55)}
.modal-head{display:flex;justify-content:space-between;gap:14px;align-items:flex-start;margin-bottom:8px}
.modal-head h2{margin:0 0 4px;font-size:20px;letter-spacing:-.01em}
.modal-sub{margin:0;font-size:12px;color:var(--muted);max-width:640px}
.key-row{border:1px solid var(--line);border-radius:14px;padding:11px 12px;margin:10px 0;background:rgba(7,11,20,.45)}
.key-row-head{display:flex;flex-wrap:wrap;gap:7px;align-items:center;margin-bottom:4px}
.key-row-head b{font-size:14px}
.kstatus{font-size:10px;font-weight:800;border-radius:999px;padding:3px 8px;border:1px solid var(--line);white-space:nowrap}
.kstatus.ok{color:var(--green);border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.1)}
.kstatus.need{color:var(--amber);border-color:rgba(251,191,36,.4);background:rgba(251,191,36,.1)}
.key-hint{font-size:11px;color:var(--muted);margin:4px 0 8px;line-height:1.45}
.key-controls{display:flex;flex-wrap:wrap;gap:7px;align-items:center}
.key-input,.model-input{flex:1;min-width:210px;border:1px solid var(--line);background:#070c16;color:var(--text);border-radius:10px;padding:8px 10px;font:inherit;font-size:12px}
.model-input{flex:0 1 280px;min-width:180px;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:11px}
.key-input:focus,.model-input:focus{outline:none;border-color:rgba(96,165,250,.65);box-shadow:0 0 0 3px rgba(96,165,250,.14)}
.ktest{font-size:11.5px;margin-top:7px;line-height:1.45}
.ktest.ok{color:var(--green)}
.ktest.fail{color:var(--red)}
.kmsg{font-size:12px;margin-top:9px;min-height:18px;line-height:1.45}
.kmsg.ok{color:var(--green)}
.kmsg.fail{color:var(--red)}
.modal-actions{display:flex;flex-wrap:wrap;gap:9px;align-items:center;margin-top:10px}
.srlabel{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}

.nav{display:flex;gap:8px;flex-wrap:wrap;margin:0 0 14px}
.nav a{text-decoration:none;color:#b9c9e2;font-size:12px;font-weight:750;border:1px solid var(--line);background:rgba(15,23,42,.65);padding:8px 13px;border-radius:999px}
.nav a:hover{color:#fff;border-color:rgba(148,163,184,.4)}
.nav a.active{color:#04221a;background:linear-gradient(135deg,#34d399,#22d3ee);border-color:transparent}
.perf-panel{margin-top:16px;border:1px solid rgba(96,165,250,.3);border-radius:18px;background:linear-gradient(180deg,rgba(16,30,54,.72),rgba(9,14,26,.55));padding:14px 16px}
.perf-head{display:flex;justify-content:space-between;gap:12px;align-items:flex-start;flex-wrap:wrap;margin-bottom:10px}
.perf-head h2{margin:0 0 3px;font-size:16px}
.perf-head p{margin:0;font-size:11.5px;color:var(--muted);max-width:760px}
.btn-link{display:inline-block;text-decoration:none;color:#04221a;background:linear-gradient(135deg,#34d399,#22d3ee);font-weight:800;font-size:11.5px;border-radius:999px;padding:7px 12px;white-space:nowrap}
.btn-link:hover{filter:brightness(1.07)}
.btn-link.ghost{background:rgba(148,163,184,.1);color:#d7e3f7;border:1px solid var(--line)}
.perf-grid{display:grid;grid-template-columns:repeat(6,minmax(0,1fr));gap:8px}
.pstat{border:1px solid var(--line);border-radius:11px;padding:8px 9px;background:rgba(7,11,20,.45);min-width:0}
.pstat span{display:block;font-size:9px;letter-spacing:.09em;text-transform:uppercase;color:var(--muted);font-weight:800;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.pstat b{display:block;font-size:17px;font-variant-numeric:tabular-nums;margin-top:2px}
.pstat small{display:block;font-size:9.5px;color:var(--muted)}
.strategy-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:15px;margin-top:18px}
.strategy-card{border:1px solid var(--line);border-radius:18px;background:linear-gradient(180deg,rgba(18,30,52,.8),rgba(9,14,26,.62));padding:15px 15px 13px;display:flex;flex-direction:column;gap:9px;min-width:0}
.strategy-card h2{margin:0;font-size:19px;letter-spacing:-.01em}
.strategy-card .desc{margin:0;font-size:11.5px;color:#b8c7e0;line-height:1.45}
.strategy-card .slate-line{font-size:11px;color:var(--muted);border:1px dashed var(--line);border-radius:9px;padding:6px 8px;background:rgba(7,11,20,.35)}
.strategy-card .slate-line b{color:#dbe7f8}
.strategy-card .perf-grid{grid-template-columns:repeat(3,minmax(0,1fr))}
.strategy-card .pstat b{font-size:15px}
.ptable{width:100%;border-collapse:collapse;font-size:10.5px;margin-top:4px}
.ptable th{text-align:left;color:var(--muted);font-size:8.5px;text-transform:uppercase;letter-spacing:.08em;padding:3px 4px;border-bottom:1px solid var(--line);font-weight:800}
.ptable td{padding:4px 4px;border-bottom:1px dashed rgba(148,163,184,.13);font-variant-numeric:tabular-nums;vertical-align:top}
.st-win{color:var(--green);font-weight:800}
.st-loss{color:var(--red);font-weight:800}
.st-open{color:var(--blue);font-weight:800}
.st-pending{color:var(--amber);font-weight:800}
.st-muted{color:var(--muted);font-weight:700}
.summary-note{font-size:11px;color:var(--muted);margin-top:14px;line-height:1.5}
@media(max-width:1120px){.strategy-grid{grid-template-columns:1fr}.perf-grid{grid-template-columns:repeat(3,minmax(0,1fr))}}
@media(max-width:520px){.perf-grid{grid-template-columns:repeat(2,minmax(0,1fr))}}

.rh-grid{display:grid;grid-template-columns:1fr 1fr;gap:10px;margin-top:4px}
.rh-card{border:1px solid var(--line);border-radius:12px;padding:11px 12px;background:rgba(7,11,20,.45);min-width:0}
.rh-card h3{margin:0 0 4px;font-size:13px;display:flex;align-items:center;gap:6px;flex-wrap:wrap}
.rh-card p{margin:0;font-size:11.5px;color:var(--muted);line-height:1.45}
.rh-status{display:inline-flex;align-items:center;gap:5px;font-size:10px;font-weight:800;padding:2px 8px;border-radius:999px;border:1px solid var(--line);white-space:nowrap}
.rh-status.ok{color:var(--green);border-color:rgba(52,211,153,.4)}
.rh-status.warn{color:var(--amber);border-color:rgba(251,191,36,.4)}
.rh-list{margin:6px 0 0;padding-left:18px;font-size:11.5px;line-height:1.5;color:#cbd7ec}
.rh-list li{margin-bottom:4px}
.rh-section{margin-top:11px}
.rh-section h3{margin:0 0 4px;font-size:12px;letter-spacing:.05em;text-transform:uppercase;color:var(--muted)}
.code{position:relative;background:#060b15;border:1px solid var(--line);border-radius:9px;padding:8px 58px 8px 10px;font:11px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace;color:#cfe1ff;white-space:pre-wrap;word-break:break-word;margin:5px 0}
.code button{position:absolute;top:5px;right:6px;font-size:10px;padding:3px 7px}
.rh-tool{border:1px solid var(--line);border-radius:10px;padding:8px 10px;margin:6px 0;background:rgba(7,11,20,.35)}
.rh-tool summary{cursor:pointer;font-size:12px;line-height:1.5}
.rh-tool p{margin:6px 0}
.rh-tool-list{display:flex;flex-wrap:wrap;gap:6px;margin-top:6px}
.rh-result{white-space:pre-wrap;word-break:break-word;max-height:260px;overflow:auto;margin:6px 0 0;font:11px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace;background:#060b15;border:1px solid var(--line);border-radius:8px;padding:8px;color:#cfe1ff}
.rh-preview-card{border:1px solid rgba(96,165,250,.45);border-radius:12px;padding:11px 12px;margin-top:10px;background:rgba(7,11,20,.55)}
.rh-preview-head{display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;margin-bottom:7px}
.rh-preview-grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(110px,1fr));gap:6px;margin:6px 0 5px}
.rh-preview-kv{border:1px solid var(--line);border-radius:8px;padding:6px 8px;background:rgba(148,163,184,.05);min-width:0}
.rh-preview-kv span{display:block;font-size:9px;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);font-weight:800;margin-bottom:2px}
.rh-preview-kv b{font-size:12.5px;word-break:break-word}
.rh-preview-quote{font-size:11.5px;color:#d5e2f5;margin:6px 0 2px;line-height:1.5}
@media(max-width:720px){.rh-grid{grid-template-columns:1fr}}
.mind{margin:8px 0 10px;border:1px solid rgba(129,140,248,.38);border-radius:12px;padding:9px 11px;background:linear-gradient(180deg,rgba(30,41,80,.55),rgba(11,17,32,.5));font-size:11.5px;line-height:1.5;color:#cbd7ec}
.mind-go{border-color:rgba(52,211,153,.45)}
.mind-warn{border-color:rgba(251,191,36,.4)}
.mind-fail{border-color:rgba(248,113,113,.5)}
.mind-head{display:flex;gap:7px;align-items:center;flex-wrap:wrap;margin-bottom:3px}
.mind-badge{font-size:10px;font-weight:850;letter-spacing:.06em;text-transform:uppercase;border-radius:999px;padding:2px 8px;border:1px solid var(--line);background:rgba(7,11,20,.45)}
.mind-go .mind-badge{color:var(--green);border-color:rgba(52,211,153,.45)}
.mind-warn .mind-badge{color:var(--amber);border-color:rgba(251,191,36,.45)}
.mind-fail .mind-badge{color:var(--red);border-color:rgba(248,113,113,.5)}
.mind-score{font-size:10px;color:var(--muted);font-variant-numeric:tabular-nums}
.mind p{margin:3px 0}
.mind small{color:var(--muted);font-size:10.5px}
.mind ul{margin:4px 0 0;padding-left:16px}
.mind li{margin-bottom:2px}
.mind .muted{color:var(--muted)}
@media print{.ai-panel{border-color:#bbb;background:#fff}.ai-model{background:#fff;border-color:#bbb;color:#111}.ai-row p,.ai-model p{color:#222}}
@media print{body{background:#fff;color:#111}.wrap{max-width:none;padding:0}.hero,.col,.play,.banner,.action,.lvl,.live{border-color:#bbb;background:#fff;color:#111;box-shadow:none}.lede,.thesis,.dbody,.facts,.chip,.colhead p,.lvl small,.lvl span,.facts span,.hint,.checks{color:#333}.gradeletter{color:#000}.hero-actions,.checks,.copy,.hint button,.trade-row{display:none}h1 span,.regime b{color:#111;-webkit-text-fill-color:#111}details{color:#111}.board{grid-template-columns:1fr}.timeline{grid-template-columns:1fr 1fr 1fr}}
#busy-overlay{position:fixed;inset:0;z-index:90;background:rgba(4,8,16,.72);backdrop-filter:blur(3px);display:flex;align-items:center;justify-content:center;padding:20px}
#busy-overlay[hidden]{display:none}
.busy-card{border:1px solid rgba(148,163,184,.35);border-radius:18px;background:linear-gradient(180deg,#13223c,#0a1220);box-shadow:0 24px 70px rgba(0,0,0,.55);padding:20px 24px;min-width:min(360px,90vw);max-width:440px;text-align:center}
.busy-spinner{width:36px;height:36px;border-radius:50%;border:3px solid rgba(148,163,184,.25);border-top-color:var(--green);border-right-color:var(--blue);margin:0 auto 10px;animation:busy-spin .8s linear infinite}
.busy-bars{display:flex;justify-content:center;align-items:flex-end;gap:4px;height:22px;margin:0 auto 10px}
.busy-bars span{display:block;width:5px;border-radius:3px;background:linear-gradient(180deg,var(--green),var(--blue));height:100%;transform-origin:bottom;animation:busy-bounce 1s ease-in-out infinite}
.busy-bars span:nth-child(2){animation-delay:.12s}.busy-bars span:nth-child(3){animation-delay:.24s}.busy-bars span:nth-child(4){animation-delay:.36s}.busy-bars span:nth-child(5){animation-delay:.48s}
.busy-title{font-size:16px;font-weight:850;margin-top:2px}
.busy-text{font-size:12.5px;color:#c6d4ea;line-height:1.5;margin-top:4px}
.busy-progress{height:6px;border-radius:999px;background:rgba(148,163,184,.16);overflow:hidden;margin-top:12px;position:relative}
.busy-progress:after{content:"";position:absolute;top:0;left:0;height:100%;width:38%;border-radius:999px;background:linear-gradient(90deg,transparent,var(--green),var(--blue),transparent);animation:busy-slide 1.15s linear infinite}
@keyframes busy-spin{to{transform:rotate(360deg)}}
@keyframes busy-bounce{0%,100%{transform:scaleY(.35)}50%{transform:scaleY(1)}}
@keyframes busy-slide{0%{left:-40%}100%{left:100%}}
"#;

/// Shared loading/activity overlay shown while a page navigation or refresh
/// request is waiting on the server (slates/summary can take time to generate).
pub(crate) fn busy_overlay_html() -> &'static str {
    r#"<div id="busy-overlay" hidden role="status" aria-live="polite"><div class="busy-card"><div class="busy-spinner"></div><div class="busy-bars"><span></span><span></span><span></span><span></span><span></span></div><div class="busy-title">Working…</div><div class="busy-text" id="busy-text">Fetching live data and building results. This can take a moment.</div><div class="busy-progress"></div></div></div>"#
}

pub(crate) const BUSY_JS: &str = r#"(function(){
  var overlay=document.getElementById('busy-overlay');
  window.__busyShow=function(msg){ if(!overlay) return; var t=document.getElementById('busy-text'); if(t && msg) t.textContent=msg; overlay.hidden=false; };
  window.__busyHide=function(){ if(overlay) overlay.hidden=true; };
  if(!overlay) return;
  var messages={
    '/summary':'Building strategy summary — reading shadow ledgers and daily bars. This can take a moment…',
    '/':'Loading 7 Plays — generating or refreshing today\'s slate can take a moment…',
    '/daily-mover':'Building Daily Mover — scanning movers and replaying history. This can take a moment…',
    '/ride-sell':'Building Ride & Sell — checking earnings dates and price histories. This can take a moment…',
    '/smalls':'Building Smalls — scanning $1–$5 stocks with the mind review. This can take a moment…',
    '/mind-move':'Building Mind Move — asking the models and checking history. This can take a moment…',
    '/core':'Building Core Strategies — fetching 5-year ETF history and running monthly rebalances…',
    '/dividends':'Loading Dividend Bank — refreshing dividends and Robinhood positions…',
    '/intelligence':'Loading Trade Intelligence…',
    '/robinhood':'Loading Robinhood connection and positions…'
  };
  document.addEventListener('click',function(ev){
    var a=ev.target && ev.target.closest ? ev.target.closest('a[href]') : null;
    if(!a) return;
    if(ev.metaKey||ev.ctrlKey||ev.shiftKey||ev.altKey||a.target||a.hasAttribute('download')) return;
    var href=a.getAttribute('href')||'';
    if(!href || href.charAt(0)==='#') return;
    var path=href.split('?')[0];
    var msg=messages[path]||('Loading '+((a.textContent||'page').trim())+'… this may take a moment.');
    window.__busyShow(msg);
  },true);
  window.addEventListener('pageshow',function(){ window.__busyHide(); });
})();"#;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn n(v: &Value, path: &[&str]) -> f64 {
    let mut cur = v;
    for key in path {
        match cur.get(*key) {
            Some(x) => cur = x,
            None => return 0.0,
        }
    }
    cur.as_f64().unwrap_or(0.0)
}

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for key in path {
        match cur.get(*key) {
            Some(x) => cur = x,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

fn pct(x: f64) -> String {
    format!("{x:+.2}%")
}

fn pprice(x: f64) -> String {
    format!("${}", price_str(x))
}

fn status_label(status: &str) -> &'static str {
    match status {
        "SCHEDULED" => "Scheduled",
        "UPCOMING" => "Upcoming window",
        "WAIT_TRIGGER" => "Waiting for trigger",
        "WAIT_PULLBACK" => "Waiting for pullback",
        "BELOW_ZONE" => "Watching support",
        "IN_ZONE" => "In entry zone",
        "ENTRY_TRIGGERED" => "Trigger hit",
        "TARGET_1_HIT" => "Target 1 reached",
        "TARGET_2_HIT" => "Target 2 reached",
        "STOP_HIT" => "Stop hit",
        "WINDOW_CLOSED" => "Window closed",
        "UNKNOWN" => "Quote unavailable",
        "PAST_SESSION" => "Past session",
        _ => "Scheduled",
    }
}

fn status_tone(status: &str) -> &'static str {
    match status {
        "IN_ZONE" | "ENTRY_TRIGGERED" => "go",
        "TARGET_1_HIT" | "TARGET_2_HIT" => "win",
        "STOP_HIT" => "stop",
        "UPCOMING" | "WAIT_TRIGGER" | "WAIT_PULLBACK" | "BELOW_ZONE" | "SCHEDULED" => "wait",
        "UNKNOWN" => "muted",
        _ => "muted",
    }
}

fn session_pill_class(status: &str) -> &'static str {
    match status {
        "MARKET_OPEN" => "pill-green",
        "PRE_SESSION" | "PRE_MARKET" => "pill-amber",
        "AFTER_CLOSE" => "pill-muted",
        "PAST_SESSION" => "pill-red",
        _ => "pill-muted",
    }
}

fn render_ai_block(research_for: Option<&Vec<Value>>, consensus: Option<&Value>) -> String {
    let Some(entries) = research_for else {
        return String::new();
    };
    if entries.is_empty() {
        return String::new();
    }
    let mut h = String::new();
    h.push_str("<div class=\"airesearch\"><div class=\"ai-head\"><span class=\"ai-title\">AI research</span>");
    if let Some(c) = consensus {
        let v = s(c, &["verdict"]);
        if !v.is_empty() && v != "UNKNOWN" {
            h.push_str(&format!(
                "<span class=\"verdict v-{}\">Consensus: {}</span><span class=\"ai-avg\">avg confidence {:.0}</span>",
                esc(&v.to_lowercase()),
                esc(v),
                n(c, &["avg_confidence"])
            ));
        }
    }
    h.push_str("</div>");
    for e in entries {
        let v = s(e, &["verdict"]);
        let vlow = v.to_lowercase();
        let conf = e["confidence"]
            .as_i64()
            .map(|x| format!("{x}/100"))
            .unwrap_or_else(|| "n/a".into());
        h.push_str(&format!(
            "<div class=\"ai-row\"><div class=\"ai-row-head\"><span class=\"verdict v-{}\">{}</span><b>{}</b><span class=\"ai-model\">{}</span><span class=\"ai-conf\">{}</span></div>",
            esc(&vlow),
            esc(v),
            esc(s(e, &["label"])),
            esc(s(e, &["model"])),
            esc(&conf)
        ));
        let summary = s(e, &["summary"]);
        if !summary.is_empty() {
            h.push_str(&format!("<p>{}</p>", esc(summary)));
        }
        let risks = e["risks"].as_array().cloned().unwrap_or_default();
        if !risks.is_empty() {
            h.push_str("<div class=\"ai-list\"><span>Risks</span><ul>");
            for r in risks.iter().take(3) {
                h.push_str(&format!("<li>{}</li>", esc(r.as_str().unwrap_or(""))));
            }
            h.push_str("</ul></div>");
        }
        let cats = e["catalysts_or_news"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !cats.is_empty() {
            h.push_str("<div class=\"ai-list\"><span>Catalysts / news</span><ul>");
            for c in cats.iter().take(3) {
                h.push_str(&format!("<li>{}</li>", esc(c.as_str().unwrap_or(""))));
            }
            h.push_str("</ul></div>");
        }
        h.push_str("</div>");
    }
    h.push_str("</div>");
    h
}

fn render_mind_block(play: &Value) -> String {
    let m = &play["mind"];
    if !m.is_object() {
        return String::new();
    }
    let verdict = s(m, &["verdict"]);
    let tone = match verdict {
        "GO" => "go",
        "NO_GO" => "fail",
        _ => "warn",
    };
    let headline = s(m, &["headline"]);
    let evidence = s(m, &["evidence_text"]);
    let score = m["score"].as_f64();
    let mut h = String::from("<div class=\"mind mind-");
    h.push_str(tone);
    h.push_str("\"><div class=\"mind-head\"><span class=\"mind-badge\">🧠 Trade Intelligence · ");
    h.push_str(&esc(verdict));
    h.push_str("</span>");
    if let Some(sc) = score {
        h.push_str(&format!(
            "<span class=\"mind-score\">score {sc:.0}/100</span>"
        ));
    }
    h.push_str("<span class=\"mind-score\">rules, this setup's own history, then AI</span></div>");
    if !headline.is_empty() {
        h.push_str(&format!("<p><b>{}</b></p>", esc(headline)));
    }
    if !evidence.is_empty() {
        h.push_str(&format!("<p>{}</p>", esc(evidence)));
    }
    let failed: Vec<String> = m["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["status"] == "FAIL" || (c["status"] == "UNKNOWN" && c["required"] == true))
        .filter_map(|c| c["message"].as_str().map(|x| x.to_string()))
        .take(4)
        .collect();
    if !failed.is_empty() {
        h.push_str("<ul>");
        for item in failed {
            h.push_str(&format!("<li>{}</li>", esc(&item)));
        }
        h.push_str("</ul>");
    }
    let r = &m["research"];
    if r["status"] == "ok" {
        let rv = s(r, &["verdict"]);
        let summary = s(r, &["summary"]);
        if !summary.is_empty() {
            h.push_str(&format!(
                "<p class=\"muted\">Live news ({rv}): {}</p>",
                esc(summary)
            ));
        }
    }
    let panel = m["second_opinions"].as_array().cloned().unwrap_or_default();
    if !panel.is_empty() {
        let items: Vec<String> = panel
            .iter()
            .filter(|p| p["status"] == "ok")
            .map(|p| format!("{} {}", s(p, &["name"]), s(p, &["verdict"])))
            .collect();
        if !items.is_empty() {
            h.push_str(&format!(
                "<p class=\"muted\">Blind reviewers: {}</p>",
                esc(&items.join(" · "))
            ));
        }
    }
    let fit = &play["account_fit"];
    if fit.is_object() {
        let shares = fit["suggested_shares"].as_f64();
        let gain = fit["gain_at_target"].as_f64();
        if let (Some(sh), Some(g)) = (shares, gain) {
            let num = |k: &str| fit[k].as_f64().unwrap_or(0.0);
            let note = if sh < 1.0 {
                format!(
                    "A ${:.0} account is too small for one share at this risk.",
                    num("account_size")
                )
            } else {
                format!(
                    "On your ${:.0} account: {sh:.0} shares, {:.0}% of it. Target is a {:.1}% move: +${g:.2} ({:+.1}% of the account), against -${:.2} at the stop.",
                    num("account_size"), num("position_pct_of_account"), num("target_move_pct"),
                    num("gain_pct_of_account"), num("loss_at_stop"),
                )
            };
            h.push_str(&format!("<p class=\"muted\">{}</p>", esc(&note)));
        }
    }
    h.push_str("</div>");
    h
}

fn plain_num(x: f64) -> String {
    if !x.is_finite() || x <= 0.0 {
        return String::new();
    }
    let s = format!("{x:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn source_label(key: &str) -> &'static str {
    match key {
        "seven_plays" => "7 Plays",
        "daily_mover" => "Daily Mover",
        "ride_sell" => "Ride & Sell",
        "smalls" => "Smalls",
        "mind_move" => "Mind Move",
        "orchestrator" => "Trade Intelligence",
        _ => "Strategy",
    }
}

fn trade_risk_tone(grade: &str, verdict: &str) -> (&'static str, &'static str) {
    let g = grade.trim().to_ascii_uppercase();
    let v = verdict.trim().to_ascii_uppercase();
    if g == "C" || matches!(v.as_str(), "NO_GO" | "AVOID") {
        ("trade-warn", "warning")
    } else if g == "B" || matches!(v.as_str(), "ADJUST" | "CAUTION") || (v.is_empty() && g != "A") {
        ("trade-caution", "caution")
    } else {
        ("trade-ok", "ok")
    }
}

fn render_card(
    play: &Value,
    live: Option<&Value>,
    research_for: Option<&Vec<Value>>,
    consensus: Option<&Value>,
    source: &str,
    dashboard: bool,
) -> String {
    let id = s(play, &["id"]);
    let rank = play["rank"].as_u64().unwrap_or(0);
    let symbol = s(play, &["symbol"]);
    let grade = s(play, &["grade"]);
    let grade_low = grade.to_lowercase();
    let style = s(play, &["style"]);
    let style_cls = style.to_lowercase().replace('_', "-");
    let direction = s(play, &["direction"]);
    let dir_low = direction.to_lowercase();
    let asset = s(play, &["asset_type"]);
    let conviction = play["conviction"].as_f64().unwrap_or(0.0);
    let thesis = s(play, &["thesis"]);
    let entry_type = s(play, &["entry", "type"]);
    let entry_low = n(play, &["entry", "low"]);
    let entry_high = n(play, &["entry", "high"]);
    let trigger = play["entry"]["trigger"].as_f64();
    let reference = n(play, &["entry", "reference"]);
    let stop = n(play, &["stop"]);
    let stop_pct = n(play, &["stop_pct_from_entry"]);
    let t1 = n(play, &["target_1"]);
    let t2 = n(play, &["target_2"]);
    let rr1 = n(play, &["reward_risk_t1"]);
    let rr2 = n(play, &["reward_risk_t2"]);
    let upside1 = n(play, &["upside_to_t1_pct"]);
    let upside2 = n(play, &["upside_to_t2_pct"]);
    let timing = s(play, &["timing"]);
    let exit_by = s(play, &["exit_by"]);
    let shares = n(play, &["sizing_example", "shares"]);
    let position_value = n(play, &["sizing_example", "position_value"]);
    let risk_dollars = n(play, &["sizing_example", "risk_dollars"]);
    let account = n(play, &["sizing_example", "account_size"]);
    let risk_pct = n(play, &["sizing_example", "risk_pct"]);
    let entry_rule = s(play, &["entry", "instructions"]);
    let confirmation = s(play, &["confirmation"]);
    let invalidation = s(play, &["invalidation"]);
    let risk_notes = s(play, &["risk_notes"]);
    let paper_hint = s(play, &["paper_hint"]);

    let status = live.map(|l| s(l, &["status"])).unwrap_or("UNKNOWN");
    let tone = status_tone(status);
    let action_now = live
        .map(|l| s(l, &["action_now"]))
        .filter(|x| !x.is_empty())
        .unwrap_or(
            "Live status unavailable — follow the plan levels and check your broker before acting.",
        );
    let live_price = live.and_then(|l| l["current_price"].as_f64());
    let live_change = live.and_then(|l| l["change_pct"].as_f64());
    let quote_time = live.map(|l| s(l, &["quote_updated_at"])).unwrap_or("");

    let entry_zone_title = match entry_type {
        "STOP_BREAKOUT" => format!(
            "Buy-stop trigger {} · zone {}–{}",
            trigger.map(pprice).unwrap_or_else(|| "—".into()),
            pprice(entry_low),
            pprice(entry_high)
        ),
        _ => format!("Buy-limit {}–{}", pprice(entry_low), pprice(entry_high)),
    };
    let entry_small = match entry_type {
        "STOP_BREAKOUT" => format!(
            "trigger {}",
            trigger.map(pprice).unwrap_or_else(|| "—".into())
        ),
        "LIMIT_SUPPORT" => "limit after stabilization".to_string(),
        _ => format!("reference {}", pprice(reference)),
    };

    let prefill_limit = if entry_type == "STOP_BREAKOUT" {
        if entry_high > 0.0 {
            entry_high
        } else {
            reference
        }
    } else if reference > 0.0 {
        reference
    } else {
        (entry_low + entry_high) / 2.0
    };
    let prefill_qty = if shares >= 1.0 { shares.round() } else { 1.0 };
    let mind_verdict = s(play, &["mind", "verdict"]).trim().to_ascii_uppercase();
    let (trade_cls, _trade_level) = trade_risk_tone(grade, &mind_verdict);
    let trade_href = format!(
        "/robinhood?trade=1&source={}&source_label={}&play_id={}&symbol={}&side=buy&type=limit&qty={}&limit={}&entry_type={}&entry_low={}&entry_high={}&trigger={}&stop={}&target_1={}&target_2={}&exit_by={}&risk={}",
        urlencode(source),
        urlencode(source_label(source)),
        urlencode(id),
        urlencode(symbol),
        plain_num(prefill_qty),
        plain_num(prefill_limit),
        urlencode(entry_type),
        plain_num(entry_low),
        plain_num(entry_high),
        trigger.map(plain_num).unwrap_or_default(),
        plain_num(stop),
        plain_num(t1),
        plain_num(t2),
        urlencode(exit_by),
        trade_cls,
    );

    let mut h = String::new();
    h.push_str(&format!(
        "<article class=\"play grade-{gl}\" data-play=\"{id}\">",
        gl = esc(&grade_low),
        id = esc(id)
    ));
    h.push_str("<div class=\"playtop\">");
    h.push_str(&format!("<div class=\"rank\">#{rank}</div>"));
    h.push_str("<div class=\"symwrap\">");
    h.push_str(&format!("<div class=\"sym\">{}</div>", esc(symbol)));
    h.push_str("<div class=\"badges\">");
    h.push_str(&format!(
        "<span class=\"badge style style-{sc}\">{st}</span>",
        sc = esc(&style_cls),
        st = esc(&style.replace('_', " "))
    ));
    h.push_str(&format!(
        "<span class=\"badge {dl}\">{dt}</span>",
        dl = esc(&dir_low),
        dt = esc(direction)
    ));
    h.push_str(&format!(
        "<span class=\"badge\">{}</span>",
        esc(&asset.replace('_', " "))
    ));
    h.push_str("</div></div>");
    h.push_str(&format!(
        "<div class=\"scorebox\"><div class=\"gradeletter\">{}</div><div class=\"conv\">{} conviction</div></div>",
        esc(grade),
        esc(&format!("{conviction:.1}"))
    ));
    h.push_str("</div>");

    // Live status row
    h.push_str(&format!("<div class=\"live live-{tone}\"><span class=\"dot\"></span><span class=\"lstatus\">{}</span>", esc(status_label(status))));
    match live_price {
        Some(p) => {
            let change = live_change
                .map(|c| format!(" <small>({})</small>", pct(c)))
                .unwrap_or_default();
            h.push_str(&format!(
                "<span class=\"lp\">{}{}</span>",
                esc(&pprice(p)),
                change
            ));
        }
        None => h.push_str("<span class=\"lp\">live price n/a</span>"),
    }
    h.push_str("</div>");

    if dashboard {
        let verdict_label = if mind_verdict.is_empty() {
            "no verdict".to_string()
        } else {
            mind_verdict.clone()
        };
        let risk_note = match trade_cls {
            "trade-warn" => format!(
                "Warning: grade {} · Trade Intelligence {} — not a recommended setup; you can still prefill and review manually.",
                grade, verdict_label
            ),
            "trade-caution" => format!(
                "Caution: grade {} · Trade Intelligence {} — prefill and review extra carefully before approving.",
                grade, verdict_label
            ),
            _ => format!(
                "Grade {} · Trade Intelligence {} — prefill the Robinhood ticket, preview, then approve.",
                grade, verdict_label
            ),
        };
        let breakout_note = if entry_type == "STOP_BREAKOUT" {
            format!(
                " Breakout: Place stays locked until the preview quote is at/above the {} trigger (zone {}–{}).",
                pprice(trigger.unwrap_or(entry_low)),
                pprice(entry_low),
                pprice(entry_high)
            )
        } else {
            String::new()
        };
        let note = format!(
            "{} Nothing is placed from this card.{}",
            risk_note, breakout_note
        );
        let trade_title = match trade_cls {
            "trade-warn" => "Warning: risky setup — you can still prefill the Robinhood ticket and review manually",
            "trade-caution" => "Caution: review carefully — prefill the Robinhood ticket and preview before approving",
            _ => "Prefill the manual Robinhood order ticket for this play",
        };
        h.push_str(&format!(
            "<div class=\"trade-row\"><a class=\"trade-btn {}\" href=\"{}\" title=\"{}\">Trade this play →</a><span class=\"trade-note\">{}</span></div>",
            trade_cls,
            esc(&trade_href),
            esc(trade_title),
            esc(&note)
        ));
    }

    // Action now
    h.push_str(&format!(
        "<div class=\"action {tone}\"><b>Do now:</b> {}</div>",
        esc(action_now)
    ));

    // Optional AI research verdicts for this play
    h.push_str(&render_ai_block(research_for, consensus));

    // Thesis
    h.push_str(&format!("<p class=\"thesis\">{}</p>", esc(thesis)));

    // Trade Intelligence verdict + account-fit / volume view (when present)
    h.push_str(&render_mind_block(play));

    // Levels
    h.push_str("<div class=\"levels\">");
    h.push_str(&format!(
        "<div class=\"lvl\"><span>Entry</span><b>{}</b><small>{}</small></div>",
        esc(&entry_zone_title),
        esc(&entry_small)
    ));
    h.push_str(&format!(
        "<div class=\"lvl stop\"><span>Stop loss</span><b>{}</b><small>−{:.2}% from entry</small></div>",
        esc(&pprice(stop)),
        stop_pct
    ));
    h.push_str(&format!(
        "<div class=\"lvl t1\"><span>Target 1 · sell 50%</span><b>{}</b><small>{:.1}R · {}</small></div>",
        esc(&pprice(t1)),
        rr1,
        esc(&pct(upside1))
    ));
    h.push_str(&format!(
        "<div class=\"lvl t2\"><span>Target 2 · runner</span><b>{}</b><small>{:.1}R · {}</small></div>",
        esc(&pprice(t2)),
        rr2,
        esc(&pct(upside2))
    ));
    h.push_str("</div>");

    // Facts grid
    let entry_type_label = s(play, &["entry", "type_label"]);
    h.push_str("<div class=\"facts\">");
    h.push_str(&format!(
        "<div><span>Timing window</span><b>{} · {}</b></div>",
        esc(s(play, &["slot_label"])),
        esc(timing)
    ));
    h.push_str(&format!(
        "<div><span>Order type</span><b>{}</b></div>",
        esc(entry_type_label)
    ));
    h.push_str(&format!(
        "<div><span>Hard exit by (7 days)</span><b>{} · 15:30 ET</b></div>",
        esc(exit_by)
    ));
    h.push_str(&format!(
        "<div><span>Example size · risk ${:.0} ({:.0}% of ${:.0})</span><b>{:.2} sh · ${:.2}</b></div>",
        risk_dollars,
        risk_pct,
        account,
        shares,
        position_value
    ));
    h.push_str("</div>");

    // Distances from live price
    if let Some(l) = live {
        let d = &l["distances_pct"];
        if d.is_object() && live_price.is_some() {
            h.push_str(&format!(
                "<div class=\"chips\" style=\"margin:0 0 8px\"><span class=\"chip\">{} <b>{}</b></span><span class=\"chip\">To stop <b>{}</b></span><span class=\"chip\">To T1 <b>{}</b></span><span class=\"chip\">To T2 <b>{}</b></span></div>",
                "Quote time",
                esc(&quote_time_suffix(quote_time)),
                esc(&pct(d["move_to_stop_pct"].as_f64().unwrap_or(0.0))),
                esc(&pct(d["move_to_target_1_pct"].as_f64().unwrap_or(0.0))),
                esc(&pct(d["move_to_target_2_pct"].as_f64().unwrap_or(0.0)))
            ));
        }
    }

    // Entry rules details
    h.push_str("<details><summary>Entry rules, confirmation &amp; invalidation</summary><div class=\"dbody\">");
    h.push_str(&format!("<p><b>Entry:</b> {}</p>", esc(entry_rule)));
    h.push_str(&format!(
        "<p><b>Confirmation:</b> {}</p>",
        esc(confirmation)
    ));
    h.push_str(&format!(
        "<p><b>Skip / invalidation:</b> {}</p>",
        esc(invalidation)
    ));
    h.push_str("</div></details>");

    // Management details
    h.push_str("<details><summary>Day-by-day management plan (exit within 7 days)</summary><div class=\"dbody\"><ol>");
    if let Some(mgmt) = play["management"].as_array() {
        for step in mgmt {
            h.push_str(&format!(
                "<li><b>{}</b> — {}</li>",
                esc(s(step, &["when"])),
                esc(s(step, &["do"]))
            ));
        }
    }
    h.push_str("</ol></div></details>");

    // Risk, catalysts, sentiment
    h.push_str(
        "<details><summary>Risk notes, catalysts &amp; sentiment</summary><div class=\"dbody\">",
    );
    h.push_str(&format!("<p><b>Risk:</b> {}</p>", esc(risk_notes)));
    let sent = &play["sentiment"];
    let cat = &play["catalysts"];
    let has_sent = !s(sent, &["label"]).is_empty();
    let has_cat = !s(cat, &["tone_label"]).is_empty();
    if !has_sent && !has_cat {
        h.push_str("<p class=\"muted\"><b>Nothing here yet</b> — no fresh sentiment or catalyst scan for this symbol. Ask the AI models below to check the latest.</p>");
    } else {
        h.push_str("<p class=\"muted\" style=\"font-size:10.5px\">Pre-generated scan from the slate build — it can be outdated. Use the AI check below for a fresh look.</p>");
        if has_sent {
            h.push_str(&format!(
                "<p><b>StockTwits:</b> {} (score {:+.2}, {} confidence, {} messages)</p>",
                esc(s(sent, &["label"])),
                n(sent, &["score"]),
                esc(s(sent, &["confidence"])),
                sent["messages_analyzed"].as_u64().unwrap_or(0)
            ));
        }
        if has_cat {
            h.push_str(&format!(
                "<p><b>Catalyst tone:</b> {} (score {:+.2}) &nbsp; ",
                esc(s(cat, &["tone_label"])),
                n(cat, &["tone_score"])
            ));
            if let Some(cats) = cat["dominant_catalysts"].as_array() {
                for c in cats {
                    h.push_str(&format!(
                        "<span class=\"tag\">{}</span>",
                        esc(c.as_str().unwrap_or(""))
                    ));
                }
            }
            h.push_str("</p>");
            if let Some(heads) = cat["headlines"].as_array() {
                if !heads.is_empty() {
                    h.push_str("<ul>");
                    for head in heads {
                        let tone = head["tone"].as_i64().unwrap_or(0);
                        let tone_cls = if tone > 0 {
                            "pos"
                        } else if tone < 0 {
                            "neg"
                        } else {
                            ""
                        };
                        let tone_txt = if tone > 0 {
                            "▲ positive"
                        } else if tone < 0 {
                            "▼ negative"
                        } else {
                            "• neutral"
                        };
                        h.push_str(&format!(
                            "<li><span class=\"tag {}\">{}</span> {} <span style=\"color:var(--muted)\">— {}</span></li>",
                            tone_cls,
                            tone_txt,
                            esc(s(head, &["title"])),
                            esc(s(head, &["source"]))
                        ));
                    }
                    h.push_str("</ul>");
                }
            }
        }
    }
    if dashboard {
        let session = id.get(0..10).unwrap_or("");
        let btn_label = if has_sent || has_cat {
            "Check latest with AI models"
        } else {
            "Ask AI models to check"
        };
        h.push_str(&format!(
            "<div class=\"ai-check\" data-ai-check><div class=\"ai-check-row\"><button type=\"button\" class=\"ai-check-btn\" data-symbol=\"{}\" data-strategy=\"{}\" data-play-id=\"{}\" data-session=\"{}\" onclick=\"checkPlayWithAI(this)\">🤖 {}</button><span class=\"ai-check-status\"></span></div><div class=\"ai-check-result\" hidden></div></div>",
            esc(symbol),
            esc(source),
            esc(id),
            esc(session),
            esc(btn_label)
        ));
    }
    h.push_str("</div></details>");

    // Paper hint
    h.push_str(&format!(
        "<div class=\"hint\"><code>{}</code><button class=\"copy\" type=\"button\" onclick=\"copyText(this)\" data-copy=\"{}\">Copy</button></div>",
        esc(paper_hint),
        esc(paper_hint)
    ));

    // Checklist
    h.push_str("<div class=\"checks\">");
    h.push_str("<label><input type=\"checkbox\" data-check=\"entered\"> Entered in window</label>");
    h.push_str("<label><input type=\"checkbox\" data-check=\"trimmed\"> Sold 50% at T1</label>");
    h.push_str("<label><input type=\"checkbox\" data-check=\"exited\"> Fully exited</label>");
    h.push_str("</div>");
    h.push_str("</article>");
    h
}

fn quote_time_suffix(q: &str) -> String {
    if q.is_empty() {
        "live".into()
    } else {
        let t = q.get(11..16).unwrap_or(q);
        format!("{t} UTC")
    }
}

/// One header status dot: green = all live/connected, yellow = partial or
/// some issue, red = not connected/unavailable, grey = not checked yet.
#[derive(Clone, Debug)]
pub struct StatusDot {
    pub tone: &'static str,
    pub label: String,
    pub title: String,
}

impl StatusDot {
    pub fn new(tone: &'static str, label: impl Into<String>, title: impl Into<String>) -> Self {
        StatusDot {
            tone,
            label: label.into(),
            title: title.into(),
        }
    }
    fn span(&self, id: &str) -> String {
        format!(
            "<span id=\"{}\" class=\"sdot sdot-{}\" title=\"{}\" aria-label=\"{}\"></span>",
            esc(id),
            esc(self.tone),
            esc(&self.title),
            esc(&self.title)
        )
    }
}

/// Header live/connection indicators shown on strategy pages.
#[derive(Clone, Debug)]
pub struct HeaderStatus {
    pub live: StatusDot,
    pub robinhood: StatusDot,
    pub models: StatusDot,
}

impl HeaderStatus {
    /// Live-status dot comes from the review we already fetched; Robinhood
    /// and model dots start grey until the caller fills them in or JS refreshes.
    pub fn base(playbook: &Value, review: &Value) -> Self {
        let total = playbook["plays"].as_array().map(|a| a.len()).unwrap_or(0);
        let rows = review["plays"].as_array().cloned().unwrap_or_default();
        let priced = rows
            .iter()
            .filter(|r| r["current_price"].as_f64().is_some())
            .count();
        let unknown = rows.iter().filter(|r| r["status"] == "UNKNOWN").count();
        let live = if total == 0 {
            StatusDot::new("yellow", "Live status", "No plays in this slate to check")
        } else if priced == total && unknown == 0 {
            StatusDot::new(
                "green",
                "Live status",
                format!("Live status is current for all {total} plays"),
            )
        } else if priced > 0 {
            StatusDot::new(
                "yellow",
                "Live status",
                format!("Live status is partial: {priced} of {total} plays have a live price"),
            )
        } else {
            StatusDot::new(
                "red",
                "Live status",
                "Live status unavailable — no live prices for this slate",
            )
        };
        HeaderStatus {
            live,
            robinhood: StatusDot::new("grey", "Robinhood", "Checking Robinhood connection…"),
            models: StatusDot::new("grey", "(…)", "Checking model keys…"),
        }
    }

    pub fn robinhood(
        mut self,
        signed_in: bool,
        tools_count: i64,
        sign_in_waiting: bool,
        auth_status: &str,
    ) -> Self {
        let low = auth_status.to_ascii_lowercase();
        let (tone, label, title) = if sign_in_waiting {
            (
                "yellow",
                "Robinhood · Sign-in pending",
                "Waiting for Robinhood approval in your browser".to_string(),
            )
        } else if signed_in && low.contains("expired") {
            (
                "yellow",
                "Robinhood · Refreshing token",
                format!("Signed in; {auth_status}"),
            )
        } else if signed_in && tools_count > 0 {
            (
                "green",
                "Robinhood · Connected",
                format!("Connected via official Robinhood Trading MCP · {tools_count} tools"),
            )
        } else if signed_in {
            (
                "yellow",
                "Robinhood · Connected · tools pending",
                "Signed in, but no Robinhood tools are cached yet".to_string(),
            )
        } else {
            (
                "red",
                "Connect Robinhood",
                "Not connected — click to sign in with Robinhood".to_string(),
            )
        };
        self.robinhood = StatusDot::new(tone, label, title);
        self
    }

    pub fn models(mut self, configured: usize, total: usize) -> Self {
        let total = total.max(1);
        let (tone, title) = if configured == 0 {
            (
                "red",
                "No model providers configured yet — click to add keys".to_string(),
            )
        } else if configured >= total {
            (
                "green",
                format!("All {total} model providers have keys saved"),
            )
        } else {
            (
                "yellow",
                format!("{configured} of {total} model providers configured — some missing"),
            )
        };
        self.models = StatusDot::new(tone, format!("({configured}/{total} ready)"), title);
        self
    }
}

/// Page-level options for rendering a strategy (or the 7 Plays wrapper).
pub struct PageOptions<'a> {
    pub dashboard: bool,
    pub badge: &'a str,
    pub h1_html: &'a str,
    pub lede: &'a str,
    pub nav_active: &'a str,
    pub links: Option<&'a HashMap<String, String>>,
    pub performance: Option<&'a Value>,
    pub status: Option<&'a HeaderStatus>,
}

pub fn dashboard_links() -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert("seven_plays".into(), "/".into());
    m.insert("daily_mover".into(), "/daily-mover".into());
    m.insert("ride_sell".into(), "/ride-sell".into());
    m.insert("smalls".into(), "/smalls".into());
    m.insert("mind_move".into(), "/mind-move".into());
    m.insert("core".into(), "/core".into());
    m.insert("orchestrator".into(), "/intelligence".into());
    m.insert("dividends".into(), "/dividends".into());
    m.insert("summary".into(), "/summary".into());
    m.insert("robinhood".into(), "/robinhood".into());
    m
}

pub(crate) fn nav_html(active: &str, links: &HashMap<String, String>) -> String {
    let items = [
        ("seven_plays", "7 Plays"),
        ("daily_mover", "Daily Mover"),
        ("ride_sell", "Ride & Sell"),
        ("smalls", "Smalls"),
        ("mind_move", "Mind Move"),
        ("core", "Core Strategies"),
        ("orchestrator", "Trade Intelligence"),
        ("dividends", "Dividend Bank"),
        ("summary", "Strategy Summary"),
        ("robinhood", "Robinhood"),
    ];
    let mut h = String::from("<nav class=\"nav\" aria-label=\"Strategies\">");
    for (key, label) in items {
        if let Some(href) = links.get(key) {
            h.push_str(&format!(
                "<a href=\"{}\"{}>{}</a>",
                esc(href),
                if active == key {
                    " class=\"active\""
                } else {
                    ""
                },
                esc(label)
            ));
        }
    }
    h.push_str("</nav>");
    h
}

fn pct_or_dash(v: &Value) -> String {
    match v.as_f64() {
        Some(x) => format!("{x:.1}%"),
        None => "—".into(),
    }
}

fn r_or_dash(v: &Value) -> String {
    match v.as_f64() {
        Some(x) => format!("{x:+.2}R"),
        None => "—".into(),
    }
}

fn perf_stat(label: &str, value: &str, sub: &str) -> String {
    format!(
        "<div class=\"pstat\"><span>{}</span><b>{}</b>{}</div>",
        esc(label),
        esc(value),
        if sub.is_empty() {
            String::new()
        } else {
            format!("<small>{}</small>", esc(sub))
        }
    )
}

fn render_perf_panel(perf: &Value, opts: &PageOptions) -> String {
    let m = &perf["metrics"];
    let name = s(perf, &["name"]);
    let summary_href = opts
        .links
        .and_then(|l| l.get("summary"))
        .cloned()
        .unwrap_or_else(|| "../summary.html".into());
    let tracked = m["plays_tracked"].as_i64().unwrap_or(0);
    let mut h = String::from("<section class=\"perf-panel\">");
    h.push_str(&format!(
        "<div class=\"perf-head\"><div><h2>Shadow performance — {}</h2><p>Every generated play is tracked automatically, whether or not you took it — hypothetical simulation at 1% risk per play using daily bars (not your actual fills).</p></div><a class=\"btn-link ghost\" href=\"{}\">Strategy summary →</a></div>",
        esc(name),
        esc(&summary_href)
    ));
    h.push_str("<div class=\"perf-grid\">");
    h.push_str(&perf_stat(
        "Plays tracked",
        &tracked.to_string(),
        &format!(
            "{} pending · {} no entry",
            m["pending"].as_i64().unwrap_or(0),
            m["no_entry"].as_i64().unwrap_or(0)
        ),
    ));
    h.push_str(&perf_stat(
        "Trigger rate",
        &pct_or_dash(&m["trigger_rate_pct"]),
        &format!(
            "{} entered · {} open",
            m["entered"].as_i64().unwrap_or(0),
            m["open"].as_i64().unwrap_or(0)
        ),
    ));
    h.push_str(&perf_stat(
        "Win rate",
        &pct_or_dash(&m["win_rate_pct"]),
        &format!("{} closed", m["closed"].as_i64().unwrap_or(0)),
    ));
    h.push_str(&perf_stat(
        "Avg R",
        &r_or_dash(&m["avg_r"]),
        &format!(
            "best {} · worst {}",
            r_or_dash(&m["best_r"]),
            r_or_dash(&m["worst_r"])
        ),
    ));
    h.push_str(&perf_stat(
        "Total R",
        &r_or_dash(&m["total_r"]),
        "closed trades",
    ));
    h.push_str(&perf_stat(
        "Hypo P&L · 1% risk",
        &match m["hypothetical_account_pct_at_1pct_risk"].as_f64() {
            Some(x) => format!("{x:+.2}%"),
            None => "—".into(),
        },
        &format!(
            "${} on $10k",
            match m["hypothetical_usd_on_10k"].as_f64() {
                Some(x) => format!("{x:+.2}"),
                None => "—".into(),
            }
        ),
    ));
    h.push_str("</div></section>");
    h
}

/// Render a strategy page (7 Plays, Daily Mover, Ride & Sell).
pub fn render_strategy_page(
    playbook: &Value,
    review: &Value,
    research: Option<&Value>,
    opts: &PageOptions,
) -> String {
    let dashboard = opts.dashboard;
    let session_date = s(playbook, &["session_date"]);
    let weekday = s(playbook, &["session_weekday"]);
    let regime_label = s(playbook, &["market_regime", "label"]);
    let regime_low = regime_label.to_lowercase();
    let spy = &playbook["market_regime"]["spy"];
    let session_state = s(review, &["session_status"]);
    let session_label = session_status_label(session_state);
    let generated_et = s(playbook, &["generated_at_et"]);
    let live_et = s(review, &["as_of_et"]);
    let disclaimer = s(playbook, &["disclaimer"]);
    let title = s(playbook, &["title"]);
    let plays = playbook["plays"].as_array().cloned().unwrap_or_default();
    let live_rows: HashMap<String, &Value> = review["plays"]
        .as_array()
        .map(|arr| arr.iter().map(|r| (s(r, &["id"]).to_string(), r)).collect())
        .unwrap_or_default();
    let mut research_per: HashMap<String, Vec<Value>> = HashMap::new();
    let mut research_consensus: HashMap<String, Value> = HashMap::new();
    if let Some(r) = research {
        if let Some(obj) = r["per_play"].as_object() {
            for (k, v) in obj {
                if let Some(arr) = v.as_array() {
                    research_per.insert(k.clone(), arr.clone());
                }
            }
        }
        if let Some(obj) = r["consensus"].as_object() {
            for (k, v) in obj {
                research_consensus.insert(k.clone(), v.clone());
            }
        }
    }

    let mut html = String::with_capacity(80_000);
    html.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    html.push_str("<meta name=\"color-scheme\" content=\"dark\">");
    html.push_str(&format!("<title>{}</title>", esc(title)));
    html.push_str("<style>");
    html.push_str(CSS);
    html.push_str("</style></head><body>");
    if dashboard {
        html.push_str(busy_overlay_html());
    }
    html.push_str("<div class=\"wrap\">");
    if let Some(links) = opts.links {
        html.push_str(&nav_html(opts.nav_active, links));
    }

    // Hero
    html.push_str("<header class=\"hero\">");
    html.push_str(&format!(
        "<div class=\"topline\"><div class=\"brand\">INVESTOR<span>·</span>MCP<em>{}</em></div><div class=\"hero-actions\">",
        esc(opts.badge)
    ));
    if dashboard {
        let status = opts
            .status
            .cloned()
            .unwrap_or_else(|| HeaderStatus::base(playbook, review));
        html.push_str(&format!(
            "<button type=\"button\" id=\"live-btn\" onclick=\"location.reload()\">{live}↻ Live status</button>",
            live = status.live.span("live-dot")
        ));
        html.push_str(&format!(
            "<button type=\"button\" id=\"robinhood-btn\" onclick=\"openRobinhood()\">{dot}🦅 <span id=\"rh-label\">{}</span></button>",
            esc(&status.robinhood.label),
            dot = status.robinhood.span("rh-dot")
        ));
        html.push_str(&format!(
            "<button type=\"button\" id=\"keys-btn\" onclick=\"openKeys()\">{dot}🔑 Models &amp; keys <span id=\"keys-count\">{}</span></button>",
            esc(&status.models.label),
            dot = status.models.span("keys-dot")
        ));
        if opts.nav_active == "seven_plays" {
            html.push_str("<button type=\"button\" class=\"primary\" id=\"ai-btn\" onclick=\"runResearch()\">✦ AI research</button>");
        }
        html.push_str("<button type=\"button\" class=\"primary\" id=\"refresh-btn\" onclick=\"refreshPlays()\">✦ Refresh plays</button>");
    }
    html.push_str("<button type=\"button\" onclick=\"window.print()\">Print / PDF</button>");
    html.push_str("</div></div>");

    html.push_str("<div class=\"hero-main\"><div>");
    html.push_str(&format!(
        "<p class=\"eyebrow\">{} · {} · US/Eastern timing</p>",
        esc(weekday),
        esc(session_date)
    ));
    html.push_str(&format!("<h1>{}</h1>", opts.h1_html));
    html.push_str(&format!("<p class=\"lede\">{}</p>", esc(opts.lede)));
    html.push_str("</div>");

    // Regime box
    html.push_str(&format!("<div class=\"regime regime-{rl}\"><span class=\"regime-k\">Market regime</span><b>{rlbl}</b>", rl = esc(&regime_low), rlbl = esc(regime_label)));
    if spy.is_object() {
        html.push_str(&format!(
            "<small>SPY {} · RSI {:.0} · 5d {} · 1mo {}</small></div>",
            esc(&pprice(n(spy, &["price"]))),
            n(spy, &["rsi14"]),
            esc(&pct(n(spy, &["momentum_5d_pct"]))),
            esc(&pct(n(spy, &["momentum_1mo_pct"])))
        ));
    } else {
        html.push_str("<small>SPY data unavailable; defensive default</small></div>");
    }
    html.push_str("</div>");

    // Chips
    html.push_str("<div class=\"chips\">");
    html.push_str(&format!(
        "<span class=\"chip {}\"><b>{}</b></span>",
        session_pill_class(session_state),
        esc(session_label)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Slate for <b>{}</b></span>",
        esc(session_date)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Generated <b>{}</b></span>",
        esc(generated_et)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Live check <b>{}</b></span>",
        esc(live_et)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Summary <b>{}</b></span>",
        esc(review["summary"].as_str().unwrap_or("—"))
    ));
    html.push_str("</div>");

    // Timeline (morning / midday / afternoon) with count of plays
    html.push_str("<div class=\"timeline\">");
    for slot in [Slot::Morning, Slot::Midday, Slot::Afternoon] {
        let count = plays
            .iter()
            .filter(|p| s(p, &["slot"]) == slot.key())
            .count();
        html.push_str(&format!(
            "<div class=\"tl\"><div class=\"tl-main\"><b>{} · {}</b><span>{}</span></div><span class=\"tl-count\">{} {}</span></div>",
            esc(slot.label()),
            esc(slot.window_et()),
            esc(slot.desktop_hint()),
            count,
            if count == 1 { "play" } else { "plays" }
        ));
    }
    html.push_str("</div>");

    // Session banner
    let banner = match session_state {
        "PRE_SESSION" => format!(
            "Markets are closed right now. This slate is for the next trading session ({}). Review them now; only act inside each play's US/Eastern window on that session, and never chase a missed entry.",
            esc(session_date)
        ),
        "PRE_MARKET" => format!(
            "It is before the US open. This slate is for today ({}). Wait for each play's window (first: Morning, 09:30–11:00 ET); pre-market prices are not triggers.",
            esc(session_date)
        ),
        "MARKET_OPEN" => format!(
            "The market is open. Live statuses below were checked at {}. Act only inside the play's window — if the window already closed, skip it and wait for the next slate.",
            esc(live_et)
        ),
        "AFTER_CLOSE" => "Today's entry windows have closed. Run <code>investor-mcp playbook</code> for the next slate. If you hold a position from this plan, follow its stop, targets and hard exit by date.".to_string(),
        "PAST_SESSION" => "This slate is from a past session. Run <code>investor-mcp playbook</code> for the next seven plays; for existing positions, honor the plan's stop, targets and exit-by date.".to_string(),
        _ => format!("Live status checked at {}.", esc(live_et)),
    };
    html.push_str(&format!(
        "<div class=\"banner {}\"><b>Session status:</b> {}</div>",
        if session_state == "MARKET_OPEN" {
            ""
        } else {
            "amber"
        },
        banner
    ));
    html.push_str("</header>");

    if let Some(perf) = opts.performance {
        html.push_str(&render_perf_panel(perf, opts));
    }
    if plays.is_empty() {
        html.push_str(&format!(
            "<div class=\"banner amber\"><b>No qualifying plays for this session:</b> the {} scan did not find setups that met its criteria today. Check the strategy summary for shadow performance and try again next session.</div>",
            esc(opts.badge)
        ));
    }

    // Optional AI research panel
    if let Some(r) = research {
        let models = r["models"].as_array().cloned().unwrap_or_default();
        if !models.is_empty() {
            html.push_str("<section class=\"ai-panel\">");
            html.push_str(&format!(
                "<div class=\"panel-head\"><div><h2>AI research panel</h2><p>Independent model reads on these seven plays and one fresh strategy idea each. Optional research input — models can be wrong, stale or hallucinate; verify every fact and citation. Asked {}</p></div><span class=\"chip pill-blue\">{} model{}</span></div>",
                esc(s(r, &["generated_at_et"])),
                models.len(),
                if models.len() == 1 { "" } else { "s" }
            ));
            html.push_str("<div class=\"ai-models\">");
            for m in &models {
                let ok = m["ok"].as_bool().unwrap_or(false);
                html.push_str(&format!(
                    "<div class=\"ai-model {}\">",
                    if ok { "ok" } else { "failed" }
                ));
                html.push_str(&format!(
                    "<div class=\"ai-model-head\"><b>{}</b><span class=\"ai-model-id\">{}</span>",
                    esc(s(m, &["name"])),
                    esc(s(m, &["model"]))
                ));
                if ok {
                    html.push_str(&format!(
                        "<span class=\"verdict v-confirm\">OK · {} ms</span>",
                        m["latency_ms"].as_u64().unwrap_or(0)
                    ));
                } else {
                    html.push_str("<span class=\"verdict v-error\">ERROR</span>");
                }
                html.push_str("</div>");
                if ok {
                    let overall = s(m, &["overall"]);
                    if !overall.is_empty() {
                        html.push_str(&format!("<p><b>Overall:</b> {}</p>", esc(overall)));
                    }
                    if let Some(si) = m["strategy_idea"].as_str() {
                        if !si.is_empty() {
                            html.push_str(&format!(
                                "<div class=\"ai-strategy\"><span>New strategy idea</span>{}</div>",
                                esc(si)
                            ));
                        }
                    }
                    if !m["parse_ok"].as_bool().unwrap_or(false) && !s(m, &["raw_text"]).is_empty()
                    {
                        html.push_str(&format!(
                            "<p class=\"err\">Could not parse structured verdicts; response excerpt: {}</p>",
                            esc(&truncate_chars(s(m, &["raw_text"]), 420))
                        ));
                    }
                    let cites = m["citations"].as_array().cloned().unwrap_or_default();
                    if !cites.is_empty() {
                        html.push_str("<div class=\"ai-cites\"><span>Sources:</span> ");
                        for c in cites.iter().take(5) {
                            if let Some(url) = c.as_str() {
                                html.push_str(&format!(
                                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
                                    esc(url),
                                    esc(&truncate_chars(url, 48))
                                ));
                            }
                        }
                        html.push_str("</div>");
                    }
                } else {
                    html.push_str(&format!("<p class=\"err\">{}</p>", esc(s(m, &["error"]))));
                }
                html.push_str("</div>");
            }
            html.push_str("</div></section>");
        }
    }

    // Board
    let mind_note = s(playbook, &["mind", "summary"]);
    if !mind_note.is_empty() {
        html.push_str(&format!(
            "<div class=\"banner\">{} An empty slot means nothing earned it.</div>",
            esc(mind_note)
        ));
        let rejected = playbook["mind"]["rejected"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !rejected.is_empty() {
            html.push_str(
                "<details class=\"banner\"><summary>Why the others were rejected</summary><ul>",
            );
            for r in &rejected {
                html.push_str(&format!(
                    "<li><b>{}</b>: {}</li>",
                    esc(s(r, &["symbol"])),
                    esc(s(r, &["reason"]))
                ));
            }
            html.push_str("</ul></details>");
        }
    }
    html.push_str("<main class=\"board\">");
    for slot in [Slot::Morning, Slot::Midday, Slot::Afternoon] {
        html.push_str("<section class=\"col\">");
        html.push_str(&format!(
            "<div class=\"colhead\"><div><h2>{} <span style=\"color:var(--muted);font-weight:600;font-size:12px\">{}</span></h2><p>{}</p></div>",
            esc(slot.label()),
            esc(slot.window_et()),
            esc(slot.desktop_hint())
        ));
        let count = plays
            .iter()
            .filter(|p| s(p, &["slot"]) == slot.key())
            .count();
        html.push_str(&format!(
            "<span class=\"colnum\">{} {}</span></div>",
            count,
            if count == 1 { "play" } else { "plays" }
        ));
        for play in plays.iter().filter(|p| s(p, &["slot"]) == slot.key()) {
            let pid = s(play, &["id"]);
            let live = live_rows.get(pid).copied();
            let rp = research_per.get(pid);
            let cons = research_consensus.get(pid);
            html.push_str(&render_card(
                play,
                live,
                rp,
                cons,
                opts.nav_active,
                dashboard,
            ));
        }
        html.push_str("</section>");
    }
    html.push_str("</main>");

    // Footer
    html.push_str("<footer class=\"foot\">");
    html.push_str(&format!(
        "<div><b>Not investment advice.</b> {}</div>",
        esc(disclaimer)
    ));
    html.push_str("<div><b>How to refresh:</b> CLI <code>investor-mcp playbook</code> (add <code>--refresh</code> for a fresh slate, <code>--open</code> to open this page) or, for a live local app, run <code>investor-mcp dashboard</code> and open <code>http://127.0.0.1:8787/</code>. MCP tools: <code>daily_playbook</code> and <code>play_review</code>.</div>");
    html.push_str("<div><b>AI research (optional):</b> add a key once with <code>investor-mcp models set-key perplexity|xai|muse|opencode</code> (hidden prompt; or env <code>PERPLEXITY_API_KEY</code> / <code>XAI_API_KEY</code> / <code>MUSE_API_KEY</code> / <code>OPENCODE_API_KEY</code>), check with <code>investor-mcp models test</code>, then run <code>investor-mcp research</code> (or <b>✦ AI research</b> in the dashboard) to have models review all 7 plays and suggest a new strategy. Ask questions with <code>investor-mcp ask \"...\"</code>; request a new strategy with <code>investor-mcp strategy \"...\"</code>. MCP tools: <code>research_playbook</code>, <code>ask_models</code>, <code>model_strategy</code>, <code>list_models</code>.</div>");
    html.push_str(&format!(
        "<div><b>Files:</b> saved JSON and HTML live in <code>~/.investor-mcp/playbooks/</code> ({}.json · {}.html · latest.html). Timing uses US/Eastern; session dates skip weekends and scheduled exchange holidays, so if an unscheduled closure is announced simply regenerate on the next trading day.</div>",
        esc(session_date),
        esc(session_date)
    ));
    html.push_str("</footer></div>");
    html.push_str("<div class=\"toast\" id=\"toast\">Copied</div>");
    if dashboard {
        html.push_str(r#"<div class="modal" id="keys-modal" hidden>
  <div class="modal-card" role="dialog" aria-modal="true" aria-labelledby="keys-title">
    <div class="modal-head">
      <div><h2 id="keys-title">AI models &amp; keys</h2>
      <p class="modal-sub">Paste each provider's key in its own labelled row below. Keys are saved only on this computer in <code>~/.investor-mcp/secrets.json</code> (owner-only 0600), are never shown again, and are sent only to that provider. Leave the field blank to keep an existing key.</p></div>
      <button type="button" onclick="closeKeys()">✕ Close</button>
    </div>
    <div id="keys-rows"><p class="key-hint">Loading model status…</p></div>
    <div class="modal-actions">
      <button type="button" id="test-all-btn" onclick="testAllModels()">Test all connections</button>
      <span class="key-hint" style="margin:0">Each test makes one tiny call with the saved key and reports the reply, model and latency.</span>
    </div>
    <div id="keys-msg" class="kmsg" role="status"></div>
  </div>
</div>
<div class="modal" id="robinhood-modal" hidden>
  <div class="modal-card" role="dialog" aria-modal="true" aria-labelledby="rh-title">
    <div class="modal-head">
      <div><h2 id="rh-title">Robinhood connection</h2>
      <p class="modal-sub">Sign in to Robinhood's official Trading MCP <b>right here</b> — no Claude Code or separate MCP client needed. Robinhood's OAuth page handles the login in your browser; this app stores the resulting tokens owner-only on this computer and can run <b>read-only</b> account tools. Equity orders are only possible through the approval-gated AI Stock Manager panel (default OFF). It never sees your Robinhood password.</p></div>
      <button type="button" onclick="closeRobinhood()">✕ Close</button>
    </div>
    <div id="rh-body"><p class="key-hint">Loading Robinhood connection…</p></div>
    <div class="modal-actions">
      <button type="button" id="rh-test-btn" onclick="loadRobinhood()">↻ Refresh status</button>
      <span class="key-hint" style="margin:0">Refreshing status is read-only. Sign-in happens on Robinhood's own page.</span>
    </div>
    <div id="rh-msg" class="kmsg" role="status"></div>
  </div>
</div>"#);
    }

    // Script
    if dashboard {
        html.push_str("<script>");
        html.push_str(BUSY_JS);
        html.push_str("</script>");
    }
    html.push_str("<script>");
    html.push_str("window.__DASHBOARD__=");
    html.push_str(if dashboard { "true" } else { "false" });
    html.push_str(";\n");
    html.push_str(r#"
(function(){
  var toast=document.getElementById('toast');
  var timer=null;
  window.showToast=function(msg){ if(!toast) return; toast.textContent=msg; toast.classList.add('show'); clearTimeout(timer); timer=setTimeout(function(){toast.classList.remove('show');},1400); };
  window.copyText=function(btn){
    var text=btn.getAttribute('data-copy')||'';
    function fallback(){ try{ var ta=document.createElement('textarea'); ta.value=text; document.body.appendChild(ta); ta.select(); document.execCommand('copy'); document.body.removeChild(ta); }catch(e){} window.showToast('Copied paper-trade command'); }
    if(navigator.clipboard && navigator.clipboard.writeText){ navigator.clipboard.writeText(text).then(function(){window.showToast('Copied paper-trade command');},fallback); } else { fallback(); }
  };
  window.checkPlayWithAI=async function(btn){
    var box=btn.closest ? btn.closest('.ai-check') : null;
    if(!box) return;
    var out=box.querySelector('.ai-check-result'); var status=box.querySelector('.ai-check-status');
    if(out){ out.hidden=false; out.innerHTML='<div class="ai-check-note">Asking configured AI models for the latest catalysts, news and risks — this can take 15–60 seconds…</div>'; }
    if(status) status.textContent='';
    btn.disabled=true; var oldLabel=btn.textContent; btn.textContent='🤖 Checking with AI models…';
    try{
      var payload={symbol:btn.getAttribute('data-symbol')||'', strategy_id:btn.getAttribute('data-strategy')||'', play_id:btn.getAttribute('data-play-id')||'', session_date:btn.getAttribute('data-session')||''};
      var r=await fetch('/api/play-ai-check',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
      var j=null; try{ j=await r.json(); }catch(e){}
      if(!r.ok || !j || j.ok===false) throw new Error((j&&j.error)||('HTTP '+r.status));
      var h='<div class="ai-check-head"><b>🤖 AI model check</b><span class="ai-check-meta">'+(j.asked_at_et?esc(j.asked_at_et):'')+'</span></div>';
      (j.answers||[]).forEach(function(a){
        if(!a || a.ok===false){
          h+='<div class="ai-check-answer fail"><div class="ai-check-meta"><b>'+esc((a&&(a.label||a.name))||'Model')+'</b></div><div class="ai-check-note">'+esc((a&&a.error)||'failed')+'</div></div>';
          return;
        }
        h+='<div class="ai-check-answer"><div class="ai-check-meta"><b>'+esc(a.label||a.name||a.provider||'Model')+'</b>'+(a.model?(' · '+esc(a.model)):'')+(a.latency_ms?(' · '+(a.latency_ms/1000).toFixed(1)+'s'):'')+'</div><div class="ai-check-content">'+esc(a.content||'')+'</div>';
        var cites=a.citations||[];
        if(cites.length){
          h+='<div class="ai-check-cites"><b>Sources:</b> ';
          cites.slice(0,6).forEach(function(c){
            var url=(typeof c==='string')?c:((c&&(c.url||c.link))||'');
            if(!url) return;
            var label=(c&&typeof c==='object'&&c.title)?c.title:url.slice(0,90);
            h+='<a href="'+esc(url)+'" target="_blank" rel="noopener noreferrer">'+esc(label)+'</a> ';
          });
          h+='</div>';
        }
        h+='</div>';
      });
      if(j.errors && j.errors.length){
        h+='<div class="ai-check-note">Some models failed: '+esc(j.errors.map(function(e){ return (e.name||e.provider||'model')+': '+(e.error||'failed'); }).join(' · '))+'</div>';
      }
      h+='<div class="ai-check-note">'+(j.note?esc(j.note):'Live AI output can be wrong, stale or hallucinate. Verify dates, headlines and sources before acting.')+'</div>';
      if(out) out.innerHTML=h;
      btn.textContent='🤖 Check again with AI models';
      if(status) status.textContent='';
    }catch(e){
      if(out) out.innerHTML='<div class="banner amber" style="margin-top:6px">AI check failed: '+esc(e.message)+'</div>';
      btn.disabled=false; btn.textContent=oldLabel;
      return;
    }
    btn.disabled=false;
  };
  window.refreshPlays=async function(){
    var b=document.getElementById('refresh-btn');
    if(b){ b.disabled=true; b.textContent='Refreshing…'; }
    if(window.__busyShow) window.__busyShow('Refreshing all strategies and re-running Trade Intelligence reviews. This can take a minute or two — keep this tab open…');
    try{
      var r=await fetch('/refresh',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
      if(!r.ok) throw new Error('HTTP '+r.status);
      window.showToast('Fresh slate generated — reloading');
      location.reload();
    }catch(e){
      if(window.__busyHide) window.__busyHide();
      if(b){ b.disabled=false; b.textContent='✦ Refresh plays'; }
      window.showToast('Refresh failed: '+e.message);
    }
  };
  window.runResearch=async function(){
    var b=document.getElementById('ai-btn');
    if(b){ b.disabled=true; b.textContent='Researching… models may take 30–120s'; }
    try{
      var r=await fetch('/research',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
      var j=await r.json();
      if(!r.ok||!j.ok) throw new Error(j.error||('HTTP '+r.status));
      window.showToast('AI research ready — reloading');
      location.reload();
    }catch(e){
      if(b){ b.disabled=false; b.textContent='✦ AI research'; }
      window.showToast('AI research failed: '+e.message);
      var em=String(e.message||'').toLowerCase();
      if(em.indexOf('key')>=0 || em.indexOf('provider')>=0 || em.indexOf('configured')>=0){ try{ openKeys(); }catch(_e){} }
      alert('AI research failed: '+e.message);
    }
  };
  function esc(v){ return String(v==null?'':v).replace(/[&<>"']/g,function(c){ return {'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]; }); }
  var __models=null;
  window.openKeys=function(){ var m=document.getElementById('keys-modal'); if(!m) return; m.hidden=false; document.body.style.overflow='hidden'; loadModels(); };
  window.closeKeys=function(){ var m=document.getElementById('keys-modal'); if(!m) return; m.hidden=true; document.body.style.overflow=''; };
  window.setKeysMsg=function(msg,ok){ var el=document.getElementById('keys-msg'); if(!el) return; el.textContent=msg||''; el.className='kmsg '+(ok?'ok':(msg?'fail':'')); };
  window.renderModels=function(d){
    var rows=document.getElementById('keys-rows'); if(!rows) return;
    var html='';
    (d.providers||[]).forEach(function(p){
      var ok=!!p.key_configured; var src=p.key_source||'';
      var statusTxt=ok?('Configured · '+(src==='secrets.json'?'saved on this computer':src)):'Needs key';
      html+='<div class="key-row" data-provider="'+esc(p.id)+'">';
      html+='<div class="key-row-head"><b>'+esc(p.name)+'</b><span class="badge">provider id: '+esc(p.id)+'</span><span class="kstatus '+(ok?'ok':'need')+'">'+esc(statusTxt)+'</span></div>';
      html+='<div class="key-hint">'+esc(p.key_hint||'')+' · env fallback: '+(p.key_env_names||[]).map(esc).join(' / ')+' · base: '+esc(p.base_url||'')+'</div>';
      html+='<div class="key-controls"><label class="srlabel" for="key-'+esc(p.id)+'">'+esc(p.name)+' API key</label><input class="key-input" type="password" id="key-'+esc(p.id)+'" autocomplete="off" spellcheck="false" placeholder="'+esc(ok?'Replace saved key (leave blank to keep)':'Paste '+p.name+' key')+'"><button type="button" class="primary" onclick="saveKey(\''+esc(p.id)+'\')">Save key</button>';
      if(ok && src==='secrets.json'){ html+='<button type="button" onclick="removeKey(\''+esc(p.id)+'\')">Remove saved</button>'; }
      html+='<button type="button" onclick="testModel(\''+esc(p.id)+'\')">Test</button></div>';
      html+='<div class="key-controls" style="margin-top:6px"><label class="srlabel" for="model-'+esc(p.id)+'">Model id for '+esc(p.name)+'</label><span class="key-hint" style="margin:0">Model:</span><input class="model-input" type="text" id="model-'+esc(p.id)+'" value="'+esc(p.model||'')+'" spellcheck="false" autocomplete="off"><button type="button" onclick="saveModel(\''+esc(p.id)+'\')">Save model</button><span class="key-hint" style="margin:0">('+esc(p.model_source||'default')+')</span></div>';
      if(ok && src && src.indexOf('env:')===0){ html+='<div class="key-hint" style="margin-top:5px">This key currently comes from environment variable <b>'+esc(src.slice(4))+'</b>. A key saved here is stored in secrets.json, but the env variable still takes precedence until you unset it.</div>'; }
      html+='<div class="ktest" id="ktest-'+esc(p.id)+'"></div>';
      html+='</div>';
    });
    rows.innerHTML=html;
  };
  window.loadModels=async function(){
    try{
      var r=await fetch('/api/models',{cache:'no-store'}); var d=await r.json(); __models=d;
      renderModels(d);
      var n=(d.configured||[]).length, tot=(d.providers||[]).length||3;
      window.updateModelsDot(n===0?'red':(n>=tot?'green':'yellow'), n===0?'No model providers configured yet — click to add keys':(n>=tot?('All '+tot+' model providers have keys saved'):(n+' of '+tot+' model providers configured — some missing')), '('+n+'/'+tot+' ready)');
      if((d.configured||[]).length===0){
        var m=document.getElementById('keys-modal');
        if(m && m.hidden){ m.hidden=false; document.body.style.overflow='hidden'; }
      }
    }catch(e){ var rows=document.getElementById('keys-rows'); if(rows){ rows.innerHTML='<p class="key-hint">Could not load model status: '+esc(e.message)+'</p>'; } }
  };
  window.saveKey=async function(provider){
    var inp=document.getElementById('key-'+provider); var key=inp?inp.value.trim():'';
    if(!key){ window.setKeysMsg('Paste a key for this provider first.',false); if(inp){ inp.focus(); } return; }
    try{
      var r=await fetch('/api/keys',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({provider:provider,key:key})});
      var j=await r.json(); if(!r.ok||!j.ok){ throw new Error(j.error||('HTTP '+r.status)); }
      if(inp){ inp.value=''; }
      var t=document.getElementById('ktest-'+provider); if(t){ t.textContent=''; t.className='ktest'; }
      window.setKeysMsg('Saved key for '+(j.name||provider)+' on this computer. Click Test to verify the connection.',true);
      await loadModels();
    }catch(e){ window.setKeysMsg('Could not save key: '+e.message,false); }
  };
  window.saveModel=async function(provider){
    var inp=document.getElementById('model-'+provider); var model=inp?inp.value.trim():'';
    if(!model){ window.setKeysMsg('Model id must not be empty.',false); return; }
    try{
      var r=await fetch('/api/keys',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({provider:provider,model:model})});
      var j=await r.json(); if(!r.ok||!j.ok){ throw new Error(j.error||('HTTP '+r.status)); }
      window.setKeysMsg(j.model_saved?('Saved model override for '+(j.name||provider)+'.'):'Model unchanged.',true);
      await loadModels();
    }catch(e){ window.setKeysMsg('Could not save model: '+e.message,false); }
  };
  window.removeKey=async function(provider){
    if(!confirm('Remove the saved key for '+provider+' from this computer? (Environment variables are not changed.)')) return;
    try{
      var r=await fetch('/api/keys/remove',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({provider:provider})});
      var j=await r.json(); if(!r.ok||!j.ok){ throw new Error(j.error||('HTTP '+r.status)); }
      window.setKeysMsg(j.removed_from_secrets_file?('Removed saved key for '+(j.name||provider)+'.'):((j.note)||('No saved key for '+(j.name||provider)+'.')),true);
      await loadModels();
    }catch(e){ window.setKeysMsg('Could not remove key: '+e.message,false); }
  };
  window.renderTests=function(j){
    (j.results||[]).forEach(function(t){
      var el=document.getElementById('ktest-'+t.provider); if(!el) return;
      if(t.ok){ el.className='ktest ok'; el.textContent='✓ Connected — '+(t.name||t.provider)+' ('+(t.model||'')+') replied '+(JSON.stringify(t.reply||''))+' in '+(t.latency_ms||0)+' ms'; }
      else { el.className='ktest fail'; el.textContent='✗ '+(t.name||t.provider)+': '+(t.error||'failed'); }
    });
  };
  window.testModel=async function(provider){
    var el=document.getElementById('ktest-'+provider); if(el){ el.className='ktest'; el.textContent='Testing…'; }
    try{
      var r=await fetch('/api/models/test',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({providers:[provider]})});
      var j=await r.json(); if(!r.ok||!j.ok){ throw new Error(j.error||('HTTP '+r.status)); }
      window.renderTests(j); await loadModels();
      var t=(j.results||[])[0]; window.setKeysMsg(t&&t.ok?'Connection OK.':'Connection test failed — see the message under the provider.',!!(t&&t.ok));
    }catch(e){ if(el){ el.className='ktest fail'; el.textContent='✗ '+e.message; } window.setKeysMsg('Test failed: '+e.message,false); }
  };
  window.testAllModels=async function(){
    var btn=document.getElementById('test-all-btn'); if(btn){ btn.disabled=true; btn.textContent='Testing…'; }
    ['muse','xai','perplexity','opencode'].forEach(function(id){ var el=document.getElementById('ktest-'+id); if(el){ el.className='ktest'; el.textContent='Testing…'; } });
    try{
      var r=await fetch('/api/models/test',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
      var j=await r.json(); if(!r.ok||!j.ok){ throw new Error(j.error||('HTTP '+r.status)); }
      window.renderTests(j);
      var rs=j.results||[], configured=rs.filter(function(r){return !!r.configured;}), ok=rs.filter(function(r){return r.configured&&r.ok;});
      var liveTone=ok.length===0?'red':(ok.length===rs.length?'green':'yellow');
      window.updateModelsDot(liveTone,'Live test: '+ok.length+' of '+rs.length+' model providers connected', '('+ok.length+'/'+rs.length+' live)');
      window.setKeysMsg(j.all_configured_ok?'All configured providers connected.':(j.any_configured?'Some tests failed or some providers have no key — see each row.':'No keys configured yet.'),!!j.all_configured_ok);
    }catch(e){ window.setKeysMsg('Test failed: '+e.message,false); }
    finally{ if(btn){ btn.disabled=false; btn.textContent='Test all connections'; } }
  };
  var rhTimer=null;
  window.openRobinhood=function(){ var m=document.getElementById('robinhood-modal'); if(!m) return; m.hidden=false; document.body.style.overflow='hidden'; loadRobinhood(); };
  window.closeRobinhood=function(){ var m=document.getElementById('robinhood-modal'); if(!m) return; m.hidden=true; document.body.style.overflow=''; if(rhTimer){ clearInterval(rhTimer); rhTimer=null; } };
  window.copyRh=function(btn){
    var text=btn.getAttribute('data-copy')||'';
    function ok(){ window.showToast('Copied'); }
    function fallback(){ try{ var ta=document.createElement('textarea'); ta.value=text; document.body.appendChild(ta); ta.select(); document.execCommand('copy'); document.body.removeChild(ta); }catch(e){} ok(); }
    if(navigator.clipboard && navigator.clipboard.writeText){ navigator.clipboard.writeText(text).then(ok,fallback); } else { fallback(); }
  };
  function rhSetMsg(txt,ok){ var el=document.getElementById('rh-msg'); if(!el) return; el.textContent=txt||''; el.className='kmsg '+(ok?'ok':(txt?'fail':'')); }
  window.updateRobinhoodDot=function(d){
    var site=d.app_connection||{}, probe=d.official_trading_mcp||{};
    var probeOk=!!(probe.probe_ok && probe.reachable);
    var dot=document.getElementById('rh-dot'); var label=document.getElementById('rh-label'); var btn=document.getElementById('robinhood-btn');
    var tone='red', text='Connect Robinhood', title='Not connected — click to sign in with Robinhood';
    var auth=String(site.auth_status||''); var login=site.login||null;
    if(login && login.status==='waiting' && !site.signed_in){
      tone='yellow'; text='Robinhood · Sign-in pending'; title='Waiting for Robinhood approval in your browser';
    } else if(site.signed_in && probeOk && (site.tools_count||0)>0){
      tone='green'; text='Robinhood · Connected'; title='Connected via official Robinhood Trading MCP · '+(site.tools_count||0)+' tools'+(auth?(' · '+auth):'');
    } else if(site.signed_in && !probeOk){
      tone='yellow'; text='Robinhood · Endpoint issue'; title='Signed in, but the Robinhood Trading MCP endpoint is not responding';
    } else if(site.signed_in && (site.tools_count||0)===0){
      tone='yellow'; text='Robinhood · Connected · tools loading'; title='Signed in; open the panel to refresh the tool catalog';
    } else if(site.signed_in && /expired/i.test(auth)){
      tone='yellow'; text='Robinhood · Refreshing token'; title=auth;
    } else if(!site.signed_in){
      tone='red'; text='Connect Robinhood'; title=probeOk?'Not connected — click to sign in with Robinhood':'Not connected and the Robinhood MCP endpoint is unreachable';
    }
    if(dot){ dot.className='sdot sdot-'+tone; dot.title=title; dot.setAttribute('aria-label',title); }
    if(label){ label.textContent=text; }
    if(btn){ btn.title=title; }
  };
  window.loadHeaderRobinhood=async function(){
    try{
      var r=await fetch('/api/robinhood',{cache:'no-store'});
      if(r.ok){ var d=await r.json(); window.updateRobinhoodDot(d); }
    }catch(e){}
  };
  window.updateModelsDot=function(tone,title,text){
    var dot=document.getElementById('keys-dot');
    if(dot){ dot.className='sdot sdot-'+tone; dot.title=title; dot.setAttribute('aria-label',title); }
    if(text){ var c=document.getElementById('keys-count'); if(c) c.textContent=text; }
  };
  window.rhPoll=function(site){
    if(rhTimer){ clearInterval(rhTimer); rhTimer=null; }
    var login=site&&site.login;
    if(login && login.status==='waiting' && !site.signed_in){
      rhTimer=setInterval(function(){ loadRobinhood(true); }, 2000);
    }
  };
  window.loadRobinhood=async function(quiet){
    var body=document.getElementById('rh-body'); if(!body) return;
    var btn=document.getElementById('rh-test-btn'); if(btn){ btn.disabled=!quiet; if(!quiet) btn.textContent='Checking…'; }
    if(!quiet) body.innerHTML='<p class="key-hint">Checking Robinhood connection…</p>';
    try{
      var r=await fetch('/api/robinhood',{cache:'no-store'}); var d=await r.json();
      window.__rh=d; window.updateRobinhoodDot(d); window.renderRobinhood(d); window.rhPoll(d.app_connection||{});
    }catch(e){
      if(!quiet){ body.innerHTML='<div class="rh-card"><h3>Could not load Robinhood status</h3><p>'+esc(e.message)+'</p></div>'; }
    }finally{ if(btn){ btn.disabled=false; btn.textContent='↻ Refresh status'; } }
  };
  window.rhPost=async function(path,payload){
    var r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload||{})});
    var j=null; try{ j=await r.json(); }catch(_e){}
    if(!r.ok || !j || j.ok===false) throw new Error((j&&j.error)||('HTTP '+r.status));
    return j;
  };
  window.rhConnect=async function(){
    var btn=document.getElementById('rh-signin-btn'); if(btn){ btn.disabled=true; btn.textContent='Starting sign-in…'; }
    try{
      var j=await window.rhPost('/api/robinhood/connect',{});
      rhSetMsg('Browser opened for Robinhood sign-in. Approve access there; this panel updates automatically. If no tab opened, click the link in the card.',true);
      if(!j.browser_opened && !j.already_waiting && j.auth_url){ try{ window.open(j.auth_url,'_blank','noopener'); }catch(_e){} }
      await loadRobinhood(true);
    }catch(e){ rhSetMsg('Could not start Robinhood sign-in: '+e.message,false); if(btn){ btn.disabled=false; btn.textContent='Sign in with Robinhood'; } }
  };
  window.rhLogout=async function(){
    if(!confirm('Sign out of Robinhood in investor-mcp? This removes the stored OAuth tokens from this computer.')) return;
    try{ await window.rhPost('/api/robinhood/logout',{}); rhSetMsg('Signed out; stored Robinhood tokens removed from this computer.',true); await loadRobinhood(true); }
    catch(e){ rhSetMsg('Sign out failed: '+e.message,false); }
  };
  window.rhRefreshTools=async function(){
    try{ var j=await window.rhPost('/api/robinhood/refresh-tools',{}); rhSetMsg('Refreshed '+(j.tools_count||0)+' Robinhood tool(s).',true); await loadRobinhood(true); }
    catch(e){ rhSetMsg('Could not refresh tools: '+e.message,false); }
  };
  window.callRhTool=async function(idx){
    var d=window.__rh||{}; var site=d.app_connection||{}; var tools=site.tools||[]; var t=tools[idx]; if(!t) return;
    var out=document.getElementById('rh-out-'+idx); var inp=document.getElementById('rh-args-'+idx); var raw=inp?inp.value.trim():''; var args={};
    if(raw){ try{ args=JSON.parse(raw); }catch(e){ if(out){ out.className='ktest fail'; out.textContent='Arguments must be valid JSON: '+e.message; } return; } }
    if(!args || typeof args!=='object' || Array.isArray(args)){ if(out){ out.className='ktest fail'; out.textContent='Arguments must be a JSON object like {"account_number":"…"}'; } return; }
    if(out){ out.className='ktest'; out.textContent='Running '+t.name+'…'; }
    try{
      var j=await window.rhPost('/api/robinhood/call',{tool:t.name,arguments:args});
      if(out){ out.className='ktest ok'; out.innerHTML=''; var pre=document.createElement('pre'); pre.className='rh-result'; pre.textContent=j.text||''; out.appendChild(pre); }
    }catch(e){ if(out){ out.className='ktest fail'; out.textContent='✗ '+e.message; } }
  };
  window.renderRobinhood=function(d){
    var body=document.getElementById('rh-body'); if(!body) return;
    var site=d.app_connection||{}; var o=d.official_trading_mcp||{}; var pub=d.public_market_data||{}; var cc=d.client_config||{}; var cl=cc.claude_code||{};
    var probeOk=!!o.probe_ok && !!o.reachable;
    var login=site.login||null;
    var waiting=!!(login && login.status==='waiting' && !site.signed_in);
    var html='';
    html+='<div class="rh-grid">';
    html+='<div class="rh-card"><h3>📊 Public market data <span class="rh-status ok">Active — no login</span></h3><p>'+esc(pub.what||'')+'</p></div>';
    var pcls=probeOk?'ok':'warn';
    var ptxt=probeOk?('Endpoint reachable'+(o.http_status?(' · HTTP '+o.http_status):'')):'Endpoint unreachable';
    html+='<div class="rh-card"><h3>🦅 Official Trading MCP <span class="rh-status '+pcls+'">'+esc(ptxt)+'</span></h3><p><code>'+esc(o.endpoint||'')+'</code></p><p style="margin-top:4px">'+esc(o.probe_note||'')+'</p></div>';
    html+='</div>';
    html+='<div class="rh-card" style="margin-top:10px"><h3>Your Robinhood connection <span class="rh-status '+(site.signed_in?'ok':'warn')+'">'+esc(site.signed_in?'Signed in':'Not signed in')+'</span></h3>';
    if(!site.signed_in){
      html+='<p>'+esc(site.auth_status||'Not signed in')+'. Click below to open Robinhood\'s official OAuth page in your browser. You sign in on Robinhood\'s site — investor-mcp never sees your password — and this page updates as soon as approval comes back.</p>';
      if(waiting){
        html+='<p style="margin-top:8px"><b>'+esc(login.message||'Waiting for browser approval…')+'</b></p>';
        if(login.auth_url){
          html+='<div class="code"><button type="button" onclick="copyRh(this)" data-copy="'+esc(login.auth_url)+'">Copy</button><a href="'+esc(login.auth_url)+'" target="_blank" rel="noopener" style="color:#7dd3fc">Open Robinhood sign-in page ↗</a></div>';
        }
        html+='<div class="key-controls" style="margin-top:8px"><button type="button" disabled>Waiting for approval in your browser…</button><span class="key-hint" style="margin:0">This panel checks every 2 seconds. You can close the modal and come back.</span></div>';
      } else {
        html+='<div class="key-controls" style="margin-top:8px"><button type="button" class="primary" id="rh-signin-btn" onclick="rhConnect()">Sign in with Robinhood</button><span class="key-hint" style="margin:0">Uses OAuth 2.1 + PKCE with a local callback on 127.0.0.1. Tokens are stored owner-only (0600) in <code>site_tokens.json</code> on this computer.</span></div>';
        if(login && login.status==='error'){ html+='<p class="kmsg fail" style="margin-top:6px">Last sign-in failed: '+esc(login.message||'')+'</p>'; }
      }
    } else {
      html+='<p>'+esc(site.auth_status||'Signed in')+'. OAuth tokens are stored owner-only on this computer and refresh automatically; they are never shown or sent anywhere except Robinhood.</p>';
      html+='<div class="key-controls" style="margin-top:8px"><button type="button" onclick="rhRefreshTools()">↻ Refresh tools</button><button type="button" onclick="rhLogout()">Sign out</button>';
      if(site.tools_fetched_at){ html+='<span class="key-hint" style="margin:0">Tools listed '+esc(site.tools_fetched_at)+'</span>'; }
      html+='</div>';
      var tools=site.tools||[];
      if(!tools.length){
        html+='<p class="key-hint" style="margin-top:8px">Signed in, but no tools are cached yet. Click <b>Refresh tools</b> to list what this Robinhood MCP exposes.</p>';
      } else {
        var roCount=tools.filter(function(t){return t.read_only;}).length;
        html+='<div class="rh-section"><h3>Read-only tools ('+roCount+') — run them right here</h3>';
        if(!roCount){ html+='<p class="key-hint">None of the listed tools advertise read-only access, so nothing is runnable from this app.</p>'; }
        tools.forEach(function(t,idx){
          if(!t.read_only) return;
          html+='<details class="rh-tool"><summary><b>'+esc(t.name)+'</b> <span class="rh-status ok">read-only</span> <span class="key-hint" style="margin:0">'+esc((t.description||'').slice(0,120))+'</span></summary>';
          html+='<p class="key-hint">'+esc(t.description||'No description supplied.')+'</p>';
          html+='<div class="key-controls"><label class="srlabel" for="rh-args-'+idx+'">Arguments JSON for '+esc(t.name)+'</label><input class="key-input" style="flex:1;min-width:170px" type="text" id="rh-args-'+idx+'" placeholder=\'Arguments JSON — leave blank for {}\' spellcheck="false" autocomplete="off"><button type="button" onclick="callRhTool('+idx+')">Run</button></div>';
          html+='<div class="ktest" id="rh-out-'+idx+'"></div></details>';
        });
        html+='</div>';
        var writes=tools.filter(function(t){return !t.read_only;});
        if(writes.length){
          html+='<div class="rh-section"><h3>Write / account-changing tools ('+writes.length+')</h3><p class="key-hint">Equity review/place/cancel are reachable only through the approval-gated AI Stock Manager + order ticket above. All other write tools (options/crypto orders, watchlists, alerts, scans, exercise/decline) are refused by this app.</p><div class="rh-tool-list">';
          writes.forEach(function(t){ html+='<span class="chip" title="'+esc(t.description||'')+'">'+esc(t.name)+'</span>'; });
          html+='</div></div>';
        }
      }
    }
    html+='</div>';
    html+='<div class="rh-section"><details><summary><b>Optional: use the same Robinhood MCP in Claude Code / Claude Desktop / other AI clients</b></summary>';
    html+='<p class="key-hint" style="margin-top:6px">Not needed for the in-app connection above. If you also want an AI agent to call Robinhood with your approval, add both servers in that client and finish OAuth there (that client holds its own tokens).</p>';
    html+='<ol class="rh-list">';
    (d.steps||[]).forEach(function(st){ html+='<li>'+esc(st)+'</li>'; });
    html+='</ol>';
    [{label:'Add investor-mcp (local stdio)',code:cl.add_investor},{label:'Add Robinhood official Trading MCP (HTTP + OAuth)',code:cl.add_robinhood}].forEach(function(item){
      if(!item.code) return;
      html+='<div class="key-hint" style="margin:5px 0 2px">'+esc(item.label)+'</div>';
      html+='<div class="code"><button type="button" onclick="copyRh(this)" data-copy="'+esc(item.code)+'">Copy</button>'+esc(item.code)+'</div>';
    });
    if(cc.mcp_json_example){
      var jsonTxt=JSON.stringify(cc.mcp_json_example,null,2);
      html+='<div class="key-hint" style="margin:6px 0 2px">Generic MCP client config (JSON)</div>';
      html+='<div class="code"><button type="button" onclick="copyRh(this)" data-copy="'+esc(jsonTxt)+'">Copy</button>'+esc(jsonTxt)+'</div>';
    }
    html+='</details></div>';
    html+='<div class="rh-section"><h3>Safety</h3><ul class="rh-list">';
    (d.safety||[]).forEach(function(st){ html+='<li>'+esc(st)+'</li>'; });
    html+='</ul></div>';
    if(o.official_docs && o.official_docs.length){
      html+='<p class="key-hint" style="margin-top:8px">Official Robinhood docs: '+o.official_docs.map(function(u){return '<code>'+esc(u)+'</code>';}).join(' · ')+'</p>';
    }
    if(d.learn_more){ html+='<p class="key-hint">'+esc(d.learn_more)+'</p>'; }
    body.innerHTML=html;
    if(site.signed_in){ rhSetMsg('Signed in to Robinhood'+(site.tools_count?(' · '+site.tools_count+' tool(s) available'):'')+'.',true); }
    else if(waiting){ rhSetMsg(login.message||'Waiting for approval in your browser…',true); }
    else if(login && login.status==='error'){ rhSetMsg('Sign-in failed: '+(login.message||''),false); }
    else { rhSetMsg(probeOk?'Robinhood Trading MCP endpoint responds. Click Sign in with Robinhood to connect your account.':'Could not reach the Robinhood Trading MCP endpoint — check your internet connection.',probeOk); }
  };
  document.addEventListener('keydown',function(ev){ if(ev.key==='Escape'){ try{ closeKeys(); }catch(e){} try{ closeRobinhood(); }catch(e){} } });
  if(window.__DASHBOARD__){ try{ loadModels(); }catch(e){} try{ window.loadHeaderRobinhood(); }catch(e){} }
  document.querySelectorAll('input[data-check]').forEach(function(cb){
    var card=cb.closest('[data-play]'); if(!card) return;
    var key='investor-mcp:'+card.getAttribute('data-play')+':'+cb.getAttribute('data-check');
    try{ cb.checked=localStorage.getItem(key)==='1'; }catch(e){}
    cb.addEventListener('change',function(){ try{ localStorage.setItem(key, cb.checked?'1':'0'); }catch(e){} });
  });
})();
"#);
    html.push_str("</script></body></html>\n");
    html
}

/// Backwards-compatible 7 Plays page wrapper.
pub fn render_html(
    playbook: &Value,
    review: &Value,
    research: Option<&Value>,
    dashboard: bool,
) -> String {
    let weekday = s(playbook, &["session_weekday"]);
    let h1_html = format!("Your <span>7 plays</span> for {}", esc(weekday));
    let links = dashboard_links();
    let opts = PageOptions {
        dashboard,
        badge: "7 PLAYS",
        h1_html: &h1_html,
        lede: "3 morning, 2 midday and 2 afternoon windows — a fresh slate every trading day. Each play has a conditional entry, a defined stop, two profit targets, an example 1%-risk size and a hard exit within 7 days. Act only inside each play's window.",
        nav_active: "seven_plays",
        links: if dashboard { Some(&links) } else { None },
        performance: None,
        status: None,
    };
    render_strategy_page(playbook, review, research, &opts)
}

fn status_cell_class(status: &str, r: Option<f64>) -> &'static str {
    match (status, r) {
        (s, Some(x)) if s.starts_with("CLOSED_") => {
            if x > 0.0 {
                "st-win"
            } else {
                "st-loss"
            }
        }
        ("OPEN", _) => "st-open",
        ("PENDING", _) => "st-pending",
        ("NO_ENTRY", _) => "st-muted",
        _ => "st-muted",
    }
}

fn pretty_status(status: &str) -> String {
    status
        .strip_prefix("CLOSED_")
        .unwrap_or(status)
        .replace('_', " ")
        .to_ascii_lowercase()
}

/// Render the strategy summary page (performance for every strategy, even if
/// the play was never taken). `links` maps strategy ids + "summary" to URLs.
pub fn render_summary_page(
    summary: &Value,
    dashboard: bool,
    links: &HashMap<String, String>,
) -> String {
    let as_of = s(summary, &["as_of_date"]);
    let gen_et = s(summary, &["generated_at_et"]);
    let overall = &summary["overall"];
    let risk_pct = n(&summary["risk_model"], &["risk_per_play_pct"]);
    let mut html = String::with_capacity(70_000);
    html.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    html.push_str("<meta name=\"color-scheme\" content=\"dark\">");
    html.push_str("<title>Strategy Summary — investor-mcp</title><style>");
    html.push_str(CSS);
    html.push_str("</style></head><body>");
    if dashboard {
        html.push_str(busy_overlay_html());
    }
    html.push_str("<div class=\"wrap\">");
    html.push_str(&nav_html("summary", links));

    // Hero
    html.push_str("<header class=\"hero\">");
    html.push_str("<div class=\"topline\"><div class=\"brand\">INVESTOR<span>·</span>MCP<em>STRATEGY SUMMARY</em></div><div class=\"hero-actions\">");
    if dashboard {
        html.push_str(
            "<button type=\"button\" onclick=\"if(window.__busyShow)window.__busyShow('Refreshing strategy summary — recalculating shadow results from daily bars. This can take a moment…');location.reload()\">↻ Live status</button>",
        );
    }
    html.push_str(
        "<button type=\"button\" onclick=\"window.print()\">Print / PDF</button></div></div>",
    );
    html.push_str("<div class=\"hero-main\"><div>");
    html.push_str(&format!(
        "<p class=\"eyebrow\">As of {} · US/Eastern · generated {}</p>",
        esc(as_of),
        esc(gen_et)
    ));
    html.push_str("<h1>Strategy <span>performance</span> &amp; slates</h1>");
    html.push_str("<p class=\"lede\">Shadow-tracked results for every generated play across all strategies — even if you never took the trade. Each play is simulated from the plan rules on daily bars at 1% risk per play. Not your actual fills and not investment advice.</p>");
    html.push_str("</div>");
    html.push_str(&format!(
        "<div class=\"regime\"><span class=\"regime-k\">Overall shadow book</span><b>{}</b><small>{} closed · win rate {} · total {}</small></div>",
        r_or_dash(&overall["total_r"]),
        overall["closed"].as_i64().unwrap_or(0),
        pct_or_dash(&overall["win_rate_pct"]),
        r_or_dash(&overall["total_r"])
    ));
    html.push_str("</div>");
    html.push_str("<div class=\"chips\">");
    html.push_str(&format!(
        "<span class=\"chip\">Plays tracked <b>{}</b></span>",
        overall["plays_tracked"].as_i64().unwrap_or(0)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Entered <b>{}</b> · trigger rate <b>{}</b></span>",
        overall["entered"].as_i64().unwrap_or(0),
        esc(&pct_or_dash(&overall["trigger_rate_pct"]))
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Win rate <b>{}</b> · avg R <b>{}</b></span>",
        esc(&pct_or_dash(&overall["win_rate_pct"])),
        esc(&r_or_dash(&overall["avg_r"]))
    ));
    html.push_str(&format!(
        "<span class=\"chip\">Hypothetical @ {:.0}% risk/play <b>{}</b> (${} on $10k)</span>",
        risk_pct,
        match overall["hypothetical_account_pct_at_1pct_risk"].as_f64() {
            Some(x) => format!("{x:+.2}%"),
            None => "—".into(),
        },
        match overall["hypothetical_usd_on_10k"].as_f64() {
            Some(x) => format!("{x:+.2}"),
            None => "—".into(),
        }
    ));
    html.push_str("</div></header>");

    // Overall perf grid
    html.push_str("<section class=\"perf-panel\" style=\"margin-top:14px\"><div class=\"perf-head\"><div><h2>All strategies combined</h2><p>Pending plays (future sessions) and no-entry plays are counted separately and excluded from win-rate/R statistics.</p></div></div><div class=\"perf-grid\">");
    html.push_str(&perf_stat(
        "Plays tracked",
        &overall["plays_tracked"].as_i64().unwrap_or(0).to_string(),
        &format!(
            "{} pending · {} no entry · {} no data",
            overall["pending"].as_i64().unwrap_or(0),
            overall["no_entry"].as_i64().unwrap_or(0),
            overall["no_data"].as_i64().unwrap_or(0)
        ),
    ));
    html.push_str(&perf_stat(
        "Entered / closed",
        &format!(
            "{} / {}",
            overall["entered"].as_i64().unwrap_or(0),
            overall["closed"].as_i64().unwrap_or(0)
        ),
        &format!("{} open", overall["open"].as_i64().unwrap_or(0)),
    ));
    html.push_str(&perf_stat(
        "Trigger rate",
        &pct_or_dash(&overall["trigger_rate_pct"]),
        "entered / settled entries",
    ));
    html.push_str(&perf_stat(
        "Win rate",
        &pct_or_dash(&overall["win_rate_pct"]),
        &format!(
            "{} W · {} L",
            overall["wins"].as_i64().unwrap_or(0),
            overall["losses"].as_i64().unwrap_or(0)
        ),
    ));
    html.push_str(&perf_stat(
        "Avg R",
        &r_or_dash(&overall["avg_r"]),
        &format!(
            "avg win {} · avg loss {}",
            r_or_dash(&overall["avg_win_r"]),
            r_or_dash(&overall["avg_loss_r"])
        ),
    ));
    html.push_str(&perf_stat(
        "Total R",
        &r_or_dash(&overall["total_r"]),
        &format!(
            "profit factor {}",
            overall["profit_factor"]
                .as_f64()
                .map(|x| format!("{x:.2}"))
                .unwrap_or_else(|| "—".into())
        ),
    ));
    html.push_str("</div></section>");

    // Per-strategy cards
    html.push_str("<main class=\"strategy-grid\">");
    for st in summary["strategies"].as_array().into_iter().flatten() {
        let id = s(st, &["id"]);
        let name = s(st, &["name"]);
        let link = links.get(id).cloned().unwrap_or_else(|| "#".into());
        let m = &st["metrics"];
        html.push_str("<section class=\"strategy-card\">");
        html.push_str(&format!(
            "<div><h2>{}</h2><p class=\"desc\">{}</p></div>",
            esc(name),
            esc(s(st, &["description"]))
        ));
        let cs = &st["current_slate"];
        if cs["exists"].as_bool().unwrap_or(false) {
            html.push_str(&format!(
                "<div class=\"slate-line\">Current slate: <b>{} plays</b> for {} · generated {}</div>",
                cs["plays"].as_i64().unwrap_or(0),
                esc(s(cs, &["session_date"])),
                esc(s(cs, &["generated_at_et"]))
            ));
        } else {
            html.push_str(
                "<div class=\"slate-line\">No slate generated yet for the current session.</div>",
            );
        }
        html.push_str(&format!(
            "<a class=\"btn-link\" href=\"{}\">Open {} →</a>",
            esc(&link),
            esc(name)
        ));
        html.push_str("<div class=\"perf-grid\">");
        html.push_str(&perf_stat(
            "Plays tracked",
            &m["plays_tracked"].as_i64().unwrap_or(0).to_string(),
            &format!(
                "{} pending · {} no entry",
                m["pending"].as_i64().unwrap_or(0),
                m["no_entry"].as_i64().unwrap_or(0)
            ),
        ));
        html.push_str(&perf_stat(
            "Trigger rate",
            &pct_or_dash(&m["trigger_rate_pct"]),
            &format!("{} entered", m["entered"].as_i64().unwrap_or(0)),
        ));
        html.push_str(&perf_stat(
            "Win rate",
            &pct_or_dash(&m["win_rate_pct"]),
            &format!("{} closed", m["closed"].as_i64().unwrap_or(0)),
        ));
        html.push_str(&perf_stat(
            "Avg R",
            &r_or_dash(&m["avg_r"]),
            &format!("avg win {}", r_or_dash(&m["avg_win_r"])),
        ));
        html.push_str(&perf_stat(
            "Total R",
            &r_or_dash(&m["total_r"]),
            &format!("worst {}", r_or_dash(&m["worst_r"])),
        ));
        html.push_str(&perf_stat(
            "Hypo P&L",
            &match m["hypothetical_account_pct_at_1pct_risk"].as_f64() {
                Some(x) => format!("{x:+.2}%"),
                None => "—".into(),
            },
            &format!(
                "${} @ 1% risk",
                match m["hypothetical_usd_on_10k"].as_f64() {
                    Some(x) => format!("{x:+.2}"),
                    None => "—".into(),
                }
            ),
        ));
        html.push_str("</div>");
        let recent = st["recent_plays"].as_array().cloned().unwrap_or_default();
        if recent.is_empty() {
            html.push_str("<p class=\"summary-note\">No shadow-tracked plays yet. Open the strategy page (or run its CLI command) to generate the first slate; every play is recorded automatically whether or not you take it.</p>");
        } else {
            html.push_str("<table class=\"ptable\"><thead><tr><th>Date</th><th>Sym</th><th>Status</th><th>R</th></tr></thead><tbody>");
            for row in recent.iter().take(8) {
                let status = s(row, &["status"]);
                let r = row["r_multiple"].as_f64();
                let cls = status_cell_class(status, r);
                html.push_str(&format!(
                    "<tr><td>{}</td><td><b>{}</b></td><td class=\"{}\">{}</td><td class=\"{}\">{}</td></tr>",
                    esc(s(row, &["session_date"]).get(5..).unwrap_or(s(row, &["session_date"]))),
                    esc(s(row, &["symbol"])),
                    cls,
                    esc(&pretty_status(status)),
                    cls,
                    r.map(|x| format!("{x:+.2}R")).unwrap_or_else(|| "—".into())
                ));
            }
            html.push_str("</tbody></table>");
        }
        html.push_str("</section>");
    }
    html.push_str("</main>");

    html.push_str(&format!(
        "<div class=\"summary-note\"><b>Methodology:</b> {}</div>",
        esc(s(summary, &["methodology"]))
    ));
    html.push_str(&format!(
        "<div class=\"summary-note\"><b>Not investment advice.</b> {}</div>",
        esc(s(summary, &["disclaimer"]))
    ));
    html.push_str("<div class=\"summary-note\"><b>How to use:</b> each strategy has its own page in the dashboard (links above) and its own CLI command: <code>investor-mcp playbook</code> (7 Plays), <code>investor-mcp daily-mover</code>, <code>investor-mcp ride-sell</code>, <code>investor-mcp smalls</code>, <code>investor-mcp mind-move</code>, plus <code>investor-mcp summary</code> for this page. MCP tools: <code>daily_playbook</code>, <code>daily_mover_playbook</code>, <code>ride_sell_playbook</code>, <code>smalls_playbook</code>, <code>mind_move_playbook</code>, <code>strategy_summary</code>.</div>");
    if dashboard {
        html.push_str("<script>");
        html.push_str(BUSY_JS);
        html.push_str("</script>");
    }
    html.push_str("</div></body></html>\n");
    let _ = dashboard;
    html
}

const RH_PAGE_CSS: &str = r#"
.rh-account-grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(310px,1fr));gap:14px;margin-top:14px}
.rh-acct{border:1px solid var(--line);border-radius:16px;background:linear-gradient(180deg,rgba(18,30,52,.8),rgba(9,14,26,.62));padding:14px 15px;min-width:0}
.rh-acct h3{margin:0 0 2px;font-size:17px;display:flex;gap:7px;align-items:center;flex-wrap:wrap}
.rh-mask{font-size:11px;color:var(--muted);font-family:ui-monospace,SFMono-Regular,Menlo,monospace}
.rh-badge{font-size:9px;font-weight:850;text-transform:uppercase;letter-spacing:.07em;border-radius:999px;padding:2px 7px;border:1px solid var(--line);color:#cbd7ec;background:rgba(148,163,184,.1);white-space:nowrap}
.rh-badge.ok{color:var(--green);border-color:rgba(52,211,153,.4)}
.rh-badge.warn{color:var(--amber);border-color:rgba(251,191,36,.42)}
.rh-badge.blue{color:#7dd3fc;border-color:rgba(96,165,250,.45)}
.rh-big{font-size:30px;font-weight:850;letter-spacing:-.02em;font-variant-numeric:tabular-nums;margin:9px 0 1px}
.rh-kv{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px;margin-top:10px}
.rh-kv>div{border:1px solid var(--line);border-radius:9px;padding:6px 8px;background:rgba(7,11,20,.35);min-width:0}
.rh-kv span{display:block;font-size:8.5px;text-transform:uppercase;letter-spacing:.07em;color:var(--muted);font-weight:800;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.rh-kv b{display:block;font-size:13px;font-variant-numeric:tabular-nums;margin-top:1px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.rh-approval{margin-top:10px;padding-top:9px;border-top:1px dashed rgba(148,163,184,.22);font-size:11px;color:#cbd7ec;display:flex;gap:6px;flex-wrap:wrap;align-items:center;line-height:1.5}
.rh-sec-title{font-size:19px;margin:26px 0 3px;letter-spacing:-.01em}
.rh-sec-sub{font-size:11.5px;color:var(--muted);margin:0 0 8px;max-width:920px;line-height:1.5}
.rh-cov-grid{display:grid;grid-template-columns:1fr 1fr;gap:14px;margin-top:10px}
.rh-cov-card{border:1px solid var(--line);border-radius:16px;background:linear-gradient(180deg,rgba(18,30,52,.78),rgba(9,14,26,.6));padding:14px 15px;min-width:0}
.rh-cov-card h3{margin:0 0 2px;font-size:16px}
.rh-cov-list{list-style:none;margin:9px 0 0;padding:0}
.rh-cov-list li{padding:8px 0;border-top:1px dashed rgba(148,163,184,.16);font-size:11.5px;line-height:1.5}
.rh-cov-list li:first-child{border-top:0;padding-top:0}
.rh-cov-list b{font-size:12.5px;color:#e6eefc}
.rh-cov-meta{color:var(--muted);font-size:10.5px;margin-top:2px}
.rh-cov-tools{margin-top:4px;display:flex;flex-wrap:wrap;gap:4px}
.rh-cov-tools code{font-size:9.5px;border:1px solid var(--line);border-radius:5px;padding:1px 5px;background:rgba(7,11,20,.5);color:#bfd2ef;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;cursor:default}
.rh-info-row{display:flex;justify-content:space-between;align-items:flex-start;gap:8px;flex-wrap:wrap}
.rh-info-btn{padding:3px 9px;font-size:10px;border-radius:999px;background:rgba(96,165,250,.12);border:1px solid rgba(96,165,250,.45);color:#cfe1ff;white-space:nowrap}
.rh-info-btn:hover{background:rgba(96,165,250,.22);border-color:rgba(96,165,250,.7)}
.rh-info-card{margin:8px 0 4px;border:1px solid rgba(96,165,250,.4);border-radius:10px;padding:9px 10px;background:rgba(7,11,20,.55);font-size:11px;line-height:1.5;color:#cbd7ec}
.rh-info-card ul{margin:4px 0 0;padding-left:16px}
.rh-info-card li{margin-bottom:3px}
.rh-info-card code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:10px;color:#bfd2ef}
.rh-toolbar{display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin:8px 0 10px}
.rh-toolbar input[type=search],.rh-toolbar select{background:#070d18;border:1px solid var(--line);color:var(--text);border-radius:9px;padding:7px 9px;font-size:12px}
.rh-toolbar input[type=search]{flex:1;min-width:210px}
.rh-catalog{display:flex;flex-direction:column;gap:5px}
.rh-tool-title{display:flex;gap:7px;align-items:center;flex-wrap:wrap;font-size:12px}
.rh-tool-code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:11.5px;color:#dbe7f8}
.rh-overview-table{width:100%;border-collapse:collapse;font-size:12px;margin-top:8px}
.rh-overview-table th{text-align:left;font-size:9px;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);padding:6px 7px;border-bottom:1px solid var(--line);font-weight:800}
.rh-overview-table td{padding:7px;border-bottom:1px dashed rgba(148,163,184,.14);font-variant-numeric:tabular-nums}
.rh-pos{color:var(--green);font-weight:800}
.rh-neg{color:var(--red);font-weight:800}
.rh-empty{border:1px dashed var(--line);border-radius:12px;padding:12px;color:var(--muted);font-size:12px;background:rgba(7,11,20,.35);margin-top:8px;line-height:1.5}
.rh-cta{display:inline-flex;align-items:center;gap:6px;background:linear-gradient(135deg,#34d399,#22d3ee);color:#04221a;font-weight:850;font-size:12.5px;border:0;border-radius:999px;padding:10px 16px;cursor:pointer}
.rh-cta:disabled{opacity:.55;cursor:wait}
.rh-signin-card{border:1px solid rgba(52,211,153,.35);border-radius:18px;background:linear-gradient(180deg,rgba(16,34,44,.8),rgba(9,14,26,.6));padding:18px 18px 16px;margin-top:14px}
.rh-signin-card h2{margin:0 0 4px;font-size:20px}
.rh-signin-card p{margin:0 0 10px;font-size:12.5px;color:#c7d5ea;line-height:1.55;max-width:820px}
.rh-switch-row{display:flex;gap:10px;flex-wrap:wrap;margin:10px 0}
.rh-switch{display:flex;align-items:flex-start;gap:9px;border:1px solid var(--line);border-radius:12px;padding:9px 11px;background:rgba(7,11,20,.35);font-size:12px;flex:1;min-width:270px}
.rh-switch.on{border-color:rgba(52,211,153,.4);background:rgba(52,211,153,.06)}
.rh-switch.danger{border-color:rgba(248,113,113,.55);background:rgba(248,113,113,.07)}
.rh-toggle{position:relative;width:42px;height:22px;border-radius:999px;border:1px solid var(--line);background:#1e293b;cursor:pointer;padding:0;flex:0 0 42px;margin-top:2px}
.rh-toggle:after{content:"";position:absolute;top:2px;left:2px;width:16px;height:16px;border-radius:50%;background:#94a3b8;transition:.15s}
.rh-toggle.on{background:rgba(52,211,153,.3);border-color:rgba(52,211,153,.6)}
.rh-toggle.on:after{left:22px;background:#34d399}
.rh-toggle.danger{background:rgba(248,113,113,.22);border-color:rgba(248,113,113,.6)}
.rh-toggle.danger:after{background:#f87171}
.rh-trade-grid{display:grid;grid-template-columns:1.2fr .9fr;gap:12px;margin-top:10px}
.rh-trade-box{border:1px solid var(--line);border-radius:14px;background:rgba(7,11,20,.35);padding:12px 13px;min-width:0}
.rh-trade-box h3{margin:0 0 7px;font-size:14px}
.rh-form-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
.rh-form-grid label{display:flex;flex-direction:column;gap:3px;font-size:9.5px;color:var(--muted);text-transform:uppercase;letter-spacing:.06em;font-weight:800}
.rh-form-grid input,.rh-form-grid select{background:#070d18;border:1px solid var(--line);color:var(--text);border-radius:8px;padding:6px 8px;font-size:12px;text-transform:none;letter-spacing:0}
.rh-proposal{border:1px solid var(--line);border-radius:11px;padding:8px 10px;margin:7px 0;background:rgba(7,11,20,.45);font-size:11.5px;line-height:1.5}
.rh-proposal.pending{border-color:rgba(251,191,36,.45)}
.rh-proposal.submitted{border-color:rgba(52,211,153,.4)}
.rh-proposal.error{border-color:rgba(248,113,113,.45)}
.rh-log{list-style:none;margin:6px 0 0;padding:0;font-size:11px;line-height:1.5}
.rh-log li{padding:4px 0;border-top:1px dashed rgba(148,163,184,.16)}
.rh-danger-btn{background:rgba(248,113,113,.16);border-color:rgba(248,113,113,.55);color:#fecaca}
@media(max-width:860px){.rh-cov-grid{grid-template-columns:1fr}.rh-kv{grid-template-columns:1fr 1fr}.rh-trade-grid{grid-template-columns:1fr}.rh-form-grid{grid-template-columns:1fr 1fr}}
@media print{.rh-toolbar,.rh-cta,.hero-actions{display:none}details{display:block}}
"#;

/// The `/robinhood` investing screen: connected accounts/positions and a clear
/// map of what the official Robinhood MCP manages vs what stays local.
pub fn render_robinhood_page(dashboard: bool) -> String {
    let links = dashboard_links();
    let mut html = String::with_capacity(70_000);
    html.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    html.push_str("<meta name=\"color-scheme\" content=\"dark\">");
    html.push_str("<title>Robinhood investing — investor-mcp</title><style>");
    html.push_str(CSS);
    html.push_str(RH_PAGE_CSS);
    html.push_str("</style></head><body>");
    if dashboard {
        html.push_str(busy_overlay_html());
    }
    html.push_str("<div class=\"wrap\">");
    html.push_str(&nav_html("robinhood", &links));

    html.push_str("<header class=\"hero\">");
    html.push_str("<div class=\"topline\"><div class=\"brand\">INVESTOR<span>·</span>MCP<em>ROBINHOOD</em></div><div class=\"hero-actions\">");
    if dashboard {
        html.push_str("<button type=\"button\" id=\"rh-refresh-btn\" onclick=\"rhPageReload()\">↻ Refresh</button>");
    }
    html.push_str(
        "<button type=\"button\" onclick=\"window.print()\">Print / PDF</button></div></div>",
    );
    html.push_str("<div class=\"hero-main\"><div>");
    html.push_str(
        "<p class=\"eyebrow\">Official Robinhood Trading MCP · OAuth 2.1 + PKCE · US brokerage</p>",
    );
    html.push_str("<h1>Robinhood <span>investing</span> &amp; MCP control room</h1>");
    html.push_str("<p class=\"lede\">Your connected accounts, portfolios and positions, an approval-gated AI stock manager with its own ON/OFF switches, and a clear map of what the Robinhood MCP manages vs what stays local.</p>");
    html.push_str("</div>");
    html.push_str("<div class=\"regime\" id=\"rh-hero-box\"><span class=\"regime-k\">MCP connection</span><b id=\"rh-hero-status\">Loading…</b><small id=\"rh-hero-sub\">Checking connection…</small></div>");
    html.push_str("</div>");
    html.push_str("<div class=\"chips\">");
    html.push_str("<span class=\"chip\" id=\"rh-chip-tools\">Tools —</span>");
    html.push_str("<span class=\"chip\" id=\"rh-chip-ro\">Read-only —</span>");
    html.push_str("<span class=\"chip\" id=\"rh-chip-wr\">Trading / write —</span>");
    html.push_str("<span class=\"chip\" id=\"rh-chip-expiry\">Token —</span>");
    html.push_str("</div></header>");
    html.push_str("<div id=\"rh-page-root\"><div class=\"rh-empty\">Loading Robinhood connection and accounts…</div></div>");
    html.push_str("<footer><div><b>You are in control.</b> Account and position data comes from the read-only tools of Robinhood's official Trading MCP. Equity orders are submitted only when the AI Stock Manager switch is ON. With Require my approval ON, every order needs your Approve here and Robinhood human trade approval must also be ON so it waits for you in the Robinhood app; turning Require my approval OFF is a separate explicit opt-in that lets the manager submit without asking here. The manager refuses to trade if your balance cannot be read, enforces position/risk/daily limits, only acts on grade A/B GO plays inside their ET windows, and manages stop/target/timed exits. Other write tools remain refused; nothing trades while the manager switch is OFF (turning it OFF also cancels orders it placed that are still open). Not investment advice.</div><div style=\"margin-top:6px\"><b>What stays local:</b> 7 Plays, Daily Mover and Ride &amp; Sell strategies, shadow performance, paper book and AI research are computed locally — the Robinhood MCP does not manage them.</div></footer>");
    html.push_str("</div>");

    if dashboard {
        html.push_str("<script>");
        html.push_str(BUSY_JS);
        html.push_str("</script>");
    }
    html.push_str(r#"<script>
(function(){
  var __data=null, __overview=null, __trade=null, __timer=null, __rhTradeMsg='', __rhTradeMsgOk=true;
  var __prefill=(function(){ try{
    var q=new URLSearchParams(location.search);
    if(!q.get('symbol')) return null;
    function num(k){ var v=parseFloat(q.get(k)||''); return isFinite(v)?v:0; }
    return {symbol:(q.get('symbol')||'').toUpperCase(), side:q.get('side')||'buy', type:q.get('type')||'limit', qty:q.get('qty')||'', limit:q.get('limit')||'', source:q.get('source')||'', sourceLabel:q.get('source_label')||q.get('source')||'strategy', playId:q.get('play_id')||'', entryType:q.get('entry_type')||'', entryLow:num('entry_low'), entryHigh:num('entry_high'), trigger:num('trigger'), stop:num('stop'), target1:num('target_1'), target2:num('target_2'), exitBy:q.get('exit_by')||'', risk:q.get('risk')||''};
  }catch(e){ return null; } })();
  window.__tradePrefill=__prefill;
  function esc(v){ return String(v==null?'':v).replace(/[&<>"']/g,function(c){ return {'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]; }); }
  function fmtUsd(x,cur){ if(x==null||isNaN(x)) return '—'; try{ return new Intl.NumberFormat('en-US',{style:'currency',currency:cur||'USD',maximumFractionDigits:2,minimumFractionDigits:2}).format(x); }catch(e){ return '$'+Number(x).toFixed(2); } }
  function fmtNum(x,d){ if(x==null||isNaN(x)) return '—'; return Number(x).toLocaleString('en-US',{maximumFractionDigits:(d==null?2:d)}); }
  function fmtPct(x){ if(x==null||isNaN(x)) return '—'; return (x>=0?'+':'')+Number(x).toFixed(2)+'%'; }
  function setChip(id,text){ var el=document.getElementById(id); if(el) el.innerHTML=text; }
  function setBox(cls,status,sub){ var b=document.getElementById('rh-hero-box'); if(!b) return; b.className='regime '+cls; var s=document.getElementById('rh-hero-status'); if(s) s.textContent=status; var x=document.getElementById('rh-hero-sub'); if(x) x.textContent=sub; }
  async function getJson(path){ var r=await fetch(path,{cache:'no-store'}); var j=null; try{ j=await r.json(); }catch(e){} if(!r.ok||!j) throw new Error((j&&j.error)||('HTTP '+r.status)); return j; }
  async function postJson(path,payload){ var r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload||{})}); var j=null; try{ j=await r.json(); }catch(e){} if(!r.ok||!j||j.ok===false) throw new Error((j&&j.error)||('HTTP '+r.status)); return j; }
  window.rhPageReload=function(){ loadAll(false); };
  window.rhConnect=async function(){
    var b=document.getElementById('rh-connect-btn'); if(b){ b.disabled=true; b.textContent='Opening Robinhood sign-in…'; }
    try{
      var j=await postJson('/api/robinhood/connect',{});
      if(!j.browser_opened && !j.already_waiting && j.auth_url){ try{ window.open(j.auth_url,'_blank','noopener'); }catch(e){} }
      await loadAll(true);
    }catch(e){ alert('Could not start Robinhood sign-in: '+e.message); if(b){ b.disabled=false; b.textContent='Sign in with Robinhood'; } }
  };
  window.rhLogout=async function(){
    if(!confirm('Sign out of Robinhood and remove the stored OAuth tokens from this computer?')) return;
    try{ await postJson('/api/robinhood/logout',{}); await loadAll(true); }catch(e){ alert('Sign out failed: '+e.message); }
  };
  window.rhRefreshTools=async function(){
    try{ await postJson('/api/robinhood/refresh-tools',{}); await loadAll(true); }catch(e){ alert('Could not refresh tools: '+e.message); }
  };
  window.rhCallTool=async function(idx){
    var tools=((__data||{}).app_connection||{}).tools||[]; var t=tools[idx]; if(!t) return;
    var out=document.getElementById('rh-tout-'+idx); var inp=document.getElementById('rh-targs-'+idx); var raw=inp?inp.value.trim():''; var args={};
    if(raw){ try{ args=JSON.parse(raw); }catch(e){ if(out){ out.className='ktest fail'; out.textContent='Arguments must be valid JSON: '+e.message; } return; } }
    if(!args||typeof args!=='object'||Array.isArray(args)){ if(out){ out.className='ktest fail'; out.textContent='Arguments must be a JSON object like {"account_number":"…"}'; } return; }
    if(out){ out.className='ktest'; out.textContent='Running '+t.name+'…'; }
    try{
      var j=await postJson('/api/robinhood/call',{tool:t.name,arguments:args});
      if(out){ out.className='ktest ok'; out.innerHTML=''; var pre=document.createElement('pre'); pre.className='rh-result'; pre.textContent=j.text||''; out.appendChild(pre); }
    }catch(e){ if(out){ out.className='ktest fail'; out.textContent='✗ '+e.message; } }
  };
  window.__rhPreview=null;
  window.rhTicketType=function(){ var t=document.getElementById('rh-type'); var l=document.getElementById('rh-limit'); if(l){ l.disabled=!!(t&&t.value==='market'); if(l.disabled) l.value=''; } };
  window.rhClearTicket=function(){ ['rh-sym','rh-qty','rh-limit','rh-cancel-id'].forEach(function(id){ var e=document.getElementById(id); if(e) e.value=''; }); var t=document.getElementById('rh-type'); if(t){ t.value='limit'; } window.rhTicketType(); var a=document.getElementById('rh-preview-area'); if(a) a.innerHTML=''; window.__rhPreview=null; };
  function applyTradePrefill(){
    var p=__prefill; if(!p) return;
    var setv=function(id,v){ var e=document.getElementById(id); if(e) e.value=v||''; };
    setv('rh-sym',p.symbol); setv('rh-side',p.side); setv('rh-type',p.type); setv('rh-qty',p.qty); setv('rh-limit',p.limit);
    try{ window.rhTicketType(); }catch(e){}
    var note=document.getElementById('rh-prefill-note');
    if(note){
      var msg='<div class="banner" style="margin:0 0 8px"><b>Prefilled from '+esc(p.sourceLabel)+(p.playId?(' · '+esc(p.playId)):'')+' ('+esc(p.symbol)+'):</b> review quantity/limit, click <b>Preview order</b>, then <b>Place order — I approve</b> only if it still fits your plan. This prefill places nothing.';
      if(p.entryType==='STOP_BREAKOUT') msg+='<div style="margin-top:4px;color:var(--amber)"><b>Breakout play:</b> the Place button stays locked until the preview quote is at/above the '+esc(fmtUsd(p.trigger))+' trigger and inside the '+esc(fmtUsd(p.entryLow))+'–'+esc(fmtUsd(p.entryHigh))+' zone. Do not chase above the zone.</div>';
      if(p.risk==='trade-warn') msg+='<div style="margin-top:4px;color:var(--red)"><b>Card warning:</b> this play was flagged as high risk on the strategy card — you can still prefill and review manually, but it is not a recommended setup.</div>';
      else if(p.risk==='trade-caution') msg+='<div style="margin-top:4px;color:var(--amber)"><b>Card caution:</b> review this setup extra carefully before approving.</div>';
      if(p.stop) msg+='<div style="margin-top:4px">Plan levels: stop '+esc(fmtUsd(p.stop))+' · T1 '+esc(fmtUsd(p.target1))+' · T2 '+esc(fmtUsd(p.target2))+(p.exitBy?(' · exit by '+esc(p.exitBy)):'')+'. Manual ticket orders are not automatically managed.</div>';
      msg+='</div>';
      note.innerHTML=msg;
    }
    if(!window.__prefillScrolled){
      window.__prefillScrolled=true;
      setTimeout(function(){ var e=document.getElementById('rh-prefill-panel')||document.getElementById('rh-sym'); if(e && e.scrollIntoView){ try{ e.scrollIntoView({block:'start'}); }catch(_e){ e.scrollIntoView(); } } }, 80);
    }
  }
  window.__applyTradePrefill=applyTradePrefill;
  function previewData(j){
    var root=null;
    if(j && j.preview && typeof j.preview==='object') root=j.preview;
    if((!root || !root.data) && j && j.preview_text){
      try{ var p=JSON.parse(j.preview_text); if(p && typeof p==='object') root=p; }catch(e){}
    }
    root=root||{};
    var d=(root.data && typeof root.data==='object')?root.data:root;
    return {root:root,data:d};
  }
  function findTradeQuote(j){
    var pd=previewData(j);
    var q=pd.data&&(pd.data.quote_data||pd.data.quote);
    if(q && typeof q==='object'){
      var v=q.last_trade_price||q.last_non_reg_trade_price||q.price;
      if(v!=null && v!=='' && isFinite(Number(v))) return Number(v);
    }
    function walk(o){
      if(!o||typeof o!=='object') return null;
      if(o.quote_data && typeof o.quote_data==='object'){
        var qv=o.quote_data.last_trade_price||o.quote_data.price;
        if(qv!=null && qv!=='' && isFinite(Number(qv))) return Number(qv);
      }
      if(o.quote && typeof o.quote==='object'){
        var qv2=o.quote.last_trade_price||o.quote.last_non_reg_trade_price||o.quote.price;
        if(qv2!=null && qv2!=='' && isFinite(Number(qv2))) return Number(qv2);
      }
      for(var k in o){ if(Object.prototype.hasOwnProperty.call(o,k)){ var r=walk(o[k]); if(r!=null) return r; } }
      return null;
    }
    var qv=walk(j&&j.preview);
    if(qv==null && j&&j.preview_text){ try{ qv=walk(JSON.parse(j.preview_text)); }catch(e){} }
    if(qv==null && j) qv=walk(j);
    return qv;
  }
  function previewQuoteText(j){
    var pd=previewData(j);
    var q=pd.data.quote_data||pd.data.quote||{};
    var parts=[];
    function add(lbl,v){ if(v!=null && v!=='' && isFinite(Number(v))) parts.push(lbl+' '+fmtUsd(Number(v))); }
    add('Last',q.last_trade_price); add('Bid',q.bid_price); add('Ask',q.ask_price); add('Prev close',q.previous_close);
    return parts.join(' · ');
  }
  function brokerAlertSummary(j){
    var pd=previewData(j);
    var checks=pd.data.order_checks;
    if(!checks || typeof checks!=='object') return {has:false,text:'',items:[],raw:null};
    var keys=Object.keys(checks).filter(function(k){ return checks[k]!==null && checks[k]!==undefined && checks[k]!==''; });
    if(!keys.length) return {has:false,text:'',items:[],raw:null};
    var alertType=checks.alertType||'BROKER_ALERT';
    var human=String(alertType).replace(/_/g,' ');
    var lines=[];
    if(alertType==='EQUITY_NOT_ENOUGH_BP'){
      var det=checks.equityNotEnoughBpAlertDetails||{};
      var dep=det.depositAmount||{};
      var depTxt=(dep.amount!=null)?fmtUsd(Number(dep.amount), dep.currency||'USD'):'';
      lines.push('Not enough buying power for this order'+(depTxt?(' — Robinhood estimates a deposit of '+depTxt+' is needed'):'')+'.');
    } else {
      lines.push('Robinhood flagged this order: '+human+'.');
    }
    var items=[{type:String(alertType),human:human,lines:lines}];
    var text=items.map(function(it){ return it.type+': '+it.lines.join(' '); }).join(' | ');
    return {has:true,text:text,items:items,raw:checks};
  }
  window.rhOrderPayload=function(){
    var sym=(document.getElementById('rh-sym')||{}).value||''; sym=sym.trim().toUpperCase();
    var side=(document.getElementById('rh-side')||{}).value||'buy';
    var type=(document.getElementById('rh-type')||{}).value||'limit';
    var qty=((document.getElementById('rh-qty')||{}).value||'').trim();
    var limit=((document.getElementById('rh-limit')||{}).value||'').trim();
    var tif=(document.getElementById('rh-tif')||{}).value||'gfd';
    if(!sym) throw new Error('Enter a symbol.');
    if(!qty) throw new Error('Enter a share quantity.');
    var o={symbol:sym,side:side,type:type,quantity:qty,time_in_force:tif};
    if(type==='limit'){ if(!limit) throw new Error('Enter a limit price.'); o.limit_price=limit; }
    return o;
  };
  window.rhTradeMsg=function(msg,ok){ __rhTradeMsg=msg||''; __rhTradeMsgOk=!!ok; };
  window.rhToggleManager=async function(){
    var t=__trade||{}; var target=!t.active; var payload={active:target};
    if(target && t.require_approval===false){
      if(!confirm('Require my approval is OFF. Turning the AI Stock Manager ON means it may submit orders WITHOUT asking you in this app (orders still wait in Robinhood if Robinhood approval is ON). Continue?')) return;
      payload.confirm='ALLOW_UNATTENDED';
    }
    try{ var j=await postJson('/api/trading/toggle',payload); var c=j.cancelled_orders||{}; var cinfo=(!j.active && c.attempted)?(' Cancel requested for '+(c.cancelled||0)+'/'+c.attempted+' open manager order(s).'):''; window.rhTradeMsg('AI Stock Manager '+(j.active?'ON':'OFF')+'.'+cinfo,true); await loadAll(true); }
    catch(e){ window.rhTradeMsg('Could not change AI Stock Manager switch: '+e.message,false); await loadAll(true); }
  };
  window.rhToggleApproval=async function(){
    var t=__trade||{}; var target=!(t.require_approval!==false); var payload={require_approval:target};
    if(!target){
      if(!confirm('Turn Require my approval OFF?\n\nWhen OFF, the AI Stock Manager can submit orders WITHOUT asking you in this app. If Robinhood human approval is also OFF, orders can execute immediately with real money. This is autonomous trading. Continue?')) return;
      payload.confirm='ALLOW_UNATTENDED';
    }
    try{ var j=await postJson('/api/trading/approval',payload); window.rhTradeMsg('Require my approval '+(j.require_approval?'ON':'OFF')+'.',true); await loadAll(true); }
    catch(e){ window.rhTradeMsg('Could not change approval switch: '+e.message,false); await loadAll(true); }
  };
  window.rhManagerTick=async function(){
    var b=document.getElementById('rh-tick-btn'); if(b){ b.disabled=true; b.textContent='Checking…'; }
    try{ var j=await postJson('/api/trading/manager/tick',{}); var s=j.summary||{}; var note=s.note||j.note||'done'; var extra=(s.created!=null)?(' · candidates '+s.candidates+' · new '+s.created+' · submitted '+s.submitted+(s.pending?(' · pending '+s.pending):'')):''; if(s.exits&&(s.exits.queued||s.exits.submitted)) extra+=' · exits queued '+s.exits.queued+' submitted '+s.exits.submitted; window.rhTradeMsg('Manager check: '+note+extra,true); await loadAll(true); }
    catch(e){ window.rhTradeMsg('Manager check failed: '+e.message,false); await loadAll(true); }
  };
  window.rhProposal=async function(id,approve){
    if(approve){
      if(!confirm('Approve this proposal and submit the order to Robinhood?\n\nOrder: '+id+'\nRobinhood human approval must be ON so the order waits for your approval in the Robinhood app.')) return;
      try{ var j=await postJson('/api/trading/proposals/approve',{id:id,confirm:'APPROVE'}); window.rhTradeMsg('Approved and submitted ('+(j.proposal&&j.proposal.ref_id||'')+'). '+(j.result&&j.result.note||''),true); await loadAll(true); }
      catch(e){ window.rhTradeMsg('Proposal not submitted: '+e.message,false); await loadAll(true); }
    } else {
      if(!confirm('Decline this proposal? Nothing will be sent to Robinhood.')) return;
      try{ await postJson('/api/trading/proposals/decline',{id:id,confirm:'DECLINE'}); window.rhTradeMsg('Proposal declined; nothing sent.',true); await loadAll(true); }
      catch(e){ window.rhTradeMsg('Could not decline: '+e.message,false); await loadAll(true); }
    }
  };
  window.rhPreviewOrder=function(){
    var area=document.getElementById('rh-preview-area'); if(area) area.innerHTML='<p class="key-hint">Previewing with Robinhood…</p>';
    var o; try{ o=window.rhOrderPayload(); }catch(e){ if(area) area.innerHTML='<div class="banner amber">'+esc(e.message)+'</div>'; return; }
    var payload={}; Object.keys(o).forEach(function(k){ payload[k]=o[k]; });
    var ticket=JSON.stringify(o);
    if(window.__rhPreview && window.__rhPreview._ticket===ticket && window.__rhPreview.ref_id){ payload.ref_id=window.__rhPreview.ref_id; }
    postJson('/api/trading/preview',payload).then(function(j){
      j._ticket=ticket;
      window.__rhPreview=j;
      var t=__trade||{}; var can=!!t.can_trade;
      var pd=previewData(j); var pdata=pd.data||{};
      var alert=brokerAlertSummary(j);
      var quote=findTradeQuote(j);
      var p=__prefill; var blocked=false; var breakoutMsg='';
      if(p && p.entryType==='STOP_BREAKOUT' && p.trigger>0){
        if(quote==null){ breakoutMsg='<div class="banner amber" style="margin-top:6px"><b>Breakout check:</b> live quote was not returned in this preview — verify the price is at or above '+esc(fmtUsd(p.trigger))+' before placing.</div>'; }
        else if(quote < p.trigger){ blocked=true; breakoutMsg='<div class="banner red" style="margin-top:6px"><b>Breakout not triggered:</b> preview quote '+esc(fmtUsd(quote))+' is below the '+esc(fmtUsd(p.trigger))+' trigger. Do not place a limit below the trigger — wait for strength.</div>'; }
        else if(p.entryHigh>0 && quote > p.entryHigh){ blocked=true; breakoutMsg='<div class="banner red" style="margin-top:6px"><b>Above the entry zone:</b> preview quote '+esc(fmtUsd(quote))+' is above '+esc(fmtUsd(p.entryHigh))+'. Do not chase.</div>'; }
        else { breakoutMsg='<div class="banner green" style="margin-top:6px"><b>Breakout trigger met:</b> preview quote '+esc(fmtUsd(quote))+' is inside the entry zone.</div>'; }
      }
      var order=j.order||{};
      var sideStr=String(order.side||o.side||'').toLowerCase();
      var typeStr=String(order.type||o.type||'limit').toLowerCase();
      var limitRaw=order.limit_price!=null?order.limit_price:o.limit_price;
      var limitNum=Number(limitRaw);
      var hasLimit=(limitRaw!=null && limitRaw!=='' && isFinite(limitNum));
      function kv(k,v){ return '<div class="rh-preview-kv"><span>'+esc(k)+'</span><b>'+esc(v)+'</b></div>'; }
      var html='<div class="rh-preview-card">';
      html+='<div class="rh-preview-head"><b>Preview only — nothing placed.</b><span class="rh-badge '+(alert.has?'warn':'ok')+'">'+(alert.has?'Broker alert':'Awaiting your approval')+'</span></div>';
      html+='<div class="rh-preview-grid">'+kv('Symbol',String(order.symbol||o.symbol||'—').toUpperCase())+kv('Side',sideStr==='sell'?'Sell':'Buy')+kv('Type',typeStr==='market'?'Market':'Limit')+kv('Quantity',String(order.quantity||o.quantity||'—'))+kv('Limit price',hasLimit?fmtUsd(limitNum):'Market')+kv('Time in force',String(order.time_in_force||o.time_in_force||'gfd').toUpperCase())+'</div>';
      html+='<div class="rh-cov-meta">Ref '+esc(j.ref_id||'—')+(order.account_mask?(' · account '+esc(order.account_mask)):'')+'</div>';
      var qtxt=previewQuoteText(j);
      var disclosure=pdata.market_data_disclosure||pd.root.market_data_disclosure||'';
      if(qtxt || disclosure){
        html+='<div class="rh-preview-quote"><b>Quote:</b> '+esc(qtxt||'—')+'</div>';
        if(disclosure) html+='<div class="rh-cov-meta" style="margin:2px 0 4px">'+esc(disclosure)+'</div>';
      }
      if(typeStr==='limit' && hasLimit){
        var qd=pdata.quote_data||pdata.quote||{};
        var refPrice=Number(sideStr==='sell'?(qd.bid_price||qd.last_trade_price):(qd.ask_price||qd.last_trade_price));
        if(isFinite(refPrice) && refPrice>0){
          var diff=limitNum-refPrice; var pct=(diff/refPrice)*100;
          var dirTxt=diff===0?'at':(diff>0?'above':'below');
          var sideRef=sideStr==='sell'?'bid':'ask';
          var marketable=(sideStr==='sell' && limitNum<=refPrice) || (sideStr!=='sell' && limitNum>=refPrice);
          html+='<div class="rh-cov-meta">Limit '+esc(fmtUsd(limitNum))+' is '+esc(fmtUsd(Math.abs(diff)))+' ('+esc(Math.abs(pct).toFixed(2))+'%) '+esc(dirTxt)+' the '+esc(sideRef)+' '+esc(fmtUsd(refPrice))+(marketable?' — marketable, could fill immediately at the current quote.':' — resting until the market reaches the limit.')+'</div>';
        }
      }
      if(alert.has){
        html+='<div class="banner red" style="margin-top:8px"><b>Broker alert — review before approving</b>';
        alert.items.forEach(function(it){ html+='<div style="margin-top:3px"><b>'+esc(it.type)+'</b> — '+esc(it.lines.join(' '))+'</div>'; });
        html+='<details style="margin-top:5px"><summary>Alert details</summary><pre class="rh-result">'+esc(JSON.stringify(alert.raw,null,2))+'</pre></details></div>';
      }
      if(pdata.customer_approval_required){
        var reason=pdata.customer_approval_required_reason||'';
        var reasonTxt=reason==='account_setting'?'Your Robinhood account setting requires approval for this order.':(reason?String(reason).replace(/_/g,' '):'');
        html+='<div class="banner amber" style="margin-top:8px"><b>Robinhood approval required:</b> '+esc(reasonTxt)+' After you place it, the order waits in the Robinhood app for you to approve or decline.</div>';
      }
      if(breakoutMsg) html+=breakoutMsg;
      html+='<details style="margin-top:6px"><summary>Raw Robinhood preview response</summary><pre class="rh-result">'+esc(j.preview_text||JSON.stringify(j.preview||{},null,2))+'</pre></details>';
      if(can && !blocked){
        if(alert.has) html+='<div class="key-hint" style="color:var(--amber);margin:6px 0 0">Broker alert is present — your confirmation dialog will repeat it before submitting.</div>';
        html+='<div class="key-controls" style="margin-top:8px"><button type="button" class="rh-danger-btn" id="rh-place-btn" onclick="rhPlaceOrder()">Place order — I approve</button><span class="key-hint" style="margin:0">'+(t.require_approval===false?'Approval is OFF — this will submit immediately (Robinhood approval may still hold it).':'Submits to Robinhood where human approval then applies.')+'</span></div>';
      } else {
        var why=blocked?'blocked by the breakout/zone check above':(((t.reasons||[]).join(' · '))||'not ready');
        html+='<p class="key-hint" style="color:var(--amber)">Placing is disabled: '+esc(why)+'</p>';
      }
      html+='</div>';
      var a=document.getElementById('rh-preview-area'); if(a) a.innerHTML=html;
    }).catch(function(e){ var a=document.getElementById('rh-preview-area'); if(a) a.innerHTML='<div class="banner amber">'+esc(e.message)+'</div>'; });
  };
  window.rhPlaceOrder=async function(){
    var p=window.__rhPreview; if(!p||!p.order){ alert('Preview the order first.'); return; }
    var o=p.order; var t=__trade||{};
    var alert=brokerAlertSummary(p); var pdata=previewData(p).data||{};
    var msg='PLACE ORDER?\n\n'+o.side.toUpperCase()+' '+o.quantity+' '+o.symbol+' ('+o.type+(o.limit_price?(' @ $'+o.limit_price):'')+', '+o.time_in_force+')\nAccount: '+o.account+' '+o.account_mask;
    if(alert.has) msg+='\n\nBROKER ALERT: '+alert.text+'\nReview this alert before approving.';
    if(pdata.customer_approval_required) msg+='\n\nRobinhood approval required'+(pdata.customer_approval_required_reason?(' ('+String(pdata.customer_approval_required_reason).replace(/_/g,' ')+')'):'')+'.';
    msg+='\n\n'+(t.require_approval===false?'Require my approval is OFF — this submits without asking you here.':'Robinhood human approval is required, so you will confirm/deny in the Robinhood app.')+'\n\nClick OK to approve and submit.';
    if(!confirm(msg)) return;
    var payload={symbol:o.symbol,side:o.side,type:o.type,quantity:o.quantity,time_in_force:o.time_in_force,confirm:'APPROVE'}; if(o.limit_price) payload.limit_price=o.limit_price; if(p.ref_id) payload.ref_id=p.ref_id;
    try{ var j=await postJson('/api/trading/place',payload); window.rhTradeMsg('Order submitted ('+(j.ref_id||'')+'). '+((j.result_text||'').slice(0,300))+' '+(j.note||''),true); window.__rhPreview=null; if(__prefill){ __prefill=null; window.__tradePrefill=null; try{ if(window.history&&history.replaceState) history.replaceState(null,'',location.pathname); }catch(_e){} } await loadAll(true); }
    catch(e){ window.rhTradeMsg('Order issue: '+e.message,false); await loadAll(true); }
  };
  window.rhCancelOrder=async function(){
    var id=((document.getElementById('rh-cancel-id')||{}).value||'').trim(); if(!id){ alert('Enter an order ID to cancel.'); return; }
    if(!confirm('Cancel order '+id+'?\n\nThis sends cancel_equity_order to Robinhood.')) return;
    try{ var j=await postJson('/api/trading/cancel',{order_id:id,confirm:'APPROVE'}); window.rhTradeMsg('Cancel sent for '+id+'. '+((j.result_text||'').slice(0,240)),true); await loadAll(true); }
    catch(e){ window.rhTradeMsg('Cancel failed: '+e.message,false); await loadAll(true); }
  };
  window.rhToggleToolsInfo=function(){ var c=document.getElementById('rh-tools-info'); if(!c) return; c.hidden=!c.hidden; var b=document.getElementById('rh-info-btn'); if(b) b.setAttribute('aria-expanded', c.hidden?'false':'true'); };
  window.rhFilterCatalog=function(){ renderCatalog(); };
  function renderCatalog(){
    var box=document.getElementById('rh-tool-catalog'); if(!box) return;
    var tools=((__data||{}).app_connection||{}).tools||[];
    var q=((document.getElementById('rh-tool-search')||{}).value||'').trim().toLowerCase();
    var f=((document.getElementById('rh-tool-filter')||{}).value||'all');
    var shown=0; var html='';
    tools.forEach(function(t,idx){
      if(f==='read' && !t.read_only) return;
      if(f==='write' && t.read_only) return;
      if(q && (t.name+' '+(t.description||'')).toLowerCase().indexOf(q)<0) return;
      shown++;
      var desc=esc(t.description||'No description supplied.');
      var short=esc((t.description||'').slice(0,130));
      if(t.read_only){
        var req=((t.input_schema||{}).required||[]);
        var reqTxt=req.length?('<p class="key-hint" style="margin:4px 0 0">Required: '+req.map(function(r){return '<code>'+esc(r)+'</code>';}).join(' ')+'</p>'):'';
        html+='<details class="rh-tool"><summary class="rh-tool-title"><span class="rh-tool-code">'+esc(t.name)+'</span><span class="rh-status ok">read-only</span><span class="key-hint" style="margin:0">'+short+'</span></summary>';
        html+='<p class="key-hint">'+desc+'</p>'+reqTxt;
        html+='<div class="key-controls" style="margin-top:6px"><label class="srlabel" for="rh-targs-'+idx+'">Arguments JSON for '+esc(t.name)+'</label><input class="key-input" style="flex:1;min-width:200px" type="text" id="rh-targs-'+idx+'" placeholder=\'Arguments JSON — leave blank for {}\' spellcheck="false" autocomplete="off"><button type="button" onclick="rhCallTool('+idx+')">Run</button></div>';
        html+='<div class="ktest" id="rh-tout-'+idx+'"></div></details>';
      } else {
        var ord=(t.name==='place_equity_order'||t.name==='cancel_equity_order'||t.name==='review_equity_order');
        html+='<details class="rh-tool"><summary class="rh-tool-title"><span class="rh-tool-code">'+esc(t.name)+'</span><span class="rh-status warn">'+(ord?'write — approval-gated in panel':'write — refused here')+'</span><span class="key-hint" style="margin:0">'+short+'</span></summary>';
        var gate=ord?'Equity order tools are reachable only through the approval-gated trading panel above (manager switch + explicit approval + Robinhood human approval for placement; exits follow the same switch/approval rules).':'investor-mcp refuses to call this tool; use the Robinhood app or an official Trading MCP client with explicit approval.';
        html+='<p class="key-hint">'+desc+'</p><p class="key-hint">'+gate+'</p></details>';
      }
    });
    var c=document.getElementById('rh-tool-count'); if(c) c.textContent=shown+' of '+tools.length+' tools shown';
    box.innerHTML=html||'<div class="rh-empty">No tools match that search.</div>';
  }
  function renderAccounts(o){
    var accounts=o.accounts||[];
    if(o.accounts_error){ return '<div class="banner red"><b>Could not read your Robinhood accounts:</b> '+esc(o.accounts_error)+'</div>'; }
    if(!accounts.length){ return '<div class="rh-empty">Signed in, but no accounts were returned by the Robinhood MCP.</div>'; }
    var html='<div class="rh-account-grid">';
    accounts.forEach(function(a){
      var p=a.portfolio||{}; var cur=p.currency||'USD';
      html+='<div class="rh-acct"><h3>'+esc(a.nickname||a.brokerage_account_type||'Robinhood account');
      if(a.is_default) html+=' <span class="rh-badge blue">Default</span>';
      if(a.agentic_allowed) html+=' <span class="rh-badge ok">Agentic / MCP</span>';
      html+=' <span class="rh-badge">'+esc(a.type||'brokerage')+'</span></h3>';
      html+='<div class="rh-mask">Account '+esc(a.account_mask||'••••')+' · '+esc(a.state||'')+'</div>';
      html+='<div class="rh-big">'+esc(fmtUsd(p.total_value,cur))+'</div><div class="rh-mask">Portfolio value</div>';
      html+='<div class="rh-kv">';
      html+='<div><span>Cash</span><b>'+esc(fmtUsd(p.cash,cur))+'</b></div>';
      html+='<div><span>Buying power</span><b>'+esc(fmtUsd(p.buying_power,cur))+'</b></div>';
      html+='<div><span>Equity value</span><b>'+esc(fmtUsd(p.equity_value,cur))+'</b></div>';
      if(p.options_value>0) html+='<div><span>Options</span><b>'+esc(fmtUsd(p.options_value,cur))+'</b></div>';
      if(p.crypto_value>0) html+='<div><span>Crypto</span><b>'+esc(fmtUsd(p.crypto_value,cur))+'</b></div>';
      html+='<div><span>Equity positions</span><b>'+esc((a.positions||[]).length)+'</b></div>';
      html+='</div>';
      html+='<div class="rh-approval">';
      if(a.human_must_approve_trades===true) html+='<span class="rh-status ok">Human approval required: ON</span>';
      else if(a.human_must_approve_trades===false) html+='<span class="rh-status warn">Human approval required: OFF — change in the Robinhood app</span>';
      else if(a.agentic_allowed) html+='<span class="rh-status warn">Approval setting unavailable</span>';
      else html+='<span class="rh-status">Approval setting: n/a (not an agentic account)</span>';
      if(a.pending_approvals_count!=null) html+='<span>Pending approvals: <b>'+esc(a.pending_approvals_count)+'</b></span>';
      html+='<span class="rh-mask">Read-only via Robinhood MCP</span></div>';
      if(a.pending_approval_titles && a.pending_approval_titles.length){ html+='<div class="rh-cov-meta" style="margin-top:5px">Pending: '+a.pending_approval_titles.map(esc).join(' · ')+'</div>'; }
      if(a.warnings && a.warnings.length){ html+='<div class="rh-cov-meta" style="margin-top:5px;color:var(--amber)">'+a.warnings.map(esc).join(' · ')+'</div>'; }
      html+='</div>';
    });
    html+='</div>';
    return html;
  }
  function renderPositions(o){
    var pos=o.positions||[];
    if(!pos.length) return '<div class="rh-empty">No open equity positions across your connected accounts. (Options, crypto and tax-lot details are available through the read-only MCP tools below.)</div>';
    var h='<table class="rh-overview-table"><thead><tr><th>Account</th><th>Symbol</th><th>Qty</th><th>Avg cost</th><th>Last</th><th>Market value</th><th>Unrealized P&amp;L</th></tr></thead><tbody>';
    pos.forEach(function(p){
      var cls=(p.unrealized_pnl!=null && p.unrealized_pnl<0)?'rh-neg':'rh-pos';
      h+='<tr><td>'+esc(p.account_label||p.account_mask||'')+'</td><td><b>'+esc(p.symbol)+'</b></td><td>'+esc(fmtNum(p.quantity,4))+'</td><td>'+esc(fmtUsd(p.average_buy_price))+'</td><td>'+esc(fmtUsd(p.last_price))+'</td><td>'+esc(fmtUsd(p.market_value))+'</td><td class="'+cls+'">'+(p.unrealized_pnl==null?'—':esc(fmtUsd(p.unrealized_pnl))+' ('+esc(fmtPct(p.unrealized_pnl_pct))+')')+'</td></tr>';
    });
    return h+'</tbody></table>';
  }
  function renderCoverage(o){
    var cov=o.coverage||{}; var cats=cov.categories||[]; var nm=o.not_managed||[];
    var html='<div class="rh-cov-grid">';
    html+='<div class="rh-cov-card"><div class="rh-info-row"><h3>✅ What the Robinhood MCP manages</h3><button type="button" class="rh-info-btn" id="rh-info-btn" aria-expanded="false" aria-controls="rh-tools-info" onclick="rhToggleToolsInfo()">ⓘ What are these tools?</button></div><p class="rh-sec-sub" style="margin-bottom:0">Official Trading MCP tool surface: <b>'+(cov.total_tools||0)+'</b> tools = <b>'+(cov.read_only_tools||0)+'</b> read-only + <b>'+(cov.write_tools||0)+'</b> write. These are <b>tool names, not buttons</b> — nothing runs just because it is listed here. Read-only tools can be run only from the <b>Robinhood MCP tool catalog</b> below; <b>equity review/place/cancel</b> is approval-gated in the trading panel above (switch + your approval + Robinhood approval); all other write tools remain listed only and refused.</p>';
    html+='<div id="rh-tools-info" class="rh-info-card" hidden><b>These are MCP tool names, not order buttons.</b> They come from the official Robinhood Trading MCP catalog; seeing a chip here does not execute it.<ul><li><b>Read-only</b> — lookups such as positions, quotes and accounts. To run one, scroll to the <b>Robinhood MCP tool catalog</b> below, expand that tool, paste JSON arguments and click <b>Run</b>.</li><li><b>Equity order tools</b> (<code>review_equity_order</code>, <code>place_equity_order</code>, <code>cancel_equity_order</code>) — reachable only through the approval-gated trading panel above (manager ON + your approval; Robinhood human approval ON while Require my approval is ON).</li><li><b>Other write tools</b> — listed for transparency only; investor-mcp refuses to call them. Use the Robinhood app.</li></ul></div>';
    if(!cats.length){ html+='<div class="rh-empty">Sign in and refresh tools to list the Robinhood MCP tool catalog.</div>'; }
    else{
      html+='<ul class="rh-cov-list">';
      cats.forEach(function(c){
        var names=(c.tools||[]).map(function(t){return t.name;});
        var shown=names.slice(0,8); var more=names.length-shown.length;
        var label=c.id==='trading'?(esc(c.count)+' write · equity orders approval-gated'):(c.runnable_in_app?esc(c.count)+' read-only · run in catalog below':esc(c.count)+' write · listed only — refused');
        var tip=c.runnable_in_app?'Read-only tool name (not a button). Run it from the Robinhood MCP tool catalog below.':'Tool name only — not called by this list.';
        html+='<li><b>'+esc(c.name)+'</b> <span class="rh-badge '+(c.runnable_in_app?'ok':'warn')+'" title="'+(c.runnable_in_app?'Read-only MCP tool; expand it in the catalog below to run it.':'MCP tool name, not a button.')+'">'+label+'</span>';
        html+='<div class="rh-cov-tools">'+shown.map(function(n){return '<code title="'+tip+'">'+esc(n)+'</code>';}).join('')+(more>0?'<code>+' + more + ' more</code>':'')+'</div></li>';
      });
      html+='</ul>';
    }
    html+='</div>';
    html+='<div class="rh-cov-card"><h3>🧩 NOT managed by the Robinhood MCP</h3><p class="rh-sec-sub" style="margin-bottom:0">These are local to investor-mcp, handled by Robinhood directly, or deliberately never done by this app.</p><ul class="rh-cov-list">';
    nm.forEach(function(x){
      html+='<li><b>'+esc(x.area)+'</b><div class="rh-cov-meta">→ '+esc(x.by)+'</div><div style="margin-top:2px">'+esc(x.detail)+'</div>';
      if(x.route) html+='<div style="margin-top:3px"><a href="'+esc(x.route)+'" style="color:#7dd3fc;font-size:11px">Open '+esc(x.route)+' →</a></div>';
      html+='</li>';
    });
    html+='</ul></div></div>';
    return html;
  }
  function renderTradingLog(entries){
    if(!entries || !entries.length) return '<p class="key-hint">No trading activity yet.</p>';
    var h='<ul class="rh-log">';
    entries.slice().reverse().slice(0,10).forEach(function(e){
      var o=e.order||{}; var what=esc(e.action||'')+' '+(o.symbol?('· '+esc(o.symbol)+' '+esc(o.side||'')+' '+esc(o.quantity||'')+' @ '+esc(o.limit_price||'mkt')):'')+(e.active!=null?(' · '+(e.active?'ON':'OFF')):'')+(e.require_approval!=null?(' · approval '+(e.require_approval?'ON':'OFF')):'');
      var ok=e.ok!==false;
      h+='<li><span class="rh-mask">'+esc(String(e.ts||'').replace('T',' ').slice(0,19))+'</span> · <b>'+what+'</b>'+(ok?'':' · <span style="color:var(--red)">'+esc(e.error||'failed')+'</span>')+'</li>';
    });
    return h+'</ul>';
  }
  function renderProposals(t){
    var ps=t.proposals||[]; if(!ps.length) return '<p class="key-hint">No AI manager proposals yet. When a saved play has a GO verdict (grade A/B, LONG), is inside its ET entry window, and fits your real account and risk limits, it will appear here (or be submitted automatically only if Require my approval is OFF).</p>';
    var h='';
    ps.slice(0,8).forEach(function(p){
      var o=p.order||{}; var st=String(p.status||'');
      var cls=(st==='pending'||st==='submitting')?'pending':(st==='submitted'?'submitted':((st==='error'||st==='unknown_outcome')?'error':''));
      var badge=(st==='pending'||st==='submitting')?'warn':(st==='submitted'?'ok':((st==='error'||st==='unknown_outcome')?'warn':''));
      var isExit=(p.intent==='exit'||o.intent==='exit');
      h+='<div class="rh-proposal '+cls+'"><b>'+esc(o.symbol||'')+'</b> '+esc(o.side||'buy')+' '+esc(o.type||'limit')+' '+esc(o.quantity||'')+' @ '+esc(o.limit_price||'mkt')+' <span class="rh-badge">'+esc(isExit?('EXIT · '+(o.exit_kind||'')):(o.strategy_id||''))+'</span> <span class="rh-badge '+badge+'">'+esc(st)+'</span>';
      if(p.auto) h+=' <span class="rh-badge warn">auto</span>';
      if(isExit && o.exit_reason) h+='<div class="rh-cov-meta"><b>Exit:</b> '+esc(o.exit_reason)+'</div>';
      if(!isExit && o.stop) h+='<div class="rh-cov-meta">Stop '+esc(fmtUsd(o.stop))+' · T1 '+esc(fmtUsd(o.target_1))+' · T2 '+esc(fmtUsd(o.target_2))+' · exit by '+esc(o.exit_by||'—')+'</div>';
      if(o.headline) h+='<div class="rh-cov-meta">'+esc(o.headline)+'</div>';
      if(o.thesis) h+='<div class="rh-cov-meta">'+esc(String(o.thesis).slice(0,180))+'</div>';
      if(p.ref_id) h+='<div class="rh-cov-meta">ref: '+esc(p.ref_id)+'</div>';
      if(st==='unknown_outcome') h+='<div class="rh-cov-meta" style="color:var(--amber)">Outcome UNKNOWN — Robinhood may have accepted this order. Check Robinhood open orders/approvals before retrying; reuse the same ref_id.</div>';
      if(p.error) h+='<div class="rh-cov-meta" style="color:var(--red)">'+esc(p.error)+'</div>';
      if(p.result_text && st==='submitted') h+='<div class="rh-cov-meta" style="color:var(--green)">'+esc(String(p.result_text).slice(0,240))+'</div>';
      if(st==='pending') h+='<div class="key-controls" style="margin-top:6px"><button type="button" class="primary" onclick="rhProposal('+JSON.stringify(p.id)+',true)">'+(isExit?'Approve exit &amp; submit':'Approve &amp; submit')+'</button><button type="button" onclick="rhProposal('+JSON.stringify(p.id)+',false)">Decline</button></div>';
      h+='</div>';
    });
    return h;
  }
  function renderManagedPositions(t){
    var ps=t.managed_positions||[]; if(!ps.length) return '<p class="key-hint">No manager-managed positions yet. Submitted manager entries get an exit plan here (stop, target 1 half + breakeven stop, target 2, timed exit by 15:45 ET on exit_by). Sells only touch shares actually held.</p>';
    var h='';
    ps.slice(0,8).forEach(function(p){
      var st=String(p.status||'');
      h+='<div class="rh-proposal '+(st==='open'?'submitted':(st==='entry_unknown'?'pending':''))+'"><b>'+esc(p.symbol||'')+'</b> '+esc(fmtNum(p.qty_remaining,4))+' / '+esc(fmtNum(p.qty_ordered,4))+' sh <span class="rh-badge">'+esc(p.strategy_id||'')+'</span> <span class="rh-badge '+(st==='open'?'ok':'warn')+'">'+esc(st)+'</span>';
      h+='<div class="rh-cov-meta">Entry '+esc(fmtUsd(p.entry_price))+' · Stop '+esc(fmtUsd(p.stop))+(p.t1_done?' (moved to breakeven)':'')+' · T1 '+esc(fmtUsd(p.target_1))+' · T2 '+esc(fmtUsd(p.target_2))+' · exit by '+esc(p.exit_by||'—')+'</div>';
      if(p.skip_exit_sig) h+='<div class="rh-cov-meta" style="color:var(--amber)">Exit retry paused'+(p.last_declined_exit_at?' after decline':' after an error')+' — use the manual sell ticket if you want out sooner.</div>';
      if(p.last_exit_error) h+='<div class="rh-cov-meta" style="color:var(--red)">'+esc(String(p.last_exit_error).slice(0,180))+'</div>';
      h+='</div>';
    });
    return h;
  }
  function manualTicketHtml(){
    var h='<div class="rh-trade-box"><h3>Manual equity order</h3><div id="rh-prefill-note"></div><div class="rh-form-grid">';
    h+='<label for="rh-sym">Symbol<input id="rh-sym" placeholder="AAPL" autocomplete="off" spellcheck="false"></label>';
    h+='<label for="rh-side">Side<select id="rh-side"><option value="buy">Buy</option><option value="sell">Sell</option></select></label>';
    h+='<label for="rh-type">Order type<select id="rh-type" onchange="rhTicketType()"><option value="limit">Limit</option><option value="market">Market</option></select></label>';
    h+='<label for="rh-qty">Quantity (shares)<input id="rh-qty" inputmode="decimal" placeholder="1" autocomplete="off"></label>';
    h+='<label for="rh-limit">Limit price ($)<input id="rh-limit" inputmode="decimal" placeholder="required for limit" autocomplete="off"></label>';
    h+='<label for="rh-tif">Time in force<select id="rh-tif"><option value="gfd">Good for day (gfD)</option><option value="gtc">Good till cancelled (gtc)</option></select></label>';
    h+='</div><div class="key-controls" style="margin-top:8px"><button type="button" class="primary" id="rh-preview-btn" onclick="rhPreviewOrder()">Preview order</button><button type="button" onclick="rhClearTicket()">Clear</button><span class="key-hint" style="margin:0">Preview is a simulation (<code>review_equity_order</code>). Nothing is sent until you click approve.</span></div><div id="rh-preview-area"></div></div>';
    return h;
  }
  function renderTrading(){
    var t=__trade||{}; var active=!!t.active; var req=t.require_approval!==false; var approval=t.approval_required;
    var html='<h2 class="rh-sec-title" id="trading">AI stock manager &amp; orders — you are in control</h2><p class="rh-sec-sub">Two switches: turn the <b>AI Stock Manager</b> ON/OFF, and choose whether it must have <b>your approval</b>. Equity buys/sells only. Nothing operates unless you switch the manager ON; with Require my approval ON, manager proposals wait in this app for your Approve and Robinhood must also require human approval. With Require my approval OFF, the manager may submit without asking you here.</p>';
    var approvalNote = req
      ? 'Manager proposals wait for your Approve here. Robinhood human trade approval must be ON in the Robinhood app, so each order also waits for you there.'
      : '<b style="color:var(--red)">Autonomous mode:</b> the manager may submit orders WITHOUT asking you here. ' + (approval===true
          ? 'Robinhood human approval is still ON, so orders wait in the Robinhood app.'
          : (approval===false ? 'Robinhood human approval is OFF too — orders can execute immediately.' : ''));
    var rl=t.risk_limits||{}; var db=t.daily_budget||{};
    html+='<div class="banner" style="margin-top:8px"><b>Risk limits &amp; safety:</b> max '+esc(rl.max_single_position_pct!=null?rl.max_single_position_pct:10)+'% per position · max '+esc(rl.max_risk_per_trade_pct!=null?rl.max_risk_per_trade_pct:1)+'% risk per trade · max '+esc(rl.max_daily_deployed_pct!=null?rl.max_daily_deployed_pct:20)+'% new buys per day across all strategies · refuses to size trades if your Robinhood balance can\'t be read · grade A/B GO plays only · entries only inside the play\'s ET window · breakouts wait for the trigger quote. Today committed: '+esc(fmtUsd(db.committed||0))+(db.date?(' ('+esc(db.date)+')'):'')+'.</div>';
    html+='<div class="rh-switch-row">';
    html+='<div class="rh-switch '+(active?'on':'')+'"><button type="button" class="rh-toggle '+(active?'on':'')+'" id="rh-manager-toggle" aria-label="AI Stock Manager switch" aria-pressed="'+(active?'true':'false')+'" onclick="rhToggleManager()"></button><div><b>AI Stock Manager: '+(active?'ON':'OFF')+'</b><div class="rh-cov-meta">Default OFF. When ON, it checks today\'s saved grade A/B GO plays inside their ET windows, sizes from your real Robinhood balance within the risk limits, manages exits, and either queues proposals or submits according to the approval switch. Background check every 20s while the dashboard is open. Turning it OFF cancels orders it placed that are still open.</div></div></div>';
    html+='<div class="rh-switch '+(req?'on':'danger')+'"><button type="button" class="rh-toggle '+(req?'on':'danger')+'" id="rh-approval-toggle" aria-label="Require my approval switch" aria-pressed="'+(req?'true':'false')+'" onclick="rhToggleApproval()"></button><div><b>Require my approval: '+(req?'ON':'OFF')+'</b><div class="rh-cov-meta">'+approvalNote+'</div></div></div>';
    html+='</div>';
    if(t.reasons && t.reasons.length) html+='<div class="banner amber" style="margin-top:8px"><b>Not ready:</b> '+t.reasons.map(esc).join(' · ')+'</div>';
    if(t.warnings && t.warnings.length) html+='<div class="banner amber" style="margin-top:8px"><b>Warnings:</b> '+t.warnings.map(esc).join(' · ')+'</div>';
    html+='<div class="key-controls" style="margin-top:8px"><span class="rh-status '+(t.account?'ok':'warn')+'">'+esc(t.account?('MCP account '+t.account.label+' '+t.account.mask):'MCP account unavailable')+'</span>';
    html+='<span class="rh-status '+(approval===true?'ok':(approval===false?'warn':''))+'">Robinhood human approval: '+(approval===true?'ON':(approval===false?'OFF':(t.signed_in?'unknown':'not signed in')))+'</span>';
    html+='<span class="rh-status '+(active&&!req?'warn':'')+'">'+(active&&!req?'Autonomous mode':'Approval mode')+'</span>';
    if(t.pending_approvals_count!=null) html+='<span class="rh-status '+(t.pending_approvals_count?'warn':'')+'">Robinhood pending approvals: '+esc(t.pending_approvals_count)+'</span>';
    if(t.last_tick_at) html+='<span class="key-hint" style="margin:0">Manager last checked '+esc(String(t.last_tick_at).replace('T',' ').slice(0,19))+'</span>';
    html+='<button type="button" id="rh-tick-btn" onclick="rhManagerTick()">Run manager check now</button></div>';
    if(t.last_tick_summary && t.last_tick_summary.note) html+='<p class="key-hint">'+esc(t.last_tick_summary.note)+'</p>';
    if(__rhTradeMsg) html+='<div class="banner '+(__rhTradeMsgOk?'green':'amber')+'" style="margin-top:8px">'+esc(__rhTradeMsg)+'</div>';
    html+='<div class="rh-trade-box" style="margin-top:10px"><h3>Manager proposals &amp; actions'+(t.pending_proposals_count?(' · '+t.pending_proposals_count+' pending'):'')+'</h3>'+renderProposals(t)+'</div>';
    html+='<div class="rh-trade-box" style="margin-top:10px"><h3>Manager positions &amp; exit rules</h3>'+renderManagedPositions(t)+'</div>';
    var oos=t.open_orders||[];
    if(oos.length){
      html+='<div class="rh-trade-box" style="margin-top:10px"><h3>Orders placed from this app (latest refs)</h3>';
      oos.slice(0,8).forEach(function(o){
        var ost=String(o.status||'');
        var tone=(ost==='open'?'ok':(ost==='unknown_outcome'?'warn':''));
        html+='<div class="rh-proposal '+(ost==='unknown_outcome'?'pending':'')+'"><b>'+esc(o.symbol||'')+'</b> '+esc(o.side||'')+' '+esc(o.type||'')+' '+esc(o.quantity||'')+' <span class="rh-badge '+tone+'">'+esc(ost)+'</span>'+(o.managed?' <span class="rh-badge warn">manager</span>':'');
        html+='<div class="rh-cov-meta">ref: '+esc(o.ref_id||'—')+' · order id: '+esc(o.order_id||'—')+(o.placed_at?(' · '+esc(String(o.placed_at).replace('T',' ').slice(0,19))):'')+'</div>';
        if(ost==='unknown_outcome') html+='<div class="rh-cov-meta" style="color:var(--amber)">Outcome unknown — check Robinhood orders/approvals before retrying; reuse this ref: '+esc(o.ref_id||'')+'</div>';
        html+='</div>';
      });
      html+='</div>';
    }
    html+='<div class="rh-trade-grid">';
    html+=(__prefill ? '<div class="rh-trade-box"><h3>Manual equity order</h3><p class="key-hint">Your prefilled ticket is pinned at the top of this page. <a href=\'#rh-prefill-panel\' style="color:#7dd3fc">Jump to ticket ↑</a></p></div>' : manualTicketHtml());
    html+='<div class="rh-trade-box"><h3>Cancel open equity order</h3><div class="key-controls"><input class="key-input" id="rh-cancel-id" placeholder="Order ID (from get_equity_orders / Robinhood)" style="flex:1;min-width:150px"><button type="button" onclick="rhCancelOrder()">Cancel order</button></div><p class="key-hint">Allowed even while the AI Stock Manager is OFF (cancelling is risk-reducing); requires your explicit confirmation; sent via <code>cancel_equity_order</code>.</p>';
    html+='<h3 style="margin-top:10px">Recent trading activity</h3>'+renderTradingLog(t.recent_log||[]);
    html+='</div></div>';
    return html;
  }
  function renderPage(){
    var d=__data||{}, o=__overview||{}; var site=d.app_connection||{}; var probe=d.official_trading_mcp||{}; var probeOk=!!(probe.probe_ok&&probe.reachable);
    var root=document.getElementById('rh-page-root'); if(!root) return;
    if(site.signed_in){ setBox('regime-risk_on','Connected to Robinhood', site.auth_status||'Signed in'); }
    else if(probeOk){ setBox('regime-cautious','Not signed in', 'Endpoint reachable · sign in to view accounts'); }
    else { setBox('regime-risk_off','Not signed in', 'Endpoint unreachable'); }
    var cov=o.coverage||{}; var tools=site.tools||[];
    setChip('rh-chip-tools','<b>'+(cov.total_tools||tools.length)+'</b> MCP tools');
    setChip('rh-chip-ro','<b>'+(cov.read_only_tools||0)+'</b> read-only');
    setChip('rh-chip-wr','<b>'+(cov.write_tools||0)+'</b> trading / write');
    setChip('rh-chip-expiry', site.signed_in?'Token: <b>auto-refresh on</b>':'Token: <b>none</b>');
    var html='';
    if(!site.signed_in){
      var login=site.login||null; var waiting=!!(login && login.status==='waiting');
      html+='<div class="rh-signin-card"><h2>Connect Robinhood in this app</h2>';
      html+='<p>Public market data already powers every strategy without a login. To see your accounts and positions here — and to let investor-mcp read your Robinhood MCP tools — sign in with Robinhood\'s official OAuth page. Your password stays on Robinhood\'s site; tokens are stored owner-only on this computer.</p>';
      if(waiting){
        html+='<p><b>'+esc(login.message||'Waiting for approval in your browser…')+'</b></p>';
        if(login.auth_url) html+='<div class="code"><a href="'+esc(login.auth_url)+'" target="_blank" rel="noopener" style="color:#7dd3fc">Open Robinhood sign-in page ↗</a><button type="button" onclick="navigator.clipboard&&navigator.clipboard.writeText(this.getAttribute(\'data-copy\'))" data-copy="'+esc(login.auth_url)+'">Copy</button></div>';
        html+='<div class="key-controls" style="margin-top:8px"><button type="button" disabled>Waiting for approval in your browser…</button><span class="key-hint" style="margin:0">This page checks every 2 seconds and will load your accounts automatically.</span></div>';
      } else {
        html+='<div class="key-controls" style="margin-top:8px"><button type="button" class="rh-cta" id="rh-connect-btn" onclick="rhConnect()">Sign in with Robinhood</button><span class="key-hint" style="margin:0">OAuth 2.1 + PKCE · loopback callback on 127.0.0.1 · tokens stored 0600 locally.</span></div>';
        if(login && login.status==='error') html+='<p class="kmsg fail" style="margin-top:6px">Last sign-in failed: '+esc(login.message||'')+'</p>';
      }
      html+='</div>';
      html+='<h2 class="rh-sec-title">What the Robinhood MCP manages — and what it does not</h2><p class="rh-sec-sub">Even before signing in, here is the coverage map. Sign in above to list the live tool catalog and read your accounts.</p>';
      html+=renderCoverage(o);
      root.innerHTML=html; return;
    }
    // Signed in view.
    html+='<div class="key-controls" style="margin-top:4px"><button type="button" onclick="rhRefreshTools()">↻ Refresh tools</button><button type="button" onclick="rhLogout()">Sign out</button><span class="key-hint" style="margin:0">Connected via Robinhood Trading MCP · snapshot '+esc(o.generated_at_et||'')+(site.tools_fetched_at?(' · tools listed '+esc(site.tools_fetched_at)):'')+'</span></div>';
    if(__prefill){
      var pr=(__prefill.risk==='trade-warn'?'red':(__prefill.risk==='trade-caution'?'amber':'green'));
      var prlbl=(__prefill.risk==='trade-warn'?'Warning':(__prefill.risk==='trade-caution'?'Caution':'Prefilled ticket'));
      html+='<div id="rh-prefill-panel" style="margin-top:10px"><div class="banner '+pr+'" style="margin:0 0 8px"><b>'+prlbl+': order ticket prefilled for '+esc(__prefill.symbol)+'</b> from '+esc(__prefill.sourceLabel)+(__prefill.playId?(' · '+esc(__prefill.playId)):'')+'. Check the fields below, click <b>Preview order</b>, then <b>Place order — I approve</b> only if it still fits your plan. Nothing has been sent.</div>'+manualTicketHtml()+'</div>';
    }
    if(o.warnings && o.warnings.length){ html+='<div class="banner amber" style="margin-top:10px"><b>Partial data:</b> '+o.warnings.map(esc).join(' · ')+'</div>'; }
    html+='<h2 class="rh-sec-title">Accounts &amp; balances</h2><p class="rh-sec-sub">Read-only snapshot from the Robinhood MCP (`get_accounts`, `get_portfolio`, `get_equity_positions`, approval tools). Equity orders are handled by the approval-gated AI Stock Manager panel below. Account numbers are masked.</p>';
    html+=renderAccounts(o);
    html+='<h2 class="rh-sec-title">Open equity positions</h2><p class="rh-sec-sub">Shares held in your connected accounts, marked with real-time Robinhood MCP quotes when available.</p>';
    html+=renderPositions(o);
    html+=renderTrading();
    html+='<h2 class="rh-sec-title">What the Robinhood MCP manages — and what it does not</h2><p class="rh-sec-sub">Official Robinhood Trading MCP surface vs everything investor-mcp keeps local. Read-only tools below can be run right in this app. Equity review/place/cancel are reachable only through the approval-gated trading panel above; all other write tools are never called here and are refused.</p>';
    html+=renderCoverage(o);
    html+='<h2 class="rh-sec-title">Robinhood MCP tool catalog</h2><p class="rh-sec-sub">All '+tools.length+' tools returned by `tools/list`. Read-only tools have a JSON arguments box and Run button; equity order tools are approval-gated in the trading panel above; other write tools are listed for transparency and refused.</p>';
    html+='<div class="rh-toolbar"><input type="search" id="rh-tool-search" placeholder="Search tools (e.g. positions, quotes, order, watchlist)…" oninput="rhFilterCatalog()" autocomplete="off"><select id="rh-tool-filter" onchange="rhFilterCatalog()"><option value="all">All tools</option><option value="read">Read-only (run in catalog)</option><option value="write">Write tools (equity orders gated; others refused)</option></select><span class="key-hint" id="rh-tool-count" style="margin:0"></span></div>';
    html+='<div class="rh-catalog" id="rh-tool-catalog"></div>';
    root.innerHTML=html;
    renderCatalog();
    applyTradePrefill();
  }
  async function loadAll(quiet){
    var root=document.getElementById('rh-page-root');
    if(!quiet && root) root.innerHTML='<div class="rh-empty">Loading your Robinhood connection and accounts…</div>';
    var btn=document.getElementById('rh-refresh-btn'); if(btn && !quiet){ btn.disabled=true; }
    try{
      var res=await Promise.all([getJson('/api/robinhood'), getJson('/api/robinhood/overview'), getJson('/api/trading/status')]);
      __data=res[0]; __overview=res[1]; __trade=res[2];
      renderPage(); managePoll();
    }catch(e){
      if(root) root.innerHTML='<div class="banner red"><b>Could not load the Robinhood screen:</b> '+esc(e.message)+'</div>';
    }finally{ if(btn) btn.disabled=false; }
  }
  function managePoll(){
    if(__timer){ clearInterval(__timer); __timer=null; }
    var site=(__data||{}).app_connection||{}; var login=site.login;
    if(login && login.status==='waiting' && !site.signed_in){ __timer=setInterval(function(){ loadAll(true); },2000); }
  }
  loadAll(false);
})();
</script></body></html>
"#);
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(n: usize) -> Value {
        let plays: Vec<Value> = (0..n).map(|i| json!({"id": format!("p{i}")})).collect();
        json!({"plays": plays})
    }

    fn review(prices: &[Option<f64>]) -> Value {
        let rows: Vec<Value> = prices
            .iter()
            .map(|p| match p {
                Some(x) => json!({"current_price": x, "status": "IN_SCHEDULE"}),
                None => json!({"current_price": null, "status": "UNKNOWN"}),
            })
            .collect();
        json!({"plays": rows})
    }

    #[test]
    fn header_status_dots_change_with_live_connection_and_models() {
        // Live status: all priced = green, some = yellow, none = red.
        let g = HeaderStatus::base(&page(3), &review(&[Some(1.0), Some(2.0), Some(3.0)]));
        assert_eq!(g.live.tone, "green");
        let y = HeaderStatus::base(&page(3), &review(&[Some(1.0), None, None]));
        assert_eq!(y.live.tone, "yellow");
        let r = HeaderStatus::base(&page(3), &review(&[None, None, None]));
        assert_eq!(r.live.tone, "red");
        assert_eq!(
            HeaderStatus::base(&page(0), &review(&[])).live.tone,
            "yellow"
        );

        // Robinhood: connected = green, partial/issue = yellow, not connected = red.
        let rh_green = g
            .clone()
            .robinhood(true, 88, false, "Signed in · token expires in 60m");
        assert_eq!(rh_green.robinhood.tone, "green");
        assert!(rh_green.robinhood.label.contains("Connected"));
        let rh_tools = g.clone().robinhood(true, 0, false, "Signed in");
        assert_eq!(rh_tools.robinhood.tone, "yellow");
        let rh_wait = g.clone().robinhood(false, 0, true, "Not signed in");
        assert_eq!(rh_wait.robinhood.tone, "yellow");
        assert!(rh_wait.robinhood.label.contains("Sign-in pending"));
        let rh_expired =
            g.clone()
                .robinhood(true, 8, false, "Signed in · token expired, will refresh");
        assert_eq!(rh_expired.robinhood.tone, "yellow");
        let rh_red = g.clone().robinhood(false, 0, false, "Not signed in");
        assert_eq!(rh_red.robinhood.tone, "red");
        assert_eq!(rh_red.robinhood.label, "Connect Robinhood");

        // Models: all ready = green, partial = yellow, none = red.
        let m4 = g.clone().models(4, 4);
        assert_eq!(m4.models.tone, "green");
        assert_eq!(m4.models.label, "(4/4 ready)");
        let m2 = g.clone().models(2, 4);
        assert_eq!(m2.models.tone, "yellow");
        assert_eq!(m2.models.label, "(2/4 ready)");
        let m0 = g.models(0, 4);
        assert_eq!(m0.models.tone, "red");
        assert_eq!(m0.models.label, "(0/4 ready)");
    }

    #[test]
    fn embedded_dashboard_scripts_parse_when_node_is_available() {
        // A JS syntax slip in an inline script previously left /robinhood
        // stuck on its loading placeholder. Check generated scripts with
        // `node --check` when Node is installed (it is on CI runners).
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .map(|o| !o.status.success())
            .unwrap_or(true)
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let pb = page(1);
        let rv = json!({"plays": [{"current_price": 10.0, "status": "IN_SCHEDULE"}]});
        let links = dashboard_links();
        let opts = PageOptions {
            dashboard: true,
            badge: "7 PLAYS",
            h1_html: "Test",
            lede: "Test lede",
            nav_active: "seven_plays",
            links: Some(&links),
            performance: None,
            status: None,
        };
        let pages = [
            ("robinhood", render_robinhood_page(true)),
            ("strategy", render_strategy_page(&pb, &rv, None, &opts)),
        ];
        for (name, html) in pages {
            let script = html
                .rsplit_once("<script>")
                .and_then(|(_, rest)| rest.split_once("</script>"))
                .map(|(js, _)| js)
                .unwrap_or_else(|| panic!("{name} page has no inline script"));
            let path = dir.path().join(format!("{name}.js"));
            std::fs::write(&path, script).unwrap();
            let out = std::process::Command::new("node")
                .arg("--check")
                .arg(&path)
                .output()
                .expect("run node --check");
            assert!(
                out.status.success(),
                "{name} inline JS syntax error:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn render_strategy_page_embeds_status_dots_and_update_hooks() {
        let pb = page(1);
        let rv = json!({"plays": [{"current_price": 10.0, "status": "IN_SCHEDULE"}]});
        let links = dashboard_links();
        let status = HeaderStatus::base(&pb, &rv)
            .robinhood(true, 88, false, "Signed in · token expires in 60m")
            .models(4, 4);
        let opts = PageOptions {
            dashboard: true,
            badge: "7 PLAYS",
            h1_html: "Test",
            lede: "Test lede",
            nav_active: "seven_plays",
            links: Some(&links),
            performance: None,
            status: Some(&status),
        };
        let html = render_strategy_page(&pb, &rv, None, &opts);
        assert!(html.contains("id=\"live-dot\" class=\"sdot sdot-green\""));
        assert!(html.contains("id=\"rh-dot\" class=\"sdot sdot-green\""));
        assert!(html.contains("Robinhood · Connected"));
        assert!(html.contains("id=\"keys-dot\" class=\"sdot sdot-green\""));
        assert!(html.contains("(4/4 ready)"));
        assert!(html.contains("updateRobinhoodDot"));
        assert!(html.contains("loadHeaderRobinhood"));
        assert!(html.contains("updateModelsDot"));
        // Static mode never shows dashboard controls/dots or the live trade prefill.
        let static_opts = PageOptions {
            dashboard: false,
            badge: "7 PLAYS",
            h1_html: "Test",
            lede: "Test lede",
            nav_active: "seven_plays",
            links: None,
            performance: None,
            status: None,
        };
        let plain = render_strategy_page(&pb, &rv, None, &static_opts);
        assert!(!plain.contains("id=\"rh-dot\""));
        assert!(!plain.contains("id=\"keys-dot\""));
    }

    #[test]
    fn trade_button_prefills_robinhood_ticket_for_dashboard_only() {
        let pb = json!({
            "session_date": "2026-12-30",
            "session_weekday": "Wednesday",
            "market_regime": {"label": "RISK_ON", "spy": {}},
            "plays": [{
                "id": "2026-12-30-01", "rank": 1, "symbol": "NVDA",
                "direction": "LONG", "style": "BREAKOUT", "slot": "MORNING",
                "slot_label": "Morning", "timing": "09:30–11:00 ET",
                "grade": "B", "conviction": 80.0, "thesis": "test",
                "mind": {"verdict": "ADJUST", "headline": "review materials"},
                "entry": {"type": "STOP_BREAKOUT", "low": 100.0, "high": 101.0,
                          "reference": 100.0, "trigger": 100.0},
                "stop": 95.0, "target_1": 110.0, "target_2": 120.0,
                "exit_by": "2027-01-06",
                "sizing_example": {"shares": 3.0, "position_value": 300.0,
                                   "risk_dollars": 15.0, "account_size": 1000.0, "risk_pct": 1.0}
            }]
        });
        let rv = json!({"plays": []});
        let links = dashboard_links();
        let opts = PageOptions {
            dashboard: true,
            badge: "7 PLAYS",
            h1_html: "Test",
            lede: "Test lede",
            nav_active: "seven_plays",
            links: Some(&links),
            performance: None,
            status: None,
        };
        let html = render_strategy_page(&pb, &rv, None, &opts);
        assert!(html.contains("class=\"trade-btn trade-caution\""));
        assert!(html.contains("Caution: grade B · Trade Intelligence ADJUST"));
        assert_eq!(trade_risk_tone("A", "GO"), ("trade-ok", "ok"));
        assert_eq!(trade_risk_tone("B", "GO"), ("trade-caution", "caution"));
        assert_eq!(trade_risk_tone("A", "ADJUST"), ("trade-caution", "caution"));
        assert_eq!(trade_risk_tone("B", "ADJUST"), ("trade-caution", "caution"));
        assert_eq!(trade_risk_tone("C", "GO"), ("trade-warn", "warning"));
        assert_eq!(trade_risk_tone("A", "NO_GO"), ("trade-warn", "warning"));
        assert!(
            html.contains("/robinhood?trade=1&amp;source=seven_plays&amp;source_label=7%20Plays"),
            "trade link missing: {html:.0}"
        );
        assert!(html.contains("play_id=2026-12-30-01"));
        assert!(html.contains("symbol=NVDA"));
        assert!(html.contains("qty=3"));
        assert!(html.contains("limit=101"));
        assert!(html.contains("entry_type=STOP_BREAKOUT"));
        assert!(html.contains("trigger=100"));
        assert!(html.contains("Nothing is placed from this card."));
        assert!(html.contains("Breakout: Place stays locked until the preview quote"));
        assert!(html.contains("Nothing here yet"));
        assert!(html.contains("class=\"ai-check-btn\""));
        assert!(html.contains("data-symbol=\"NVDA\""));
        assert!(html.contains("data-strategy=\"seven_plays\""));
        assert!(html.contains("data-play-id=\"2026-12-30-01\""));
        assert!(html.contains("checkPlayWithAI(this)"));
        assert!(html.contains("Ask AI models to check"));
        // Prefill gating code ships on the Robinhood page.
        let rh = render_robinhood_page(true);
        assert!(rh.contains("applyTradePrefill"));
        assert!(rh.contains("findTradeQuote"));
        assert!(rh.contains("EntryType") || rh.contains("entryType"));
        assert!(rh.contains("id=\"rh-info-btn\""));
        assert!(rh.contains("id=\"rh-tools-info\""));
        assert!(rh.contains("not order buttons") || rh.contains("not buttons"));
        assert!(rh.contains("run in catalog below"));
        assert!(rh.contains("rhToggleToolsInfo"));
        assert!(rh.contains("id=\"rh-prefill-panel\""));
        assert!(rh.contains("function manualTicketHtml"));
        assert!(rh.contains("Card warning:"));
        assert!(rh.contains("rh-preview-card"));
        assert!(rh.contains("Broker alert — review before approving"));
        assert!(rh.contains("market_data_disclosure"));
        assert!(rh.contains("Raw Robinhood preview response"));
        assert!(rh.contains("brokerAlertSummary"));
        assert!(html.contains("risk=trade-caution"));
        // Static saved HTML stays offline-only (no dashboard trading link).
        let static_opts = PageOptions {
            dashboard: false,
            badge: "7 PLAYS",
            h1_html: "Test",
            lede: "Test lede",
            nav_active: "seven_plays",
            links: None,
            performance: None,
            status: None,
        };
        let plain = render_strategy_page(&pb, &rv, None, &static_opts);
        assert!(!plain.contains("class=\"trade-btn\""));
    }
}
