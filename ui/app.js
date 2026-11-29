'use strict';
// Core: state, helpers, sidebar, message list, reader, compose.

const T = window.__TAURI__;
const $ = (sel, root = document) => root.querySelector(sel);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const safeIcon = s => (/^[a-z0-9-]+$/.test(s || '') ? s : 'circle');
const safeColor = s => (/^#[0-9a-f]{6}$/i.test(s || '') ? s : '#5f6b7a');

const LEVELS = {
  trusted: { label: 'Verified business', short: 'Verified', icon: 'shield-check', color: '#1baf7a' },
  known: { label: 'Known sender', short: 'Known', icon: 'user-check', color: '#2a78d6' },
  unknown: { label: 'Unknown sender', short: 'Unknown', icon: 'circle-help', color: '#eda100' },
  suspicious: { label: 'Suspicious', short: 'Suspicious', icon: 'triangle-alert', color: '#e34948' },
  blocked: { label: 'Blocked', short: 'Blocked', icon: 'ban', color: '#6b6f7b' },
};
// The same app runs on Windows and on macOS; a few words and shortcuts differ.
const MAC = /Macintosh|Mac OS X/.test(navigator.userAgent);
const VAULT = MAC ? 'the macOS Keychain' : 'Windows Credential Manager';
const HERE = MAC ? 'this Mac' : 'this PC';
const OSNAME = MAC ? 'macOS' : 'Windows';
const MOD = MAC ? '⌘' : 'Ctrl ';
const EXE = MAC ? '"/Applications/Kestrel Mail.app/Contents/MacOS/kestrel-mail"' : 'kestrel-mail.exe';
const ROLE_ICON = { inbox: 'inbox', sent: 'send', drafts: 'file-text', archive: 'archive', junk: 'shield-alert', trash: 'trash-2', custom: 'folder' };

// ---------- appearance ----------
// The colour theme and the list style are kept on this PC, like the pane widths.
const THEMES = [
  { id: 'paper', name: 'Paper', note: 'Warm stone, soft cards' },
  { id: 'sage', name: 'Sage', note: 'Calm green-grey' },
  { id: 'kestrel', name: 'Kestrel', note: 'Cool grey and indigo' },
  { id: 'ink', name: 'Ink', note: 'Dark, easy at night' },
];
const LIST_VIEWS = [
  { id: 'lines', icon: 'align-justify', label: 'Lines: one subject line per message' },
  { id: 'rows', icon: 'layout-list', label: 'Rows: sender, subject and a preview' },
  { id: 'cards', icon: 'layout-grid', label: 'Cards: subject and a few lines of the message' },
];
let ui = {};
try { ui = JSON.parse(localStorage.getItem('ui') || '{}') || {}; } catch {}
if (!THEMES.some(t => t.id === ui.theme)) ui.theme = 'paper';
if (!LIST_VIEWS.some(v => v.id === ui.list)) ui.list = 'cards';
// The AOL-style view: chosen per account ('aol' or 'app'), offered once when an AOL address is opened.
if (!ui.looks || typeof ui.looks !== 'object') ui.looks = {};
if (!['right', 'bottom', 'off'].includes(ui.aolPane)) ui.aolPane = 'right';
if (!['date', 'oldest', 'from', 'subject', 'unread'].includes(ui.aolSort)) ui.aolSort = 'date';
function saveUi() { try { localStorage.setItem('ui', JSON.stringify(ui)); } catch {} }
document.documentElement.dataset.theme = ui.theme;

// AOL addresses, including the older AOL-run brands and Verizon addresses that moved to AOL Mail.
const AOL_DOMAINS = ['aol.com', 'aim.com', 'love.com', 'ygm.com', 'games.com', 'wow.com', 'cs.com', 'verizon.net'];
const isAolAccount = a => !!a && (/(^|\.)aol\.com$/i.test(a.imap_host || '') || AOL_DOMAINS.includes(String(a.email || '').split('@').pop().toLowerCase()));
// Folder names as AOL Mail shows them, whatever the server calls them (AOL's IMAP spam folder is "Bulk Mail").
const AOL_LABEL = { inbox: 'Inbox', drafts: 'Drafts', sent: 'Sent', archive: 'Archive', junk: 'Spam', trash: 'Trash' };
const AOL_ORDER = ['drafts', 'sent', 'archive', 'junk', 'trash'];
const AOL_SORTS = { date: 'Date (newest first)', oldest: 'Date (oldest first)', from: 'From', subject: 'Subject', unread: 'Unread first' };

const S = {
  accounts: [], settings: {}, account: null, folders: [],
  view: 'mail', folderId: null, pinned: false, pooled: false, pool: null, subs: [], drafts: [], storage: null, level: 'all', query: '',
  rows: [], counts: {}, more: false, selected: null, detail: null, showImages: false,
  checked: new Set(), sync: {}, progress: {}, dash: null, senders: null, senderFilter: 'all', senderSort: 'last', rules: [],
  compose: null, chartTable: false,
};

async function call(cmd, args) {
  try {
    return await T.core.invoke(cmd, args);
  } catch (e) {
    toast(String(e), { error: true });
    throw e;
  }
}

function icons() {
  lucide.createIcons();
  tame();
}

// ---------- long sections ----------
// Any list that grows past LONG entries (blocked senders, mailing lists, folders, a sender's recent
// mail...) gets a filter box, and scrolls inside a fixed height instead of stretching the page. It runs
// after every redraw, and puts back what was typed in a filter box and where the cursor was.
const LONG = 8, listFilters = {};
let filterFocus = null;
// A redraw removes the box without the user leaving it, so only a real move elsewhere ends the focus.
document.addEventListener('focusin', e => { if (!e.target.classList?.contains('lfilter')) filterFocus = null; });
document.addEventListener('pointerdown', e => { if (!e.target.classList?.contains('lfilter')) filterFocus = null; }, true);
function tame() {
  const groups = new Map();
  const sel = '#main .rule, #main .mini, #drawer .mini, .nav > .nav-item:has(.del), .menu:not(.ctx) > .mi[data-move]';
  document.querySelectorAll(sel).forEach(e => {
    const p = e.parentElement;
    if (p.classList.contains('scrollbox') || p.dataset.tamed) return;
    if (!groups.has(p)) groups.set(p, []);
    groups.get(p).push(e);
  });
  for (const [parent, items] of groups) {
    if (items.length <= LONG) continue;
    parent.dataset.tamed = '1';
    // The sidebar and menus already scroll; cards and the sender panel get their own scrolling box.
    const scrolls = parent.matches('.nav, .menu');
    const title = parent.matches('.nav') ? 'folders' : parent.matches('.menu') ? 'move' : (items[0].previousElementSibling?.closest('h4') || parent.querySelector('h3'))?.textContent.trim() || 'list';
    const key = (parent.closest('#drawer') ? 'drawer:' : '') + title;
    const input = document.createElement('input');
    input.className = 'input lfilter';
    input.placeholder = `Filter ${items.length}…`;
    input.spellcheck = false;
    input.value = listFilters[key] || '';
    const none = document.createElement('div');
    none.className = 'muted lnone';
    none.textContent = 'Nothing matches.';
    parent.insertBefore(input, items[0]);
    if (!scrolls) {
      const box = document.createElement('div');
      box.className = 'scrollbox';
      parent.insertBefore(box, items[0]);
      items.forEach(e => box.appendChild(e));
      box.appendChild(none);
    } else {
      items[items.length - 1].after(none);
    }
    const apply = () => {
      const q = input.value.trim().toLowerCase();
      let shown = 0;
      for (const e of items) { const ok = !q || e.textContent.toLowerCase().includes(q); e.style.display = ok ? '' : 'none'; if (ok) shown++; }
      none.style.display = shown ? 'none' : '';
    };
    input.oninput = () => { listFilters[key] = input.value; apply(); };
    input.onfocus = () => { filterFocus = key; };
    input.onkeydown = e => { if (e.key === 'Escape' && input.value) { e.stopPropagation(); input.value = ''; input.oninput(); } };
    apply();
    if (filterFocus === key && document.activeElement !== input) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
  }
}

function toast(text, opts = {}) {
  const el = document.createElement('div');
  el.className = 'toast' + (opts.error ? ' err' : '');
  el.innerHTML = `<span>${esc(text)}</span>`;
  if (opts.action) {
    const b = document.createElement('button');
    b.textContent = opts.action;
    b.onclick = () => { el.remove(); opts.onAction(); };
    el.appendChild(b);
  }
  $('#toasts').appendChild(el);
  setTimeout(() => el.remove(), opts.error ? 9000 : opts.action ? 7000 : 3200);
}

function fmtTime(ts) {
  const d = new Date(ts * 1000), now = new Date();
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  if (now - d < 6 * 864e5) return d.toLocaleDateString([], { weekday: 'short' });
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString([], { month: 'short', day: 'numeric' });
  return d.toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' });
}
const fmtFull = ts => new Date(ts * 1000).toLocaleString([], { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
const fmtDate = ts => (ts ? new Date(ts * 1000).toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' }) : '-');
function fmtSize(n) {
  if (n < 1024) return n + ' B';
  if (n < 1048576) return (n / 1024).toFixed(0) + ' KB';
  return (n / 1048576).toFixed(1) + ' MB';
}
function ago(ts) {
  const s = Math.max(0, Date.now() / 1000 - ts);
  if (s < 90) return 'just now';
  if (s < 3600) return Math.round(s / 60) + ' min ago';
  if (s < 86400) return Math.round(s / 3600) + ' h ago';
  return Math.round(s / 86400) + ' d ago';
}

function avatarHtml(a, trust, size = 38) {
  const inner = a.image ? `<img src="${esc(a.image)}" alt="">` : a.icon ? `<i data-lucide="${safeIcon(a.icon)}"></i>` : esc(a.initials);
  const badge = trust ? `<span class="badge b-${trust.level}" title="${esc(trust.label)}"><i data-lucide="${LEVELS[trust.level].icon}"></i></span>` : '';
  return `<span class="avatar" style="--c:${safeColor(a.color)};--s:${size}px">${inner}${badge}</span>`;
}
const pillHtml = t => `<span class="pill p-${t.level}" title="${esc(t.reason)}"><i data-lucide="${LEVELS[t.level].icon}"></i>${esc(t.label)}</span>`;

const acct = () => S.accounts.find(a => a.id === S.account);
const folder = id => S.folders.find(f => f.id === id);
const byRole = role => S.folders.find(f => f.role === role);
const myDrafts = () => S.drafts.filter(d => d.account_id === S.account);

// ---------- the AOL-style view ----------
// Not AOL's web page: the app's own window, laid out the way AOL Mail on the web is, with the buttons
// where AOL users expect them. Chosen per account; the rest of the app keeps its own look.
const aolView = () => S.account != null && ui.looks[S.account] === 'aol';
function applyTheme() { document.documentElement.dataset.theme = aolView() ? 'aol' : ui.theme; }
function applyLayout() {
  applyTheme();
  const app = $('#app');
  if (!app || !S.account || app.classList.contains('welcome')) return;
  const aol = aolView();
  app.classList.toggle('aol', aol);
  for (const p of ['right', 'bottom', 'off']) app.classList.toggle('pane-' + p, aol && ui.aolPane === p);
  app.classList.toggle('reading', S.view === 'mail' && !!S.selected);
}
// The messages the AOL toolbar acts on: the ticked ones, or else the one that is open.
const aolTargets = () => (S.checked.size ? [...S.checked] : S.detail ? [S.detail.msg.id] : []);
function sortRows() {
  if (!aolView() || ui.aolSort === 'date') return;
  const name = m => (m.from_name || m.from_addr || '').toLowerCase();
  const by = { oldest: (a, b) => a.date - b.date, from: (a, b) => name(a).localeCompare(name(b)) || b.date - a.date,
    subject: (a, b) => (a.subject || '').localeCompare(b.subject || '', undefined, { sensitivity: 'base' }) || b.date - a.date,
    unread: (a, b) => a.seen - b.seen || b.date - a.date }[ui.aolSort];
  S.rows.sort(by);
}

// ---------- boot ----------

async function boot() {
  let b;
  try { b = await call('bootstrap'); } catch { return splashHide(); }
  S.accounts = b.accounts;
  S.settings = b.settings;
  // The first sync starts before this window can hear about it, so it is caught up from here.
  for (const x of b.sync || []) {
    if (x.state) S.sync[x.state.account] = x.state;
    if (x.progress) S.progress[x.progress.account] = x.progress;
  }
  if (!S.accounts.length) { splashHide(); return renderWelcome(); }
  for (const id of b.empty || []) if (!['idle', 'error'].includes(S.sync[id]?.state)) splashTrack(id);
  for (const p of Object.values(S.progress)) if (p.first) splashTrack(p.account);
  let saved = null;
  try { saved = Number(localStorage.getItem('account')); } catch {}
  // With more than one account, start in the pooled inbox.
  try {
    await useAccount(S.accounts.some(a => a.id === saved) ? saved : S.accounts[0].id, { pooled: true });
  } finally {
    if (!SPL.track.size) splashHide(); else splashRender();
  }
}

// ---------- start-up screen ----------
// Shown while the mailbox opens, and while an account downloads its mail for the first time. The bar
// covers that whole first download. The inbox comes first; once it is in, you can go and read it while
// the rest keeps downloading, and the sidebar shows how far it has got.
const SPL = { track: new Set(), skipped: new Set(), ready: new Set(), finished: false, foot: '' };
const fmtN = n => Number(n || 0).toLocaleString();

function splashTrack(id) {
  if (SPL.skipped.has(id) || SPL.track.has(id)) return;
  SPL.track.add(id);
  SPL.finished = false;
  const el = $('#splash');
  if (el.classList.contains('gone') || el.classList.contains('out')) {
    el.classList.remove('gone');
    void el.offsetWidth; // let the fade back in run
    el.classList.remove('out');
  }
  splashRender();
}

function splashRender() {
  const el = $('#splash');
  if (!el || el.classList.contains('out')) return;
  const ps = [...SPL.track].map(id => S.progress[id]).filter(Boolean);
  const done = ps.reduce((n, p) => n + p.done, 0), total = ps.reduce((n, p) => n + p.total, 0);
  const cur = ps.find(p => p.done < p.total) || ps[ps.length - 1];
  const who = S.accounts.filter(a => SPL.track.has(a.id)).map(a => a.email);
  let msg = 'Opening your mailbox…', sub = '', pct = null;
  if (SPL.finished) { msg = 'All set'; pct = 100; sub = total ? `${fmtN(total)} message${total === 1 ? '' : 's'} downloaded` : 'Your mailbox is ready'; }
  else if (SPL.track.size && !total) { msg = 'Connecting to your mail…'; sub = who.join(', '); }
  else if (SPL.track.size) { msg = 'Downloading your mail'; pct = (done / total) * 100; sub = `${fmtN(done)} of ${fmtN(total)} messages${cur?.folder ? ' · ' + cur.folder : ''}`; }
  $('.splash-msg', el).textContent = msg;
  $('.splash-sub', el).textContent = sub || '\u00a0';
  const bar = $('.splash-bar', el);
  bar.classList.toggle('indet', pct === null);
  $('i', bar).style.width = pct === null ? '' : Math.max(2, Math.min(100, pct)).toFixed(1) + '%';
  // Leaving is offered from the start, but only once the inbox is in is it the main choice: before
  // that the list would still be filling up.
  const ready = SPL.track.size && [...SPL.track].every(id => SPL.ready.has(id));
  const foot = SPL.finished || !SPL.track.size ? '' : ready ? 'ready' : 'wait';
  if (foot !== SPL.foot) {
    SPL.foot = foot;
    $('.splash-foot', el).innerHTML = foot === 'ready'
      ? `<p>Your inbox is ready. The rest keeps downloading in the background.</p><button class="btn primary" data-act="splashSkip"><i data-lucide="inbox"></i>Open my inbox</button>`
      : foot === 'wait' ? `<p>Your newest mail comes first.</p><button class="splash-link" data-act="splashSkip">Continue in the background</button>` : '';
    lucide.createIcons();
  }
}

function splashHide() {
  const el = $('#splash');
  if (!el || el.classList.contains('out')) return;
  // Not faded in yet (a quick start): just drop it, with no fade to watch.
  if (+getComputedStyle(el).opacity < 0.05) return el.classList.add('out', 'gone');
  el.classList.add('out');
  setTimeout(() => { if (el.classList.contains('out')) el.classList.add('gone'); }, 520);
}

// An account's first download ended, by finishing or by failing.
function splashEnd(id, error) {
  if (!SPL.track.has(id)) return;
  if (error) {
    SPL.track.delete(id);
    SPL.skipped.add(id);
    toast(`Could not download your mail. ${error}`, { error: true });
    return SPL.track.size ? splashRender() : splashHide();
  }
  if ([...SPL.track].some(x => x !== id && !SPL.skipped.has(x))) {
    SPL.track.delete(id);
    SPL.skipped.add(id);
    return splashRender();
  }
  // The last one: show the bar full for a moment, then fade out.
  SPL.finished = true;
  splashRender();
  setTimeout(() => {
    if (!SPL.finished) return;
    SPL.track.forEach(x => SPL.skipped.add(x));
    SPL.track.clear();
    SPL.finished = false;
    splashHide();
  }, 700);
}

async function useAccount(id, opts = {}) {
  S.account = id;
  try { localStorage.setItem('account', id); } catch {}
  [S.folders, S.pool, S.drafts] = await Promise.all([call('list_folders', { account: id }), call('pooled_summary'), call('list_drafts')]);
  Object.assign(S, { view: 'mail', folderId: byRole('inbox')?.id ?? S.folders[0]?.id ?? null, pinned: false, pooled: !!opts.pooled && S.accounts.length > 1, level: 'all', query: '', selected: null, detail: null, senders: null, dash: null });
  S.checked.clear();
  $('#app').className = '';
  $('#app').innerHTML = '<header id="topbar"></header><div id="aolbar" class="aol-tools" role="toolbar"></div><aside id="sidebar"></aside><section id="list" class="panel"></section><section id="main" class="panel"></section><div class="split" data-split="side" title="Drag to resize. Double-click to reset."></div><div class="split" data-split="list" title="Drag to resize. Double-click to reset."></div>';
  applyPanes();
  await Promise.all([loadList(), loadDash()]);
  render();
  askLook();
}

function renderWelcome() {
  clearTip();
  S.account = null;
  $('#app').className = 'welcome';
  $('#app').innerHTML = `<div class="welcome-box"><div class="in">
    <img src="logo.png" alt="">
    <h1>Kestrel Mail</h1>
    <p>A private mail client that tells you who is really writing to you.</p>
    <button class="btn primary full" data-act="addAccount"><i data-lucide="plus"></i>Add an email account</button>
    <button class="btn full" data-act="demo"><i data-lucide="flask-conical"></i>Explore a sample mailbox</button>
    <ul>
      <li><i data-lucide="check"></i>Mail stays on ${HERE}. Passwords are kept in ${VAULT}.</li>
      <li><i data-lucide="check"></i>Scripts in emails never run, and remote images are blocked until you allow them.</li>
      <li><i data-lucide="check"></i>Senders are sorted into verified businesses, people you know, unknown and suspicious.</li>
    </ul></div></div>`;
  icons();
}

// ---------- data loading ----------

async function loadFolders() {
  [S.folders, S.pool, S.drafts] = await Promise.all([call('list_folders', { account: S.account }), call('pooled_summary'), call('list_drafts')]);
  if (S.accounts.length < 2) S.pooled = false;
  if (S.folderId && !folder(S.folderId)) S.folderId = byRole('inbox')?.id ?? null;
}

let listSeq = 0;
async function loadList() {
  // A different list starts short again; "Show more" lengthens the one on screen.
  const key = [S.account, S.folderId, S.pinned, S.pooled, S.level, S.query].join('|');
  if (key !== S.listKey) { S.listKey = key; S.limit = 600; }
  const seq = ++listSeq;
  const r = await call('list_messages', { account: S.account, folder: S.folderId, pinned: S.pinned, pooled: S.pooled, level: S.level, query: S.query, limit: S.limit });
  // An answer that was overtaken by a newer request is dropped, so rows never sit under the wrong title.
  if (seq !== listSeq) return;
  S.rows = r.rows;
  sortRows();
  S.counts = r.counts;
  S.more = r.more;
  S.moreLocal = r.more_local;
  for (const id of [...S.checked]) if (!S.rows.some(m => m.id === id)) S.checked.delete(id);
}

async function loadDash() {
  S.dash = await call('dashboard', { account: S.account });
}

async function refresh(opts = {}) {
  await loadFolders();
  const jobs = [loadList()];
  if (S.view === 'dashboard' || opts.dash) jobs.push(loadDash());
  if (S.view === 'senders') jobs.push(loadSenders());
  if (S.view === 'spam') jobs.push(loadRules());
  await Promise.all(jobs);
  let cleared = false;
  if (S.selected && !S.rows.some(m => m.id === S.selected) && S.view === 'mail' && !opts.keep) { S.selected = null; S.detail = null; cleared = true; }
  render({ keepReader: !cleared });
  if (window.refreshDrawer) refreshDrawer();
}

// ---------- rendering ----------

function render(opts = {}) {
  clearTip();
  if (!S.account) return;
  const mail = S.view === 'mail';
  $('#app').classList.toggle('wide', !mail);
  applyLayout();
  renderSidebar();
  if (mail) {
    renderList();
    if (!opts.keepReader || !$('#main .reader-head, #main .aol-read, #main .empty')) renderReader();
  } else {
    ({ dashboard: renderDashboard, senders: renderSenders, spam: renderSpam, settings: renderSettings })[S.view]();
  }
  icons();
}

function navItem(act, icon, label, on, extra = '', n = '') {
  return `<button class="nav-item${on ? ' on' : ''}" data-act="${act}" ${extra}><i data-lucide="${icon}"></i><span class="t">${esc(label)}</span>${n ? `<span class="n">${n}</span>` : ''}</button>`;
}

function renderSidebar() {
  const a = acct();
  const mail = S.view === 'mail' && !S.query;
  const sys = S.folders.filter(f => f.role !== 'custom');
  const custom = S.folders.filter(f => f.role === 'custom');
  const fItem = (f, label = f.name, on = mail && !S.pinned && !S.pooled && S.folderId === f.id) => `<button class="nav-item${on ? ' on' : ''}" data-act="openFolder" data-id="${f.id}" data-drop="${f.id}"><i data-lucide="${ROLE_ICON[f.role] || 'folder'}"></i><span class="t">${esc(label)}</span>${f.role === 'drafts' ? (myDrafts().length ? `<span class="n">${myDrafts().length}</span>` : '') : f.unread && f.role !== 'trash' && f.role !== 'sent' ? `<span class="n">${f.unread}</span>` : ''}${f.role === 'custom' ? `<span class="del" data-act="deleteFolder" data-id="${f.id}" title="Delete folder"><i data-lucide="x"></i></span>` : ''}</button>`;
  const p = S.dash?.protection;
  const sus = S.dash?.totals?.suspicious?.messages ?? 0;
  const oldQ = $('#q'), qFocus = oldQ && document.activeElement === oldQ, qVal = qFocus ? oldQ.value : S.query, qPos = qFocus ? oldQ.selectionStart : 0;
  const navScroll = $('#sidebar .nav')?.scrollTop ?? 0;
  const tile = `<span class="tile">${esc((a.name || a.email)[0].toUpperCase())}</span>`;
  const aol = aolView();
  // The AOL-style view: search and the account across the top, a big Compose button on the left, and
  // the folders in AOL's order with AOL's names.
  $('#topbar').innerHTML = aol ? `
    <div class="tb-brand"><img src="logo.png" alt=""><span>Kestrel <b>Mail</b></span></div>
    <div class="tb-search"><input id="q" placeholder="Search Mail" value="${esc(S.query)}" spellcheck="false"><button class="tb-go" data-act="runSearch" title="Search (${MOD.trim()}${MAC ? '' : '+'}K)"><i data-lucide="search"></i></button></div>
    <span class="grow"></span>
    <button class="acct tb-acct" data-act="accountMenu">${tile}<span class="who"><b>${esc(a.name || a.email)}</b><span>${esc(a.email)}</span></span><i data-lucide="chevron-down"></i></button>` : '';
  const inbox = sys.find(f => f.role === 'inbox');
  const inboxOn = id => mail && !S.pinned && !S.pooled && S.folderId === inbox?.id && (id === 'inbox' ? !['unread', 'flagged'].includes(S.level) : S.level === id);
  const aItem = f => fItem(f, AOL_LABEL[f.role] || f.name, f.role === 'inbox' ? inboxOn('inbox') : undefined);
  $('#sidebar').innerHTML = aol ? `
    <button class="btn primary aol-compose" data-act="compose"><i data-lucide="pencil"></i>Compose</button>
    <nav class="nav">
      ${S.accounts.length > 1 ? navItem('openPooled', 'mails', 'All inboxes', mail && S.pooled, 'title="Inbox mail from every account in one list"', S.pool?.unread || '') : ''}
      ${inbox ? aItem(inbox) : ''}
      ${inbox ? navItem('aolSmart', 'mail', 'Unread', inboxOn('unread'), 'data-level="unread" title="Unread mail in your Inbox"') : ''}
      ${inbox ? navItem('aolSmart', 'flag', 'Flagged', inboxOn('flagged'), 'data-level="flagged" title="Flagged mail in your Inbox"') : ''}
      ${navItem('openPinned', 'pin', 'Pinned', mail && S.pinned && !S.pooled)}
      ${AOL_ORDER.flatMap(r => sys.filter(f => f.role === r)).concat(sys.filter(f => f.role !== 'inbox' && !AOL_ORDER.includes(f.role))).map(aItem).join('')}
      <div class="nav-head"><span>My Folders</span><button class="icon-btn sm" data-act="newFolder" title="New folder"><i data-lucide="plus"></i></button></div>
      ${custom.map(f => fItem(f)).join('') || '<div class="muted" style="padding:2px 10px 6px;font-size:12.5px">Create folders to organize mail.</div>'}
      <div class="nav-head"><span>Tools</span></div>
      ${navItem('go', 'layout-dashboard', 'Dashboard', S.view === 'dashboard', 'data-view="dashboard"')}
      ${navItem('go', 'users', 'Senders', S.view === 'senders', 'data-view="senders"')}
      ${navItem('go', 'shield', 'Spam control', S.view === 'spam', 'data-view="spam"')}
      ${navItem('go', 'settings', 'Settings', S.view === 'settings', 'data-view="settings"')}
    </nav>
    ${p ? `<div class="guard"><h3><i data-lucide="shield-check"></i>Protection</h3>
      <p>${p.trackers} tracking pixel${p.trackers === 1 ? '' : 's'} blocked. ${sus ? `${sus} suspicious message${sus === 1 ? '' : 's'} flagged.` : 'Nothing suspicious right now.'}</p>
      <button class="btn full sm" data-act="go" data-view="dashboard">View dashboard</button></div>` : ''}
    ${syncLineHtml()}` : `
    <button class="acct" data-act="accountMenu">${tile}<span class="who"><b>${esc(a.name || a.email)}</b><span>${esc(a.email)}</span></span><i data-lucide="chevrons-up-down"></i></button>
    <div class="search"><i data-lucide="search"></i><input id="q" placeholder="Search mail" value="${esc(S.query)}" spellcheck="false"><kbd>${MOD}K</kbd></div>
    <nav class="nav">
      ${navItem('go', 'layout-dashboard', 'Dashboard', S.view === 'dashboard', 'data-view="dashboard"')}
      ${S.accounts.length > 1 ? navItem('openPooled', 'mails', 'All inboxes', mail && S.pooled, 'title="Inbox mail from every account in one list"', S.pool?.unread || '') : ''}
      ${sys.filter(f => f.role === 'inbox').map(f => fItem(f)).join('')}
      ${navItem('openPinned', 'pin', 'Pinned', mail && S.pinned && !S.pooled)}
      ${sys.filter(f => f.role !== 'inbox').map(f => fItem(f)).join('')}
      <div class="nav-head"><span>Folders</span><button class="icon-btn sm" data-act="newFolder" title="New folder"><i data-lucide="plus"></i></button></div>
      ${custom.map(f => fItem(f)).join('') || '<div class="muted" style="padding:2px 10px 6px;font-size:12.5px">Create folders to organize mail.</div>'}
      <div class="nav-head"><span>People and safety</span></div>
      ${navItem('go', 'users', 'Senders', S.view === 'senders', 'data-view="senders"')}
      ${navItem('go', 'shield', 'Spam control', S.view === 'spam', 'data-view="spam"')}
      ${navItem('go', 'settings', 'Settings', S.view === 'settings', 'data-view="settings"')}
    </nav>
    ${p ? `<div class="guard"><h3><i data-lucide="shield-check"></i>Protection</h3>
      <p>${p.trackers} tracking pixel${p.trackers === 1 ? '' : 's'} blocked. ${sus ? `${sus} suspicious message${sus === 1 ? '' : 's'} flagged.` : 'Nothing suspicious right now.'}</p>
      <button class="btn full sm" data-act="go" data-view="dashboard">View dashboard</button></div>` : ''}
    ${syncLineHtml()}`;
  $('#sidebar .nav').scrollTop = navScroll;
  if (qFocus) { const q = $('#q'); q.value = qVal; q.focus(); q.setSelectionRange(qPos, qPos); }
}

function syncLineHtml() {
  const a = acct();
  const sync = S.sync[S.account] || {};
  // A download in progress, in this account or (in All inboxes) any of them.
  const ps = (S.pooled ? S.accounts.map(x => x.id) : [S.account]).map(id => S.progress[id]).filter(p => p && p.total);
  const done = ps.reduce((n, p) => n + p.done, 0), total = ps.reduce((n, p) => n + p.total, 0);
  return a.auth === 'demo' ? `<div class="syncline"><i data-lucide="flask-conical"></i>Sample mailbox. Nothing is sent.</div>`
    : total ? `<div class="syncline" title="${esc(ps.map(p => p.folder).filter(Boolean).join(', '))}"><i data-lucide="download"></i><span class="grow">Downloading ${fmtN(done)} of ${fmtN(total)}</span><span class="minibar"><i style="width:${Math.max(3, (done / total) * 100).toFixed(1)}%"></i></span></div>`
    : sync.state === 'syncing' ? `<div class="syncline"><i data-lucide="refresh-cw" class="spin"></i>Checking for mail…</div>`
    : sync.state === 'error' ? `<button class="syncline err" data-act="syncError" title="${esc(sync.message)}"><i data-lucide="circle-alert"></i>Could not sync. Click for details</button>`
    // The status line doubles as the "check for new mail" button.
    : `<button class="syncline" data-act="sync" title="Check for new mail now"><i data-lucide="check"></i><span class="grow">${sync.at ? 'Up to date, checked ' + ago(sync.at) : 'Ready'}</span><i data-lucide="refresh-cw" class="hov"></i></button>`;
}

function listTitle() {
  if (S.query) return `Results for "${S.query}"`;
  if (S.pooled) return 'All inboxes';
  if (S.pinned) return 'Pinned';
  return folder(S.folderId)?.name ?? 'Mail';
}

// One message in the list, drawn in the chosen list style from the same pieces. Every style keeps the
// .row element with its pick box and hover actions, so clicking, ticking, dragging and right-click work alike.
function itemHtml(o) {
  const aol = aolView();
  const v = aol ? 'lines' : ui.list;
  const tags = o.tags || '';
  if (v === 'cards') {
    const who = o.avatar?.image || o.avatar?.icon ? avatarHtml(o.avatar, null, 18) : '';
    return `<div class="row${o.cls}" ${o.attrs}>${o.pick}${o.unread ? '<i class="unread-dot"></i>' : ''}
      <div class="c-subj">${esc(o.subject)}</div>
      ${o.warn ? `<div class="warn"><i data-lucide="triangle-alert"></i>${esc(o.warn)}</div>` : o.snip ? `<div class="c-snip">${esc(o.snip)}</div>` : ''}
      <div class="c-foot"><span class="ring r-${o.ring}" title="${esc(o.ringTip)}"></span><span class="tag" title="${esc(o.nameTip || o.name)}">${who}<span>${esc(o.name)}</span></span>${tags}<span class="time">${o.time}</span>${o.quick}</div></div>`;
  }
  if (v === 'lines') {
    const after = o.warn ? `<small class="bad"> · ${esc(o.warn)}</small>` : o.snip ? `<small> · ${esc(o.snip)}</small>` : '';
    return `<div class="row${o.cls}" ${o.attrs}>${o.pick}${aol ? o.flag || '<span class="flag"></span>' : ''}<span class="ring r-${o.ring}" title="${esc(o.ringTip)}"></span>
      <span class="l-name" title="${esc(o.nameTip || o.name)}">${esc(o.name)}</span><span class="l-subj"><span>${esc(o.subject)}</span>${after}</span>${tags}${o.unread ? '<i class="unread-dot"></i>' : ''}<span class="time">${o.time}</span>${o.quick}</div>`;
  }
  return `<div class="row${o.cls}" ${o.attrs}>${o.pick}
    ${o.avatarHtml}
    <div class="body">
      <div class="top"><span class="name">${esc(o.name)}</span><span class="time">${o.time}</span></div>
      <div class="subj"><span>${esc(o.subject)}</span>${tags}${o.unread ? '<i class="unread-dot"></i>' : ''}</div>
      ${o.warn ? `<div class="warn"><i data-lucide="triangle-alert"></i>${esc(o.warn)}</div>` : `<div class="snip">${esc(o.snip)}</div>`}
    </div>${o.quick}</div>`;
}

function rowHtml(m) {
  const role = m.folder_role;
  const outgoing = role === 'sent' || role === 'drafts';
  const name = outgoing ? 'To: ' + (m.to || '(no recipient)') : m.from_name || m.from_addr || '(no sender)';
  const sus = m.trust.level === 'suspicious' && !outgoing;
  return itemHtml({
    cls: `${m.seen ? '' : ' unread'}${S.selected === m.id ? ' on' : ''}${S.checked.has(m.id) ? ' picked' : ''}`,
    attrs: `data-act="openMsg" data-id="${m.id}" draggable="true"`,
    pick: `<span class="pick" data-act="pick" data-id="${m.id}"><i data-lucide="check"></i></span>`,
    avatar: outgoing ? null : m.avatar,
    avatarHtml: avatarHtml(m.avatar, outgoing ? null : m.trust),
    ring: outgoing ? 'out' : m.trust.level,
    ringTip: outgoing ? 'Sent by you' : `${m.trust.label}. ${m.trust.reason}.`,
    name, nameTip: outgoing ? name : m.from_addr,
    subject: m.subject || '(no subject)',
    snip: m.snippet,
    warn: sus ? m.trust.label : '',
    unread: !m.seen,
    flag: `<button class="flag${m.flagged ? ' on' : ''}" data-act="aolFlag" data-id="${m.id}" title="${m.flagged ? 'Remove flag' : 'Flag this message'}"><i data-lucide="flag"></i></button>`,
    tags: `${S.pooled ? `<em class="folder-tag acct-tag" title="Received by ${esc(m.account)}">${esc(m.account.split('@')[0])}</em>` : ''}${S.query || S.pinned ? `<em class="folder-tag">${esc(m.folder)}</em>` : ''}`,
    time: `${m.has_attach ? '<i data-lucide="paperclip"></i>' : ''}${m.pinned ? '<i data-lucide="pin"></i>' : ''}${m.answered ? '<i data-lucide="reply"></i>' : ''}${esc(fmtTime(m.date))}`,
    quick: `<div class="quick">
      <button class="icon-btn sm" data-act="moveMenu" data-id="${m.id}" title="Move to folder"><i data-lucide="folder-input"></i></button>
      <button class="icon-btn sm" data-act="togglePin" data-id="${m.id}" title="${m.pinned ? 'Unpin' : 'Pin'}"><i data-lucide="${m.pinned ? 'pin-off' : 'pin'}"></i></button>
      <button class="icon-btn sm danger" data-act="trash" data-id="${m.id}" title="Delete"><i data-lucide="trash-2"></i></button></div>`,
  });
}

function draftRowHtml(d) {
  const name = d.to ? 'To: ' + d.to : '(no recipient yet)';
  return itemHtml({
    cls: ' draft', attrs: `data-act="openDraft" data-id="${d.id}"`, pick: '',
    avatar: null, avatarHtml: '<span class="avatar" style="--c:#5f6b7a;--s:38px"><i data-lucide="file-pen-line"></i></span>',
    ring: 'out', ringTip: 'Draft, not sent yet', name,
    subject: d.subject || '(no subject)',
    snip: d.body.trim().split('\n')[0].slice(0, 140),
    time: esc(fmtTime(d.updated)),
    quick: `<div class="quick"><button class="icon-btn sm danger" data-act="discardDraft" data-id="${d.id}" title="Discard draft"><i data-lucide="trash-2"></i></button></div>`,
  });
}

// AOL Mail's toolbar, in AOL's order: Delete, Spam, Keep as New, Move, Action. It acts on the ticked
// messages, or on the open one. Sits above the list, or above the message when it fills the window.
function aolActionsHtml() {
  const ids = aolTargets();
  const dis = ids.length ? '' : ' disabled';
  const junk = ids.length && ids.every(id => (S.rows.find(m => m.id === id) || S.detail?.msg)?.folder_role === 'junk');
  return `<button class="tb" data-act="aolDelete"${dis} title="Delete (Del)"><i data-lucide="trash-2"></i><span>Delete</span></button>
    ${junk ? `<button class="tb" data-act="aolNotSpam"${dis}><i data-lucide="shield-check"></i><span>Not Spam</span></button>` : `<button class="tb" data-act="aolSpam"${dis} title="Report as spam"><i data-lucide="shield-alert"></i><span>Spam</span></button>`}
    <button class="tb" data-act="aolKeepNew"${dis} title="Mark as unread so it stays new"><i data-lucide="mail"></i><span>Keep as New</span></button>
    <button class="tb" data-act="aolMove"${dis}><i data-lucide="folder-input"></i><span>Move</span><i data-lucide="chevron-down" class="car"></i></button>
    <button class="tb" data-act="aolAction"${dis}><span>Action</span><i data-lucide="chevron-down" class="car"></i></button>`;
}

function selAllHtml() {
  const n = S.checked.size;
  return `<span class="selall"><button class="icon-btn sm" data-act="selectAll" title="${n && n === S.rows.length ? 'Clear selection' : `Select all (${MOD.trim()}${MAC ? '' : '+'}A)`}"><i data-lucide="${n && n === S.rows.length ? 'square-check' : n ? 'square-minus' : 'square'}"></i></button><button class="icon-btn sm caret" data-act="selectMenu" title="Select read, unread…"><i data-lucide="chevron-down"></i></button></span>`;
}

// The toolbar row across the top of the mail, as in AOL Mail. With the reading pane off and a message
// open, it starts with Back.
function renderAolBar() {
  const bar = $('#aolbar');
  if (!bar) return;
  if (!aolView() || S.view !== 'mail') { bar.innerHTML = ''; return; }
  const m = S.detail?.msg, f = m && folder(m.folder_id);
  const back = S.pooled ? 'All inboxes' : S.query ? 'Search results' : S.pinned ? 'Pinned' : f ? AOL_LABEL[f.role] || f.name : listTitle();
  bar.innerHTML = ui.aolPane === 'off' && S.selected
    ? `<button class="tb" data-act="aolBack" title="Back (Esc)"><i data-lucide="arrow-left"></i><span>Back to ${esc(back)}</span></button><span class="tsep"></span>${aolActionsHtml()}`
    : `${selAllHtml()}<span class="tsep"></span>${aolActionsHtml()}<span class="grow"></span><button class="tb" data-act="aolSort" title="Sort messages"><span>Sort: ${esc(AOL_SORTS[ui.aolSort].replace(' (newest first)', ''))}</span><i data-lucide="chevron-down" class="car"></i></button>`;
}

function renderList() {
  const c = S.counts;
  const drafts = !S.pooled && !S.pinned && !S.query && S.level === 'all' && folder(S.folderId)?.role === 'drafts' ? myDrafts() : [];
  const chip = (k, label, dot) => `<button class="chip${S.level === k ? ' on' : ''}" data-act="level" data-level="${k}">${dot ? `<i class="dot" style="background:${dot}"></i>` : ''}${label} <em>${c[k] ?? 0}</em></button>`;
  const pinned = S.pinned || S.query ? [] : S.rows.filter(m => m.pinned);
  const rest = S.pinned || S.query ? S.rows : S.rows.filter(m => !m.pinned);
  const f = folder(S.folderId);
  const emptyText = S.query ? ['search-x', 'No matches', S.pooled ? 'Nothing in any account matches that search.' : 'Nothing in this account matches that search.']
    : S.level !== 'all' ? ['list-filter', 'Nothing in this filter', 'Switch to All to see every message.']
    : S.pinned ? ['pin', 'No pinned messages', 'Pin a message to keep it at the top of your inbox.']
    : ['inbox', 'This folder is empty', (S.sync[S.account] || {}).state === 'syncing' ? 'Mail is still downloading…' : 'Messages you move here will show up in this list.'];
  const n = S.checked.size;
  // Redrawing must not throw the reader back to the top of a list they scrolled down.
  const was = $('#list .rows'), top = was && renderList.key === S.listKey ? was.scrollTop : 0;
  renderList.key = S.listKey;
  const aol = aolView();
  $('#list').className = 'panel ' + (aol ? 'v-lines v-aol' : 'v-' + ui.list);
  const total = c[S.level];
  const selall = selAllHtml();
  // Checking for mail lives in the sidebar's status line, which is always on screen.
  $('#list').innerHTML = `${aol ? `
    <div class="aol-sub"><h2><span class="ttl">${esc(listTitle())}</span>${total ? `<span class="cnt">${fmtN(total)}</span>` : ''}</h2>${S.query ? '<button class="icon-btn sm" data-act="clearSearch" title="Clear search"><i data-lucide="x"></i></button>' : ''}
      <div class="chips">${chip('all', 'All')}${chip('trusted', 'Verified', LEVELS.trusted.color)}${chip('known', 'Known', LEVELS.known.color)}${chip('unknown', 'Unknown', LEVELS.unknown.color)}${chip('suspicious', 'Suspicious', LEVELS.suspicious.color)}</div></div>
    ${n && S.moreLocal && n === S.rows.length ? `<div class="bulk"><span>${n} selected <button class="link" data-act="selectEverything">Select all ${S.counts[S.level] ?? ''} in this list</button></span></div>` : ''}` : `
    <div class="list-head">
      ${selall}
      <h2><span class="ttl">${esc(listTitle())}</span>${total ? `<span class="cnt">${fmtN(total)}</span>` : ''}</h2>
      ${S.query ? '<button class="icon-btn" data-act="clearSearch" title="Clear search"><i data-lucide="x"></i></button>' : ''}
      <div class="seg-ctl views" role="group" aria-label="List style">${LIST_VIEWS.map(v => `<button class="${ui.list === v.id ? 'on' : ''}" data-act="listView" data-v="${v.id}" title="${esc(v.label)}" aria-label="${esc(v.label)}" aria-pressed="${ui.list === v.id}"><i data-lucide="${v.icon}"></i></button>`).join('')}</div>
      <button class="icon-btn" data-act="compose" title="New message"><i data-lucide="square-pen"></i></button></div>
    <div class="chips">${chip('all', 'All')}${chip('unread', 'Unread')}${chip('trusted', 'Verified', LEVELS.trusted.color)}${chip('known', 'Known', LEVELS.known.color)}${chip('unknown', 'Unknown', LEVELS.unknown.color)}${chip('suspicious', 'Suspicious', LEVELS.suspicious.color)}</div>
    ${n ? `<div class="bulk"><span>${n} selected${S.moreLocal && n === S.rows.length ? ` <button class="link" data-act="selectEverything">Select all ${S.counts[S.level] ?? ''} in this list</button>` : ''}</span>
      <button class="icon-btn sm" data-act="bulkMove" title="Move to folder"><i data-lucide="folder-input"></i></button>
      <button class="icon-btn sm" data-act="bulkRead" title="Mark as read"><i data-lucide="mail-open"></i></button>
      <button class="icon-btn sm" data-act="bulkSpam" title="Mark as spam"><i data-lucide="shield-alert"></i></button>
      <button class="icon-btn sm" data-act="bulkTrash" title="Delete"><i data-lucide="trash-2"></i></button>
      <button class="icon-btn sm" data-act="bulkClear" title="Clear selection"><i data-lucide="x"></i></button></div>` : ''}`}
    <div class="rows${n ? ' picking' : ''}">
      ${drafts.length ? `<div class="sect">Unsent drafts on ${HERE}</div>${drafts.map(draftRowHtml).join('')}${S.rows.length ? '<div class="sect">On the mail server</div>' : ''}` : ''}
      ${S.rows.length || drafts.length ? '' : `<div class="empty" style="margin-top:60px"><i data-lucide="${emptyText[0]}"></i><b>${emptyText[1]}</b>${emptyText[2]}</div>`}
      ${pinned.length ? `<div class="sect">Pinned</div>${pinned.map(rowHtml).join('')}<div class="sect">All messages</div>` : ''}
      ${rest.map(rowHtml).join('')}
      ${S.moreLocal ? `<div class="more"><button class="btn sm" data-act="moreLocal">Show more messages</button></div>` : S.more && S.level === 'all' && f ? `<div class="more"><button class="btn sm" data-act="older">Load older messages</button></div>` : ''}
    </div>`;
  if (top) $('#list .rows').scrollTop = top;
  renderAolBar();
}

// ---------- reader ----------

const FRAME_CSS = `html{color-scheme:light}body{margin:0;padding:2px;font:14.5px/1.55 "Segoe UI",system-ui,sans-serif;color:#1b1b1f;overflow-wrap:anywhere;background:#fff}
img{max-width:100%;height:auto}table{max-width:100%}a{color:#4a4ac4}.plain{white-space:pre-wrap;font:14.5px/1.6 "Segoe UI",system-ui,sans-serif}
blockquote{margin:8px 0;padding-left:12px;border-left:3px solid #dcdce4;color:#5c5e69}pre{white-space:pre-wrap}`;

function frameDoc(html, showImages) {
  const csp = `default-src 'none'; style-src 'unsafe-inline'; img-src data:${showImages ? ' https:' : ''}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none'`;
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp}"><meta http-equiv="x-dns-prefetch-control" content="off"><base target="_blank"><style>${FRAME_CSS}</style></head><body>${html}</body></html>`;
}

function mountFrame(host, html, showImages) {
  const f = document.createElement('iframe');
  f.className = 'mailframe';
  f.setAttribute('sandbox', 'allow-same-origin'); // no scripts, forms, popups or navigation
  f.setAttribute('referrerpolicy', 'no-referrer');
  f.srcdoc = frameDoc(html, showImages);
  f.addEventListener('load', () => {
    const doc = f.contentDocument;
    if (!doc) return;
    // Capped, and limited in how often it may grow, so a message styled to always be taller than its
    // frame cannot stretch the page without end.
    let last = 0, grown = 0;
    const fit = () => {
      const h = Math.min(40000, Math.max(80, doc.documentElement.scrollHeight));
      if (h === last || (h > last && ++grown > 60)) return;
      last = h;
      f.style.height = h + 'px';
    };
    const onLink = ev => {
      const a = ev.target.closest && ev.target.closest('a[href]');
      if (!a) return;
      ev.preventDefault();
      if (ev.type === 'click') linkDialog(a.getAttribute('href'), a.textContent.trim());
    };
    doc.addEventListener('click', onLink, true);
    doc.addEventListener('auxclick', onLink, true);
    doc.addEventListener('mousedown', () => closeMenu());
    doc.addEventListener('contextmenu', ev => {
      ev.preventDefault();
      const r = f.getBoundingClientRect();
      const a = ev.target.closest && ev.target.closest('a[href]');
      const sel = String(doc.getSelection() || '').trim();
      ctxMenu(r.left + ev.clientX, r.top + ev.clientY, [
        a && { icon: 'external-link', label: 'Open link…', run: () => linkDialog(a.getAttribute('href'), a.textContent.trim()) },
        a && { icon: 'link', label: 'Copy link address', run: () => copyText(a.getAttribute('href')) },
        a && '-',
        sel && { icon: 'copy', label: 'Copy', run: () => copyText(sel) },
        { icon: 'text-select', label: 'Select all', run: () => doc.getSelection().selectAllChildren(doc.body) },
      ]);
    });
    doc.addEventListener('load', fit, true);
    new ResizeObserver(fit).observe(doc.body);
    fit();
  });
  host.replaceChildren(f);
}

// Under the sender's address: who they are, whether the mail provider verified them, and what you can
// do about them, as a row of small chips. Hover one for the full story; the trust chip and the address
// open the sender's details.
function factsHtml(d) {
  const m = d.msg, t = m.trust, addr = esc(m.from_addr);
  const pass = v => v === 'pass', fail = v => ['fail', 'softfail', 'permerror'].includes(v);
  const checks = pass(d.dmarc) || (pass(d.spf) && pass(d.dkim)) ? ['ok', 'shield-check', 'Verified']
    : fail(d.dmarc) || (fail(d.spf) && fail(d.dkim)) ? ['bad', 'shield-x', 'Failed checks'] : ['na', 'shield', 'Not verified'];
  const say = v => v || 'none';
  const btn = (act, icon, tip, data = '', cls = '') => `<button class="fact icon${cls}" data-act="${act}" ${data} title="${esc(tip)}" aria-label="${esc(tip)}"><i data-lucide="${icon}"></i></button>`;
  const acts = [];
  if (t.level === 'unknown') acts.push(btn('status', 'user-check', 'I know this sender', `data-status="known" data-addr="${addr}"`), btn('status', 'ban', 'Block this sender…', `data-status="blocked" data-addr="${addr}"`, ' danger'));
  if (t.level === 'blocked') acts.push(btn('status', 'undo-2', 'Unblock this sender', `data-status="none" data-addr="${addr}"`));
  if (d.unsubscribe && !['suspicious', 'blocked'].includes(t.level)) acts.push(btn('unsubscribe', 'mail-x', `Unsubscribe from this mailing list. ${d.unsubscribe.url ? 'Opens the sender\'s page in your browser.' : 'Sends a short email to the sender.'}`));
  return `<div class="facts">
    <span class="fact p-${t.level}" title="${esc(`${t.label}. ${t.reason}.`)}"><i data-lucide="${LEVELS[t.level].icon}"></i><span>${esc(t.label)}</span></span>
    <span class="fact icon chk-${checks[0]}" title="${esc(`${checks[2]} by your mail provider. SPF ${say(d.spf)}, DKIM ${say(d.dkim)}, DMARC ${say(d.dmarc)}.`)}"><i data-lucide="${checks[1]}"></i></span>
    ${acts.length ? `<span class="fsep"></span>${acts.join('')}` : ''}</div>`;
}

function renderReader() {
  const d = S.detail;
  const main = $('#main');
  applyLayout();
  if (!d) {
    main.innerHTML = `<div class="empty"><i data-lucide="mail-open"></i><b>Select a message</b>Pick something from the list to read it here.</div>`;
    return;
  }
  const m = d.msg, t = m.trust;
  const role = m.folder_role, inJunk = role === 'junk';
  const outgoing = role === 'sent' || role === 'drafts';
  // Suspicious mail keeps its full-width warning: that one must not be missed.
  const unsafeList = d.unsubscribe && t.level === 'suspicious';
  const warn = !outgoing && t.level === 'suspicious' ? `<div class="notice n-suspicious"><i data-lucide="${LEVELS[t.level].icon}"></i><div class="grow"><b>${esc(t.label)}.</b> ${esc(t.reason)}.${unsafeList ? ' It also offers an unsubscribe link: do not use it, that would only confirm your address is real.' : ''}</div><div class="acts">${inJunk ? '' : `<button class="btn sm danger" data-act="spam" data-id="${m.id}"><i data-lucide="shield-alert"></i>Move to Spam</button>`}${unsafeList || inJunk ? `<button class="btn sm danger" data-act="status" data-status="blocked" data-addr="${esc(m.from_addr)}"><i data-lucide="ban"></i>Block</button>` : ''}</div></div>` : '';
  const imgs = d.remote_images && !S.showImages ? `<div class="notice n-plain"><i data-lucide="image-off"></i><div class="grow">Remote images are blocked so the sender cannot tell that you opened this${m.trackers ? ` (${m.trackers} tracking pixel${m.trackers === 1 ? '' : 's'} found)` : ''}.</div><div class="acts"><button class="btn sm" data-act="showImages">Load images</button></div></div>` : '';
  const atts = d.attachments.length ? `<div class="atts">${d.attachments.map(a => `<button class="att${a.risky ? ' risky' : ''}" data-act="saveAtt" data-index="${a.index}" title="Save to Downloads"><span class="ic"><i data-lucide="${a.risky ? 'file-warning' : 'paperclip'}"></i></span><span><b>${esc(a.name)}</b><small>${fmtSize(a.size)}${a.risky ? ' · can run code, be careful' : ''}</small></span></button>`).join('')}</div>` : '';
  if (aolView()) {
    // AOL's message view: subject on top, then the sender with Reply, Reply All and Forward beside it.
    renderAolBar();
    main.innerHTML = `
      <div class="reader-scroll aol-read">
        <h1>${esc(m.subject || '(no subject)')}</h1>
        <div class="aol-from">
          <div data-act="sender" data-addr="${esc(m.from_addr)}" style="cursor:pointer" title="Sender details">${avatarHtml(m.avatar, outgoing ? null : t, 40)}</div>
          <div class="who" data-act="sender" data-addr="${esc(m.from_addr)}"><b title="Sender details"><span class="nm">${esc(m.from_name || m.from_addr)}</span> <small>&lt;${esc(m.from_addr)}&gt;</small></b>
            <div class="aol-to">To: ${esc(m.to || '-')}${d.cc ? ` · Cc: ${esc(d.cc)}` : ''}${d.reply_to && d.reply_to !== m.from_addr ? ` · Replies go to ${esc(d.reply_to)}` : ''}</div>
            ${outgoing ? '' : factsHtml(d)}</div>
          <div class="aol-side"><span class="aol-when">${esc(fmtFull(m.date))}</span>
            <div class="aol-reply"><button class="tb" data-act="reply"><i data-lucide="reply"></i><span>Reply</span></button><button class="tb" data-act="replyAll"><i data-lucide="reply-all"></i><span>Reply All</span></button><button class="tb" data-act="forward"><i data-lucide="forward"></i><span>Forward</span></button></div></div>
        </div>
        ${warn}${imgs}
        <div id="frame"></div>
        ${atts}
      </div>`;
    return mountFrame($('#frame'), d.html, S.showImages);
  }
  main.innerHTML = `
    <div class="reader-head">
      <div data-act="sender" data-addr="${esc(m.from_addr)}" style="cursor:pointer" title="Sender details">${avatarHtml(m.avatar, outgoing ? null : t, 42)}</div>
      <div class="who" data-act="sender" data-addr="${esc(m.from_addr)}"><b title="Sender details"><span class="nm">${esc(m.from_name || m.from_addr)}</span></b><small title="Sender details">${esc(m.from_addr)}</small>${outgoing ? '' : factsHtml(d)}</div>
      <div class="tools">
        <button class="icon-btn" data-act="reply" title="Reply"><i data-lucide="reply"></i></button>
        <button class="icon-btn" data-act="replyAll" title="Reply all"><i data-lucide="reply-all"></i></button>
        <button class="icon-btn" data-act="forward" title="Forward"><i data-lucide="forward"></i></button>
        <span class="sep"></span>
        <button class="btn sm" data-act="moveMenu" data-id="${m.id}" title="Move to a folder"><i data-lucide="folder-input"></i>Move to</button>
        <button class="icon-btn${m.pinned ? ' on' : ''}" data-act="togglePin" data-id="${m.id}" title="${m.pinned ? 'Unpin' : 'Pin to top'}"><i data-lucide="pin"></i></button>
        <button class="icon-btn" data-act="unread" data-id="${m.id}" title="Mark as unread"><i data-lucide="mail"></i></button>
        ${inJunk ? `<button class="icon-btn" data-act="notSpam" data-id="${m.id}" title="Not spam"><i data-lucide="shield-check"></i></button>` : `<button class="icon-btn danger" data-act="spam" data-id="${m.id}" title="Mark as spam"><i data-lucide="shield-alert"></i></button>`}
        <button class="icon-btn danger" data-act="trash" data-id="${m.id}" title="${role === 'trash' ? 'Delete forever' : 'Delete'}"><i data-lucide="trash-2"></i></button>
      </div>
    </div>
    <div class="reader-scroll">
      <h1>${esc(m.subject || '(no subject)')}</h1>
      <div class="meta"><span>${esc(fmtFull(m.date))}</span><span><b>To</b> ${esc(m.to || '-')}</span>${d.cc ? `<span><b>Cc</b> ${esc(d.cc)}</span>` : ''}${d.reply_to && d.reply_to !== m.from_addr ? `<span><b>Replies go to</b> ${esc(d.reply_to)}</span>` : ''}</div>
      ${warn}
      ${imgs}
      <div id="frame"></div>
      ${atts}
    </div>`;
  mountFrame($('#frame'), d.html, S.showImages);
}

async function openMsg(id) {
  S.selected = id;
  let d;
  try { d = await call('get_message', { id }); } catch { if (S.selected === id) { S.selected = null; renderList(); icons(); } return; }
  if (S.selected !== id) return;
  S.detail = d;
  S.showImages = d.load_images;
  const row = S.rows.find(m => m.id === id);
  if (row && !row.seen) {
    row.seen = true;
    const f = folder(row.folder_id);
    if (f && f.unread > 0) f.unread--;
    if (row.folder_role === 'inbox' && S.pool?.unread > 0) S.pool.unread--;
  }
  renderSidebar();
  renderList();
  renderReader();
  icons();
}

// ---------- link safety ----------

const LINK_LEVEL = {
  official: { cls: 'n-trusted', icon: 'shield-check' },
  unknown: { cls: 'n-plain', icon: 'globe' },
  caution: { cls: 'n-unknown', icon: 'triangle-alert' },
  danger: { cls: 'n-suspicious', icon: 'octagon-alert' },
};

function shownHost(text) {
  const m = (text || '').match(/^(?:https?:\/\/)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?:[/?#]\S*)?$/i);
  return m ? m[1].toLowerCase().replace(/^www\./, '') : '';
}

async function linkDialog(href, text) {
  let u;
  try { u = new URL(href); } catch { return toast('That link is not a valid web address.', { error: true }); }
  if (u.protocol === 'mailto:') return openCompose({ to: decodeURIComponent(u.pathname) });
  if (!['http:', 'https:'].includes(u.protocol)) return toast(`Links of type "${u.protocol}" are not opened.`, { error: true });
  // Looked up locally: the site is not contacted until you choose to open it.
  const info = await call('inspect_link', { url: href });
  const host = info.host;
  const th = shownHost(text);
  const mismatch = th && host !== th && !host.endsWith('.' + th) ? th : '';
  const level = mismatch && info.level !== 'danger' ? 'danger' : info.level;
  const L = LINK_LEVEL[level];
  const who = info.kind === 'official' ? `<b>${esc(info.owner.name)}</b> official site`
    : info.kind === 'hosted' ? `Hosted on <b>${esc(info.owner.name)}</b>, published by someone else`
    : info.kind === 'shortener' ? `Short link by <b>${esc(info.owner.name)}</b>, destination hidden`
    : info.kind === 'redirect' ? `Forwarding link by <b>${esc(info.owner.name)}</b>, destination hidden`
    : 'Not a site this app knows. That is normal for small businesses and personal sites';
  const whoIcon = { official: 'building-2', hosted: 'users', shortener: 'shuffle', redirect: 'shuffle' }[info.kind] || 'circle-help';
  const notes = [...(mismatch ? [`The link text says ${mismatch} but it really goes to ${host}. This is a common trick in scam emails`] : []), ...info.danger, ...info.caution];
  const full = info.url;
  const i = full.indexOf(info.full_host);
  modal(`<div class="modal narrow"><div class="modal-head"><h2>Open this link?</h2><button class="icon-btn" data-act="closeModal"><i data-lucide="x"></i></button></div>
    <div class="modal-body">
      <div class="linkfacts">
        <div class="lf ${info.encrypted ? 'ok' : 'bad'}"><i data-lucide="${info.encrypted ? 'lock' : 'lock-open'}"></i><span><b>${info.encrypted ? 'Encrypted (HTTPS)' : 'Not encrypted (HTTP)'}</b><small>${info.encrypted ? 'Others cannot read what you send. This does not prove who runs the site.' : 'Anything you type could be read on the way.'}</small></span></div>
        <div class="lf ${info.kind === 'official' ? 'ok' : info.kind === 'unknown' ? '' : 'warn'}"><i data-lucide="${whoIcon}"></i><span><b>${esc(host)}</b><small>${who}</small></span></div>
      </div>
      ${notes.length ? `<div class="notice ${L.cls}"><i data-lucide="${L.icon}"></i><div class="grow">${notes.map(n => `<div>${esc(n)}.</div>`).join('')}</div></div>` : ''}
      <details class="urlmore"${level === 'danger' ? ' open' : ''}><summary>Show full address</summary><div class="urlbox">${esc(full.slice(0, i))}<b>${esc(info.full_host)}</b>${esc(full.slice(i + info.full_host.length))}</div></details>
    </div>
    <div class="modal-foot"><button class="btn" data-act="closeModal">Cancel</button><button class="btn ${level === 'danger' ? 'danger' : 'primary'}" id="golink"><i data-lucide="external-link"></i>${level === 'danger' ? 'Open anyway' : 'Open in browser'}</button></div></div>`);
  $('#golink').onclick = () => { closeModal(); call('open_link', { url: full }); };
}

// ---------- overlays ----------

function modal(html) {
  $('#overlay').innerHTML = `<div class="scrim top" data-act="closeModal"></div>${html}`;
  icons();
}
function closeModal() {
  $('#overlay').innerHTML = '';
}
function closeMenu() {
  document.querySelectorAll('.menu').forEach(m => m.remove());
}
function menuAt(anchor, html) {
  closeMenu();
  const m = document.createElement('div');
  m.className = 'menu';
  m.innerHTML = html;
  document.body.appendChild(m);
  const r = anchor.getBoundingClientRect();
  const w = m.offsetWidth, h = m.offsetHeight;
  m.style.left = Math.max(8, Math.min(r.left, innerWidth - w - 8)) + 'px';
  m.style.top = (r.bottom + h + 8 > innerHeight ? Math.max(8, r.top - h - 6) : r.bottom + 6) + 'px';
  icons();
  return m;
}

// ---------- right-click menus ----------

/// Items are {icon, label, run, danger}; '-' draws a line; empty entries are skipped.
function ctxMenu(x, y, items) {
  const live = items.filter(Boolean);
  while (live.length && live[live.length - 1] === '-') live.pop();
  if (!live.length) return closeMenu();
  const at = { getBoundingClientRect: () => ({ left: x, top: y, bottom: y - 4 }) };
  const m = menuAt(at, live.map((it, i) => it === '-' ? '<hr>' : `<button class="mi${it.danger ? ' danger' : ''}" data-i="${i}"><i data-lucide="${it.icon}"></i><span>${esc(it.label)}</span></button>`).join(''));
  m.classList.add('ctx');
  m.onclick = ev => { const b = ev.target.closest('[data-i]'); if (!b) return; ev.stopPropagation(); closeMenu(); live[Number(b.dataset.i)].run(at); };
}

async function copyText(text) {
  try { await navigator.clipboard.writeText(text); }
  catch {
    const t = document.createElement('textarea');
    t.value = text; t.style.cssText = 'position:fixed;opacity:0';
    document.body.appendChild(t); t.select(); document.execCommand('copy'); t.remove();
  }
  toast('Copied.');
}

function searchFor(q) {
  Object.assign(S, { view: 'mail', query: q, level: 'all', selected: null, detail: null });
  const box = $('#q'); if (box) box.value = q;
  loadList().then(() => render());
}

function rowMenu(x, y, id) {
  const m = S.rows.find(r => r.id === id);
  if (!m) return;
  const n = S.checked.size;
  if (S.checked.has(id) && n > 1) {
    return ctxMenu(x, y, [
      { icon: 'folder-input', label: `Move ${n} messages to…`, run: at => moveMenu(at, [...S.checked]) },
      { icon: 'mail-open', label: 'Mark as read', run: () => A.bulkRead() },
      { icon: 'mail', label: 'Mark as unread', run: async () => { await call('set_flag', { ids: [...S.checked], flag: 'seen', value: false }); S.checked.clear(); refresh({ keep: true }); } },
      { icon: 'shield-alert', label: 'Mark as spam', run: () => A.bulkSpam() },
      '-',
      { icon: 'trash-2', label: `Delete ${n} messages`, danger: true, run: () => A.bulkTrash() },
      { icon: 'x', label: 'Clear selection', run: () => A.bulkClear() },
    ]);
  }
  const el = { dataset: { id: String(id), addr: m.from_addr } };
  const role = m.folder_role, outgoing = role === 'sent' || role === 'drafts';
  const then = act => async () => { await openMsg(id); if (S.detail?.msg.id === id) A[act](); };
  ctxMenu(x, y, [
    { icon: 'mail-open', label: 'Open', run: () => openMsg(id) },
    { icon: 'reply', label: 'Reply', run: then('reply') },
    { icon: 'reply-all', label: 'Reply all', run: then('replyAll') },
    { icon: 'forward', label: 'Forward', run: then('forward') },
    '-',
    m.seen
      ? { icon: 'mail', label: aolView() ? 'Keep as New' : 'Mark as unread', run: async () => { await call('set_flag', { ids: [id], flag: 'seen', value: false }); if (S.selected === id) { S.selected = null; S.detail = null; } refresh(); } }
      : { icon: 'mail-open', label: 'Mark as read', run: async () => { await call('set_flag', { ids: [id], flag: 'seen', value: true }); refresh({ keep: true }); } },
    aolView() && { icon: 'flag', label: m.flagged ? 'Remove Flag' : 'Flag', run: () => setFlagged([id], !m.flagged) },
    { icon: m.pinned ? 'pin-off' : 'pin', label: m.pinned ? 'Unpin' : 'Pin to top', run: () => A.togglePin(el) },
    { icon: 'folder-input', label: 'Move to…', run: at => moveMenu(at, [id]) },
    { icon: 'square-check', label: S.checked.has(id) ? 'Unselect' : 'Select', run: () => A.pick(el) },
    '-',
    !outgoing && m.from_addr && { icon: 'user-round', label: 'Sender details', run: () => openSender(m.from_addr) },
    !outgoing && m.from_addr && { icon: 'search', label: 'All mail from this sender', run: () => searchFor(m.from_addr) },
    !outgoing && m.from_addr && { icon: 'copy', label: 'Copy sender address', run: () => copyText(m.from_addr) },
    '-',
    outgoing ? null : role === 'junk' ? { icon: 'shield-check', label: 'Not spam', run: () => A.notSpam(el) } : { icon: 'shield-alert', label: 'Mark as spam', run: () => A.spam(el) },
    { icon: 'trash-2', label: role === 'trash' ? 'Delete forever' : 'Delete', danger: true, run: () => A.trash(el) },
  ]);
}

// ---------- blocking: address, domain or ending ----------
const COMMON_ENDINGS = ['com', 'net', 'org', 'edu', 'gov', 'mil', 'int'];
const endingOf = addr => { const d = String(addr).split('@').pop() || ''; return d.includes('.') ? d.split('.').pop().toLowerCase() : ''; };
// What "block" can mean for one sender, as menu entries. Each runs the block and reports what happened.
function blockChoices(addr, account) {
  const dom = String(addr).split('@').pop() || '', end = endingOf(addr);
  return [
    { icon: 'at-sign', label: `Block ${addr}`, run: () => blockSender(addr, 'address', account) },
    dom && { icon: 'globe', label: `Block everything from ${dom}`, run: () => blockSender(addr, 'domain', account) },
    end && !COMMON_ENDINGS.includes(end) && { icon: 'asterisk', label: `Block everything ending in .${end}`, run: () => blockSender(addr, 'ending', account) },
  ];
}
function blockMenu(x, y, addr, account) { ctxMenu(x, y, blockChoices(addr, account)); }
async function blockSender(addr, scope, account) {
  const end = endingOf(addr);
  if (scope === 'ending' && !(await confirmBox(`Block everything ending in .${end}?`, `Mail from any address ending in .${end} will go straight to Spam. Senders you marked as known, people you have written to and verified businesses are still let through, so you can make exceptions in the Senders list.`, `Block .${end}`, true))) return;
  let n;
  try { n = await call('set_sender_status', { account: account ?? accountFor(addr), addr, status: 'blocked', wholeDomain: scope === 'domain', scope }); } catch { return; }
  const what = scope === 'ending' ? `Everything ending in .${end}` : scope === 'domain' ? `The domain of ${addr}` : addr;
  toast(`${what} is blocked.${n ? ` ${n} message${n === 1 ? '' : 's'} moved to Spam.` : ' Future mail goes straight to Spam.'}`);
  if (S.detail && (scope === 'address' ? S.detail.msg.from_addr === addr : true) && S.view === 'mail') {
    const gone = scope === 'address' || (scope === 'ending' ? endingOf(S.detail.msg.from_addr) === end : S.detail.msg.from_addr.split('@').pop().endsWith(addr.split('@').pop().split('.').slice(-2).join('.')));
    if (gone) { S.selected = null; S.detail = null; }
  }
  await refresh({ dash: true, keep: true });
  if (S.view === 'spam') { await loadRules(); render(); }
  if (window.refreshDrawer) refreshDrawer();
  if (S.selected) openMsg(S.selected); else if (S.view === 'mail') { renderReader(); icons(); }
}

function folderMenu(x, y, id) {
  const f = folder(id);
  if (!f) return;
  const el = { dataset: { id: String(id) } };
  ctxMenu(x, y, [
    { icon: 'folder-open', label: 'Open', run: () => A.openFolder(el) },
    f.unread > 0 && !['sent', 'drafts'].includes(f.role) && { icon: 'mail-open', label: 'Mark all as read', run: async () => {
      const r = await call('list_messages', { account: S.account, folder: id, pinned: false, pooled: false, level: 'unread', query: '', limit: 5000 });
      if (r.rows.length) await call('set_flag', { ids: r.rows.map(m => m.id), flag: 'seen', value: true });
      refresh({ keep: true });
    } },
    { icon: 'refresh-cw', label: 'Check for new mail', run: () => A.sync() },
    '-',
    { icon: 'folder-plus', label: 'New folder…', run: () => A.newFolder() },
    f.role === 'custom' && { icon: 'trash-2', label: 'Delete folder…', danger: true, run: () => A.deleteFolder(el) },
  ]);
}

function confirmBox(title, text, okLabel, danger) {
  return new Promise(res => {
    modal(`<div class="modal narrow"><div class="modal-head"><h2>${esc(title)}</h2></div><div class="modal-body"><p style="color:var(--text-2)">${esc(text)}</p></div>
      <div class="modal-foot"><button class="btn" id="cno">Cancel</button><button class="btn ${danger ? 'danger' : 'primary'}" id="cyes">${esc(okLabel)}</button></div></div>`);
    $('#cno').onclick = () => { closeModal(); res(false); };
    $('#cyes').onclick = () => { closeModal(); res(true); };
    $('.scrim.top').onclick = () => { closeModal(); res(false); };
  });
}

/// Shows the mail database's recovery key. With `encrypting`, also asks for the typed ENCRYPT that
/// replaces the unencrypted database with an encrypted copy.
async function recoveryModal(encrypting) {
  const key = await call('recovery_key');
  const mb = Math.max(1, Math.round((S.storage?.size || 0) / 1048576));
  const file = `${S.storage?.folder || '%LOCALAPPDATA%\\KestrelMail'}\\mail.db`;
  modal(`<div class="modal narrow"><div class="modal-head"><h2>${encrypting ? 'Encrypt mail on ' + HERE : 'Recovery key'}</h2></div><div class="modal-body">
    <p style="color:var(--text-2)">Save this key somewhere other than ${HERE}, for example in your password manager. If ${OSNAME} is reinstalled or your ${MAC ? 'Mac user account' : 'Windows account'} is lost, it is the only way to open the mail kept here.</p>
    <div class="keybox">${esc(key)}</div>
    <button class="btn sm" id="rcopy"><i data-lucide="copy"></i>Copy</button>
    ${encrypting
      ? `<p class="danger-note">This replaces the unencrypted mail database <code>${esc(file)}</code> (${mb} MB) with an encrypted copy, after checking that the copy holds every message. If both ${VAULT} and this recovery key are lost later, the mail, drafts, rules and sender notes on ${HERE} cannot be opened.</p>
        <div class="field"><label for="rconfirm">Type ENCRYPT to continue</label><input class="input" id="rconfirm" autocomplete="off" spellcheck="false"></div>`
      : `<p class="hint" style="margin-top:12px">To unlock with it after reinstalling ${OSNAME}, start <code>${esc(EXE)} --recovery-key</code> followed by the key. In other SQLCipher 4 tools, enter it without dashes, in lower case.</p>`}
  </div><div class="modal-foot"><button class="btn" data-act="closeModal">${encrypting ? 'Cancel' : 'Close'}</button>${encrypting ? '<button class="btn danger" id="rgo" disabled><i data-lucide="lock"></i>Encrypt</button>' : ''}</div></div>`);
  $('#rcopy').onclick = () => copyText(key);
  if (!encrypting) return;
  const inp = $('#rconfirm'), go = $('#rgo');
  inp.focus();
  inp.oninput = () => { go.disabled = inp.value.trim() !== 'ENCRYPT'; };
  go.onclick = async () => {
    go.disabled = inp.disabled = true;
    // The dialog stays until encrypting ends, so its result is always seen.
    $('.scrim.top').removeAttribute('data-act');
    $('.modal-foot [data-act="closeModal"]').disabled = true;
    go.textContent = 'Encrypting…';
    try { const msg = await call('encrypt_storage', { confirm: inp.value.trim() }); toast(msg); } catch { /* call() already showed the error */ }
    closeModal();
    S.storage = await call('storage_status');
    render();
  };
}

function promptBox(title, label, placeholder) {
  return new Promise(res => {
    modal(`<div class="modal narrow"><div class="modal-head"><h2>${esc(title)}</h2></div><div class="modal-body"><div class="field"><label>${esc(label)}</label><input class="input" id="pval" placeholder="${esc(placeholder)}" maxlength="60"></div></div>
      <div class="modal-foot"><button class="btn" id="cno">Cancel</button><button class="btn primary" id="cyes">Create</button></div></div>`);
    const done = v => { closeModal(); res(v); };
    $('#pval').focus();
    $('#pval').onkeydown = e => { if (e.key === 'Enter') done($('#pval').value.trim()); };
    $('#cno').onclick = () => done(null);
    $('#cyes').onclick = () => done($('#pval').value.trim());
    $('.scrim.top').onclick = () => done(null);
  });
}

// ---------- moving and organizing ----------

async function moveMenu(anchor, ids) {
  const picked = ids.map(id => S.rows.find(m => m.id === id) || (S.detail?.msg.id === id ? S.detail.msg : null)).filter(Boolean);
  const first = picked[0];
  if (!first) return;
  if (picked.some(m => m.account_id !== first.account_id)) return toast('These messages are in different accounts. Move one account\'s messages at a time.', { error: true });
  const account = first.account_id;
  const folders = account === S.account ? S.folders : await call('list_folders', { account });
  const fname = id => folders.find(f => f.id === id)?.name ?? 'folder';
  const cur = ids.length === 1 ? first?.folder_id : null;
  const item = f => `<button class="mi${f.id === cur ? ' cur' : ''}" data-move="${f.id}" ${f.id === cur ? 'disabled' : ''}><i data-lucide="${ROLE_ICON[f.role] || 'folder'}"></i><span>${esc(f.name)}</span>${f.id === cur ? '<small>here</small>' : ''}</button>`;
  const custom = folders.filter(f => f.role === 'custom');
  const sys = folders.filter(f => ['inbox', 'archive'].includes(f.role));
  const canRule = ids.length === 1 && first && !['sent', 'drafts'].includes(first.folder_role) && first.from_addr;
  const m = menuAt(anchor, `
    <div class="mh">${account === S.account ? 'Your folders' : 'Folders in ' + esc(first.account)}</div>
    ${custom.map(item).join('') || '<div class="muted" style="padding:4px 9px 6px;font-size:12.5px">No folders yet. Create one below.</div>'}
    <div class="newf"><input class="input" placeholder="New folder name" maxlength="60"><button class="btn sm primary" data-newf>Create</button></div>
    <hr>${sys.map(item).join('')}
    ${canRule ? `<hr><label class="chk"><input type="checkbox" id="always"><span>Always move mail from <b>${esc(first.from_addr)}</b> to the folder I pick</span></label>` : ''}`);
  const go = async fid => {
    const always = $('#always', m)?.checked;
    closeMenu();
    if (always) {
      const n = await call('set_file_rule', { account, addr: first.from_addr, folder: fid, wholeDomain: false });
      toast(`Mail from ${first.from_addr} now goes to ${fname(fid)}. ${n} moved.`);
      S.checked.clear();
      await afterRemove(ids);
    } else {
      await moveIds(ids, fid, fname(fid));
    }
  };
  m.addEventListener('click', async ev => {
    const b = ev.target.closest('[data-move]');
    if (b) return go(Number(b.dataset.move));
    if (ev.target.closest('[data-newf]')) createAndMove();
  });
  const input = $('.newf input', m);
  const createAndMove = async () => {
    const name = input.value.trim();
    if (!name) return input.focus();
    const f = await call('create_folder', { account, name });
    folders.push(f);
    go(f.id);
  };
  input.onkeydown = e => { if (e.key === 'Enter') createAndMove(); };
}

// The account a sender's mail arrived in: the open message's, or the mailing-list row's. In the pooled
// inbox that is often not the account picked in the sidebar.
function accountFor(addr) {
  if (S.view === 'mail' && S.detail?.msg.from_addr === addr) return S.detail.msg.account_id;
  if (S.view === 'spam') return S.subs.find(x => x.addr === addr)?.account_id ?? S.account;
  return S.account;
}

async function afterRemove(ids) {
  if (ids.includes(S.selected)) {
    const i = S.rows.findIndex(m => m.id === S.selected);
    const next = S.rows.slice(i + 1).find(m => !ids.includes(m.id)) || S.rows.slice(0, i).reverse().find(m => !ids.includes(m.id));
    S.selected = null;
    S.detail = null;
    await refresh({ dash: true });
    renderReader();
    icons();
    if (next && S.rows.some(m => m.id === next.id)) openMsg(next.id);
    return;
  }
  await refresh({ dash: true });
}

async function moveIds(ids, fid, name) {
  const first = S.rows.find(m => m.id === ids[0]) ?? S.detail?.msg;
  const from = first?.folder_id;
  const n = await call('move_messages', { ids, folder: fid });
  if (!n) return toast('Nothing was moved. A message can only go to a folder in its own account.', { error: true });
  S.checked.clear();
  const demo = S.accounts.find(a => a.id === first?.account_id)?.auth === 'demo';
  toast(`${n === 1 ? 'Message' : n + ' messages'} moved to ${name ?? folder(fid)?.name ?? 'folder'}.`, demo && from ? { action: 'Undo', onAction: async () => { await call('move_messages', { ids, folder: from }); refresh({ dash: true }); } } : {});
  await afterRemove(ids);
}

// ---------- compose ----------

function quote(d) {
  const body = (d.text || '').trim().split('\n').map(l => '> ' + l).join('\n');
  return `\n\nOn ${fmtFull(d.msg.date)}, ${d.msg.from_name || d.msg.from_addr} wrote:\n${body}`;
}

function openCompose(init = {}) {
  // A message already being written is kept as a draft before the new one takes its place.
  if (S.compose) { clearTimeout(draftTimer); saveDraft(S.compose); }
  S.compose = Object.assign({ to: '', cc: '', bcc: '', subject: '', body: '', files: [], in_reply_to: '', references: '', replyToId: null, showCc: false, account: S.account, draftId: 0, dirty: false }, init);
  if (!S.accounts.some(a => a.id === S.compose.account)) S.compose.account = S.account;
  S.compose.showCc = !!(S.compose.cc || S.compose.bcc);
  renderCompose();
  const c = $('#compose');
  (S.compose.to ? $('textarea', c) : $('[data-f=to]', c)).focus();
  if (S.compose.to) $('textarea', c).setSelectionRange(0, 0);
}

let draftTimer = null;
// Saves for one message run one after another, so two can never create two drafts.
function saveDraft(c) {
  if (!c) return Promise.resolve();
  c.saving = (c.saving || Promise.resolve()).then(() => saveDraftNow(c));
  return c.saving;
}
async function saveDraftNow(c) {
  if (!c.dirty || c.sent || c.discarded) return;
  c.dirty = false;
  try {
    // Nothing written (typed, then erased): no draft is kept.
    if (![c.to, c.cc, c.bcc, c.subject, c.body].some(v => (v || '').trim())) {
      if (c.draftId) { await T.core.invoke('delete_draft', { id: c.draftId }); c.draftId = 0; }
    } else {
      c.draftId = await T.core.invoke('save_draft', { draft: { id: c.draftId, account_id: c.account, to: c.to, cc: c.cc, bcc: c.bcc, subject: c.subject, body: c.body, in_reply_to: c.in_reply_to, references: c.references, reply_to_id: c.replyToId } });
      // Sent or discarded while this save was on its way: the copy just written is removed again.
      if (c.discarded || c.sent) { await T.core.invoke('delete_draft', { id: c.draftId }); c.draftId = 0; }
    }
    S.drafts = await T.core.invoke('list_drafts');
    if (S.account && S.view === 'mail') { renderSidebar(); if (folder(S.folderId)?.role === 'drafts' && !S.pooled) renderList(); icons(); }
  } catch { c.dirty = true; }
}
async function dropDraft(id) {
  if (id) await call('delete_draft', { id });
  S.drafts = await call('list_drafts');
  if (S.account && S.view === 'mail') { renderSidebar(); renderList(); icons(); }
}

function renderCompose() {
  const c = S.compose, host = $('#compose');
  if (!c) { host.innerHTML = ''; return; }
  host.innerHTML = `<div class="composer">
    <div class="ch"><span>${esc(c.subject || 'New message')}</span><button class="icon-btn" data-act="closeCompose" title="Close and keep as draft"><i data-lucide="x"></i></button></div>
    <div class="line"><label>To</label><input data-f="to" value="${esc(c.to)}" placeholder="name@example.com, another@example.com" spellcheck="false">${c.showCc ? '' : '<button class="link" data-act="showCc">Cc Bcc</button>'}</div>
    ${c.showCc ? `<div class="line"><label>Cc</label><input data-f="cc" value="${esc(c.cc)}" spellcheck="false"></div><div class="line"><label>Bcc</label><input data-f="bcc" value="${esc(c.bcc)}" spellcheck="false"></div>` : ''}
    <div class="line"><label>Subject</label><input data-f="subject" value="${esc(c.subject)}"></div>
    <textarea data-f="body" placeholder="Write your message">
${esc(c.body)}</textarea>
    ${c.files.length ? `<div class="files">${c.files.map((f, i) => `<span><i data-lucide="paperclip"></i>${esc(f.name)} <em class="muted">${fmtSize(f.size)}</em><button class="icon-btn sm" data-act="dropFile" data-i="${i}"><i data-lucide="x"></i></button></span>`).join('')}</div>` : ''}
    <div class="cf"><button class="btn primary" data-act="send" id="sendbtn"><i data-lucide="send"></i>Send</button><button class="icon-btn" data-act="attach" title="Attach files"><i data-lucide="paperclip"></i></button><span class="grow">From ${S.accounts.length > 1 ? `<select class="from" data-f="account">${S.accounts.map(a => `<option value="${a.id}"${a.id === c.account ? ' selected' : ''}>${esc(a.email)}</option>`).join('')}</select>` : esc(acct().email)} · plain text</span></div></div>`;
  host.oninput = e => {
    const f = e.target.dataset.f;
    if (!f) return;
    c[f] = f === 'account' ? Number(e.target.value) : e.target.value;
    // What you type is saved on this PC a moment after you stop, so nothing is lost if the window closes.
    c.dirty = true;
    clearTimeout(draftTimer);
    draftTimer = setTimeout(() => saveDraft(c), 1200);
  };
  icons();
}

// ---------- AOL-style view: helpers ----------

function runSearch(v) {
  Object.assign(S, { query: String(v || '').trim(), view: 'mail', level: 'all', selected: null, detail: null });
  loadList().then(() => { render(); $('#q')?.focus(); });
}

async function setFlagged(ids, value) {
  await call('set_flag', { ids, flag: 'flagged', value });
  for (const m of S.rows) if (ids.includes(m.id)) m.flagged = value;
  if (S.detail && ids.includes(S.detail.msg.id)) S.detail.msg.flagged = value;
  toast(value ? (ids.length === 1 ? 'Flagged.' : `${ids.length} messages flagged.`) : 'Flag removed.');
  if (S.level === 'flagged') { S.checked.clear(); return refresh({ keep: true }); }
  renderList(); icons();
}

// Printing: Windows prints the window itself; on macOS the app opens the system print dialog.
// The print styles show just the open message.
function printMessage() {
  if (MAC) call('print_view'); else window.print();
}

// Miniature windows for the "how should this look" choice.
const aolPreview = () => `<span class="aprev" data-theme="aol"><i class="ap-top"><u></u></i><i class="ap-side"><u></u></i><i class="ap-list"><u></u><u></u><u></u><u></u><u></u><u></u></i><i class="ap-read"><u></u><u></u><u></u></i></span>`;
const appPreview = () => `<span class="tprev" data-theme="${ui.theme}"><i class="tp-side"></i><i class="tp-col"><u></u><u></u><u></u></i><i class="tp-read"><u></u><u></u><u></u><u></u></i></span>`;

// Asked once, the first time an AOL address is opened. "Decide later" (or Esc) asks again next time.
function askLook() {
  const a = acct();
  if (!isAolAccount(a) || ui.looks[a.id] || $('#overlay').innerHTML) return;
  modal(`<div class="modal"><div class="modal-head"><h2>How should ${esc(a.email)} look?</h2></div>
    <div class="modal-body"><p style="color:var(--text-2)">This is an AOL address. Kestrel Mail can lay it out like AOL Mail on the web, with the buttons where you are used to them, or use its own design.</p>
      <div class="looks">
        <button class="look" data-look="aol">${aolPreview()}<b>AOL-style view</b><small>Search across the top, Compose on the left, and Delete, Spam, Keep as New, Move and Action above your mail.</small></button>
        <button class="look" data-look="app">${appPreview()}<b>Kestrel view</b><small>The app's own design, with cards or lines and colour themes.</small></button>
      </div>
      <p class="hint" style="margin-top:10px">You can change this any time in Settings, under Appearance.</p></div>
    <div class="modal-foot"><button class="btn" data-act="closeModal">Decide later</button></div></div>`);
  document.querySelectorAll('#overlay .look').forEach(b => { b.onclick = () => { closeModal(); setLook(a.id, b.dataset.look); }; });
  $('#overlay .look').focus();
}

function setLook(id, look) {
  ui.looks[id] = look;
  saveUi();
  S.checked.clear();
  if (id === S.account) { S.selected = null; S.detail = null; loadList().then(() => render()); } else render();
}

// ---------- actions ----------

const A = {
  addAccount: () => accountModal(),
  splashSkip: () => { SPL.track.forEach(id => SPL.skipped.add(id)); SPL.track.clear(); SPL.finished = false; splashHide(); },
  demo: async () => { const id = await call('add_demo_account'); S.accounts = (await call('bootstrap')).accounts; useAccount(id); },
  go: el => { S.view = el.dataset.view; S.query = ''; (async () => { if (S.view === 'dashboard') await loadDash(); if (S.view === 'senders') await loadSenders(); if (S.view === 'spam') await loadRules(); if (S.view === 'settings') S.storage = await call('storage_status'); render(); })(); },
  openPooled: async () => { Object.assign(S, { view: 'mail', pooled: true, pinned: false, query: '', level: 'all', selected: null, detail: null }); S.checked.clear(); await loadList(); render(); },
  openFolder: async el => { Object.assign(S, { view: 'mail', folderId: Number(el.dataset.id), pinned: false, pooled: false, query: '', level: 'all', selected: null, detail: null }); S.checked.clear(); await loadList(); render(); },
  openPinned: async () => { Object.assign(S, { view: 'mail', pinned: true, pooled: false, query: '', level: 'all', selected: null, detail: null }); S.checked.clear(); await loadList(); render(); },
  level: async el => { S.level = el.dataset.level; await loadList(); renderList(); icons(); },
  clearSearch: async () => { S.query = ''; const q = $('#q'); if (q) { q.value = ''; q.blur(); } await loadList(); render(); },
  openMsg: el => openMsg(Number(el.dataset.id)),
  pick: (el, ev) => {
    const id = Number(el.dataset.id);
    // Shift-click selects everything between the last tick and this one, in the order shown.
    const order = (S.pinned || S.query ? S.rows : [...S.rows.filter(m => m.pinned), ...S.rows.filter(m => !m.pinned)]).map(m => m.id);
    const a = order.indexOf(S.lastPick), b = order.indexOf(id);
    if (ev?.shiftKey && a >= 0 && b >= 0) order.slice(Math.min(a, b), Math.max(a, b) + 1).forEach(i => S.checked.add(i));
    else S.checked.has(id) ? S.checked.delete(id) : S.checked.add(id);
    S.lastPick = id;
    renderList(); icons();
  },
  selectAll: () => {
    const all = S.rows.length && S.checked.size === S.rows.length;
    S.checked.clear();
    if (!all) S.rows.forEach(m => S.checked.add(m.id));
    renderList(); icons();
  },
  selectMenu: el => {
    const pick = keep => () => { S.checked.clear(); S.rows.filter(keep).forEach(m => S.checked.add(m.id)); renderList(); icons(); };
    const r = el.getBoundingClientRect();
    ctxMenu(r.left - 24, r.bottom + 6, [
      { icon: 'square-check', label: 'All', run: pick(() => true) },
      { icon: 'square', label: 'None', run: pick(() => false) },
      '-',
      { icon: 'mail-open', label: 'Read', run: pick(m => m.seen) },
      { icon: 'mail', label: 'Unread', run: pick(m => !m.seen) },
      { icon: 'pin', label: 'Pinned', run: pick(m => m.pinned) },
      { icon: 'paperclip', label: 'With attachments', run: pick(m => m.has_attach) },
    ]);
  },
  // Beyond the rows on screen: every message in this folder, search or filter.
  selectEverything: async () => { S.limit = 5000; await loadList(); S.rows.forEach(m => S.checked.add(m.id)); renderList(); icons(); },
  bulkClear: () => { S.checked.clear(); renderList(); icons(); },
  bulkMove: el => moveMenu(el, [...S.checked]),
  bulkRead: async () => { await call('set_flag', { ids: [...S.checked], flag: 'seen', value: true }); S.checked.clear(); refresh(); },
  bulkSpam: async () => { const ids = [...S.checked]; await call('mark_spam', { ids, block: false }); S.checked.clear(); toast(`${ids.length} moved to Spam.`); afterRemove(ids); },
  bulkTrash: async () => { const ids = [...S.checked]; await call('trash_messages', { ids }); S.checked.clear(); afterRemove(ids); },
  moveMenu: el => moveMenu(el, [Number(el.dataset.id)]),
  togglePin: async el => {
    const id = Number(el.dataset.id);
    const m = S.rows.find(x => x.id === id) || S.detail?.msg;
    await call('set_pinned', { id, value: !m.pinned });
    if (S.detail?.msg.id === id) S.detail.msg.pinned = !m.pinned;
    await loadList(); renderList(); if (S.detail?.msg.id === id) renderReader(); icons();
  },
  unread: async el => { const id = Number(el.dataset.id); await call('set_flag', { ids: [id], flag: 'seen', value: false }); S.selected = null; S.detail = null; await refresh(); renderReader(); icons(); },
  trash: async el => {
    const id = Number(el.dataset.id);
    // One delete at a time: a held-down key must not send the same message twice.
    if (A.trashing) return;
    A.trashing = true;
    try {
      const m = S.rows.find(x => x.id === id) || S.detail?.msg;
      if (m?.folder_role === 'trash' && !(await confirmBox('Delete forever?', 'This message will be removed from the mail server and cannot be recovered.', 'Delete forever', true))) return;
      await call('trash_messages', { ids: [id] });
      await afterRemove([id]);
    } finally { A.trashing = false; }
  },
  spam: async el => {
    const id = Number(el.dataset.id);
    const m = S.rows.find(x => x.id === id) || S.detail?.msg;
    await call('mark_spam', { ids: [id], block: false });
    toast('Moved to Spam.', m?.from_addr ? { action: 'Also block sender…', onAction: () => blockMenu(Math.max(12, innerWidth / 2 - 150), Math.max(12, innerHeight - 250), m.from_addr, m.account_id ?? S.account) } : {});
    afterRemove([id]);
  },
  notSpam: async el => { const id = Number(el.dataset.id); await call('not_spam', { ids: [id] }); toast('Moved back to Inbox.'); afterRemove([id]); },
  status: async el => {
    const { addr, status } = el.dataset;
    // Blocking first asks how wide: this address, the whole domain, or everything at that ending.
    if (status === 'blocked') { const r = el.getBoundingClientRect(); return blockMenu(r.left, r.bottom + 6, addr); }
    await call('set_sender_status', { account: accountFor(addr), addr, status, wholeDomain: false });
    toast(status === 'known' ? `${addr} is now a known sender.` : `${addr} is no longer blocked.`);
    await refresh({ dash: true, keep: true });
    if (S.selected) openMsg(S.selected); else if (S.view === 'mail') { renderReader(); icons(); }
  },
  showImages: () => { S.showImages = true; renderReader(); icons(); },
  unsubscribe: el => {
    // From the reader, or from a row in the mailing-list table on the Spam control page.
    const s = el?.dataset.addr ? S.subs.find(x => x.addr === el.dataset.addr) : null;
    const how = s ? s.unsubscribe : S.detail?.unsubscribe;
    const account = s ? s.account_id : S.detail?.msg.account_id;
    if (!how) return;
    if (how.url) return linkDialog(how.url, '');
    openCompose({ to: how.mailto, subject: how.subject || 'unsubscribe', body: 'unsubscribe', account });
    toast('Press Send to ask this sender to take you off their list.');
  },
  saveAtt: async el => {
    const a = S.detail.attachments.find(x => x.index === Number(el.dataset.index));
    if (a.risky && !(await confirmBox('Save this file?', `"${a.name}" is a type of file that can run code or imitate a sign-in page. Only save it if you were expecting it from this sender.`, 'Save anyway', true))) return;
    const r = await call('save_attachment', { id: S.detail.msg.id, index: a.index });
    toast(`Saved ${r.name} to Downloads.${r.marked ? '' : ` ${OSNAME} could not tag it as downloaded from the internet, so open it with care.`}`, { action: 'Show in folder', onAction: () => call('reveal_file', { path: r.path }) });
  },
  sender: el => el.dataset.addr && openSender(el.dataset.addr),
  sync: async () => {
    const list = (S.pooled ? S.accounts : [acct()]).filter(a => a.auth !== 'demo');
    if (!list.length) return toast('The sample mailbox has nothing to check.');
    for (const a of list) await call('sync_now', { account: a.id });
  },
  syncError: () => toast((S.sync[S.account] || {}).message || 'Sync failed.', { error: true, action: 'Try again', onAction: () => A.sync() }),
  listView: el => { ui.list = el.dataset.v; saveUi(); renderList(); icons(); },
  // The AOL-style view's buttons.
  runSearch: () => runSearch($('#q')?.value),
  aolSmart: async el => {
    const inbox = byRole('inbox');
    if (!inbox) return;
    Object.assign(S, { view: 'mail', folderId: inbox.id, pinned: false, pooled: false, query: '', level: el.dataset.level, selected: null, detail: null });
    S.checked.clear(); await loadList(); render();
  },
  aolBack: () => { S.selected = null; S.detail = null; render(); },
  aolDelete: () => { if (S.checked.size) return A.bulkTrash(); if (S.detail) return A.trash({ dataset: { id: S.detail.msg.id } }); },
  aolSpam: () => { if (S.checked.size) return A.bulkSpam(); if (S.detail) return A.spam({ dataset: { id: S.detail.msg.id } }); },
  aolNotSpam: async () => {
    const ids = aolTargets();
    if (!ids.length) return;
    await call('not_spam', { ids }); S.checked.clear();
    toast(ids.length === 1 ? 'Moved back to Inbox.' : `${ids.length} messages moved back to Inbox.`);
    afterRemove(ids);
  },
  // AOL's "Keep as New": the message goes back to unread and you return to your mail.
  aolKeepNew: async () => {
    const ids = aolTargets();
    if (!ids.length) return;
    await call('set_flag', { ids, flag: 'seen', value: false });
    S.checked.clear();
    if (ids.includes(S.selected)) { S.selected = null; S.detail = null; }
    toast(ids.length === 1 ? 'Kept as new.' : `${ids.length} messages kept as new.`);
    await refresh(); renderReader(); icons();
  },
  aolMove: el => { const ids = aolTargets(); if (ids.length) moveMenu(el, ids); },
  aolFlag: el => { const id = Number(el.dataset.id); const m = S.rows.find(x => x.id === id); setFlagged([id], !m?.flagged); },
  aolAction: el => {
    const ids = aolTargets();
    if (!ids.length) return;
    const rows = ids.map(id => S.rows.find(m => m.id === id) || (S.detail?.msg.id === id ? S.detail.msg : null)).filter(Boolean);
    const one = rows.length === 1 ? rows[0] : null;
    const theirs = one && one.from_addr && !['sent', 'drafts'].includes(one.folder_role);
    const flagged = rows.length && rows.every(m => m.flagged);
    const r = el.getBoundingClientRect();
    ctxMenu(r.left, r.bottom + 4, [
      { icon: 'mail-open', label: 'Mark as Read', run: async () => { await call('set_flag', { ids, flag: 'seen', value: true }); S.checked.clear(); refresh({ keep: true }); } },
      { icon: 'flag', label: flagged ? 'Remove Flag' : 'Flag', run: () => setFlagged(ids, !flagged) },
      one && { icon: one.pinned ? 'pin-off' : 'pin', label: one.pinned ? 'Unpin' : 'Pin to Top', run: () => A.togglePin({ dataset: { id: String(one.id) } }) },
      S.detail && one && S.detail.msg.id === one.id && { icon: 'printer', label: 'Print', run: () => printMessage() },
      theirs && '-',
      theirs && { icon: 'user-round', label: 'Sender Details', run: () => openSender(one.from_addr) },
      theirs && { icon: 'search', label: 'All Mail from This Sender', run: () => searchFor(one.from_addr) },
      theirs && { icon: 'ban', label: 'Block Sender…', danger: true, run: () => blockMenu(r.left, r.bottom + 4, one.from_addr, one.account_id) },
    ]);
  },
  aolSort: el => {
    const r = el.getBoundingClientRect();
    ctxMenu(Math.max(8, r.right - 232), r.bottom + 4, Object.entries(AOL_SORTS).map(([k, label]) => ({ icon: ui.aolSort === k ? 'check' : 'arrow-down-up', label, run: async () => { ui.aolSort = k; saveUi(); await loadList(); renderList(); icons(); } })));
  },
  setLook: el => setLook(Number(el.dataset.id), el.dataset.look),
  setAolPane: el => { ui.aolPane = el.dataset.pane; saveUi(); render(); },
  setTheme: el => { ui.theme = el.dataset.themeId; saveUi(); applyTheme(); render(); },
  older: async el => { el.disabled = true; el.textContent = 'Loading…'; try { await call('load_older', { folder: S.folderId }); } catch { el.disabled = false; el.textContent = 'Load older messages'; } },
  moreLocal: async () => { S.limit += 600; await loadList(); renderList(); icons(); },
  newFolder: async () => { const name = await promptBox('New folder', 'Folder name', 'e.g. Receipts'); if (!name) return; await call('create_folder', { account: S.account, name }); await refresh(); },
  deleteFolder: async el => {
    const f = folder(Number(el.dataset.id));
    if (!(await confirmBox(`Delete "${f.name}"?`, `The folder and the ${f.total} message${f.total === 1 ? '' : 's'} in it will be deleted from the mail server. This cannot be undone.`, 'Delete folder', true))) return;
    await call('delete_folder', { folder: f.id });
    if (S.folderId === f.id) S.folderId = byRole('inbox')?.id;
    refresh();
  },
  compose: () => openCompose(),
  reply: () => { const d = S.detail; openCompose({ to: d.reply_to || d.msg.from_addr, subject: /^re:/i.test(d.msg.subject) ? d.msg.subject : 'Re: ' + d.msg.subject, body: quote(d), in_reply_to: d.message_id, references: d.refs, replyToId: d.msg.id, account: d.msg.account_id }); },
  replyAll: () => {
    const d = S.detail, me = (S.accounts.find(a => a.id === d.msg.account_id) || acct()).email.toLowerCase();
    const others = [d.msg.to, d.cc].filter(Boolean).join(', ').split(',').map(s => s.trim()).filter(s => s && !s.toLowerCase().includes(me));
    openCompose({ to: d.reply_to || d.msg.from_addr, cc: others.join(', '), subject: /^re:/i.test(d.msg.subject) ? d.msg.subject : 'Re: ' + d.msg.subject, body: quote(d), in_reply_to: d.message_id, references: d.refs, replyToId: d.msg.id, account: d.msg.account_id });
  },
  forward: () => { const d = S.detail; openCompose({ account: d.msg.account_id, subject: /^fwd?:/i.test(d.msg.subject) ? d.msg.subject : 'Fwd: ' + d.msg.subject, body: `\n\n---------- Forwarded message ----------\nFrom: ${d.msg.from_name} <${d.msg.from_addr}>\nDate: ${fmtFull(d.msg.date)}\nSubject: ${d.msg.subject}\nTo: ${d.msg.to}\n\n${(d.text || '').trim()}` }); },
  showCc: () => { S.compose.showCc = true; renderCompose(); },
  closeCompose: async () => {
    const c = S.compose;
    clearTimeout(draftTimer);
    await saveDraft(c);
    if (c.dirty) return toast('The draft could not be saved, so the message was left open.', { error: true });
    if (S.compose === c) { S.compose = null; renderCompose(); }
    if (c.draftId) toast(`Saved to Drafts on ${HERE}.`, { action: 'Discard', onAction: () => {
      c.discarded = true;
      if (S.compose && S.compose.draftId === c.draftId) { S.compose.discarded = true; clearTimeout(draftTimer); S.compose = null; renderCompose(); }
      dropDraft(c.draftId);
    } });
  },
  openDraft: el => {
    const d = S.drafts.find(x => x.id === Number(el.dataset.id));
    if (d) openCompose({ to: d.to, cc: d.cc, bcc: d.bcc, subject: d.subject, body: d.body, in_reply_to: d.in_reply_to, references: d.references, replyToId: d.reply_to_id, account: d.account_id, draftId: d.id });
  },
  discardDraft: async el => { const id = Number(el.dataset.id); if (S.compose?.draftId === id) { S.compose.discarded = true; S.compose = null; renderCompose(); } await dropDraft(id); },
  attach: async () => { const files = await call('pick_files'); S.compose.files.push(...files); renderCompose(); },
  dropFile: el => { S.compose.files.splice(Number(el.dataset.i), 1); renderCompose(); },
  send: async () => {
    const c = S.compose, btn = $('#sendbtn');
    if (!c.to.trim() && !c.cc.trim() && !c.bcc.trim()) return toast('Add at least one recipient.', { error: true });
    if (!c.subject.trim() && !(await confirmBox('Send without a subject?', 'This message has no subject line.', 'Send anyway'))) return;
    btn.disabled = true; btn.lastChild.textContent = 'Sending…';
    try {
      const from = S.accounts.find(a => a.id === c.account) || acct();
      await call('send_mail', { account: from.id, mail: { to: c.to, cc: c.cc, bcc: c.bcc, subject: c.subject, body: c.body, in_reply_to: c.in_reply_to, references: c.references, attachments: c.files.map(f => f.path) }, replyToId: c.replyToId });
      clearTimeout(draftTimer); c.sent = true;
      // Only this message is closed; another one opened while it was sending stays.
      if (S.compose === c) { S.compose = null; renderCompose(); }
      await c.saving;
      if (c.draftId) await dropDraft(c.draftId);
      toast(from.auth === 'demo' ? 'Sample mailbox: saved to Sent, nothing was actually sent.' : 'Message sent.'); refresh();
    } catch { btn.disabled = false; btn.lastChild.textContent = 'Send'; }
  },
  closeModal: () => closeModal(),
  showRecoveryKey: () => recoveryModal(false),
  encryptStorage: () => recoveryModal(true),
  accountMenu: el => {
    const m = menuAt(el, `<div class="mh">Accounts</div>${S.accounts.map(a => `<button class="mi" data-acc="${a.id}"><i data-lucide="${a.id === S.account ? 'check' : 'mail'}"></i><span>${esc(a.email)}</span></button>`).join('')}<hr><button class="mi" data-add><i data-lucide="plus"></i><span>Add account</span></button>`);
    m.onclick = ev => { const b = ev.target.closest('[data-acc]'); closeMenu(); if (b) useAccount(Number(b.dataset.acc)); else if (ev.target.closest('[data-add]')) accountModal(); };
  },
};

document.addEventListener('click', ev => {
  if (!ev.target.closest('.menu') && !ev.target.closest('[data-act=moveMenu],[data-act=bulkMove],[data-act=accountMenu]')) closeMenu();
  const el = ev.target.closest('[data-act]');
  if (!el || el.disabled) return;
  const fn = A[el.dataset.act];
  if (fn) { ev.stopPropagation(); fn(el, ev); }
});

document.addEventListener('keydown', ev => {
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k') { ev.preventDefault(); $('#q')?.focus(); $('#q')?.select(); }
  if (ev.key === 'Escape') { if ($('.menu')) closeMenu(); else if ($('#overlay').innerHTML) closeModal(); else if ($('#drawer').innerHTML) closeDrawer(); else if (aolView() && ui.aolPane === 'off' && S.view === 'mail' && S.selected && !/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName)) A.aolBack(); }
  const typing = /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName);
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'a' && !typing && S.view === 'mail' && S.account && !S.compose && !$('#overlay').innerHTML) { ev.preventDefault(); A.selectAll(); }
  if (ev.key === 'Delete' && !ev.repeat && !typing && !S.compose && !$('#overlay').innerHTML && !$('.menu') && S.view === 'mail' && S.detail) A.trash({ dataset: { id: S.detail.msg.id } });
  if (ev.key === 'Enter' && ev.target.id === 'q') runSearch(ev.target.value);
});
document.addEventListener('contextmenu', ev => {
  // Text boxes keep the usual cut, copy and paste menu.
  if (/INPUT|TEXTAREA/.test(ev.target.tagName)) return;
  ev.preventDefault();
  if ($('#overlay').innerHTML || ev.target.closest('.menu')) return;
  const x = ev.clientX, y = ev.clientY;
  const row = ev.target.closest('.row[data-id]');
  const nav = ev.target.closest('.nav-item[data-act=openFolder]');
  if (row && row.classList.contains('draft')) {
    const el = { dataset: { id: row.dataset.id } };
    return ctxMenu(x, y, [{ icon: 'file-pen-line', label: 'Continue writing', run: () => A.openDraft(el) }, '-', { icon: 'trash-2', label: 'Discard draft', danger: true, run: () => A.discardDraft(el) }]);
  }
  if (row) return rowMenu(x, y, Number(row.dataset.id));
  if (nav) return folderMenu(x, y, Number(nav.dataset.id));
  // A sender in the Senders table: the whole ticked set when the row is part of it, otherwise that one.
  const srow = S.view === 'senders' && ev.target.closest('tr[data-act=sender]');
  if (srow) { const a = srow.dataset.addr, p = sPicks(); return senderMenu(x, y, p.has(a) && p.size > 1 ? [...p] : [a]); }
  // Anywhere else: copy what is selected, and sender shortcuts on a sender's name or address.
  const sel = String(getSelection() || '').trim();
  const who = ev.target.closest('[data-addr]')?.dataset.addr;
  ctxMenu(x, y, [
    sel && { icon: 'copy', label: 'Copy', run: () => copyText(sel) },
    who && { icon: 'copy', label: 'Copy address', run: () => copyText(who) },
    who && { icon: 'user-round', label: 'Sender details', run: () => openSender(who) },
    who && { icon: 'search', label: 'All mail from this sender', run: () => searchFor(who) },
  ]);
});

// Drag a message onto a folder in the sidebar.
document.addEventListener('dragstart', ev => {
  const row = ev.target.closest?.('.row');
  if (!row) return;
  const id = Number(row.dataset.id);
  const ids = S.checked.has(id) ? [...S.checked] : [id];
  ev.dataTransfer.setData('application/x-kestrel-ids', JSON.stringify(ids));
  ev.dataTransfer.effectAllowed = 'move';
  row.classList.add('dragging');
});
document.addEventListener('dragend', ev => { ev.target.closest?.('.row')?.classList.remove('dragging'); document.querySelectorAll('.drop').forEach(e => e.classList.remove('drop')); });
document.addEventListener('dragover', ev => { const t = ev.target.closest?.('[data-drop]'); if (t) { ev.preventDefault(); t.classList.add('drop'); } });
document.addEventListener('dragleave', ev => ev.target.closest?.('[data-drop]')?.classList.remove('drop'));
document.addEventListener('drop', ev => {
  const t = ev.target.closest?.('[data-drop]');
  if (!t) return;
  ev.preventDefault();
  t.classList.remove('drop');
  try { const ids = JSON.parse(ev.dataTransfer.getData('application/x-kestrel-ids')); if (Array.isArray(ids) && ids.length) moveIds(ids, Number(t.dataset.drop)); } catch {}
});

// ---------- resizable panes ----------
// The sidebar and the message list can be dragged wider or narrower; the widths are remembered on this PC.
let panes = {};
try { panes = JSON.parse(localStorage.getItem('panes') || '{}') || {}; } catch {}
function applyPanes() {
  const root = document.documentElement.style;
  // The reading pane always keeps room, whatever was saved on a bigger window.
  const side = panes.side ? Math.max(170, Math.min(panes.side, 420, innerWidth - 700)) : 0;
  const sideNow = side || parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--w-side')) || 252;
  const list = panes.list ? Math.max(250, Math.min(panes.list, 760, innerWidth - sideNow - 400)) : 0;
  side > 0 ? root.setProperty('--w-side', side + 'px') : root.removeProperty('--w-side');
  list > 0 ? root.setProperty('--w-list', list + 'px') : root.removeProperty('--w-list');
}
document.addEventListener('pointerdown', ev => {
  const h = ev.target.closest?.('.split');
  if (!h || ev.button !== 0) return;
  ev.preventDefault();
  const which = h.dataset.split, pane = $(which === 'side' ? '#sidebar' : '#list');
  const start = ev.clientX, from = pane.getBoundingClientRect().width;
  h.setPointerCapture(ev.pointerId);
  h.classList.add('drag');
  document.body.classList.add('resizing');
  const move = e => { panes[which] = Math.round(from + e.clientX - start); applyPanes(); };
  const up = () => {
    h.removeEventListener('pointermove', move);
    h.classList.remove('drag');
    document.body.classList.remove('resizing');
    try { localStorage.setItem('panes', JSON.stringify(panes)); } catch {}
  };
  h.addEventListener('pointermove', move);
  h.addEventListener('pointerup', up, { once: true });
  h.addEventListener('pointercancel', up, { once: true });
});
document.addEventListener('dblclick', ev => {
  const h = ev.target.closest?.('.split');
  if (!h) return;
  delete panes[h.dataset.split];
  try { localStorage.setItem('panes', JSON.stringify(panes)); } catch {}
  applyPanes();
});
window.addEventListener('resize', applyPanes);

let refreshTimer = null;
T.event.listen('mail-updated', e => {
  if (e.payload.account !== S.account && !S.pooled) {
    // Another account got mail: only the "All inboxes" count changes.
    if (S.account) T.core.invoke('pooled_summary').then(p => { S.pool = p; if (!$('.menu')) { renderSidebar(); icons(); } }, () => {});
    return;
  }
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => refresh({ dash: true, keep: true }), 350);
});
T.event.listen('sync-state', e => {
  const p = e.payload;
  S.sync[p.account] = p;
  if (p.state !== 'syncing') {
    // Before the progress is dropped, so the closing screen can still count what came in.
    splashEnd(p.account, p.state === 'error' ? p.message || 'The mail server did not answer.' : '');
    delete S.progress[p.account];
  }
  if (S.account) { renderSidebar(); icons(); }
});
T.event.listen('sync-progress', e => {
  const p = e.payload;
  S.progress[p.account] = p;
  // Folders are synced inbox first, so reaching any other folder means the inbox is in.
  if (p.role && p.role !== 'inbox') SPL.ready.add(p.account);
  if (p.first) splashTrack(p.account);
  splashRender();
  // Just the sync line, so a download does not keep redrawing the sidebar under the pointer.
  const line = $('#sidebar .syncline');
  if (S.account && line) { const t = document.createElement('div'); t.innerHTML = syncLineHtml(); line.replaceWith(t.firstElementChild); lucide.createIcons(); }
});
setInterval(() => { if (S.account && !$('.menu')) { renderSidebar(); icons(); } }, 60000);

window.addEventListener('DOMContentLoaded', boot);
