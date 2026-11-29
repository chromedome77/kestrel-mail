'use strict';
// Dashboard, senders, spam control, settings, sender drawer, add-account dialog.

const CHART_KEYS = ['trusted', 'known', 'unknown', 'suspicious'];
const PICK_ICONS = ['user', 'users', 'heart', 'house', 'baby', 'dog', 'cat', 'briefcase', 'building-2', 'landmark', 'store', 'shopping-cart', 'shopping-bag', 'package', 'truck', 'credit-card', 'wallet', 'piggy-bank', 'receipt', 'calculator', 'scale', 'graduation-cap', 'school', 'book-open', 'stethoscope', 'hospital', 'dumbbell', 'plane', 'car', 'bus', 'train-front', 'bike', 'bed-double', 'map-pin', 'utensils', 'coffee', 'pizza', 'wine', 'gift', 'ticket', 'music', 'film', 'tv', 'gamepad-2', 'camera', 'palette', 'brush', 'scissors', 'shirt', 'wrench', 'hammer', 'code', 'terminal', 'server', 'cpu', 'smartphone', 'wifi', 'cloud', 'newspaper', 'megaphone', 'bell', 'calendar', 'phone', 'mail', 'message-circle', 'leaf', 'tree-pine', 'sun', 'zap', 'flame', 'rocket', 'trophy', 'crown', 'gem', 'star', 'flag', 'bookmark', 'shield', 'key-round', 'church', 'tent', 'anchor', 'fish', 'bird', 'flower-2', 'sparkles', 'globe'];
const PICK_COLORS = ['#5b5bd6', '#0e8fd6', '#12a594', '#30a46c', '#d97706', '#e5484d', '#d6409f', '#8e4ec6', '#5f6b7a', '#1b1b1f'];

async function loadSenders() {
  S.senders = await call('list_senders', { account: S.account });
}
async function loadRules() {
  [S.rules, S.subs] = await Promise.all([call('list_rules'), call('list_subscriptions')]);
}

// ---------- dashboard ----------

function niceMax(n) {
  const steps = [2, 4, 6, 8, 10, 20, 30, 40, 50, 80, 100, 150, 200, 300, 400, 500, 800, 1000, 2000, 5000, 10000];
  return steps.find(s => s >= n) || Math.ceil(n / 10000) * 10000;
}

function chartHtml(days) {
  const total = d => CHART_KEYS.reduce((s, k) => s + d[k], 0);
  const top = niceMax(Math.max(1, ...days.map(total)));
  if (S.chartTable) {
    return `<div style="max-height:250px;overflow:auto"><table class="t"><thead><tr><th>Day</th>${CHART_KEYS.map(k => `<th class="num">${LEVELS[k].short}</th>`).join('')}<th class="num">Total</th></tr></thead><tbody>
      ${days.map(d => `<tr><td>${esc(d.weekday)} ${esc(d.label)}</td>${CHART_KEYS.map(k => `<td class="num">${d[k]}</td>`).join('')}<td class="num"><b>${total(d)}</b></td></tr>`).join('')}</tbody></table></div>`;
  }
  return `<div class="chart"><div class="yaxis" style="margin-bottom:34px">${[0, top / 2, top].map(v => `<span style="bottom:${(v / top) * 100}%">${v}</span>`).join('')}</div>
    <div class="plot"><div class="grid" style="bottom:50%"></div><div class="grid" style="bottom:100%"></div>
      <div class="cols">${days.map((d, i) => `<div class="col" data-day="${i}">
        <div class="stack" style="height:${(total(d) / top) * 100}%">${CHART_KEYS.filter(k => d[k]).map(k => `<div class="seg" style="flex:${d[k]} 0 0;background:${LEVELS[k].color}"></div>`).join('')}</div>
        <span class="xl"><b>${esc(d.weekday)}</b>${esc(i === 0 || d.label.endsWith(' 1') ? d.label : d.label.split(' ')[1])}</span></div>`).join('')}</div></div></div>`;
}

function renderDashboard() {
  const d = S.dash, t = d.totals, p = d.protection;
  const tile = level => `<button class="tile-stat" data-act="sendersOf" data-level="${level}"><div class="lab"><i class="dot" style="background:${LEVELS[level].color}"></i>${{ trusted: 'Verified businesses', known: 'Known senders', unknown: 'Unknown senders', suspicious: 'Suspicious senders' }[level]}</div><div class="val">${t[level].senders}</div><div class="sub">${t[level].messages} message${t[level].messages === 1 ? '' : 's'}</div></button>`;
  const senderTotal = Math.max(1, CHART_KEYS.reduce((s, k) => s + t[k].senders, 0));
  const authTotal = p.verified + p.failed;
  $('#main').innerHTML = `<div class="page">
    <div class="page-head"><div class="grow"><h1>Dashboard</h1><p>Who is writing to ${esc(acct().email)}, and how much of it you can trust.</p></div></div>
    <div class="tiles">
      <div class="tile-stat"><div class="lab"><i data-lucide="mail"></i>Mail received</div><div class="val">${d.received}</div><div class="sub">${d.unread} unread · ${d.senders} sender${d.senders === 1 ? '' : 's'}</div></div>
      ${tile('trusted')}${tile('known')}${tile('unknown')}${tile('suspicious')}
    </div>
    <div class="cards">
      <div class="card span"><h3><span class="grow">Mail by sender type, last 14 days</span><button class="btn sm" data-act="chartTable"><i data-lucide="${S.chartTable ? 'chart-column' : 'table'}"></i>${S.chartTable ? 'Chart' : 'Table'}</button></h3>
        <div class="hint">Each bar is one day of received mail, split by how well the sender is known.</div>
        <div class="legend">${CHART_KEYS.map(k => `<span><i style="background:${LEVELS[k].color}"></i>${LEVELS[k].label}</span>`).join('')}</div>
        ${chartHtml(d.days)}</div>
      <div class="card"><h3><i data-lucide="triangle-alert"></i>Needs a careful look</h3><div class="hint">Mail that failed verification or imitates a known business.</div>
        ${d.review.length ? d.review.map(m => `<div class="mini click" data-act="jump" data-id="${m.id}" data-folder="${m.folder_id}">${avatarHtml(m.avatar, m.trust, 34)}<div class="grow person"><div class="tx"><b>${esc(m.from_name || m.from_addr)}</b><small>${esc(m.trust.reason)}</small></div></div><span class="muted">${esc(fmtTime(m.date))}</span></div>`).join('') : '<div class="muted" style="padding:14px 6px">Nothing suspicious in your mail right now.</div>'}</div>
      <div class="card"><h3><i data-lucide="circle-help"></i>Unknown senders to sort</h3><div class="hint">Decide once and every future message is labelled for you.</div>
        ${d.top_unknown.length ? d.top_unknown.map(s => `<div class="mini">${avatarHtml(s.avatar, s.trust, 34)}<div class="grow person click" data-act="sender" data-addr="${esc(s.addr)}" style="cursor:pointer"><div class="tx"><b>${esc(s.name || s.addr)}</b><small>${esc(s.addr)} · ${s.count} message${s.count === 1 ? '' : 's'}</small></div></div>
          <div class="acts"><button class="icon-btn sm" data-act="status" data-status="known" data-addr="${esc(s.addr)}" title="I know this sender"><i data-lucide="user-check"></i></button><button class="icon-btn sm danger" data-act="status" data-status="blocked" data-addr="${esc(s.addr)}" title="Block"><i data-lucide="ban"></i></button><button class="icon-btn sm" data-act="sender" data-addr="${esc(s.addr)}" title="Research this sender"><i data-lucide="scan-search"></i></button></div></div>`).join('') : '<div class="muted" style="padding:14px 6px">Every sender has been sorted.</div>'}</div>
      <div class="card"><h3>Your senders by type</h3><div class="hint">${d.senders} different senders in your cached mail.</div>
        <div class="segbar">${CHART_KEYS.filter(k => t[k].senders).map(k => `<i style="width:${(t[k].senders / senderTotal) * 100}%;background:${LEVELS[k].color}" title="${LEVELS[k].label}: ${t[k].senders}"></i>`).join('')}</div>
        <div class="kv">${CHART_KEYS.map(k => `<div><b>${t[k].senders}</b><span><i class="dot" style="background:${LEVELS[k].color}"></i>${LEVELS[k].short}</span></div>`).join('')}</div></div>
      <div class="card"><h3><i data-lucide="shield-check"></i>Protection</h3><div class="hint">What the client has kept away from you.</div>
        <div class="kv">
          <div><b>${p.trackers}</b><span><i data-lucide="eye-off"></i>Tracking pixels found</span></div>
          <div><b>${p.remote_images}</b><span><i data-lucide="image-off"></i>Remote images held back</span></div>
          <div><b>${p.spam_folder}</b><span><i data-lucide="shield-alert"></i>In Spam now</span></div>
          <div><b>${p.spam_blocked}</b><span><i data-lucide="ban"></i>Auto-blocked on arrival</span></div>
          <div><b>${p.auto_filed}</b><span><i data-lucide="folder-input"></i>Filed by your rules</span></div>
          <div><b>${authTotal ? Math.round((p.verified / authTotal) * 100) + '%' : '-'}</b><span><i data-lucide="badge-check"></i>Passed verification</span></div>
        </div></div>
    </div></div>`;
}

let tipEl = null;
function clearTip() { tipEl?.remove(); tipEl = null; }
document.addEventListener('mousemove', ev => {
  const col = ev.target.closest?.('.chart .col');
  if (!col || !S.dash) { tipEl?.remove(); tipEl = null; return; }
  const d = S.dash.days[Number(col.dataset.day)];
  if (!tipEl) { tipEl = document.createElement('div'); tipEl.className = 'tip'; document.body.appendChild(tipEl); }
  tipEl.innerHTML = `<h4>${esc(d.weekday)}, ${esc(d.label)}</h4>${CHART_KEYS.map(k => `<div><i style="background:${LEVELS[k].color}"></i>${LEVELS[k].short}<b>${d[k]}</b></div>`).join('')}`;
  tipEl.style.left = Math.min(ev.clientX + 14, innerWidth - tipEl.offsetWidth - 10) + 'px';
  tipEl.style.top = Math.max(10, ev.clientY - tipEl.offsetHeight - 12) + 'px';
});

// ---------- senders ----------

function renderSenders() {
  const all = S.senders || [];
  const counts = { all: all.length };
  for (const s of all) counts[s.trust.level] = (counts[s.trust.level] || 0) + 1;
  const term = (S.senderTerm || '').toLowerCase();
  let rows = all.filter(s => (S.senderFilter === 'all' || s.trust.level === S.senderFilter) && (!term || (s.name + ' ' + s.addr + ' ' + s.note).toLowerCase().includes(term)));
  rows = [...rows].sort(S.senderSort === 'count' ? (a, b) => b.count - a.count || b.last - a.last : S.senderSort === 'name' ? (a, b) => (a.name || a.addr).localeCompare(b.name || b.addr) : (a, b) => b.last - a.last);
  const tab = (k, label) => `<button class="${S.senderFilter === k ? 'on' : ''}" data-act="senderFilter" data-level="${k}">${k !== 'all' ? `<i class="dot" style="background:${LEVELS[k].color}"></i>` : ''}${label} <span class="muted">${counts[k] || 0}</span></button>`;
  const picks = sPicks();
  for (const a of [...picks]) if (!all.some(s => s.addr === a)) picks.delete(a);
  S.senderShown = rows.map(s => s.addr);
  const np = picks.size, allOn = rows.length && rows.every(s => picks.has(s.addr));
  const bb = (kind, icon, label, danger) => `<button class="btn sm${danger ? ' danger' : ''}" data-act="sBulk" data-kind="${kind}"><i data-lucide="${icon}"></i>${label}</button>`;
  const th = (k, label, cls = '') => `<th class="${cls}"><button data-act="senderSort" data-sort="${k}" style="font:inherit;color:${S.senderSort === k ? 'var(--text)' : 'inherit'}">${label}${S.senderSort === k ? ' ↓' : ''}</button></th>`;
  $('#main').innerHTML = `<div class="page">
    <div class="page-head"><div class="grow"><h1>Senders</h1><p>Everyone who has written to you. Click a sender to research them, add notes or give them their own icon. Tick senders, or right-click one, to block, report or clean up.</p></div></div>
    <div class="inline" style="margin-bottom:12px;flex-wrap:wrap"><div class="seg-ctl">${tab('all', 'All')}${tab('trusted', 'Verified')}${tab('known', 'Known')}${tab('unknown', 'Unknown')}${tab('suspicious', 'Suspicious')}${tab('blocked', 'Blocked')}</div>
      <span class="grow"></span><input class="input" id="sterm" style="width:230px" placeholder="Filter by name, address or note" value="${esc(S.senderTerm || '')}" spellcheck="false"></div>
    ${np ? `<div class="bulk sbulk"><span>${np} selected</span>${bb('block', 'ban', 'Block')}${bb('report', 'shield-alert', 'Report spam and block')}${bb('spam', 'mail-warning', 'Move mail to Spam')}${bb('known', 'user-check', 'Mark as known')}${bb('clear', 'rotate-ccw', 'Clear marks')}${bb('trash', 'trash-2', 'Delete their mail', true)}<button class="icon-btn sm" data-act="sPickNone" title="Clear selection"><i data-lucide="x"></i></button></div>` : ''}
    <div class="card tablecard"><table class="t"><thead><tr><th style="width:26px"><span class="spick${allOn ? ' on' : ''}" data-act="sPickAll" title="${allOn ? 'Clear selection' : 'Select all shown'}"><i data-lucide="${np && !allOn ? 'minus' : 'check'}"></i></span></th>${th('name', 'Sender')}<th>Type</th>${th('count', 'Messages', 'num')}${th('last', 'Last mail')}<th class="c-first">First seen</th><th class="c-note">Notes and rules</th><th></th></tr></thead><tbody>
      ${rows.map(s => `<tr class="click${picks.has(s.addr) ? ' picked' : ''}" data-act="sender" data-addr="${esc(s.addr)}"><td><span class="spick${picks.has(s.addr) ? ' on' : ''}" data-act="sPick" data-addr="${esc(s.addr)}"><i data-lucide="check"></i></span></td><td style="max-width:300px"><div class="person">${avatarHtml(s.avatar, s.trust, 34)}<div class="tx"><b>${esc(s.name || s.addr)}</b><small>${esc(s.addr)}</small></div></div></td>
        <td>${pillHtml(s.trust)}</td><td class="num">${s.count}${s.unread ? ` <span class="muted">(${s.unread} new)</span>` : ''}</td><td class="nw">${esc(fmtTime(s.last))}</td><td class="nw c-first">${esc(fmtDate(s.first))}</td>
        <td class="muted note c-note">${s.file_folder ? `<span class="folder-tag">→ ${esc(folderName(s.file_folder))}</span> ` : ''}${s.spam ? `<span class="folder-tag">${s.spam} in Spam</span> ` : ''}${esc(s.note)}</td><td><button class="icon-btn sm" data-act="sMenu" data-addr="${esc(s.addr)}" title="Block, report, clean up…"><i data-lucide="ellipsis"></i></button></td></tr>`).join('')}
      </tbody></table>${rows.length ? '' : '<div class="empty"><i data-lucide="users"></i><b>No senders here</b>Try another filter.</div>'}</div></div>`;
  const input = $('#sterm');
  input.oninput = () => { S.senderTerm = input.value; const pos = input.selectionStart; renderSenders(); icons(); const n = $('#sterm'); n.focus(); n.setSelectionRange(pos, pos); };
}

// ---------- acting on senders ----------
const sPicks = () => (S.senderPicks ||= new Set());
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;

async function senderDo(kind, addrs) {
  if (!addrs.length) return;
  const who = addrs.length === 1 ? addrs[0] : plural(addrs.length, 'sender');
  const each = async status => {
    let moved = 0;
    for (const addr of addrs) { try { moved += await call('set_sender_status', { account: S.account, addr, status, wholeDomain: false }); } catch {} }
    return moved;
  };
  const sweep = to => call('sender_mail', { account: S.account, addrs, to });
  try {
    if (kind === 'block') { const n = await each('blocked'); toast(`Blocked ${who}.${n ? ` ${plural(n, 'message')} moved to Spam.` : ' Future mail goes straight to Spam.'}`); }
    else if (kind === 'report') {
      // Putting mail in the Spam folder on the server is the report: the mail provider learns from it.
      const n = await each('blocked') + await sweep('junk');
      toast(`Reported and blocked ${who}. ${plural(n, 'message')} moved to Spam, which also tells your mail provider.`);
    }
    else if (kind === 'spam') { const n = await sweep('junk'); toast(n ? `${plural(n, 'message')} moved to Spam.` : 'Nothing to move: their mail is already in Spam or gone.'); }
    else if (kind === 'known') { await each('known'); toast(`Marked ${who} as known.`); }
    else if (kind === 'clear') { await each('none'); toast(`Cleared block and known marks for ${who}.`); }
    else if (kind === 'trash') {
      if (!(await confirmBox(`Delete all mail from ${who}?`, 'Every message from them, including what is in Spam, moves to Trash. You can still get it back from Trash.', 'Delete mail', true))) return;
      const n = await sweep('trash'); toast(n ? `${plural(n, 'message')} moved to Trash.` : 'Nothing to delete.');
    }
  } catch { return; }
  sPicks().clear();
  await refresh({ dash: true });
  if (drawer) refreshDrawer();
}

// A report to the Anti-Phishing Working Group. It opens as an ordinary message so you can read it before it leaves.
async function reportPhishing(addr) {
  let s, d;
  try {
    s = await call('get_sender', { account: S.account, addr });
    if (!s.recent?.length) return toast('There is no message from this sender to report.', { error: true });
    d = await call('get_message', { id: s.recent[0].id });
  } catch { return; }
  const m = s.recent[0];
  openCompose({ account: S.account, to: 'reportphishing@apwg.org', subject: 'Phishing report: ' + (m.subject || '(no subject)'),
    body: `I received this message and believe it is phishing.\n\nFrom: ${m.from_name} <${addr}>\nDate: ${fmtFull(m.date)}\nSubject: ${m.subject}\nChecks reported by my mail provider: SPF ${d.spf}, DKIM ${d.dkim}, DMARC ${d.dmarc}\n\n---------- Message text ----------\n${(d.text || '').trim()}` });
  toast('Read the report, then press Send. It goes from your own address to the Anti-Phishing Working Group.');
}

function senderMenu(x, y, addrs) {
  const one = addrs.length === 1 ? addrs[0] : null;
  const rows = (S.senders || []).filter(s => addrs.includes(s.addr));
  const allBlocked = rows.length && rows.every(s => s.trust.level === 'blocked');
  const go = kind => () => senderDo(kind, addrs);
  ctxMenu(x, y, [
    one && { icon: 'user-round', label: 'Sender details', run: () => openSender(one) },
    one && { icon: 'search', label: 'All mail from this sender', run: () => searchFor(one) },
    one && { icon: 'copy', label: 'Copy address', run: () => copyText(one) },
    one && '-',
    ...(one ? blockChoices(one, S.account) : [!allBlocked && { icon: 'ban', label: 'Block', run: go('block') }]),
    { icon: 'shield-alert', label: 'Report spam and block', run: go('report') },
    { icon: 'mail-warning', label: 'Move their mail to Spam', run: go('spam') },
    one && { icon: 'flag', label: 'Report phishing…', run: () => reportPhishing(one) },
    '-',
    { icon: 'user-check', label: 'Mark as known', run: go('known') },
    { icon: 'rotate-ccw', label: allBlocked ? 'Unblock' : 'Clear block or known mark', run: go('clear') },
    '-',
    { icon: 'trash-2', label: 'Delete all their mail', danger: true, run: go('trash') },
  ]);
}
window.senderMenu = senderMenu;
window.sPicks = sPicks;

Object.assign(A, {
  sPick: el => { const p = sPicks(), a = el.dataset.addr; p.has(a) ? p.delete(a) : p.add(a); renderSenders(); icons(); },
  sPickAll: () => { const p = sPicks(), shown = S.senderShown || []; const all = shown.length && shown.every(a => p.has(a)); shown.forEach(a => all ? p.delete(a) : p.add(a)); renderSenders(); icons(); },
  sPickNone: () => { sPicks().clear(); renderSenders(); icons(); },
  sBulk: el => senderDo(el.dataset.kind, [...sPicks()]),
  sMenu: el => { const r = el.getBoundingClientRect(); senderMenu(r.right - 220, r.bottom + 6, [el.dataset.addr]); },
});

const folderName = path => S.folders.find(f => f.path === path)?.name ?? path;

// ---------- sender drawer ----------

let drawer = null;

async function openSender(addr) {
  const account = accountFor(addr);
  drawer = { addr, account, data: await call('get_sender', { account, addr }), picking: false };
  renderDrawer();
}
function closeDrawer() {
  drawer = null;
  $('#drawer').innerHTML = '';
}
async function refreshDrawer() {
  if (!drawer) return;
  drawer.data = await call('get_sender', { account: drawer.account, addr: drawer.addr });
  const note = $('#snote');
  if (note && document.activeElement === note) return;
  renderDrawer();
}
window.refreshDrawer = refreshDrawer;

async function saveMeta(patch) {
  const m = Object.assign({}, drawer.data.meta, patch);
  await call('save_sender', { addr: drawer.addr, meta: m });
  drawer.data.meta = m;
}

function rdapHtml(r) {
  if (!r) return '';
  const young = r.age_days != null && r.age_days < 120;
  const age = r.age_days == null ? '' : r.age_days < 60 ? `${r.age_days} days ago` : r.age_days < 730 ? `${Math.round(r.age_days / 30)} months ago` : `${Math.floor(r.age_days / 365)} years ago`;
  return `<div class="notice ${young ? 'n-suspicious' : 'n-plain'}" style="margin-top:8px"><i data-lucide="${young ? 'triangle-alert' : 'globe'}"></i><div class="grow">
    <b>${esc(r.domain)}</b> ${r.registered ? `was registered ${esc(age)} (${esc(fmtDate(Date.parse(r.registered) / 1000))})` : 'has no public registration date'}${r.registrar ? ` through ${esc(r.registrar)}` : ''}.
    ${young ? ' Very new domains are common in scams.' : ''}</div></div>`;
}

function renderDrawer() {
  const d = drawer.data, m = d.meta, t = d.trust;
  const statusKind = d.status?.kind;
  const cur = statusKind === 'block' ? 'blocked' : statusKind === 'allow' ? 'known' : statusKind === 'trust' ? 'trusted' : 'none';
  const seg = (k, icon, label) => `<button class="${cur === k ? 'on' : ''}" data-act="dStatus" data-status="${k}"><i data-lucide="${icon}"></i>${label}</button>`;
  const custom = S.folders.filter(f => f.role === 'custom');
  const authTotal = d.auth_pass + d.auth_fail;
  $('#drawer').innerHTML = `<div class="scrim" data-act="closeDrawer"></div><div class="drawer">
    <div class="drawer-head"><button class="avatar-edit" data-act="dPick" title="Change icon">${avatarHtml(d.avatar, t, 52)}<span class="pen"><i data-lucide="pencil"></i></span></button>
      <div class="grow"><b>${esc(d.name || d.addr)}</b><small>${esc(d.addr)}</small></div><button class="icon-btn" data-act="closeDrawer"><i data-lucide="x"></i></button></div>
    <div class="drawer-body">
      <div class="notice n-${t.level}"><i data-lucide="${LEVELS[t.level].icon}"></i><div class="grow"><b>${esc(t.label)}.</b> ${esc(t.reason)}.</div></div>
      ${drawer.picking ? `<h4>ICON FOR THIS SENDER</h4>
        <div class="swatches">${PICK_COLORS.map(c => `<button style="--c:${c}" class="${m.color === c ? 'on' : ''}" data-act="dColor" data-color="${c}" title="Colour"></button>`).join('')}</div>
        <div class="icon-grid">${PICK_ICONS.map(i => `<button class="${m.icon === i && !m.image ? 'on' : ''}" data-act="dIcon" data-icon="${i}" title="${i}"><i data-lucide="${i}"></i></button>`).join('')}</div>
        <div class="inline" style="margin-top:8px"><button class="btn sm" data-act="dUpload"><i data-lucide="image"></i>Use a picture</button><button class="btn sm" data-act="dResetIcon"><i data-lucide="undo-2"></i>Back to automatic</button><span class="grow"></span><button class="btn sm primary" data-act="dPick">Done</button></div>` : ''}
      <h4>HOW TO TREAT THIS SENDER</h4>
      <div class="seg-ctl">${seg('known', 'user-check', 'Known')}${seg('none', 'circle-help', 'Automatic')}${seg('blocked', 'ban', 'Blocked')}</div>
      ${d.status ? `<p class="muted" style="margin-top:6px;font-size:12.5px">Rule applies to <b>${esc(d.status.value)}</b>.</p>` : ''}
      ${d.shared_domain ? '' : `<div class="inline" style="margin-top:8px;flex-wrap:wrap"><button class="btn sm" data-act="dTrust"><i data-lucide="shield-check"></i>${cur === 'trusted' ? 'Trusted business' : `Trust ${esc(d.org_domain)} as a business`}</button><button class="btn sm danger" data-act="dBlockDomain"><i data-lucide="ban"></i>Block all of ${esc(d.org_domain)}</button></div>`}
      ${d.ending && !d.ending_common ? `<div class="inline" style="margin-top:8px;flex-wrap:wrap">${d.ending_blocked
        ? `<span class="muted" style="font-size:12.5px">Every address ending in <b>.${esc(d.ending)}</b> is blocked. Choose Known above to let this sender through, or remove the ending under Spam control.</span>`
        : `<button class="btn sm danger" data-act="dBlockEnding"><i data-lucide="asterisk"></i>Block everything ending in .${esc(d.ending)}</button>`}</div>` : ''}
      <h4>ACTIVITY</h4>
      <div class="kv">
        <div><b>${d.count}</b><span>Messages</span></div>
        <div><b>${d.written}</b><span>Times you wrote to them</span></div>
        <div><b style="font-size:14px;line-height:28px">${esc(fmtDate(d.first))}</b><span>First seen</span></div>
        <div><b style="font-size:14px;line-height:28px">${esc(fmtDate(d.last))}</b><span>Last mail</span></div>
        <div><b>${authTotal ? `${d.auth_pass}/${authTotal}` : '-'}</b><span>Passed verification</span></div>
        <div><b>${d.trackers}</b><span>Tracking pixels</span></div>
      </div>
      <h4>RESEARCH</h4>
      ${S.settings.online_lookups === '1' ? `<div class="inline" style="flex-wrap:wrap"><button class="btn sm" data-act="dRdap" id="rdapbtn"><i data-lucide="scan-search"></i>Check when ${esc(d.org_domain)} was registered</button><button class="btn sm" data-act="dWeb"><i data-lucide="external-link"></i>Search the web</button></div>
      ${rdapHtml(d.rdap)}` : `<div class="muted" style="font-size:12.5px">Online lookups are off, so nothing about this sender leaves your PC. You can allow them in Settings.</div>`}
      <div class="muted" style="font-size:12.5px;margin-top:6px">${d.history ? `Seen ${d.history.total} time${d.history.total === 1 ? '' : 's'}: ${d.history.pass_n} verified, ${d.history.fail_n} failed.${d.history.reply_dom ? ` Replies normally go to ${esc(d.history.reply_dom)}.` : ''} A break in this pattern is flagged as suspicious.` : ''}</div>
      <div class="field" style="margin-top:10px"><label for="snote">Your notes</label><textarea class="input" id="snote" rows="3" placeholder="Who is this? Where did they get your address? Anything worth remembering.">${esc(m.note)}</textarea></div>
      <h4>ORGANIZE</h4>
      <div class="field"><label>Always file mail from this sender in</label><select class="input" id="sfile"><option value="">Nowhere (leave in Inbox)</option>${custom.map(f => `<option value="${f.id}" ${d.file_folder === f.path ? 'selected' : ''}>${esc(f.name)}</option>`).join('')}</select>${custom.length ? '' : '<small>Create a folder first, from the sidebar.</small>'}</div>
      <label class="switch"><span class="tx"><b>Always load remote images</b><span>Only for senders you trust. It lets them see when you open mail.</span></span><input type="checkbox" id="simg" ${m.load_images ? 'checked' : ''}></label>
      ${d.recent.length ? `<h4>RECENT MAIL</h4>${d.recent.map(r => `<div class="mini click" data-act="jump" data-id="${r.id}" data-folder="${r.folder_id}"><div class="grow person"><div class="tx"><b style="font-weight:${r.seen ? 550 : 700}">${esc(r.subject || '(no subject)')}</b><small>${esc(r.folder)} · ${esc(fmtTime(r.date))}</small></div></div></div>`).join('')}` : ''}
    </div></div>`;
  icons();
  $('#snote').onblur = async e => { if (e.target.value !== drawer?.data.meta.note) { await saveMeta({ note: e.target.value }); toast('Note saved.'); if (S.view === 'senders') { await loadSenders(); renderSenders(); icons(); } } };
  $('#simg').onchange = e => saveMeta({ load_images: e.target.checked });
  $('#sfile').onchange = async e => {
    const fid = e.target.value ? Number(e.target.value) : null;
    const n = await call('set_file_rule', { account: drawer.account, addr: drawer.addr, folder: fid, wholeDomain: false });
    toast(fid ? `Mail from this sender will go to ${folder(fid).name}.${n ? ` ${n} moved now.` : ''}` : 'Filing rule removed.');
    refresh({ dash: true, keep: true });
  };
}

async function afterDrawerChange() {
  await refresh({ dash: true, keep: true });
  if (S.view === 'mail' && S.selected && S.rows.some(m => m.id === S.selected)) openMsg(S.selected);
}

function pickImage() {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = 'image/png,image/jpeg,image/webp,image/gif';
  input.onchange = () => {
    const file = input.files[0];
    if (!file) return;
    const img = new Image();
    img.onload = async () => {
      const c = document.createElement('canvas');
      c.width = c.height = 96;
      const s = Math.min(img.width, img.height);
      c.getContext('2d').drawImage(img, (img.width - s) / 2, (img.height - s) / 2, s, s, 0, 0, 96, 96);
      URL.revokeObjectURL(img.src);
      await saveMeta({ image: c.toDataURL('image/png') });
      await refreshDrawer();
      afterDrawerChange();
    };
    img.onerror = () => toast('That file could not be read as a picture.', { error: true });
    img.src = URL.createObjectURL(file);
  };
  input.click();
}

Object.assign(A, {
  closeDrawer,
  dPick: () => { drawer.picking = !drawer.picking; renderDrawer(); },
  dColor: async el => { await saveMeta({ color: el.dataset.color }); await refreshDrawer(); afterDrawerChange(); },
  dIcon: async el => { await saveMeta({ icon: el.dataset.icon, image: '' }); await refreshDrawer(); afterDrawerChange(); },
  dResetIcon: async () => { await saveMeta({ icon: '', color: '', image: '' }); await refreshDrawer(); afterDrawerChange(); },
  dUpload: pickImage,
  dStatus: async el => {
    const status = el.dataset.status;
    const n = await call('set_sender_status', { account: drawer.account, addr: drawer.addr, status, wholeDomain: false });
    if (status === 'blocked') toast(`Blocked.${n ? ` ${n} message${n === 1 ? '' : 's'} moved to Spam.` : ' Future mail goes straight to Spam.'}`);
    await refreshDrawer(); afterDrawerChange();
  },
  dTrust: async () => { await call('set_sender_status', { account: drawer.account, addr: drawer.addr, status: 'trusted', wholeDomain: true }); toast(`${drawer.data.org_domain} is now a trusted business. Mail must still pass verification to get the badge.`); await refreshDrawer(); afterDrawerChange(); },
  dBlockEnding: () => blockSender(drawer.addr, 'ending', drawer.account),
  dBlockDomain: async () => {
    const dom = drawer.data.org_domain;
    if (!(await confirmBox(`Block everything from ${dom}?`, `All mail from any address at ${dom} will go straight to Spam, including what is in your Inbox now.`, 'Block domain', true))) return;
    const n = await call('set_sender_status', { account: drawer.account, addr: drawer.addr, status: 'blocked', wholeDomain: true });
    toast(`${dom} is blocked.${n ? ` ${n} moved to Spam.` : ''}`);
    await refreshDrawer(); afterDrawerChange();
  },
  dRdap: async () => {
    const b = $('#rdapbtn');
    b.disabled = true; b.lastChild.textContent = 'Looking up…';
    try { drawer.data.rdap = await call('rdap_lookup', { domain: drawer.data.org_domain }); } catch {}
    renderDrawer();
  },
  dWeb: () => call('open_link', { url: 'https://duckduckgo.com/?q=' + encodeURIComponent(`"${drawer.data.org_domain}" email scam OR reviews`) }),
  jump: async el => {
    closeDrawer();
    Object.assign(S, { view: 'mail', folderId: Number(el.dataset.folder), pinned: false, pooled: false, query: '', level: 'all', selected: null, detail: null });
    await loadList(); render(); openMsg(Number(el.dataset.id));
  },
  sendersOf: async el => { S.view = 'senders'; S.senderFilter = el.dataset.level; S.senderTerm = ''; await loadSenders(); render(); },
  senderFilter: el => { S.senderFilter = el.dataset.level; renderSenders(); icons(); },
  senderSort: el => { S.senderSort = el.dataset.sort; renderSenders(); icons(); },
  chartTable: () => { S.chartTable = !S.chartTable; renderDashboard(); icons(); },
});

// ---------- spam control ----------

function renderSpam() {
  const kind = k => S.rules.filter(r => r.kind === k);
  const junk = byRole('junk');
  const list = (rules, empty) => rules.length ? rules.map(r => `<div class="rule"><i data-lucide="${r.value.startsWith('@') ? 'globe' : r.value.startsWith('.') ? 'asterisk' : 'at-sign'}"></i><span class="v">${esc(r.value.startsWith('@') ? r.value.slice(1) : r.value.startsWith('.') ? 'Everything ending in ' + r.value : r.value)}</span>${r.kind === 'file' ? `<small>→ ${esc(folderName(r.folder))}</small>` : ''}${r.hits ? `<small>${r.hits} caught</small>` : ''}<small>${esc(fmtDate(r.created))}</small><button class="icon-btn sm danger" data-act="ruleDel" data-id="${r.id}" title="Remove"><i data-lucide="x"></i></button></div>`).join('') : `<div class="muted" style="padding:8px 4px">${empty}</div>`;
  const adder = (k, ph) => `<div class="inline" style="margin-top:10px"><input class="input grow" data-rule="${k}" placeholder="${ph}" spellcheck="false"><button class="btn" data-act="ruleAdd" data-kind="${k}"><i data-lucide="plus"></i>Add</button></div>`;
  $('#main').innerHTML = `<div class="page">
    <div class="page-head"><div class="grow"><h1>Spam control</h1><p>Decide who never reaches your inbox, who always does, and what gets filed automatically.</p></div>
      ${junk ? `<button class="btn" data-act="openFolder" data-id="${junk.id}"><i data-lucide="shield-alert"></i>Open Spam folder${junk.total ? ` (${junk.total})` : ''}</button>` : ''}</div>
    <div class="cards">
      <div class="card"><h3><i data-lucide="ban"></i>Blocked</h3><div class="hint">Mail from these goes straight to Spam when it arrives. A blocked ending such as .top still lets through senders you marked as known.</div>${list(kind('block'), 'Nobody is blocked.')}${adder('block', 'address@example.com, example.com or .top')}</div>
      <div class="card"><h3><i data-lucide="user-check"></i>Always known</h3><div class="hint">Shown as known senders. People you have written to are added automatically.</div>${list(kind('allow'), 'No addresses added by hand yet.')}${adder('allow', 'address@example.com or example.com')}</div>
      <div class="card"><h3><i data-lucide="shield-check"></i>Your trusted businesses</h3><div class="hint">Added on top of the built-in list of well-known companies. They still have to pass verification each time.</div>${list(kind('trust'), 'No extra businesses yet. Add your bank, utility or school.')}${adder('trust', 'example.com')}</div>
      <div class="card"><h3><i data-lucide="folder-input"></i>Auto-file rules</h3><div class="hint">Created with "Always move mail from…" in the Move to menu or on a sender's page.</div>${list(kind('file'), 'No filing rules yet.')}</div>
      <div class="card span"><h3><i data-lucide="mail-x"></i>Mailing lists</h3><div class="hint">Senders that offer a proper unsubscribe option${S.accounts.length > 1 ? ', across all your accounts' : ''}. Unsubscribe from the ones you trust; block the rest, because unsubscribing from a scammer only confirms your address.</div>
        ${S.subs.length ? S.subs.map(s => { const risky = s.trust.level === 'suspicious'; return `<div class="rule sub">${avatarHtml(s.avatar, s.trust, 36)}<span class="v" data-act="sender" data-addr="${esc(s.addr)}" title="Sender details"><b>${esc(s.name || s.addr)}</b><small>${esc(s.addr)}</small></span><small>${s.count} message${s.count === 1 ? '' : 's'}</small><small>last ${esc(fmtDate(s.last))}</small>${s.trust.level === 'blocked' ? '<small>blocked</small>' : `<button class="btn sm${risky ? '' : ' primary'}" data-act="unsubscribe" data-addr="${esc(s.addr)}" title="${s.unsubscribe.url ? 'Opens the sender\'s unsubscribe page' : 'Sends an unsubscribe email'}"><i data-lucide="mail-x"></i>Unsubscribe</button><button class="btn sm${risky ? ' danger' : ''}" data-act="status" data-status="blocked" data-addr="${esc(s.addr)}"><i data-lucide="ban"></i>Block</button>`}</div>`; }).join('') : '<div class="muted" style="padding:8px 4px">No mailing lists found yet.</div>'}
      </div>
      <div class="card span"><h3><i data-lucide="sliders-horizontal"></i>Automatic handling</h3>
        <label class="switch"><span class="tx"><b>Send suspicious mail to Spam</b><span>Mail that fails verification (DMARC fails, or both SPF and DKIM fail), imitates a known business, or breaks a sender's own pattern skips the inbox. Off by default so you can judge for yourself first.</span></span><input type="checkbox" data-setting="junk_suspicious" ${S.settings.junk_suspicious === '1' ? 'checked' : ''}></label>
        <label class="switch"><span class="tx"><b>Send mail with no verification at all to Spam</b><span>Stricter. Applies only to senders you do not know, and only when your provider checked and found nothing: no SPF, no DKIM, no DMARC. Mail with even one passing check stays, since forwarding and mailing lists often break one of them. Some small senders will land in Spam.</span></span><input type="checkbox" data-setting="junk_unverified" ${S.settings.junk_unverified === '1' ? 'checked' : ''}></label>
        <label class="switch"><span class="tx"><b>Load images from verified businesses</b><span>Pictures show straight away in mail from a verified business, but only when all three checks passed: SPF, DKIM and DMARC. Images are fetched over HTTPS only, inside a frame that cannot run scripts.</span></span><input type="checkbox" data-setting="images_verified" ${S.settings.images_verified === '1' ? 'checked' : ''}></label>
        <label class="switch"><span class="tx"><b>Load images from known senders</b><span>Pictures show straight away in mail from senders you marked as known or have written to, but only when your mail provider verified the message as really theirs.</span></span><input type="checkbox" data-setting="images_known" ${S.settings.images_known === '1' ? 'checked' : ''}></label>
        <label class="switch"><span class="tx"><b>Block remote images</b><span>Stops senders from seeing when and where you open their mail. You can still load images per message.</span></span><input type="checkbox" data-setting="block_images" ${S.settings.block_images === '1' ? 'checked' : ''}></label>
      </div>
    </div></div>`;
}

Object.assign(A, {
  ruleAdd: async el => {
    const input = $(`[data-rule=${el.dataset.kind}]`);
    if (!input.value.trim()) return input.focus();
    await call('add_rule', { kind: el.dataset.kind, value: input.value });
    await loadRules(); await refresh({ dash: true });
  },
  ruleDel: async el => { await call('remove_rule', { id: Number(el.dataset.id) }); await refresh({ dash: true }); },
});

document.addEventListener('change', async ev => {
  const key = ev.target.dataset?.setting;
  if (!key) return;
  const value = ev.target.type === 'checkbox' ? (ev.target.checked ? '1' : '0') : ev.target.value;
  try { await call('set_setting', { key, value }); } catch { if (ev.target.type === 'checkbox') ev.target.checked = !ev.target.checked; return; }
  S.settings[key] = value;
  // The open message was drawn under the old image rule; it is closed so it reopens under the new one.
  if (key === 'block_images' || key === 'images_known' || key === 'images_verified') { S.selected = null; S.detail = null; }
});
document.addEventListener('keydown', ev => { if (ev.key === 'Enter' && ev.target.dataset?.rule) A.ruleAdd({ dataset: { kind: ev.target.dataset.rule } }); });

// ---------- settings ----------

function renderSettings() {
  $('#main').innerHTML = `<div class="page narrow">
    <div class="page-head"><div class="grow"><h1>Settings</h1></div></div>
    <div class="card" style="margin-bottom:14px"><h3><span class="grow">Accounts</span><button class="btn sm primary" data-act="addAccount"><i data-lucide="plus"></i>Add account</button></h3><div class="hint">Mail is read over IMAP and sent over SMTP, always encrypted.</div>
      ${S.accounts.map(a => `<div class="rule"><i data-lucide="${a.auth === 'demo' ? 'flask-conical' : 'mail'}"></i><span class="v">${esc(a.email)}</span><small>${a.auth === 'demo' ? 'Sample mailbox' : esc(a.imap_host) + (a.auth === 'oauth' ? ' · browser sign-in' : ' · app password')}</small><button class="btn sm danger" data-act="removeAccount" data-id="${a.id}">Remove</button></div>`).join('')}</div>
    <div class="card" style="margin-bottom:14px"><h3><i data-lucide="palette"></i>Appearance</h3><div class="hint">Colours for the Kestrel view. Opened messages keep the sender's own colours. Lines, rows or cards: switch at the top of the message list.</div>
      <div class="themes">${THEMES.map(t => `<button class="theme${ui.theme === t.id ? ' on' : ''}" data-act="setTheme" data-theme-id="${t.id}" aria-pressed="${ui.theme === t.id}"><span class="tprev" data-theme="${t.id}"><i class="tp-side"></i><i class="tp-col"><u></u><u></u><u></u></i><i class="tp-read"><u></u><u></u><u></u><u></u></i></span><b>${esc(t.name)}${ui.theme === t.id ? '<i data-lucide="check"></i>' : ''}</b><small>${esc(t.note)}</small></button>`).join('')}</div>
      <h4 class="apphead">Look for each account</h4>
      ${S.accounts.map(a => `<div class="rule"><i data-lucide="${a.auth === 'demo' ? 'flask-conical' : 'mail'}"></i><span class="v">${esc(a.email)}</span>${isAolAccount(a) ? '<small>AOL address</small>' : ''}<div class="seg-ctl"><button class="${ui.looks[a.id] !== 'aol' ? 'on' : ''}" data-act="setLook" data-id="${a.id}" data-look="app">Kestrel view</button><button class="${ui.looks[a.id] === 'aol' ? 'on' : ''}" data-act="setLook" data-id="${a.id}" data-look="aol">AOL-style view</button></div></div>`).join('')}
      ${S.accounts.some(a => ui.looks[a.id] === 'aol') ? `<h4 class="apphead">Reading pane in the AOL-style view</h4><div class="seg-ctl">${[['right', 'Right'], ['bottom', 'Bottom'], ['off', 'Off: messages open in the full window']].map(([k, l]) => `<button class="${ui.aolPane === k ? 'on' : ''}" data-act="setAolPane" data-pane="${k}">${l}</button>`).join('')}</div>` : ''}</div>
    <div class="card" style="margin-bottom:14px"><h3>Mail</h3>
      <div class="field" style="margin-top:10px;max-width:260px"><label>Check for new mail</label><select class="input" data-setting="sync_minutes">${[1, 3, 5, 10, 15, 30].map(n => `<option value="${n}" ${S.settings.sync_minutes == n ? 'selected' : ''}>Every ${n} minute${n === 1 ? '' : 's'}</option>`).join('')}</select></div>
      <label class="switch"><span class="tx"><b>Block remote images</b><span>Recommended. Images load only when you ask for them.</span></span><input type="checkbox" data-setting="block_images" ${S.settings.block_images === '1' ? 'checked' : ''}></label>
      <label class="switch"><span class="tx"><b>Allow online lookups about senders</b><span>Off by default. When on, a sender's page offers a domain-registration check (sends the sender's domain to rdap.org) and a web search. Nothing is sent until you press those buttons.</span></span><input type="checkbox" data-setting="online_lookups" ${S.settings.online_lookups === '1' ? 'checked' : ''}></label></div>
    <div class="card"><h3><i data-lucide="lock"></i>How your mail is protected</h3>
      <ul style="color:var(--text-2);padding-left:18px;margin:10px 0 0;display:grid;gap:6px;user-select:text">
        <li>Passwords and sign-in tokens are stored in ${VAULT}, not in any file.</li>
        <li>${S.storage?.encrypted
          ? `Downloaded mail in <code>${esc(S.storage.folder)}</code> is <b>encrypted</b> (AES-256). The key is kept in ${VAULT}; keep a copy of the recovery key somewhere off ${HERE}. <button class="btn sm" data-act="showRecoveryKey" style="margin-top:6px"><i data-lucide="key-round"></i>Show recovery key</button>`
          : `Downloaded mail is kept in <code>${esc(S.storage?.folder || '%LOCALAPPDATA%\\KestrelMail')}</code> and is <b>not encrypted</b>.${S.storage && !S.storage.demo ? ` <button class="btn sm" data-act="encryptStorage" style="margin-top:6px"><i data-lucide="lock"></i>Encrypt it…</button>` : ''}`}</li>
        <li>Search covers the full text of messages using an index kept in the same folder${S.storage ? ` (${S.storage.indexed} of ${S.storage.total} messages indexed)` : ''}.</li>
        <li>A sender who has always passed verification and suddenly does not, or whose replies suddenly go elsewhere, is flagged as suspicious.</li>
        <li>Saved attachments are tagged as downloaded from the internet, so ${MAC ? 'macOS checks them and asks before opening them' : 'Windows and Office open them with their own protections'}.</li>
        <li>Emails are shown with scripts, forms and embedded frames removed, inside a locked-down frame.</li>
        <li>Links open in your normal browser, after showing you the real destination.</li>
        <li>Attachments are only saved when you click them, and are never opened automatically.</li>
        <li>The app connects only to your mail servers, and to Google or Microsoft when an account uses browser sign-in. It has no telemetry, update checks or cloud service. Other sites are contacted only by something you do: opening a link, loading a message's images, or an online lookup if you allowed those.</li>
      </ul></div></div>`;
}

Object.assign(A, {
  removeAccount: async el => {
    const a = S.accounts.find(x => x.id === Number(el.dataset.id));
    if (!(await confirmBox(`Remove ${a.email}?`, `The local copy of its mail and its saved sign-in are deleted from ${HERE}. Nothing is deleted from the mail server.`, 'Remove account', true))) return;
    await call('remove_account', { account: a.id });
    S.accounts = S.accounts.filter(x => x.id !== a.id);
    if (!S.accounts.length) return renderWelcome();
    if (S.account === a.id) return useAccount(S.accounts[0].id);
    render();
  },
});

// ---------- add account ----------

const PROVIDERS = {
  gmail: { name: 'Gmail', color: '#d9534f', imap: ['imap.gmail.com', 993], smtp: ['smtp.gmail.com', 465], auth: ['password', 'oauth'],
    password: ['Turn on 2-Step Verification for your Google account.', 'Open <a data-href="https://myaccount.google.com/apppasswords">myaccount.google.com/apppasswords</a> and create an app password.', 'Paste the 16-letter password below. Your normal Google password will not work.'],
    oauth: ['In <a data-href="https://console.cloud.google.com/apis/credentials">Google Cloud Console</a>, create a project and enable the Gmail API.', 'Set up the consent screen and add your own address as a test user.', 'Create an OAuth client ID of type <b>Desktop app</b>, then paste its client ID and secret below.'] },
  outlook: { name: 'Outlook', color: '#0f6cbd', imap: ['outlook.office365.com', 993], smtp: ['smtp-mail.outlook.com', 587], auth: ['oauth'],
    oauth: ['Microsoft no longer accepts passwords for mail apps, so sign-in happens in your browser.', 'In <a data-href="https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade">Azure App registrations</a>, register an app for "Accounts in any organizational directory and personal Microsoft accounts".', 'Add a redirect URI of type <b>Mobile and desktop applications</b>: <code>http://localhost</code>', 'Paste the Application (client) ID below. Leave the secret empty.'] },
  aol: { name: 'AOL', color: '#3d3df5', imap: ['imap.aol.com', 993], smtp: ['smtp.aol.com', 465], auth: ['password'],
    password: ['Open <a data-href="https://login.aol.com/account/security">AOL Account Security</a>.', 'Choose "Generate app password" and name it Kestrel Mail.', 'Paste the generated password below. Your normal AOL password will not work.'] },
  yahoo: { name: 'Yahoo', color: '#6001d2', imap: ['imap.mail.yahoo.com', 993], smtp: ['smtp.mail.yahoo.com', 465], auth: ['password'],
    password: ['Open <a data-href="https://login.yahoo.com/account/security">Yahoo Account Security</a>.', 'Choose "Generate app password".', 'Paste the generated password below.'] },
  icloud: { name: 'iCloud', color: '#5f6b7a', imap: ['imap.mail.me.com', 993], smtp: ['smtp.mail.me.com', 587], auth: ['password'],
    password: ['Sign in at <a data-href="https://account.apple.com">account.apple.com</a>.', 'Under Sign-In and Security, create an app-specific password.', 'Paste it below.'] },
  other: { name: 'Other', color: '#12a594', imap: ['', 993], smtp: ['', 465], auth: ['password'],
    password: ['Enter the IMAP and SMTP servers from your mail provider\'s help pages.', 'Only encrypted connections are supported: IMAP on port 993, SMTP on 465 or 587.'] },
};
let am = null;

function accountModal() {
  am = am || { provider: 'gmail', auth: 'password', name: '', email: '', password: '', client_id: '', client_secret: '', imap_host: '', imap_port: 993, smtp_host: '', smtp_port: 465, busy: false };
  const p = PROVIDERS[am.provider];
  if (!p.auth.includes(am.auth)) am.auth = p.auth[0];
  const other = am.provider === 'other';
  const v = k => esc(am[k]);
  modal(`<div class="modal"><div class="modal-head"><h2>Add an email account</h2><button class="icon-btn" data-act="amClose"><i data-lucide="x"></i></button></div>
    <div class="modal-body" id="amform">
      <div class="providers">${Object.entries(PROVIDERS).map(([k, x]) => `<button class="${am.provider === k ? 'on' : ''}" data-act="amProvider" data-p="${k}"><span class="lt" style="--c:${x.color}">${x.name[0]}</span>${x.name}</button>`).join('')}</div>
      ${p.auth.length > 1 ? `<div class="seg-ctl" style="margin-bottom:12px"><button class="${am.auth === 'password' ? 'on' : ''}" data-act="amAuth" data-a="password"><i data-lucide="key-round"></i>App password (simplest)</button><button class="${am.auth === 'oauth' ? 'on' : ''}" data-act="amAuth" data-a="oauth"><i data-lucide="globe"></i>Browser sign-in</button></div>` : ''}
      <ol class="steps">${p[am.auth].map(s => `<li>${s}</li>`).join('')}</ol>
      <div class="inline"><div class="field grow"><label>Your name</label><input class="input" data-am="name" value="${v('name')}" placeholder="Shown to people you write to"></div>
        <div class="field grow"><label>Email address</label><input class="input" data-am="email" value="${v('email')}" placeholder="you@example.com" spellcheck="false"></div></div>
      ${am.auth === 'password' ? `<div class="field"><label>${other ? 'Password' : 'App password'}</label><input class="input" type="password" data-am="password" value="${v('password')}" autocomplete="off"></div>`
        : `<div class="field"><label>Client ID</label><input class="input" data-am="client_id" value="${v('client_id')}" spellcheck="false"></div>
           ${am.provider === 'gmail' ? `<div class="field"><label>Client secret</label><input class="input" type="password" data-am="client_secret" value="${v('client_secret')}" autocomplete="off"></div>` : ''}`}
      ${other ? `<div class="inline"><div class="field grow"><label>Incoming server (IMAP)</label><input class="input" data-am="imap_host" value="${v('imap_host')}" placeholder="imap.example.com" spellcheck="false"></div><div class="field" style="width:90px"><label>Port</label><input class="input" data-am="imap_port" value="${v('imap_port')}"></div></div>
        <div class="inline"><div class="field grow"><label>Outgoing server (SMTP)</label><input class="input" data-am="smtp_host" value="${v('smtp_host')}" placeholder="smtp.example.com" spellcheck="false"></div><div class="field" style="width:90px"><label>Port</label><select class="input" data-am="smtp_port"><option ${am.smtp_port == 465 ? 'selected' : ''}>465</option><option ${am.smtp_port == 587 ? 'selected' : ''}>587</option></select></div></div>` : ''}
    </div>
    <div class="modal-foot"><span class="grow">${am.busy ? (am.auth === 'oauth' ? 'Finish signing in in your browser…' : 'Checking the sign-in…') : `Your sign-in is saved in ${VAULT}.`}</span>
      <button class="btn" data-act="amClose">Cancel</button><button class="btn primary" data-act="amSave" ${am.busy ? 'disabled' : ''}><i data-lucide="${am.busy ? 'loader-circle' : 'check'}" class="${am.busy ? 'spin' : ''}"></i>${am.busy ? 'Connecting…' : am.auth === 'oauth' ? 'Sign in with browser' : 'Add account'}</button></div></div>`);
  const form = $('#amform');
  form.oninput = e => { const k = e.target.dataset.am; if (k) am[k] = e.target.value; };
  form.onclick = e => { const a = e.target.closest('a[data-href]'); if (a) call('open_link', { url: a.dataset.href }); };
  $('.scrim.top').onclick = e => e.stopPropagation();
}

Object.assign(A, {
  amClose: () => { if (am?.busy) return; am = null; closeModal(); },
  amProvider: el => { am.provider = el.dataset.p; accountModal(); },
  amAuth: el => { am.auth = el.dataset.a; accountModal(); },
  amSave: async () => {
    const p = PROVIDERS[am.provider], other = am.provider === 'other';
    am.busy = true; accountModal();
    try {
      const a = await call('add_account', { account: {
        name: am.name, email: am.email, provider: am.provider, auth: am.auth, password: am.password, client_id: am.client_id, client_secret: am.client_secret,
        imap_host: other ? am.imap_host : p.imap[0], imap_port: other ? Number(am.imap_port) || 993 : p.imap[1],
        smtp_host: other ? am.smtp_host : p.smtp[0], smtp_port: other ? Number(am.smtp_port) || 465 : p.smtp[1] } });
      am = null; closeModal();
      S.accounts.push(a);
      toast(`${a.email} added. Downloading your mail…`);
      await useAccount(a.id);
    } catch { if (am) { am.busy = false; accountModal(); } }
  },
});
