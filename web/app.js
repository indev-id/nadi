// nadi dashboard
import {
  html, raw, esc, $, $$, on, api, reach, ApiError, store, throttle, keepFocus, passwordInput, newPassword, logoHtml, setBrand, loading, toast, modal, confirmDialog, copy, busy, st, dur, ago, until, pct, ms, dt,
  dateOnly, clock, shortDay, toLocalInput, intervalLabel, uptimeClass, pulse, latencyChart, mountChart, dayBars, sinceOf, incidentColumns, avatar, tag, hue, dayStart, dayGroups, ic, formData, field, opt, block, seg, toggle, cap,
} from './lib.js';
import { menu, popup, closePopup, combo, combos, codeBlock, codeEditor } from './ui.js';
import { sceneHtml, playScene } from './scene.js';
import { blank } from './ghost.js';

const S = { auth: null, bus: new EventTarget(), status: new Map(), openIncidents: 0 };
const RANK = { viewer: 0, editor: 1, admin: 2 };
const can = (role) => RANK[S.auth?.user?.role] >= RANK[role];
const me = () => S.auth.user;
/** The button on an empty page, or who to ask when you may only look. */
const addFirst = (label, attrs, role = 'editor') => (can(role) ? html`<${raw(attrs.startsWith('href') ? 'a' : 'button type="button"')} class="btn primary" ${raw(attrs)}>${ic('plus')}${label}</${raw(attrs.startsWith('href') ? 'a' : 'button')}>` : html`<p class="ask">Ask ${role === 'editor' ? 'an Editor or Admin' : 'an Admin'} to add the first one.</p>`);
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;

// ------------------------------------------------------------------ theme
const prefersLight = matchMedia('(prefers-color-scheme: light)');
const theme = () => store.get('nadi-theme') || 'dark';
const applyTheme = () => { const t = theme(); document.documentElement.dataset.theme = t === 'system' ? (prefersLight.matches ? 'light' : 'dark') : t; };
const setTheme = (t) => { store.set('nadi-theme', t); applyTheme(); };
prefersLight.addEventListener('change', applyTheme);
const isMini = () => document.documentElement.classList.contains('mini');
document.documentElement.classList.toggle('mini', store.get('nadi-sidebar') === 'mini');
applyTheme();

// ------------------------------------------------------------------ router
const routes = [
  ['/', viewDashboard], ['/monitors', viewMonitors], ['/monitors/new', viewMonitorForm], ['/monitors/:id', viewMonitor], ['/monitors/:id/edit', viewMonitorForm],
  ['/incidents', viewIncidents], ['/incidents/new', viewIncidentForm], ['/incidents/:id', viewIncident], ['/incidents/:id/edit', viewIncidentForm],
  ['/maintenance', viewMaintenance], ['/status-pages', viewPages], ['/status-pages/new', viewPageForm], ['/status-pages/:id', viewPageForm],
  ['/integrations', viewChannels],
  ['/settings/profile', viewProfile], ['/settings/api', viewApi], ['/settings/team', viewTeam], ['/settings/general', viewGeneral],
  ['/settings/branding', viewBranding], ['/settings/email', viewEmail], ['/settings/reliability', viewReliability], ['/settings/system', viewSystem], ['/settings/import', viewTransfer],
];
// Addresses from before settings had its own area.
const moved = () => ({ '/forgot-password': '/', '/account': '/settings/profile', '/api': '/settings/api', '/team': '/settings/team', '/settings': can('admin') ? '/settings/general' : '/settings/profile' });
function match(path) {
  for (const [pattern, view] of routes) {
    const a = pattern.split('/'), b = path.replace(/\/$/, '').split('/');
    if (pattern === '/' && (path === '/' || path === '')) return { view, params: {} };
    if (a.length !== b.length) continue;
    const params = {};
    if (a.every((seg, i) => (seg.startsWith(':') ? /^\d+$/.test(params[seg.slice(1)] = b[i]) : seg === b[i]))) return { view, params };
  }
  return { view: viewNotFound, params: {} };
}
let cleanup = null, turn = 0;
export function go(path, { replace = false } = {}) {
  history[replace ? 'replaceState' : 'pushState']({}, '', path);
  scrollTo(0, 0);
  render();
}
// A view that finishes something slow only moves on if the person is still looking at it.
const leave = (root, path) => { if (root.isConnected) go(path); };
const again = (root) => { if (root.isConnected) render(); };
window.addEventListener('popstate', () => render());
document.addEventListener('click', (e) => {
  const a = e.target.closest('a[href]');
  if (!a || e.defaultPrevented || a.target || a.hasAttribute('download') || e.metaKey || e.ctrlKey || e.shiftKey || e.button) return;
  const href = a.getAttribute('href');
  if (!/^\/(?!\/)/.test(href) || /^\/(api|status|preview|s|badge|assets|mcp)\//.test(href)) return;
  e.preventDefault();
  $('.side')?.classList.remove('open');
  go(href);
});
window.addEventListener('nadi:unauthorized', sessionEnded);

async function render() {
  const mine = ++turn;
  S.unfinished = false;
  closePopup();
  cleanup?.(); cleanup = null;
  $$('dialog[open]:not(.stay)').forEach((d) => d.close());
  if (!S.auth.user) stopEvents();
  if (location.pathname === '/invite' && !S.auth.setup_needed) return viewInvite();
  if (!S.auth.user) return S.auth.setup_needed ? viewSetup() : viewLogin();
  if (S.auth.setup_pending && location.pathname === '/') history.replaceState({}, '', '/setup');
  if (/^\/setup(\/|$)/.test(location.pathname)) {
    if (S.auth.setup_pending) {
      try { await viewSteps(); } catch (e) {
        if (mine === turn && e.status !== 401) { authLayout(html`<h1>Something went wrong</h1><p class="muted">${e.message}</p><button type="button" class="btn" id="retry">Try again</button>`); $('#retry').onclick = () => render(); }
      }
      return;
    }
    history.replaceState({}, '', '/');
  }
  const to = moved()[location.pathname.replace(/(.)\/$/, '$1')];
  if (to) history.replaceState({}, '', to);
  shell(); paintNav();
  const { view, params } = match(location.pathname);
  const old = $('#view'), root = old.cloneNode(false);
  old.replaceWith(root);
  root.innerHTML = String(html`<div class="page">${bar()}${loading()}</div>`);
  try {
    const stop = (await view({ root, params, query: new URLSearchParams(location.search) })) || null;
    if (mine === turn) cleanup = stop; else stop?.(); // left while it was loading
  } catch (e) {
    if (!(e instanceof ApiError) && !e.status) console.error(e);
    if (mine !== turn) return;
    S.unfinished = e.status === 401; // painted again after signing in
    root.innerHTML = String(html`<div class="page">${bar()}<div class="empty"><span class="glyph">${ic(e.status === 404 ? 'search' : 'alert')}</span><h3>${e.status === 404 ? 'Not found' : 'Something went wrong'}</h3><p>${e.message}</p><a class="btn" href="/">Back to the dashboard</a></div></div>`);
  }
}

// ------------------------------------------------------------------ boot
const setTitle = (down = 0) => { document.title = (down ? `(${down} down) ` : '') + (hasOwnName() ? `${S.auth.site_name} · nadi` : 'nadi'); };
async function boot() {
  try { S.auth = await api('/auth/state'); } catch { return unreachable(); }
  setTitle();
  hideSplash();
  render();
  startEvents(); refreshCounts();
}
const hideSplash = () => { const sp = $('.splash'); if (sp) { sp.style.opacity = 0; setTimeout(() => sp.remove(), 350); } };
/** The server didn't answer, so nobody knows yet whether you are signed in. */
function unreachable() {
  S.auth = {};
  hideSplash();
  authLayout(html`<h1>Can't reach nadi</h1><p class="muted">The server is not answering. It may be restarting, or your connection is down. This page tries again by itself.</p><button type="button" class="btn" id="retry">Try again</button>`);
  const retry = async () => { clearTimeout(timer); try { S.auth = await api('/auth/state'); } catch { timer = setTimeout(retry, 5000); return; } document.body.innerHTML = ''; setTitle(); render(); startEvents(); refreshCounts(); };
  let timer = setTimeout(retry, 5000);
  $('#retry').onclick = (ev) => busy(ev.currentTarget, retry);
}
boot();

/** Load who is signed in. Signing in can work while the browser refuses to keep the cookie, which would look like nothing happened. */
async function whoAmI() {
  S.auth = await api('/auth/state');
  if (S.auth.user) return;
  const url = S.auth.base_url || '';
  throw new Error(location.protocol === 'http:' && url.startsWith('https:') ? `Your browser didn't keep the sign-in, because nadi is set up for https. Open ${url} instead.` : "Your browser didn't keep the sign-in. Allow cookies for this address, then try again.");
}

/** The session is over. Sign in on top of the page, so nothing that was typed gets lost. */
function sessionEnded() {
  if (!S.auth?.user || S.expired) return;
  S.expired = true;
  stopEvents();
  const was = me();
  const m = modal(html`<form><div class="modal-h"><h3>Sign in again</h3></div><div class="modal-b"><p class="muted">You were signed out. This page stays as it is.</p>
    ${field('Email', html`<input type="email" name="email" value="${was.email}" autocomplete="username" required>`)}
    ${field('Password', passwordInput('name="password" placeholder="Enter your password" autocomplete="current-password" required autofocus'))}
    <div class="err" role="alert"></div></div><div class="modal-f"><button type="button" class="btn ghost" data-out>Leave this page</button><button class="btn primary">Sign in</button></div></form>`, { stay: true });
  $('[data-out]', m.el).onclick = () => { location.href = '/'; };
  $('form', m.el).onsubmit = async (e) => {
    e.preventDefault();
    const err = $('.err', m.el), b = $('.primary', m.el); err.textContent = ''; b.disabled = true;
    try {
      await api('/auth/login', { method: 'POST', body: formData(e.target) });
      await whoAmI();
    } catch (x) { S.auth.user ||= was; err.textContent = x.message; b.disabled = false; return; }
    if (me().id !== was.id) return location.reload();
    S.expired = false; m.close();
    if (S.unfinished) render(); else S.bus.dispatchEvent(new CustomEvent('resync'));
    startEvents(); refreshCounts();
  };
}

// ------------------------------------------------------------------ live updates
let es = null, tries = 0, retryTimer = null, hideTimer = null, lostTimer = null, missed = false, lastSeen = Date.now();
function startEvents() {
  // Browsers allow about six open connections to one address, so tabs in the background give theirs up.
  if (es || !S.auth?.user || S.expired || document.hidden) return;
  clearTimeout(retryTimer);
  es = new EventSource('/api/events');
  es.onopen = () => { tries = 0; lastSeen = Date.now(); connection(true); if (missed) { missed = false; resync(); } };
  es.onmessage = (e) => {
    const d = JSON.parse(e.data);
    lastSeen = Date.now();
    if (d.type === 'resync') return resync();
    if (d.type === 'beat') { if ((S.status.get(d.id) === 0) !== (d.s === 0)) refreshCounts(); S.status.set(d.id, d.s); paintCounts(); }
    if (d.type === 'monitor' || d.type === 'incident') refreshCounts();
    S.bus.dispatchEvent(new CustomEvent(d.type, { detail: d }));
  };
  es.onerror = () => {
    missed = true; connection(false);
    if (es?.readyState !== EventSource.CLOSED) return; // the browser is already trying again
    es = null;
    retryTimer = setTimeout(async () => {
      // An ordinary request says why: signed out, or the server is away.
      try { await loadCounts(); } catch (x) { if (x.status === 401) return; }
      startEvents();
    }, Math.min(30000, 1000 * 2 ** tries++));
  };
}
function stopEvents() { clearTimeout(retryTimer); es?.close(); es = null; missed = true; connection(true); }
function resync() { refreshCounts(); S.bus.dispatchEvent(new CustomEvent('resync')); }
/** A short hiccup goes unmentioned. After that, say that what is on screen may be old. */
function connection(ok) {
  if (ok) { clearTimeout(lostTimer); lostTimer = null; $('#offline')?.remove(); return; }
  lostTimer ??= setTimeout(() => {
    if ($('#offline')) return;
    $('.main')?.insertAdjacentHTML('afterbegin', String(html`<div id="offline" role="status">${ic('alert')}<span>Connection lost. This page shows what nadi knew at ${clock(lastSeen)}. Trying to reconnect.</span></div>`));
  }, 4000);
}
document.addEventListener('visibilitychange', () => {
  clearTimeout(hideTimer);
  if (document.hidden) hideTimer = setTimeout(stopEvents, 20000);
  else if (es) resync(); // what happened meanwhile was not painted
  else startEvents();
});
// The tab title still says when something is down while the tab is in the background.
setInterval(() => { if (document.hidden && !S.expired) refreshCounts(); }, 60000);

const timers = {};
function debounce(key, fn, wait) { clearTimeout(timers[key]); timers[key] = setTimeout(fn, wait); }
function listen(type, fn) { S.bus.addEventListener(type, fn); return () => S.bus.removeEventListener(type, fn); }
let pressed = false;
addEventListener('pointerdown', () => { pressed = true; }, true);
for (const t of ['pointerup', 'pointercancel', 'blur']) addEventListener(t, () => { setTimeout(() => { pressed = false; }, 0); }, true);
/** Not while something is being clicked, a menu is open or someone reads a chart: a repaint would pull it away. */
const calm = (root) => !pressed && !$('.popup') && !$('.chart:hover, .plot:hover, .daybars:hover', root);
/**
 * Keeps a view current. `reload` runs after the events in `on` ({ type: filter or true }), after the connection was lost,
 * and every `every` ms. It is throttled, and waits for a calm moment.
 */
function keepFresh(root, reload, { on: types = {}, gap = 700, every = 0 } = {}) {
  let waiting = 0;
  const run = throttle(async () => {
    if (!root.isConnected || document.hidden || S.expired) return;
    waiting ||= Date.now();
    // A pointer left lying on a chart must not freeze the page for good.
    if (!calm(root) && (pressed || $('.popup') || Date.now() - waiting < 15000)) return false;
    waiting = 0;
    try { await reload(); } catch (e) { if (!(e instanceof ApiError)) throw e; } // the strip at the top already says so
  }, gap);
  const offs = [listen('resync', run), ...Object.entries(types).map(([t, want]) => listen(t, ({ detail }) => { if (want === true || want(detail)) run(); }))];
  const tick = every && setInterval(run, every);
  const stop = () => { offs.forEach((off) => off()); clearInterval(tick); run.stop(); };
  return { run, stop };
}

async function loadCounts() {
  const c = await api('/counts');
  S.status = new Map(Object.entries(c.status).map(([id, s]) => [+id, s]));
  S.openIncidents = c.open_incidents; S.down = c.down;
  paintCounts();
}
const refreshCounts = throttle(async () => { if (S.auth?.user && !S.expired) await loadCounts().catch(() => {}); }, 300);
function paintCounts() {
  const down = [...S.status.values()].filter((s) => s === 0).length;
  const put = (sel, n, what) => { const el = $(sel); if (el) { el.textContent = n || ''; el.hidden = !n; el.title = `${n} ${what}`; } };
  put('#nav-monitors .count', down, 'down'); put('#nav-incidents .count', S.openIncidents, 'open');
  setTitle(down); paintDown();
}
/** Fixed to the top of every page while a monitor is down. It leaves by itself after the last recovery. */
function paintDown() {
  const view = $('#view'), list = (S.down || []).filter((m) => (S.status.get(m.id) ?? 0) === 0);
  let el = $('#down');
  if (!view) return;
  if (!list.length) return el?.remove();
  if (!el) { el = document.createElement('div'); el.id = 'down'; el.setAttribute('role', 'status'); view.before(el); }
  const [m] = list, more = list.length - 3;
  // The time is only for the eye: a screen reader would read the whole line again every minute.
  const text = String(list.length === 1
    ? html`<a href="/monitors/${m.id}">${ic('alert')}<b>${m.name} is down</b><span aria-hidden="true">for ${dur(Date.now() - m.since)}</span><em>View monitor${ic('chevron')}</em></a>`
    : html`<a href="/monitors?state=down">${ic('alert')}<b>${list.length} monitors are down</b><span>${list.slice(0, 3).map((x) => x.name).join(', ')}${more > 0 ? ` and ${more} more` : ''}</span><em>View all${ic('chevron')}</em></a>`);
  if (el.dataset.text !== text) { el.dataset.text = text; el.innerHTML = text; }
}
setInterval(paintDown, 30000);

// ------------------------------------------------------------------ shell
const hasOwnName = () => S.auth.site_name && S.auth.site_name !== 'nadi';
const REPO = 'https://github.com/indev-id/nadi';
/** Always shown, whatever branding is set. */
const credit = () => html`<footer class="credit"><span>© ${new Date().getFullYear()} nadi</span>${S.auth.version ? html`<span>Version ${S.auth.version}</span>` : ''}<a href="${REPO}" target="_blank" rel="noopener">Open-source uptime monitoring</a></footer>`;
/** The running version next to the logo. Admins also get a "New" badge when a newer one is out. */
const versionTag = () => {
  const u = S.auth.update, v = html`<span>v${S.auth.version}</span>`;
  return u ? html`<button type="button" class="ver" data-update aria-haspopup="dialog" aria-expanded="false" aria-label="nadi ${S.auth.version}. Version ${u.version} is available">${v}<em>New</em></button>`
    : html`<span class="ver" title="nadi ${S.auth.version}">${v}</span>`;
};
function showUpdate(btn) {
  if (btn.getAttribute('aria-expanded') === 'true') return closePopup();
  const u = S.auth.update;
  const p = popup(btn, html`<div class="upd" role="dialog" aria-label="Update nadi"><b>nadi ${u.version} is available</b><p>You have ${S.auth.version}. ${u.docker ? 'Pull the new image, then start the container again with the same options.' : 'Run this on the server to upgrade.'} Your settings and data stay.</p>
    ${codeBlock(u.docker ? 'docker pull indevid/nadi' : 'curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | sh', 'bash', { title: u.docker ? 'Docker' : 'Shell' })}
    <a class="btn" href="${u.url}" target="_blank" rel="noopener">See what's new${ic('external')}</a></div>`, { align: 'start', onClose: () => btn.setAttribute('aria-expanded', 'false') });
  btn.setAttribute('aria-expanded', 'true');
  $('a', p.el).focus({ preventScroll: true });
}
const starHidden = () => store.get('nadi-star') === 'hidden';
const starCard = () => html`<aside class="star" aria-label="Support nadi"><button type="button" class="icon-btn" data-star-hide aria-label="Hide this" title="Hide this">${ic('x')}</button>
  <b>Enjoying nadi?</b><p>It's free and open source. A star on GitHub helps others find it.</p>
  <div><a class="btn sm" href="${REPO}" target="_blank" rel="noopener" data-star data-name="Star nadi on GitHub" aria-label="Star nadi on GitHub">${ic('star')}<span>Star on GitHub</span></a><a class="link" href="${REPO}/issues/new?template=feature.yml" target="_blank" rel="noopener">Share an idea</a></div></aside>`;

function shell() {
  if ($('.shell')) return;
  const u = me();
  document.body.innerHTML = String(html`
  <div class="shell">
    <aside class="side">
      <div class="side-h"><a class="brand" href="/" aria-label="Dashboard">${logoHtml(S.auth.site_name)}</a>${versionTag()}<button type="button" class="icon-btn" data-fold>${ic('sidebar')}</button></div>
      <nav class="nav" aria-label="Main"></nav>
      <div class="foot">${starHidden() ? '' : starCard()}<button class="acct" id="acct" aria-label="Account, ${u.name}" data-name="${u.name}" aria-haspopup="menu" aria-expanded="false">${avatar(u.name, u.id)}<span class="who"><b>${u.name}</b><small>${hasOwnName() ? `${S.auth.site_name}, ` : ''}${hasOwnName() ? u.role : cap(u.role)}</small></span>${ic('updown')}</button></div>
    </aside><div class="scrim"></div>
    <div class="main">
      <main id="view"></main>${credit()}
    </div>
  </div>`);
  on(document.querySelector('.main'), 'click', '[data-menu]', () => $('.side').classList.add('open'));
  $('.scrim').onclick = () => $('.side').classList.remove('open');
  foldable($('.side'));
  on($('.side'), 'click', '[data-update]', (e, b) => showUpdate(b));
  // Gone for good once someone closes it or goes to give the star.
  on($('.side'), 'click', '[data-star-hide], [data-star]', () => { store.set('nadi-star', 'hidden'); $('.star').remove(); });
  $('#acct').onclick = (e) => {
    const p = menu(e.currentTarget, [
      html`<div class="id"><b>${me().name}</b><small>${me().email}</small></div>`, '-',
      { label: 'Profile', icon: 'user', href: '/settings/profile' },
      { label: 'API tokens and MCP', icon: 'code', href: '/settings/api' },
      html`<div class="line"><span>Theme</span>${seg('theme', [['light', 'Light'], ['dark', 'Dark'], ['system', 'Auto']], theme())}</div>`, '-',
      { label: 'Sign out', icon: 'logout', act: async () => { await api('/auth/logout', { method: 'POST' }); location.href = '/'; } },
    ], { side: 'top', align: 'start', match: true });
    p && on(p.el, 'change', '[name=theme]', (e2, i) => setTheme(i.value));
  };
}

/** Collapses the sidebar to icons and back. The choice is remembered, and icons show their name on hover. */
function foldable(side) {
  const btn = $('[data-fold]', side);
  let tip = null;
  const hide = () => { tip?.remove(); tip = null; };
  const paint = () => { const t = isMini() ? `Expand sidebar${S.auth.update ? ` (nadi ${S.auth.update.version} is available)` : ''}` : 'Collapse sidebar'; btn.setAttribute('aria-label', t); btn.setAttribute('aria-expanded', !isMini()); btn.dataset.name = t; };
  const show = (e) => {
    const el = e.target.closest('a, button');
    hide();
    if (!el || !isMini() || matchMedia('(max-width: 860px)').matches || el.id === 'acct' && el.getAttribute('aria-expanded') === 'true') return;
    const r = el.getBoundingClientRect();
    tip = document.createElement('div'); tip.className = 'side-tip'; tip.setAttribute('aria-hidden', 'true');
    tip.textContent = el.dataset.name || $('.t', el)?.textContent || '';
    tip.style.cssText = `left:${r.right + 10}px;top:${r.top + r.height / 2}px`;
    document.body.append(tip);
  };
  btn.onclick = () => {
    document.documentElement.classList.toggle('mini');
    store.set('nadi-sidebar', isMini() ? 'mini' : 'full');
    paint(); setTimeout(() => dispatchEvent(new Event('resize')), 220); // charts redraw at the new width
  };
  for (const t of ['mouseover', 'focusin']) side.addEventListener(t, (e) => { if (t === 'mouseover' || e.target.matches(':focus-visible')) show(e); });
  for (const t of ['mouseleave', 'focusout', 'click']) side.addEventListener(t, hide);
  paint();
}

function paintNav() {
  const nav = $('.nav'), path = location.pathname, settings = path.startsWith('/settings');
  const link = (href, icon, label, id = '') => {
    const at = href === '/' ? path === '/' : path.startsWith(href);
    return html`<a href="${href}" ${raw(id ? `id="${id}"` : '')} class="${sectionHue(href)} ${at ? 'on' : ''}" ${raw(at ? 'aria-current="page"' : '')}>${ic(icon)}<span class="t">${label}</span>${id ? raw('<span class="count" hidden></span>') : ''}</a>`;
  };
  nav.innerHTML = String(settings ? html`
    <a class="back" href="/" data-name="Back">${ic('back')}<span class="t">Settings</span></a>
    <h2><span>You</span></h2>${link('/settings/profile', 'user', 'Profile')}${link('/settings/api', 'code', 'API and MCP')}
    <h2><span>${hasOwnName() ? S.auth.site_name : 'Workspace'}</span></h2>${can('admin') ? html`${link('/settings/general', 'settings', 'General')}${link('/settings/branding', 'palette', 'Branding')}${link('/settings/email', 'mail', 'Email')}${link('/settings/reliability', 'shield', 'Reliability')}` : ''}
    ${link('/settings/team', 'users', 'Team')}${can('editor') ? link('/settings/import', 'swap', 'Import and export') : ''}${can('admin') ? link('/settings/system', 'server', 'System') : ''}`
    : html`${link('/', 'dashboard', 'Dashboard')}${link('/monitors', 'monitor', 'Monitors', 'nav-monitors')}${link('/incidents', 'incident', 'Incidents', 'nav-incidents')}${link('/maintenance', 'wrench', 'Maintenance')}
    ${link('/status-pages', 'globe', 'Status pages')}${link('/integrations', 'bell', 'Notifications')}${link('/settings', 'settings', 'Settings')}`);
  paintCounts();
}

const SECTIONS = [
  ['/settings/profile', 'user', 'Profile'], ['/settings/api', 'code', 'API and MCP'], ['/settings/general', 'settings', 'General'], ['/settings/branding', 'palette', 'Branding'],
  ['/settings/email', 'mail', 'Email'], ['/settings/reliability', 'shield', 'Reliability'], ['/settings/team', 'users', 'Team'], ['/settings/system', 'server', 'System'], ['/settings/import', 'swap', 'Import and export'],
  ['/incidents', 'incident', 'Incidents'], ['/maintenance', 'wrench', 'Maintenance'], ['/status-pages', 'globe', 'Status pages'], ['/integrations', 'bell', 'Notifications'], ['/monitors', 'monitor', 'Monitors'], ['/', 'dashboard', 'Dashboard'],
];
// Each section keeps one color, on its active menu item and in the header bar.
const HUES = { '/': 0, '/monitors': 5, '/incidents': 3, '/maintenance': 7, '/status-pages': 1, '/integrations': 6 };
const sectionHue = (href) => (href in HUES ? `h${HUES[href]}` : 'h0');
/** The strip across the top of every page: where you are on the left, what you can do on the right. `trail` is [label, href?] pairs. */
const bar = (trail = [], actions = '') => {
  const [href, icon, label] = SECTIONS.find(([p]) => location.pathname.startsWith(p));
  const crumb = ([l, h]) => (h ? html`<a href="${h}">${l}</a>` : html`<span aria-current="page">${l}</span>`);
  return html`<div class="bar"><button type="button" class="icon-btn" data-menu aria-label="Menu">${ic('menu')}</button>${trail.length ? html`<a class="icon-btn to-parent" href="${trail.findLast(([, h]) => h)?.[1] || href}" aria-label="Back">${ic('back')}</a>` : ''}<span class="bi ${sectionHue(href)}">${ic(icon)}</span><nav class="trail" aria-label="Breadcrumb">${crumb([label, trail.length && href])}${trail.map((t) => html`<i>/</i>${crumb(t)}`)}</nav>${actions ? html`<div class="actions">${actions}</div>` : ''}</div>`;
};
const pageHead = (title, sub = '', actions = '', trail = []) => html`${bar(trail, actions)}<header class="ph"><h1>${title}</h1>${sub ? html`<p>${sub}</p>` : ''}</header>`;
/** For an empty nadi: most people come from another tool. */
const importLink = () => (can('editor') ? html`<a class="btn" href="/settings/import">Import from another tool</a>` : '');
const secHead = (title, sub = '', end = '') => html`<div class="sec-h"><h2>${title}</h2>${sub ? html`<p>${sub}</p>` : ''}${end ? html`<div class="end">${end}</div>` : ''}</div>`;

// ------------------------------------------------------------------ auth views
function authLayout(inner, wide = false) {
  const box = $('.auth .box');
  if (box) {
    // Moving between steps: keep the picture running and swap only the form.
    const next = box.cloneNode(false);
    next.innerHTML = String(inner); next.classList.toggle('wide', wide);
    box.replaceWith(next);
    $('.auth-l > header').innerHTML = String(logoHtml(S.auth.site_name));
    $('.auth-l').scrollTop = 0;
    if (matchMedia('(hover: hover)').matches) $('.auth [autofocus]')?.focus();
    return;
  }
  document.body.innerHTML = String(html`<div class="auth"><div class="auth-l"><header>${logoHtml(S.auth.site_name)}</header><main class="box ${wide ? 'wide' : ''}">${inner}</main>${credit()}</div>
    <aside class="auth-r" aria-hidden="true">${sceneHtml()}</aside></div>`);
  playScene($('.auth-r'));
  // Skipped on touch screens, where it would open the keyboard over the page.
  if (matchMedia('(hover: hover)').matches) $('.auth [autofocus]')?.focus();
}
function viewLogin() {
  if (location.pathname === '/forgot-password') return viewForgot();
  authLayout(html`<h1>Sign in</h1><p class="muted">${hasOwnName() ? `Welcome back to ${S.auth.site_name}.` : 'Welcome back.'}</p>
    <form id="f">${field('Email', html`<input type="email" name="email" value="${S.email || ''}" placeholder="you@company.com" autocomplete="username" required ${raw(S.email ? '' : 'autofocus')}>`)}
    <div class="pw-f">${field('Password', passwordInput(`name="password" placeholder="Enter your password" autocomplete="current-password" required ${S.email ? 'autofocus' : ''}`))}<a href="/forgot-password">Forgot password?</a></div>
    <div class="err" id="err" role="alert"></div><button class="btn primary">Sign in</button></form>`);
  $('#f').oninput = (e) => { if (e.target.name === 'email') S.email = e.target.value; };
  $('#f').onsubmit = async (e) => {
    e.preventDefault(); $('#err').textContent = '';
    try {
      await busy($('.primary', e.target), () => api('/auth/login', { method: 'POST', body: formData(e.target) }));
      await whoAmI();
      document.body.innerHTML = '';
      startEvents(); refreshCounts(); render();
    } catch (err) { if ($('#err')) $('#err').textContent = err.message; }
  };
}
/** nadi has no reset emails: an admin sets a new password, or whoever runs the server does it from the command line. */
function viewForgot() {
  const WAYS = [['linux', 'Linux', (m) => `sudo -u nadi nadi --data /var/lib/nadi reset-password ${m}`], ['mac', 'Mac', (m) => `nadi --data "$HOME/Library/Application Support/nadi" reset-password ${m}`], ['docker', 'Docker', (m) => `docker exec nadi /nadi reset-password ${m}`], ['binary', 'Binary', (m) => `nadi --data ./nadi-data reset-password ${m}`]];
  const NOTES = { linux: 'For servers set up with the install script.', mac: 'For Macs set up with the install script.', docker: 'Change the first “nadi” if your container has another name.', binary: 'Point --data at the folder nadi runs with.' };
  let way = 'linux';
  authLayout(html`<h1>Reset your password</h1><p class="muted">Ask an admin to set a new one for you under Settings, Team.</p>
    <div class="steps"><h2>If you run the server</h2><p>Run this command on it. It prints a new password and signs you out everywhere.</p>
      ${field('Your email', html`<input type="email" id="mail" value="${S.email || ''}" placeholder="you@company.com" autocomplete="username">`)}
      ${seg('way', WAYS.map(([k, l]) => [k, l]), way)}<div id="cmd"></div></div>
    <a class="btn" href="/">${ic('back')}Back to sign in</a>`);
  const paint = () => {
    // Only a plain address goes into the command, so nothing odd can be pasted into a shell.
    const mail = /^[\w.+-]+@[\w.-]+$/.test(S.email || '') ? S.email : 'you@company.com';
    $('#cmd').innerHTML = String(html`${codeBlock(WAYS.find(([k]) => k === way)[2](mail), 'bash', { title: 'Terminal' })}<p class="hint">${NOTES[way]} Change the password afterwards in your profile.</p>`);
  };
  paint();
  $('#mail').oninput = (e) => { S.email = e.target.value.trim(); paint(); };
  on($('.auth .steps'), 'change', 'input[name=way]', (e) => { way = e.target.value; paint(); });
}
// ------------------------------------------------------------------ first-run setup
const SETUP = [['account', 'Account'], ['notifications', 'Notifications'], ['monitor', 'Monitor'], ['team', 'Team']];
const stepper = (at) => html`<ol class="wiz" aria-label="Setup, step ${at + 1} of ${SETUP.length}">${SETUP.map(([k, l], i) => html`<li class="${i < at ? 'done' : i === at ? 'now' : ''}" ${raw(i === at ? 'aria-current="step"' : '')}>${at && i ? html`<a href="/setup/${k}">${l}</a>` : html`<span>${l}</span>`}</li>`)}</ol>`;
/** Load the signed-in user and hand the page over from the sign-in layout to the dashboard. */
async function enter(path) {
  await whoAmI();
  document.body.innerHTML = '';
  history.replaceState({}, '', path);
  startEvents(); refreshCounts(); render();
}
function viewSetup() {
  authLayout(html`${stepper(0)}<h1>Set up nadi</h1><p class="muted">Start with your account. It's the first admin.</p>
    <form id="f">${field(opt('Organization'), raw('<input type="text" name="site_name" placeholder="Acme Inc." autofocus>'), 'Shown on your status pages.')}
    ${field('Your name', raw('<input type="text" name="name" placeholder="Your full name" required autocomplete="name">'))}
    ${field('Email', raw('<input type="email" name="email" placeholder="you@company.com" required autocomplete="email">'))}
    ${newPassword('Password', 'name="password" minlength="8" placeholder="At least 8 characters" required autocomplete="new-password"')}
    <div class="err" id="err" role="alert"></div><button class="btn primary">Create account</button></form>`);
  $('#f').onsubmit = async (e) => {
    e.preventDefault(); $('#err').textContent = '';
    try {
      await busy($('.primary', e.target), () => api('/auth/setup', { method: 'POST', body: { ...formData(e.target), origin: location.origin } }));
      await whoAmI();
      go('/setup/notifications', { replace: true });
    } catch (err) { if ($('#err')) $('#err').textContent = err.message; }
  };
}
/** Steps 2 to 4. Each can be skipped, and closing the tab comes back to the first one that is still empty. */
async function viewSteps() {
  const at = SETUP.findIndex(([k]) => k === location.pathname.split('/')[2]);
  const [{ channels }, { monitors }] = await Promise.all([api('/channels'), api('/monitors')]);
  if (at < 1) return go(`/setup/${!channels.length ? 'notifications' : !monitors.length ? 'monitor' : 'team'}`, { replace: true });
  [null, stepChannel, stepMonitor, stepTeam][at]({ at, channels: channels.map((c) => c.channel), monitors });
}
const nextStep = (at) => (SETUP[at + 1] ? go(`/setup/${SETUP[at + 1][0]}`) : finishSetup());
async function finishSetup(to = '/') { await api('/setup/finish', { method: 'POST' }); await enter(to); }
const doneList = (rows) => (rows.length ? html`<ul class="added">${rows.map((r) => html`<li>${r}</li>`)}</ul>` : '');

function stepChannel({ at, channels }) {
  const kinds = Object.entries(KINDS).filter(([k]) => k !== 'email'), first = 6;
  const pick = (all) => {
    authLayout(html`${stepper(at)}<h1>Where should alerts go?</h1><p class="muted">nadi tells you here when something goes down, and when it's back.</p>
      ${doneList(channels.map((c) => html`${kindLogo(c.kind)}<b>${c.name}</b><span class="good">${ic('check')}Added</span>`))}
      <div class="pick">${(all ? kinds : kinds.slice(0, first)).map(([k, x]) => html`<button type="button" data-kind="${k}">${kindLogo(k)}<span>${x.name}</span></button>`)}</div>
      ${all ? html`<p class="hint">For email alerts, first add your mail server under Settings, Email.</p>` : html`<button type="button" class="link" id="all">Show ${kinds.length - first} more</button>`}
      <div class="wiz-f"><button type="button" class="btn ${channels.length ? 'primary' : ''}" id="next">${channels.length ? 'Continue' : 'Skip for now'}</button></div>`, true);
    if ($('#all')) $('#all').onclick = () => pick(true);
    $('#next').onclick = () => nextStep(at);
    $$('[data-kind]').forEach((b) => { b.onclick = () => form(b.dataset.kind); });
  };
  const form = (kind) => {
    const def = KINDS[kind];
    authLayout(html`${stepper(at)}<h1 class="with-logo">${kindLogo(kind)}${def.name}</h1>
      <p class="muted">${def.help ? html`<a class="ext" href="${def.help}" target="_blank" rel="noopener">How to set this up in ${def.name}</a>` : def.desc}</p>
      <form id="f">${channelFields(kind, {}, { brief: true })}<div id="res" class="result" role="status"></div>
        <div class="wiz-f"><button class="btn primary">Save and continue</button><button type="button" class="btn" id="test">Send test</button><button type="button" class="btn ghost" id="back">Back</button></div></form>`, true);
    const body = () => ({ name: def.name, kind, config: channelConfig($('#f')), is_default: true, enabled: true, apply_to_all: true });
    $('#f input')?.focus();
    $('#back').onclick = () => pick(false);
    $('#test').onclick = async (e) => showSent($('#res'), await busy(e.currentTarget, () => api('/channels/test', { method: 'POST', body: body() })));
    $('#f').onsubmit = async (e) => {
      e.preventDefault();
      await busy($('.primary', e.target), () => api('/channels', { method: 'POST', body: body() }));
      nextStep(at);
    };
  };
  pick(false);
}

function stepMonitor({ at, channels, monitors }) {
  const WHAT = {
    http: ['Address', 'https://example.com', 'A website or an API endpoint.'],
    tcp: ['Host and port', 'db.example.com:5432', 'Good for databases, caches and mail servers.'],
    ping: ['Host', 'server.example.com', 'A server or a device on your network.'],
  };
  const where = channels.filter((c) => c.is_default).map((c) => c.name).join(', ');
  authLayout(html`${stepper(at)}<h1>What should nadi watch?</h1><p class="muted">Start with one. ${where ? `Alerts go to ${where}.` : 'You can add alerts to it later.'}</p>
    ${doneList(monitors.map(({ monitor: m }) => html`<b>${m.name}</b><span class="good">${ic('check')}Added</span>`))}
    <form id="f">${seg('kind', [['http', 'Website or API'], ['tcp', 'Port'], ['ping', 'Ping']], 'http')}<div id="where"></div>
      ${field(opt('Name'), raw('<input type="text" name="name" placeholder="Website" autocomplete="off">'))}
      ${field('Check every', seg('interval_s', [['30', '30 seconds'], ['60', '1 minute'], ['300', '5 minutes']], '60'))}
      <div id="res" class="result" role="status"></div>
      <div class="wiz-f"><button class="btn primary" id="save">Save and continue</button><button type="button" class="btn" id="test">Test</button><button type="button" class="btn ${monitors.length ? '' : 'ghost'}" id="next">${monitors.length ? 'Continue' : 'Skip for now'}</button></div></form>
    ${monitors.length ? '' : html`<p class="muted small">Coming from Uptime Kuma, UptimeRobot or Better Stack? <button type="button" class="link inl" id="imp">Import your monitors</button></p>`}`, true);
  if ($('#imp')) $('#imp').onclick = () => finishSetup('/settings/import');
  const f = $('#f');
  let named = false, checked = null;
  const target = () => {
    const v = f.target_.value.trim();
    if (f.elements.kind.value !== 'http' || !v || /^https?:\/\//i.test(v)) return v;
    return (/^(localhost|[\d.]+)([:/]|$)/.test(v) ? 'http://' : 'https://') + v;
  };
  const suggest = () => { if (!named) try { const t = target(); f.elements.name.value = t.includes('://') ? new URL(t).hostname.replace(/^www\./, '') : t.split(':')[0]; } catch { /* still typing */ } };
  const reset = () => { checked = null; $('#res').textContent = ''; $('#save').textContent = 'Save and continue'; };
  const paint = () => {
    const [label, ph, hint] = WHAT[f.elements.kind.value];
    $('#where').innerHTML = String(field(label, html`<input type="text" name="target_" inputmode="url" placeholder="${ph}" required autocapitalize="off" autocomplete="off" spellcheck="false">`, hint));
    f.target_.focus(); reset(); suggest();
  };
  paint();
  f.oninput = (e) => { if (e.target.name === 'name') named = !!e.target.value; if (e.target.name === 'target_') { suggest(); reset(); } };
  on(f, 'change', '[name=kind]', paint);
  const body = () => ({ kind: f.elements.kind.value, target: target(), name: f.elements.name.value.trim() || target(), interval_s: +f.elements.interval_s.value });
  const check = async () => {
    const r = await api('/monitors/test', { method: 'POST', body: body() });
    checked = r;
    $('#res').className = `result ${r.ok ? 'ok' : 'bad'}`;
    $('#res').innerHTML = String(html`${ic(r.ok ? 'check' : 'alert')}<span>${r.ok ? 'It works.' : 'It looks down.'} ${r.message}${r.ok && r.latency_ms != null ? `, ${ms(r.latency_ms)}` : ''}</span>`);
    $('#save').textContent = r.ok ? 'Save and continue' : 'Add it anyway';
    return r.ok;
  };
  $('#test').onclick = (e) => { if (f.reportValidity()) busy(e.currentTarget, check); };
  $('#next').onclick = () => nextStep(at);
  f.onsubmit = async (e) => {
    e.preventDefault();
    await busy($('#save'), async () => {
      // One check first, so a typo shows up here and not as an alert a minute later.
      if (!checked && !(await check())) return;
      await api('/monitors', { method: 'POST', body: body() });
      nextStep(at);
    });
  };
}

function stepTeam({ at }) {
  S.invited ||= [];
  authLayout(html`${stepper(at)}<h1>Invite your team</h1><p class="muted">Add everyone at once. Each person gets their own link to choose a password.</p>
    <form id="f">${inviteFields()}<button class="btn">Create invite link</button></form><div id="links"></div>
    <div class="wiz-f"><button type="button" class="btn primary" id="next">Go to the dashboard</button></div>`, true);
  const paint = () => { $('#links').innerHTML = S.invited.length ? String(inviteList(S.invited)) : ''; };
  paint();
  const mails = mountEmails($('#f'));
  $('#f').onsubmit = async (e) => {
    e.preventDefault();
    const made = await createInvites(e.target, mails);
    S.invited = [...made, ...S.invited.filter((x) => !made.some((i) => i.email === x.email))];
    paint();
  };
  $('#next').onclick = (e) => busy(e.currentTarget, finishSetup);
}

// ------------------------------------------------------------------ invites
const inviteFields = () => html`${field('Emails', raw('<div class="tagbox mails" data-emails><span class="tb"></span><input type="text" inputmode="email" aria-label="Email addresses" autocomplete="off" autocapitalize="off" spellcheck="false" autofocus></div>'), 'Press Enter after each one, or paste a whole list.')}<div class="err" role="alert"></div>
  ${field('Role', seg('role', [['viewer', 'Viewer'], ['editor', 'Editor'], ['admin', 'Admin']], 'editor'), 'Applies to everyone in this list. Viewers can only look, Editors manage monitoring, Admins control everything.')}`;
/** The box that collects addresses as chips. Addresses that don't look right, or that the server refuses, stay in it in red. */
function mountEmails(form) {
  const box = $('[data-emails]', form), inp = $('input', box), err = $('.err', form), send = form.querySelector('.btn:not([type=button])');
  let list = []; // { email, bad }
  const valid = (e) => /^[^\s@]+@[^\s@.][^\s@]*\.[^\s@]+$/.test(e);
  const paint = () => {
    $('.tb', box).innerHTML = String(html`${list.map((x) => html`<span class="tag ${x.bad ? 'bad' : ''}" title="${x.bad || x.email}"><span>${x.email}</span><button type="button" data-unmail="${x.email}" aria-label="Remove ${x.email}">${ic('x')}</button></span>`)}`);
    inp.placeholder = list.length ? '' : 'ana@company.com, budi@company.com';
    const bad = [...new Set(list.map((x) => x.bad).filter(Boolean))];
    err.textContent = bad.length > 3 ? `${bad.slice(0, 3).join('. ')}, and ${bad.length - 3} more` : bad.join('. ');
    send.textContent = list.length > 1 ? `Create ${list.length} invite links` : 'Create invite link';
  };
  const add = (text) => {
    let parts = text.split(/[\s,;<>()"]+/).filter(Boolean);
    if (parts.length > 1 && parts.some((p) => p.includes('@'))) parts = parts.filter((p) => p.includes('@')); // "Ana Lee <ana@company.com>"
    for (const p of parts) {
      const email = p.toLowerCase();
      if (!list.some((x) => x.email === email)) list.push({ email, bad: valid(email) ? '' : `${email} isn't an email address` });
    }
    paint();
  };
  const take = () => { const v = inp.value; inp.value = ''; if (v.trim()) add(v); };
  inp.addEventListener('keydown', (e) => {
    if ([',', ';', ' '].includes(e.key) || (e.key === 'Enter' && inp.value.trim())) { e.preventDefault(); take(); }
    else if (e.key === 'Backspace' && !inp.value && list.length) { list.pop(); paint(); }
  });
  inp.addEventListener('input', () => { if (/[\s,;]/.test(inp.value)) take(); }); // phone keyboards don't report which key was pressed
  inp.addEventListener('paste', (e) => { const t = e.clipboardData.getData('text'); if (/[\s,;]/.test(t.trim())) { e.preventDefault(); take(); add(t); } });
  inp.addEventListener('blur', take);
  box.addEventListener('click', (e) => {
    const b = e.target.closest('[data-unmail]');
    if (b) { list = list.filter((x) => x.email !== b.dataset.unmail); paint(); }
    inp.focus();
  });
  paint();
  return {
    send,
    ready() {
      take();
      if (!list.length) err.textContent = 'Add at least one email address';
      if (!list.length || list.some((x) => x.bad)) { inp.focus(); return null; }
      return list.map((x) => x.email);
    },
    left: () => list.length,
    keep(failed) { list = failed; paint(); inp.focus(); },
  };
}
/** Creates a link for each address in the box, a few at a time. Refused ones stay in the box with the reason; the rest are returned. */
async function createInvites(form, mails) {
  const emails = mails.ready(), { role } = formData(form);
  if (!emails) return [];
  const made = [], failed = [], unsent = [], queue = [...emails];
  const work = async () => {
    for (let email; (email = queue.shift());) {
      try {
        const r = await api('/invites', { method: 'POST', body: { email, role } });
        made.push({ email, role, url: location.origin + r.path, emailed: r.emailed });
        if (r.email_error) unsent.push(r.email_error);
      } catch (e) { failed.push({ email, bad: e.message }); }
    }
  };
  await busy(mails.send, () => Promise.all([work(), work(), work(), work()]));
  mails.keep(failed);
  if (unsent.length) toast(`${unsent.length === 1 ? 'An email' : `${unsent.length} emails`} could not be sent: ${unsent[0]}`, 'err');
  return made.sort((a, b) => emails.indexOf(a.email) - emails.indexOf(b.email));
}
const inviteList = (list) => html`<div class="invites ${list.length > 1 ? 'many' : ''}">${list.length > 1 ? html`<div class="invites-h"><span>${list.length} invite links</span><button type="button" class="btn sm" data-cp="${list.map((i) => `${i.email}: ${i.url}`).join('\n')}">${ic('copy')}Copy all</button></div>` : ''}${list.map(inviteLink)}</div>`;
const inviteLink = (i) => html`<div class="invite"><div><b>${i.email}</b><small>${cap(i.role)}. ${i.emailed ? 'We emailed them this link.' : 'Send them this link.'}</small></div><button type="button" class="btn sm" data-cp="${i.url}">${ic('copy')}Copy link</button><code>${i.url}</code></div>`;

/** Where an invite link leads. The token stays after the #, so it never reaches a server log. */
async function viewInvite() {
  const token = location.hash.slice(1);
  let i;
  try { i = await api('/auth/invite', { method: 'POST', body: { token } }); } catch (err) {
    authLayout(html`<h1>This link doesn't work</h1><p class="muted">${err.message}</p><a class="btn" href="/">Go to sign in</a>`);
    return;
  }
  authLayout(html`<h1>Join ${S.auth.site_name}</h1><p class="muted">You were invited as ${i.role === 'viewer' ? 'a Viewer' : i.role === 'editor' ? 'an Editor' : 'an Admin'}.</p>
    <form id="f">${field('Email', html`<input type="email" value="${i.email}" readonly autocomplete="username">`)}
    ${field('Your name', raw('<input type="text" name="name" placeholder="Your full name" required autocomplete="name" autofocus>'))}
    ${newPassword('Password', 'name="password" minlength="8" placeholder="At least 8 characters" required autocomplete="new-password"')}
    <div class="err" id="err" role="alert"></div><button class="btn primary">Create account</button></form>`);
  $('#f').onsubmit = async (e) => {
    e.preventDefault(); $('#err').textContent = '';
    try {
      await busy($('.primary', e.target), () => api('/auth/invite/accept', { method: 'POST', body: { ...formData(e.target), token } }));
      await enter('/');
    } catch (err) { if ($('#err')) $('#err').textContent = err.message; }
  };
}
function viewNotFound({ root }) {
  root.innerHTML = String(html`<div class="page">${bar()}<div class="empty"><span class="glyph">${ic('search')}</span><h3>Page not found</h3><p>There's nothing at this address.</p><a class="btn" href="/">Go to the dashboard</a></div></div>`);
}

// ------------------------------------------------------------------ dashboard
async function viewDashboard({ root }) {
  let mon, inc, mt, d;
  const load = async () => { [mon, inc, mt, d] = await Promise.all([api('/monitors'), api('/incidents?status=open&limit=20'), api('/maintenance'), api('/dashboard')]); };
  await load();
  const key = (m) => st(m.status).key;
  const fact = (k, v, note = '', cls = '') => html`<div><dt>${k}</dt><dd class="${cls}">${v}${note ? html`<small title="${note}">${note}</small>` : ''}</dd></div>`;
  const all = (href, n, shown) => (n > shown ? html`<a class="link" href="${href}">See all ${n}</a>` : html`<a class="link" href="${href}">See all</a>`);
  const line = (href, tone, title, note, right) => html`<li><a href="${href}"><span class="dot ${tone}"></span><div class="m"><b>${title}</b><span>${note}</span></div><span class="t">${right}</span></a></li>`;
  const none = (icon, text) => html`<p class="calm">${ic(icon)}${text}</p>`;

  const draw = () => {
    const list = mon.monitors, n = (k) => list.filter((m) => key(m) === k).length;
    if (!list.length) {
      root.innerHTML = String(html`<div class="page">${bar()}${blank('dashboard', { icon: 'monitor', title: 'Nothing to watch yet', text: 'Add a website, API, port, host or cron job. nadi starts checking it right away.', act: html`${addFirst('New monitor', 'href="/monitors/new"')}${importLink()}` })}</div>`);
      return;
    }
    const down = n('down'), slow = n('pending'), maintNow = mt.maintenance.filter((m) => m.state === 'in_progress'), open = inc.incidents, opened = inc.counts.open;
    const is = (x, w) => `${plural(x, 'monitor')} ${x === 1 ? 'is' : 'are'} ${w}`;
    const title = down ? `${is(down, 'down')}${slow ? `, ${slow} degraded` : ''}` : slow ? is(slow, 'degraded') : n('up') ? 'Everything is up' : n('maint') ? 'Under maintenance' : n('unknown') ? 'Waiting for the first checks' : 'Nothing is being checked';
    const tone = down ? 'down' : slow ? 'pending' : n('up') ? 'up' : n('maint') ? 'maint' : 'unknown';
    const sub = [opened ? plural(opened, 'open incident') : 'No open incidents', maintNow.length ? `${plural(maintNow.length, 'maintenance window')} running` : ''].filter(Boolean).join(', ');
    const STATES = [['up', 'Up'], ['pending', 'Degraded'], ['down', 'Down'], ['maint', 'Maintenance'], ['paused', 'Paused'], ['unknown', 'Pending']].map(([k, l]) => [k, l, n(k)]).filter((x) => x[2]);
    const trouble = [...list.filter((m) => key(m) === 'down'), ...list.filter((m) => key(m) === 'pending')].sort((x, y) => (key(x) === key(y) ? sinceOf(y.live, y.status) - sinceOf(x.live, x.status) : 0));
    const crit = open.filter((x) => x.incident.severity === 'critical').length;
    const expires = (m) => m.live.domain?.expires_at || m.live.cert_expires_at;
    const certs = list.filter(expires).map((m) => ({ m, days: Math.floor((expires(m) - Date.now()) / 86400000) })).sort((x, y) => x.days - y.days);
    const slowest = list.filter((m) => m.avg_latency_24h != null && m.status !== -2).sort((x, y) => y.avg_latency_24h - x.avg_latency_24h).slice(0, 6);
    const next = [...maintNow, ...mt.maintenance.filter((m) => m.state === 'scheduled').sort((x, y) => x.starts_at - y.starts_at)];
    const up24 = mean(list.map((m) => m.uptime_24h));
    root.innerHTML = String(html`<div class="page dash">
      ${bar([], can('editor') ? html`<a class="btn" href="/incidents/new">${ic('incident')}Report incident</a><a class="btn primary" href="/monitors/new">${ic('plus')}New monitor</a>` : '')}
      <header class="ph sum ${tone}"><span class="glyph">${ic({ up: 'check', maint: 'wrench', unknown: n('unknown') ? 'clock' : 'pause' }[tone] || 'alert')}</span><div><h1>${title}</h1><p>${sub}</p></div></header>
      <section class="states" aria-label="Monitors by state"><div class="sbar">${STATES.map(([k, l, c]) => html`<a class="${k}" style="flex:${c}" href="/monitors?state=${k}" title="${c} ${l.toLowerCase()}" tabindex="-1"></a>`)}</div>
        <div class="legend">${STATES.map(([k, l, c]) => html`<a href="/monitors${k === 'unknown' ? '' : `?state=${k}`}"><i class="${k}"></i>${l} <b>${c}</b></a>`)}</div></section>
      <dl class="facts">
        ${fact('Uptime, 24h', pct(up24), 'all monitors', quietUptime(up24))}
        ${fact('Uptime, 30 days', pct(d.uptime_30d), 'all monitors', quietUptime(d.uptime_30d))}
        ${fact('Response, 24h', ms(mean(list.map((m) => m.avg_latency_24h))), 'average')}
        ${fact('Open incidents', opened, crit ? `${crit} critical` : opened ? 'none critical' : 'all clear', crit ? 'bad' : '')}
        ${fact('Time to resolve', d.time_to_resolve_ms != null ? dur(d.time_to_resolve_ms) : '—', 'average, 30 days')}
      </dl>
      <div class="cols even">
        <div>${secHead('Needs attention', '', trouble.length ? all(down ? '/monitors?state=down' : '/monitors?state=pending', trouble.length, 6) : '')}
          ${trouble.length || d.failing_channels.length ? html`<ul class="events go">${trouble.slice(0, 6).map((m) => line(`/monitors/${m.monitor.id}`, key(m), m.monitor.name, m.live.message || st(m.status).label, dur(Date.now() - sinceOf(m.live, m.status))))}
            ${d.failing_channels.map((c) => line('/integrations', 'pending', `${c.name} isn't delivering`, c.error || 'The last alert did not arrive.', 'Notifications'))}</ul>` : none('check', 'No monitor is down or degraded.')}</div>
        <div>${secHead('Open incidents', '', opened ? all('/incidents', opened, 6) : '')}
          ${open.length ? html`<ul class="events go">${open.slice(0, 6).map(({ incident: i, acknowledged_by_name: by }) => line(`/incidents/${i.id}`, sevTone(i), i.title, html`${cap(i.severity)}, ${i.status}${by ? '' : html`, <em class="warn">not acknowledged</em>`}`, dur(Date.now() - i.created_at)))}</ul>` : none('check', 'Nothing is open.')}</div>
      </div>
      <div class="cols even">
        <div>${secHead('Response time', 'Average of all monitors, last 24 hours')}<div id="chart"></div></div>
        <div>${secHead('Incidents opened', 'Last 30 days', html`<a class="link" href="/incidents?status=all&date=30d">See all</a>`)}${incidentColumns(d.incidents_opened)}</div>
      </div>
      <div class="full-row">${secHead('Uptime', 'All monitors, last 30 days. Amber is below 99.5%, red below 97%.')}${dayBars(d.daily, 30, [99.5, 97])}<div class="axis"><span>30 days ago</span><span>Today</span></div></div>
      <div class="cols even">
        <div>${secHead('Maintenance', '', html`<a class="link" href="/maintenance">See all</a>`)}
          ${next.length ? html`<ul class="events go">${next.slice(0, 5).map((m) => line(`/maintenance?tab=${m.state === 'in_progress' ? 'now' : 'upcoming'}`, m.state === 'in_progress' ? 'maint' : 'unknown', m.title, `${dt(m.starts_at)}, ${dur(m.ends_at - m.starts_at)}`, m.state === 'in_progress' ? html`<em class="blue">Ends ${until(m.ends_at)}</em>` : until(m.starts_at)))}</ul>` : blank('events', { slim: true, text: 'Nothing is running or planned.', act: can('editor') ? html`<a class="btn sm" href="/maintenance">Schedule maintenance</a>` : '' })}</div>
        <div>${secHead('Recent changes')}
          ${d.events.length ? html`<ul class="events go">${d.events.slice(0, 5).map((e) => line(`/monitors/${e.monitor_id}`, st(e.s).key, html`${e.monitor} ${e.s === 1 ? 'came back up' : e.s === 0 ? 'went down' : e.s === 3 ? 'entered maintenance' : 'is degraded'}`, e.msg, ago(e.t)))}</ul>` : blank('events', { slim: true, text: 'When a monitor goes down or comes back, it shows up here.' })}</div>
      </div>
      <div class="cols even">
        <div>${secHead('Slowest monitors', 'Average response, 24 hours')}
          ${slowest.length ? html`<div class="hbars">${slowest.map((m) => html`<a href="/monitors/${m.monitor.id}"><span>${m.monitor.name}</span><b>${ms(m.avg_latency_24h)}</b><i><u style="width:${Math.max(1, (m.avg_latency_24h / Math.max(1, slowest[0].avg_latency_24h)) * 100).toFixed(1)}%"></u></i></a>`)}</div>` : blank('bars', { slim: true, text: 'Response times are compared here after the first successful checks.' })}</div>
        <div>${secHead('Expiring next', 'Certificates and domain names')}
          ${certs.length ? html`<ul class="events go">${certs.slice(0, 5).map(({ m, days }) => line(`/monitors/${m.monitor.id}`, days < 7 ? 'down' : days < 21 ? 'pending' : 'up', m.monitor.name, `${m.live.domain ? 'Domain name' : 'Certificate'}, ${dateOnly(expires(m))}`, html`<em class="${days < 7 ? 'bad' : days < 21 ? 'warn' : ''}">${days < 0 ? 'Expired' : plural(days, 'day')}</em>`))}</ul>` : blank('events', { slim: true, text: 'Monitor an https address or a domain name, and nadi tracks when it expires.' })}</div>
      </div></div>`);
    paintChart();
  };
  const paintChart = () => { const el = $('#chart', root); if (!el) return; el.innerHTML = String(latencyChart(d.latency_24h, { h: 190, w: el.clientWidth, bucket_ms: 1800000 })); mountChart(el, d.latency_24h); };
  draw();
  const fresh = keepFresh(root, async () => { await load(); if (root.isConnected) keepFocus(root, draw); }, { on: {
    incident: true, monitor: true, maintenance: true,
    beat: (b) => { const m = mon.monitors.find((x) => x.monitor.id === b.id), changed = m && m.status !== -2 && m.status !== b.s; if (changed) m.status = b.s; return changed; },
  }, gap: 1000, every: 30000 });
  const resized = () => debounce('chart', paintChart, 120);
  addEventListener('resize', resized);
  return () => { fresh.stop(); removeEventListener('resize', resized); };
}

// ------------------------------------------------------------------ monitors
const KIND_META = {
  http: ['HTTP', 'globe', 'Requests a URL and checks the status code and response time.'],
  keyword: ['Keyword', 'search', 'Requests a page and checks that it contains, or lacks, some text.'],
  json: ['JSON', 'code', 'Requests an API and checks one value in the answer, such as status being ok.'],
  tls: ['SSL', 'lock', 'Watches the SSL certificate of a website, mail server or any other port, and warns before it expires.'],
  domain: ['Domain', 'tag', 'Watches when the registration of a domain name expires, and warns before it does.'],
  tcp: ['TCP', 'link', 'Opens a connection to a host and port. Good for databases and caches.'],
  ping: ['Ping', 'heart', 'Sends an ICMP echo to a host.'],
  dns: ['DNS', 'server', 'Resolves a record and can compare the answer.'],
  push: ['Heartbeat', 'zap', 'Your cron job or worker calls nadi. You get an alert when it goes silent.'],
};
const bare = (t) => t.replace(/^https?:\/\//, '').replace(/\/$/, '');
const mean = (list) => { const v = list.filter((x) => x != null); return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null; };
const quietUptime = (v) => (v == null || v >= 99.9 ? '' : v >= 95 ? 'warn' : 'bad');
const FILTERS = [['all', 'All'], ['down', 'Down'], ['pending', 'Degraded'], ['maint', 'Maintenance'], ['up', 'Up'], ['paused', 'Paused']];

async function viewMonitors({ root, query }) {
  let data, byId;
  const load = async () => { data = await api('/monitors'); byId = new Map(data.monitors.map((m) => [m.monitor.id, m])); if (ready && root.isConnected) refresh(); };
  let ready = false;
  await load();
  let q = '', filter = FILTERS.some(([k]) => k === query.get('state')) ? query.get('state') : 'all';
  let shut; try { shut = new Set(JSON.parse(store.get('nadi-shut') || '[]')); } catch { shut = new Set(); }
  const key = (m) => st(m.status).key;
  const count = (list, k) => list.filter((m) => key(m) === k).length;

  // Trouble first. The order is set when the page opens, so rows don't jump around while you read.
  const order = { down: 0, pending: 1, maint: 2 };
  const rank = new Map(data.monitors.map((m) => [m.monitor.id, order[key(m)] ?? 3]));
  const worst = (list) => Math.min(...list.map((m) => rank.get(m.monitor.id) ?? 3));

  const row = (m) => {
    const mon = m.monitor, k = key(m), l = m.live, word = k !== 'up';
    return html`<a class="mgrid mrow" href="/monitors/${mon.id}" data-m="${mon.id}">
      <span class="dot live ${k}"></span>
      <span class="name"><b>${mon.name}</b><small>${KIND_META[mon.kind]?.[0] || mon.kind}, ${mon.kind === 'push' ? `expected every ${intervalLabel(mon.interval_s)}` : bare(mon.target)}</small></span>
      <span class="c-p">${pulse(l.recent, 40)}</span>
      <span class="v c-u ${quietUptime(m.uptime_24h)}">${pct(m.uptime_24h)}</span>
      <span class="v ${word ? `st ${k}` : ''}" title="${l.last_check ? `Checked ${ago(l.last_check)}` : ''}">${word ? st(m.status).label : mon.kind === 'push' ? 'On time' : mon.kind === 'domain' ? (l.domain ? `${plural(Math.floor((l.domain.expires_at - Date.now()) / 86400000), 'day')} left` : '—') : ms(l.latency_ms)}</span>
      ${can('editor') ? html`<button type="button" class="icon-btn more" data-more="${mon.id}" aria-label="Actions for ${mon.name}">${ic('more')}</button>` : html`<span></span>`}</a>`;
  };
  // What a group needs you to know, without opening it.
  const groupHead = (g, closed) => {
    const list = data.monitors.filter((m) => (m.monitor.group_name || '') === g), up = count(list, 'up');
    const bits = [['down', 'down', 'alert'], ['pending', 'degraded', 'alert'], ['maint', 'in maintenance', 'wrench']].map(([k, w, i]) => [k, count(list, k), w, i]).filter((x) => x[1]);
    if (!bits.length) bits.push(up ? ['up', up, 'up', 'check'] : ['paused', count(list, 'paused') || list.length, count(list, 'paused') ? 'paused' : 'waiting for a check', 'pause']);
    return html`<div class="mgrid mgrp-h" data-group="${g}">
      <button type="button" class="tw" data-tw="${g}" aria-expanded="${!closed}" aria-label="${closed ? 'Show' : 'Hide'} ${g || 'ungrouped monitors'}">${ic('chevron')}</button>
      <div class="t"><b>${g || 'Ungrouped'}</b>${bits.map(([k, n, w, i], at) => html`<span class="gstat ${k}">${ic(i)}${n === list.length && n > 1 ? `All ${n}` : at ? n : `${n} of ${list.length}`} ${w}</span>`)}</div>
      <span class="c-p squares">${list.map((m) => html`<i class="${key(m)}" title="${m.monitor.name}: ${st(m.status).label}"></i>`)}</span>
      <span class="v c-u ${quietUptime(mean(list.map((m) => m.uptime_24h)))}">${pct(mean(list.map((m) => m.uptime_24h)))}</span>
      <span class="v">${ms(mean(list.map((m) => m.avg_latency_24h)))}</span>
      ${can('editor') ? html`<a class="icon-btn" href="/monitors/new?group=${encodeURIComponent(g)}" title="Add a monitor to ${g || 'this list'}" aria-label="Add a monitor to ${g || 'this list'}">${ic('plus')}</a>` : html`<span></span>`}</div>`;
  };
  const shown = (m) => { const n = q.toLowerCase(); return (filter === 'all' || key(m) === filter) && (!n || [m.monitor.name, m.monitor.target, m.monitor.group_name].some((x) => (x || '').toLowerCase().includes(n))); };
  const list = () => {
    const needle = q, narrowed = filter !== 'all' || !!needle;
    const items = [...data.monitors].sort((x, y) => worst([x]) - worst([y])).filter(shown);
    if (!items.length) return html`<div class="empty slim">${needle ? `Nothing matches “${q}”.` : filter === 'down' ? 'Nothing is down.' : 'No monitors in this state.'}</div>`;
    const groups = new Map();
    for (const m of items) { const g = m.monitor.group_name || ''; if (!groups.has(g)) groups.set(g, []); groups.get(g).push(m); }
    const named = groups.size > 1 || [...groups.keys()][0];
    return html`<div class="mgrid mcols"><span></span><span></span><span class="c-p">Latest checks</span><span class="c-u">Uptime, 24h</span><span>Response</span><span></span></div>
      ${[...groups].sort(([a, x], [b, y]) => worst(x) - worst(y) || (!a) - (!b)).map(([g, ms2]) => { const closed = !!named && !narrowed && shut.has(g); return html`<section class="mgrp ${closed ? 'shut' : ''}">${named ? groupHead(g, closed) : ''}${closed ? '' : ms2.map(row)}</section>`; })}`;
  };
  const sum = () => `${pct(mean(data.monitors.map((m) => m.uptime_24h)))} uptime and ${ms(mean(data.monitors.map((m) => m.avg_latency_24h)))} average response over the last 24 hours.`;
  const tabs = () => html`${FILTERS.filter(([k]) => ['all', 'down', 'up', filter].includes(k) || count(data.monitors, k)).map(([k, l]) => {
    const n = k === 'all' ? data.monitors.length : count(data.monitors, k);
    return html`<button type="button" data-f="${k}" class="${k === filter ? 'on' : ''}" aria-pressed="${k === filter}">${l}<small class="${n ? k : ''}">${n}</small></button>`;
  })}`;
  const draw = () => {
    root.innerHTML = String(html`<div class="page">
      ${pageHead('Monitors', data.monitors.length ? html`<span id="sum">${sum()}</span>` : '', can('editor') ? html`<a class="btn primary" href="/monitors/new">${ic('plus')}New monitor</a>` : '')}
      ${data.monitors.length ? html`<div class="mbar"><div class="tabs" id="tabs" role="group" aria-label="Filter by state">${tabs()}</div><div class="tools">${searchBox(q, 'Search monitors')}</div></div><div id="mlist">${list()}</div>`
      : blank('monitors', { icon: 'monitor', title: 'No monitors yet', text: 'Add a website, API, port, host or cron job. nadi starts checking it right away.', act: html`${addFirst('New monitor', 'href="/monitors/new"')}${importLink()}` })}
    </div>`);
  };
  const refresh = () => keepFocus(root, () => {
    const el = $('#mlist', root), b = $('#tabs', root); if (!el || !b || !data.monitors.length) return draw();
    el.innerHTML = String(list()); b.innerHTML = String(tabs()); $('#sum', root).textContent = sum();
  });
  draw();
  on(root, 'input', '#q', (e) => { q = e.target.value.trim(); $('#mlist', root).innerHTML = String(list()); });
  on(root, 'click', '[data-f]', (e, b) => { filter = b.dataset.f; history.replaceState({}, '', filter === 'all' ? '/monitors' : `/monitors?state=${filter}`); refresh(); });
  on(root, 'click', '.mgrp-h', (e, h) => {
    if (e.target.closest('a')) return;
    const g = h.dataset.group; shut.has(g) ? shut.delete(g) : shut.add(g);
    store.set('nadi-shut', JSON.stringify([...shut])); refresh();
  });
  on(root, 'click', '[data-more]', (e, b) => {
    e.preventDefault();
    const m = byId.get(+b.dataset.more), id = m.monitor.id, off = m.status === -2;
    menu(b, [
      { label: 'Edit', icon: 'edit', href: `/monitors/${id}/edit` },
      { label: off ? 'Resume' : 'Pause', icon: off ? 'play' : 'pause', act: async () => { await api(`/monitors/${id}/${off ? 'resume' : 'pause'}`, { method: 'POST' }); toast(off ? 'Monitor resumed' : 'Monitor paused'); await load(); } },
      { label: 'Report incident', icon: 'incident', href: `/incidents/new?monitor=${id}` },
    ]);
  });

  ready = true;
  // A check changes one row, its group and the counts. Only those are painted, unless the row belongs somewhere else now.
  const changed = new Map(); // monitor id -> whether it was on the list before
  const paintChanged = throttle(() => {
    if (!root.isConnected) return;
    if (!calm(root)) return false;
    const list_ = [...changed].filter(([id]) => byId.has(id)).map(([id, was]) => [byId.get(id), was]); changed.clear();
    if (list_.some(([m, was]) => shown(m) !== was)) return refresh();
    keepFocus(root, () => {
      for (const [m] of list_) { const el = $(`[data-m="${m.monitor.id}"]`, root); if (el) el.outerHTML = String(row(m)); }
      for (const g of new Set(list_.map(([m]) => m.monitor.group_name || ''))) {
        const el = $(`.mgrp-h[data-group="${CSS.escape(g)}"]`, root);
        if (el) el.outerHTML = String(groupHead(g, el.parentElement.classList.contains('shut')));
      }
      const b = $('#tabs', root); if (b) b.innerHTML = String(tabs());
    });
  }, 400);
  const offBeat = listen('beat', ({ detail: b }) => {
    const m = byId.get(b.id); if (!m) return;
    if (!changed.has(b.id)) changed.set(b.id, shown(m));
    if (m.status !== -2) m.status = b.s;
    Object.assign(m.live, { status: b.s, latency_ms: b.l, last_check: b.t, message: b.msg });
    m.live.recent.push({ t: b.t, s: b.s, l: b.l }); if (m.live.recent.length > 90) m.live.recent.shift();
    paintChanged();
  });
  // Checks keep the rows current. The 24-hour figures are loaded again now and then.
  const fresh = keepFresh(root, load, { on: { monitor: true }, gap: 1000, every: 60000 });
  return () => { offBeat(); fresh.stop(); paintChanged.stop(); };
}

async function viewMonitor({ root, params }) {
  const id = +params.id;
  let d = await api(`/monitors/${id}`);
  let range = 24, chart = null;
  const RANGES = [['1', '1h'], ['24', '24h'], ['168', '7d'], ['720', '30d']];

  const paintChart = () => {
    const el = $('#chart', root); if (!el || !chart) return;
    el.innerHTML = String(latencyChart(chart.points, { ...chart, w: el.clientWidth })); mountChart(el, chart.points);
  };
  let asked = 0;
  const loadChart = async () => {
    const n = ++asked;
    try {
      const c = await api(`/monitors/${id}/heartbeats?hours=${range}&points=${range === 1 ? 60 : 240}`);
      if (n === asked && root.isConnected) { chart = c; paintChart(); } // a slower answer for another range is dropped
    } catch (e) {
      if (n === asked && $('#chart', root)) $('#chart', root).innerHTML = String(html`<div class="empty slim"><p>${e.message}</p><button type="button" class="btn" data-act="chart">Try again</button></div>`);
    }
  };
  const draw = () => {
    const m = d.monitor, s = st(d.status), l = d.live, stx = d.stats, web = ['http', 'keyword', 'json'].includes(m.kind), timed = !['push', 'domain'].includes(m.kind), troubled = ['down', 'pending'].includes(s.key);
    const certDays = l.cert_expires_at ? Math.floor((l.cert_expires_at - Date.now()) / 86400000) : null;
    const domainDays = l.domain ? Math.floor((l.domain.expires_at - Date.now()) / 86400000) : null;
    const forLabel = { 0: 'Down for', 1: 'Up for', [-2]: 'Paused for' }[d.status] || `${s.label} for`;
    const fact = (k, v, note = '', cls = '') => html`<div><dt>${k}</dt><dd class="${cls}">${v}${note ? html`<small title="${note}">${note}</small>` : ''}</dd></div>`;
    root.innerHTML = String(html`<div class="page">
      ${bar([[m.name]], can('editor') ? html`${m.kind === 'push' ? '' : html`<button class="btn" data-act="test">${ic('zap')}Test</button>`}<button class="btn" data-act="share">${ic('link')}Share</button>
          <button class="btn" data-act="${d.status === -2 ? 'resume' : 'pause'}">${ic(d.status === -2 ? 'play' : 'pause')}${d.status === -2 ? 'Resume' : 'Pause'}</button>
          <a class="btn" href="/monitors/${id}/edit">${ic('edit')}Edit</a>
          <button class="icon-btn" data-act="more" aria-label="More actions">${ic('more')}</button>` : '')}
      <header class="ph"><h1>${m.name}</h1>
          <div class="lede"><span class="st ${s.key}"><span class="dot live ${s.key}"></span>${s.label}</span>
          ${web ? html`<a href="${m.target}" target="_blank" rel="noopener">${bare(m.target)}</a>` : m.kind === 'push' ? '' : html`<span>${m.target}</span>`}
          <span>${m.kind === 'push' ? `Expects a heartbeat every ${intervalLabel(m.interval_s)}` : `${KIND_META[m.kind][0]} check every ${intervalLabel(m.interval_s)}`}</span></div>${troubled && l.message ? html`<p class="why">${l.message}</p>` : ''}</header>
      <dl class="facts">
        ${fact(forLabel, dur(Date.now() - sinceOf(l, d.status)), troubled || ['tls', 'domain'].includes(m.kind) ? '' : l.message || '')}
        ${m.kind === 'push' ? fact('Last heartbeat', l.last_check ? ago(l.last_check) : '—') : m.kind === 'domain' ? fact('Registration', domainDays == null ? '—' : domainDays < 0 ? 'Expired' : plural(domainDays, 'day'), l.domain ? `${domainDays < 0 ? 'on' : 'until'} ${dateOnly(l.domain.expires_at)}` : 'no date published', domainDays == null ? '' : domainDays < 7 ? 'bad' : domainDays < 30 ? 'warn' : '') : fact('Response, 24h', ms(stx.avg_latency_24h), stx.min_latency_24h != null ? `${Math.round(stx.min_latency_24h)} to ${ms(stx.max_latency_24h)}` : '')}
        ${[['Uptime, 24h', stx.uptime_24h], ['7 days', stx.uptime_7d], ['30 days', stx.uptime_30d], ['90 days', stx.uptime_90d]].map(([k, v]) => fact(k, pct(v), '', quietUptime(v)))}
        ${certDays != null ? fact('SSL certificate', certDays < 0 ? 'Expired' : plural(certDays, 'day'), `${certDays < 0 ? 'on' : 'until'} ${dateOnly(l.cert_expires_at)}`, certDays < 7 ? 'bad' : certDays < 21 ? 'warn' : '') : ''}
      </dl>
      ${m.kind === 'push' && d.push_url ? html`${secHead('Heartbeat URL', `Call it every ${intervalLabel(m.interval_s)}. nadi alerts when the calls stop.`)}
        ${codeBlock(`# at the end of your job\ncurl -fsS -m 10 --retry 3 "${d.push_url}"\n\n# report a failure yourself\ncurl -fsS "${d.push_url}?status=down&msg=disk+full"`, 'bash', { title: 'Shell', copyText: `curl -fsS -m 10 --retry 3 "${d.push_url}"` })}` : ''}
      ${l.domain?.registrar ? html`${secHead('Domain name')}<ul class="events certs"><li><span class="dot ${domainDays < 7 ? 'down' : domainDays < 30 ? 'pending' : 'up'}"></span><div class="m"><b>${m.target}</b><span>Registered at ${l.domain.registrar}</span></div><span class="t">${dateOnly(l.domain.expires_at)}</span></li></ul>` : ''}
      ${timed ? html`${secHead('Response time', '', seg('range', RANGES, String(range)))}<div id="chart">${chart ? '' : loading()}</div>` : ''}
      ${l.certs?.length ? html`${secHead('SSL certificate', l.certs.length > 1 ? 'nadi watches every address on the way to the last one.' : '')}
        <ul class="events certs">${l.certs.map((x) => { const n = Math.floor((x.expires_at - Date.now()) / 86400000), k = n < 7 ? 'bad' : n < 21 ? 'warn' : ''; return html`<li><span class="dot ${{ bad: 'down', warn: 'pending' }[k] || 'up'}"></span>
          <div class="m"><b>${x.host}</b><span>Issued by ${x.issuer}</span><span>Valid for ${x.names.slice(0, 4).join(', ')}${x.names.length > 4 ? ` and ${x.names.length - 4} more` : ''}</span></div>
          <span class="t"><em class="${k}">${x.expires_at < Date.now() ? 'Expired' : n < 1 ? 'Expires today' : `${plural(n, 'day')} left`}</em>${dateOnly(x.expires_at)}</span></li>`; })}</ul>` : ''}
      ${secHead('Latest checks', l.last_check ? `Last one ${ago(l.last_check)}` : '')}${pulse(l.recent, 90)}
      ${secHead('Last 90 days')}${dayBars(d.daily)}<div class="axis"><span>90 days ago</span><span>Today</span></div>
      <div class="cols">
        <div>${secHead('Status changes')}
          ${d.events.length ? html`<ul class="events">${d.events.map((e) => html`<li><span class="dot ${st(e.s).key}"></span><div class="m"><b>${st(e.s).label}</b><span>${e.msg}</span></div><span class="t">${dt(e.t)}</span></li>`)}</ul>` : blank('events', { slim: true, text: 'When this monitor goes down or comes back, it shows up here.' })}</div>
        <div>${secHead('Incidents')}
          ${d.incidents.length ? html`<ul class="events">${d.incidents.map((i) => html`<li><span class="dot ${i.status === 'resolved' ? 'up' : 'down'}"></span><div class="m"><a href="/incidents/${i.id}"><b>${i.title}</b></a><span>${cap(i.status)}, ${i.visibility}</span></div><span class="t">${ago(i.created_at)}</span></li>`)}</ul>` : blank('events', { slim: true, text: 'No incidents for this monitor. nadi opens one when it goes down.' })}</div>
      </div></div>`);
    $('.pulse', root)?.classList.add('wide');
    paintChart();
  };
  draw();
  if ($('#chart', root)) loadChart();
  const resized = () => debounce('chart', paintChart, 120);
  addEventListener('resize', resized);

  on(root, 'change', 'input[name=range]', (e) => { range = +e.target.value; loadChart(); });
  on(root, 'click', '[data-act]', async (e, b) => {
    const act = b.dataset.act;
    if (act === 'chart') loadChart();
    if (act === 'pause' || act === 'resume') { await busy(b, () => api(`/monitors/${id}/${act}`, { method: 'POST' })); d = await api(`/monitors/${id}`); keepFocus(root, draw); toast(act === 'pause' ? 'Monitor paused' : 'Monitor resumed'); }
    if (act === 'more') menu(b, [{ label: 'Report incident', icon: 'incident', href: `/incidents/new?monitor=${id}` }, { label: 'Delete monitor', icon: 'trash', danger: true, act: remove }]);
    if (act === 'share') shareMonitor();
    if (act === 'test') {
      const { name, kind, target, timeout_s, config } = d.monitor;
      const r = await busy(b, () => api('/monitors/test', { method: 'POST', body: { name, kind, target, timeout_s, config } }));
      toast(`${verdict(r)}: ${r.message}${r.latency_ms != null ? `, ${ms(r.latency_ms)}` : ''}`, r.ok ? 'ok' : 'err');
    }
  });
  const remove = async () => {
    if (!(await confirmDialog({ title: `Delete ${d.monitor.name}?`, body: 'Its check history and stats will be removed. This cannot be undone.' }))) return;
    await api(`/monitors/${id}`, { method: 'DELETE' }); toast('Monitor deleted'); leave(root, '/monitors');
  };
  const shareMonitor = () => {
    const badge = d.share_url?.replace('/s/m/', '/badge/');
    const line = (v, open) => html`<div class="copyline"><code>${v}</code>${open ? html`<a class="icon-btn" href="${v}" target="_blank" aria-label="Open">${ic('external')}</a>` : ''}<button type="button" class="icon-btn" data-cp="${v}" aria-label="Copy">${ic('copy')}</button></div>`;
    const m = modal(html`<div class="modal-h"><h3>Share ${d.monitor.name}</h3></div><div class="modal-b">${d.share_url ? html`
        ${field('Public page', line(d.share_url, true), 'Shows status and uptime. The checked address and settings stay private.')}
        <div class="field"><span class="lbl">Badge</span><div class="row wrap"><img src="${badge}/status.svg" alt="Status badge"><img src="${badge}/uptime.svg" alt="Uptime badge"></div>${line(`![status](${badge}/status.svg)`)}</div>
        ${field('JSON', line(`${d.share_url}.json`))}` : html`<p class="muted">Create a read-only link to this monitor's status and uptime. The checked address and settings stay private.</p>`}</div>
      <div class="modal-f">${d.share_url ? html`<button class="btn ghost" data-off style="margin-right:auto">Turn off link</button>` : ''}<button class="btn" data-close>Close</button>${d.share_url ? '' : html`<button class="btn primary" data-on>Create link</button>`}</div>`);
    on(m.el, 'click', '[data-on],[data-off]', async (e, b) => {
      const r = await busy(b, () => api(`/monitors/${id}/share`, { method: 'POST', body: { enabled: b.hasAttribute('data-on') } }));
      d.share_url = r.share_url; m.close(); if (r.share_url) shareMonitor(); else toast('Share link turned off');
    });
  };

  const mine = (x) => x.id === id;
  const fresh = keepFresh(root, async () => {
    try { d = await api(`/monitors/${id}`); } catch (e) {
      if (e.status === 404 && root.isConnected) { toast('This monitor was deleted'); leave(root, '/monitors'); }
      throw e;
    }
    if (!root.isConnected) return;
    const y = scrollY; keepFocus(root, draw); scrollTo(0, y);
    if (range <= 24 && $('#chart', root)) loadChart();
  }, { on: { beat: mine, monitor: mine, incident: true }, gap: 600, every: 60000 });
  return () => { fresh.stop(); removeEventListener('resize', resized); };
}

const verdict = (r) => (r.ok ? 'Up' : r.unsure ? 'Not sure' : 'Down');
const STATUS_CODES = [['200-299', 'Any success'], ['300-399', 'Any redirect'], ['4xx', 'Any refusal'], ['5xx', 'Any server error'], ['200', 'OK'], ['201', 'Created'], ['202', 'Accepted'], ['204', 'No content'], ['301', 'Moved permanently'], ['302', 'Moved for now'], ['304', 'Not modified'], ['307', 'Temporary redirect'], ['308', 'Permanent redirect'], ['400', 'Bad request'], ['401', 'Sign-in needed'], ['403', 'Forbidden'], ['404', 'Not found'], ['405', 'Method not allowed'], ['410', 'Gone'], ['418', "I'm a teapot"], ['422', 'Unprocessable'], ['429', 'Too many requests'], ['500', 'Internal error'], ['502', 'Bad gateway'], ['503', 'Unavailable'], ['504', 'Gateway timeout']];
const JSON_RULES = [['equals', 'is'], ['not_equals', 'is not'], ['contains', 'contains'], ['greater', 'is more than'], ['at_least', 'is at least'], ['less', 'is less than'], ['at_most', 'is at most'], ['exists', 'is there']];

const headerLines = (h) => (typeof h === 'string' ? h : Object.entries(h || {}).map(([k, v]) => `${k}: ${v}`).join('\n'));
const options = (list, value) => list.map(([v, l]) => html`<option value="${v}" ${raw(v === value ? 'selected' : '')}>${l}</option>`);

async function viewMonitorForm({ root, params, query }) {
  if (!can('editor')) throw Object.assign(new Error("Viewers can't edit monitors"), { status: 403 });
  const editing = !!params.id;
  const [{ channels }, { monitors, second_location: second }, existing] = await Promise.all([api('/channels'), api('/monitors'), editing ? api(`/monitors/${params.id}`) : null]);
  const m = existing?.monitor || { kind: 'http', name: '', target: '', interval_s: 60, timeout_s: 10, retries: 1, group_name: query.get('group') || '', config: {}, channel_ids: channels.filter((c) => c.channel.is_default).map((c) => c.channel.id) };
  const c = m.config || {};
  const intervals = [30, 60, 120, 180, 300, 600, 900, 1800, 3600, 21600, 43200, 86400];
  if (!intervals.includes(m.interval_s)) intervals.push(m.interval_s);
  const long = (s) => (s === 86400 ? '1 day' : s % 3600 === 0 ? plural(s / 3600, 'hour') : s % 60 === 0 ? plural(s / 60, 'minute') : plural(s, 'second'));
  const show = (kinds) => raw(`data-kinds="${kinds}"`);
  const groups = new Map();
  for (const x of monitors) if (x.monitor.group_name) groups.set(x.monitor.group_name, (groups.get(x.monitor.group_name) || 0) + 1);
  combos.groups = () => [...groups].sort(([a], [b]) => a.localeCompare(b)).map(([v, n]) => ({ v, note: plural(n, 'monitor') }));

  combos.codes = () => STATUS_CODES.map(([v, note]) => ({ v, note }));

  root.innerHTML = String(html`<div class="page">
    ${pageHead(editing ? `Edit ${m.name}` : 'New monitor', editing ? '' : 'Checks start as soon as you save.', '', editing ? [[m.name, `/monitors/${m.id}`], ['Edit']] : [['New']])}
    <form id="f" autocomplete="off">
      ${block('What to check', html`<span id="kdesc"></span>`, html`
        <div class="seg" role="radiogroup" aria-label="Type">${Object.entries(KIND_META).map(([k, [label, ico]]) => html`<label><input type="radio" name="kind" value="${k}" ${raw(k === m.kind ? 'checked' : '')}><span>${ic(ico)}${label}</span></label>`)}</div>
        <div ${show('http keyword json')}>${field('URL', html`<input type="url" name="target" value="${['http', 'keyword', 'json'].includes(m.kind) ? m.target : ''}" placeholder="https://example.com/health" class="code" required>`)}</div>
        <div ${show('tls')} class="grid2">
          ${field('Host, and port if it is not 443', html`<input type="text" name="target" value="${m.kind === 'tls' ? m.target : ''}" placeholder="mail.example.com:465" class="code" required>`)}
          ${field('SSL starts', html`<select name="cfg.starttls">${options([['auto', 'Automatically, from the port'], ['none', 'Right away'], ['smtp', 'After STARTTLS, SMTP'], ['imap', 'After STARTTLS, IMAP'], ['pop3', 'After STLS, POP3'], ['postgres', 'After SSLRequest, PostgreSQL']], c.starttls || 'auto')}</select>`)}</div>
        <div ${show('tcp')}>${field('Host and port', html`<input type="text" name="target" value="${m.kind === 'tcp' ? m.target : ''}" placeholder="db.internal:5432" class="code" required>`)}</div>
        <div ${show('domain')}>${field('Domain name', html`<input type="text" name="target" value="${m.kind === 'domain' ? m.target : ''}" placeholder="example.com" class="code" required>`, 'nadi asks the public registry. Some, such as .de and .eu, do not publish the date.')}</div>
        <div ${show('ping dns')}>${field('Hostname or IP', html`<input type="text" name="target" value="${['ping', 'dns'].includes(m.kind) ? m.target : ''}" placeholder="example.com" class="code" required>`)}</div>
        <div ${show('keyword')} class="stack">
          ${field('Text to look for', html`<input type="text" name="cfg.keyword" value="${c.keyword || ''}" placeholder="All systems go">`)}
          <div class="grid2">${toggle('cfg.keyword_case_insensitive', c.keyword_case_insensitive, 'Ignore upper and lower case')}${toggle('cfg.keyword_invert', c.keyword_invert, 'Alert when the text is found')}</div>
        </div>
        <div ${show('json')} class="grid3">
          ${field(opt('Value to check'), html`<input type="text" name="cfg.json_path" value="${c.json_path || ''}" placeholder="data.status" class="code">`, 'Or items[0].ok in a list. Empty is the whole answer.')}
          ${field('Healthy when it', html`<select name="cfg.json_rule">${options(JSON_RULES, c.json_rule || 'equals')}</select>`)}
          <div id="want">${field('Expected', html`<input type="text" name="cfg.json_value" value="${c.json_value ?? ''}" placeholder="ok" class="code">`)}</div></div>
        <div ${show('dns')} class="grid3">
          ${field('Record type', html`<select name="cfg.record_type">${options(['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS', 'SOA', 'CAA'].map((r) => [r, r]), c.record_type || 'A')}</select>`)}
          ${field(opt('Resolver'), html`<input type="text" name="cfg.resolver" value="${c.resolver || ''}" placeholder="1.1.1.1" class="code">`)}
          ${field(opt('Expected answer'), html`<input type="text" name="cfg.expected" value="${c.expected || ''}" placeholder="Any" class="code">`)}
        </div>`)}
      ${block('Name and group', 'Groups keep related monitors together and get their own summary.', html`<div class="grid2">
          ${field('Name', html`<input type="text" name="name" value="${m.name}" placeholder="Marketing site" required>`)}
          ${field(opt('Group'), combo('groups', html`name="group_name" value="${m.group_name}" placeholder="Pick one or type a new name"`, { clear: 'No group' }))}</div>`)}
      ${block('Schedule', 'nadi checks again quickly before it alerts anyone.', html`<div class="grid3">
          ${field('Every', html`<select name="interval_s">${options(intervals.sort((a, b) => a - b).map((s) => [s, long(s)]), m.interval_s)}</select>`)}
          ${field('Alert after', html`<select name="retries">${options([0, 1, 2, 3, 5, ...([0, 1, 2, 3, 5].includes(m.retries) ? [] : [m.retries])].map((r) => [r, r === 0 ? 'The first failure' : `${r + 1} failures in a row`]), m.retries)}</select>`)}
          <div ${show('http keyword json tls domain tcp ping dns')}>${field('Timeout, seconds', html`<input type="number" name="timeout_s" value="${m.timeout_s}" min="1" max="120">`)}</div>
          <div ${show('push')}>${field(opt('Grace period, seconds'), html`<input type="number" name="cfg.grace_s" value="${c.grace_s ?? ''}" placeholder="${Math.round(m.interval_s / 2)}" min="5">`)}</div></div>
        ${second ? html`<div ${show('http keyword json tls tcp ping dns')}>${toggle('second', c.second_location !== 'never', `Ask ${second} before an alert`, 'When it works from there, nadi waits 10 minutes before it alerts. Headers and passwords of this monitor are sent there too.')}</div>` : ''}`)}
      <div ${show('http keyword json')}>${block('Request', 'Sent with every check.', html`
          <div class="grid2">
            ${field('Method', html`<select name="cfg.method">${options(['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'].map((x) => [x, x]), c.method || 'GET')}</select>`)}
            ${field('Healthy status codes', combo('codes', html`name="cfg.expected_status" value="${c.expected_status || '200-299'}" placeholder="200-299" class="code" spellcheck="false"`, { many: true }), 'Pick some, or type your own.')}</div>
          ${field(opt('Headers'), codeEditor('cfg.headers', headerLines(c.headers), { lang: 'headers', label: 'Headers', placeholder: 'Authorization: Bearer …\nX-Env: production' }))}
          ${field(opt('Body'), codeEditor('cfg.body', c.body || '', { label: 'Body', placeholder: '{ "ping": true }' }))}
          <details class="adv" ${raw(c.auth_user || c.follow_redirects === false ? 'open' : '')}><summary>${ic('chevron')}Sign-in and redirects</summary><div class="body">
            <div class="grid2">${field(opt('Basic auth user'), html`<input type="text" name="cfg.auth_user" value="${c.auth_user || ''}">`)}${field(opt('Basic auth password'), passwordInput(`name="cfg.auth_pass" value="${esc(c.auth_pass || '')}" autocomplete="new-password"`))}</div>
            <div class="grid2">${toggle('cfg.follow_redirects', c.follow_redirects !== false, 'Follow redirects')}</div></div></details>`)}</div>
      <div ${show('domain')}>${block('Before it expires', 'Your channels hear about it in time to renew.', html`<div class="grid2">${field('First warning, days before', html`<input type="number" name="cfg.domain_expiry_days" value="${c.domain_expiry_days ?? 30}" min="0" max="365">`, 'Again at 7, 3 and 1 day. 0 turns it off.')}</div>`)}</div>
      <div ${show('http keyword json tls')}>${block('SSL certificate', html`<span ${show('http keyword json')}>Checked with every request to an https address, also when it redirects to another one.</span><span ${show('tls')}>Down when it has expired, isn't trusted or belongs to another address.</span>`, html`
          <div class="grid2">${field('First warning, days before it expires', html`<input type="number" name="cfg.cert_expiry_days" value="${c.cert_expiry_days ?? 14}" min="0" max="90">`, 'Again at 7, 3 and 1 day. 0 turns it off.')}</div>
          ${toggle('cfg.ignore_tls', c.ignore_tls, "Accept a certificate that browsers don't trust", 'For certificates that you signed yourself.')}`)}</div>
      ${block(opt('Notifications'), 'Who hears about it.', channels.length ? html`<div class="checklist">${channels.map((x) => html`<label><input type="checkbox" name="channel_ids" data-multi value="${x.channel.id}" ${raw(m.channel_ids.includes(x.channel.id) ? 'checked' : '')}><span>${x.channel.name}</span><small>${KINDS[x.channel.kind]?.name || x.channel.kind}${x.channel.enabled ? '' : ', off'}</small></label>`)}</div>`
        : html`<div class="note">${ic('bell')}<span>No channels yet. <a href="/integrations"><b>Add Slack, a webhook or email</b></a> to get alerts.</span></div>`)}
      <div class="sticky-actions"><div id="result" class="result" role="status"></div><button type="button" class="btn" id="test">Test now</button><button class="btn primary">${editing ? 'Save changes' : 'Create monitor'}</button></div>
    </form></div>`);

  const form = $('#f', root);
  const sync = () => {
    const kind = form.querySelector('input[name=kind]:checked').value;
    $('#kdesc', root).textContent = KIND_META[kind][2];
    $$('[data-kinds]', form).forEach((el) => {
      const vis = el.dataset.kinds.split(' ').includes(kind);
      el.hidden = !vis;
      $$('input,select,textarea', el).forEach((i) => (i.disabled = !vis));
    });
    $('#test', root).hidden = kind === 'push';
    $('#want', root).style.visibility = form.elements['cfg.json_rule'].value === 'exists' ? 'hidden' : '';
    for (const o of form.elements.interval_s.options) o.hidden = kind === 'domain' && +o.value < 3600;
  };
  sync();
  let setting = false, paced = editing; // a certificate changes slowly, so once an hour is plenty unless the user chose something
  form.addEventListener('change', (e) => {
    if (e.target.name === 'interval_s' && !setting) paced = true;
    if (e.target.name === 'cfg.json_rule') sync();
    if (e.target.name !== 'kind') return;
    sync();
    const every = form.elements.interval_s, want = { tls: '3600', domain: '86400' }[e.target.value] || '60';
    if ((!paced || every.selectedOptions[0].hidden) && every.value !== want) { setting = true; every.value = want; every.dispatchEvent(new Event('change')); setting = false; }
  });
  // Suggest a name from the target until the user types one.
  const nameEl = form.elements.name;
  let named = !!nameEl.value;
  nameEl.addEventListener('input', () => (named = !!nameEl.value));
  form.addEventListener('input', (e) => {
    if (e.target.name !== 'target' || named) return;
    const v = e.target.value.trim();
    try { nameEl.value = v.includes('://') ? new URL(v).hostname.replace(/^www\./, '') : v.split(':')[0]; } catch { nameEl.value = v; }
  });

  const payload = () => {
    const f = formData(form), config = Object.fromEntries(Object.entries(c).filter(([k]) => !form.elements[`cfg.${k}`])), out = { channel_ids: f.channel_ids || [] };
    for (const [k, v] of Object.entries(f)) {
      if (k.startsWith('cfg.')) { if (v !== '' && v !== null) config[k.slice(4)] = v; } else if (k !== 'channel_ids') out[k] = v;
    }
    out.interval_s = +out.interval_s; out.retries = +out.retries; out.timeout_s = +(out.timeout_s || 10);
    if (out.kind === 'push') out.target = '';
    if ('second' in out) { delete config.second_location; if (!out.second) config.second_location = 'never'; delete out.second; }
    return { ...out, config };
  };
  $('#test', root).onclick = async (e) => {
    const body = payload(); body.name ||= 'Test';
    const r = await busy(e.currentTarget, () => api('/monitors/test', { method: 'POST', body })), el = $('#result', root);
    el.className = `result ${r.ok ? 'ok' : 'bad'}`;
    el.innerHTML = String(html`${ic(r.ok ? 'check' : 'alert')}<span>${verdict(r)}: ${r.message}${r.latency_ms != null ? `, ${ms(r.latency_ms)}` : ''}</span>`);
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    const saved = await busy(form.querySelector('.btn.primary'), () => api(editing ? `/monitors/${m.id}` : '/monitors', { method: editing ? 'PUT' : 'POST', body: payload() }));
    toast(editing ? 'Monitor saved' : 'Monitor created');
    leave(root, `/monitors/${saved.id}`);
  };
}

// ------------------------------------------------------------------ incidents
function mdEditor(name, label, value = '', placeholder = 'Markdown works here: **bold**, lists, links, `code`') {
  return html`<div class="editor" data-editor><div class="tabs"><button type="button" class="on" data-mode="write">Write</button><button type="button" data-mode="preview">Preview</button></div>
    <textarea name="${name}" aria-label="${label}" placeholder="${placeholder}">${value}</textarea><div class="preview md" hidden></div></div>`;
}
function mountEditors(root) {
  on(root, 'click', '[data-editor] [data-mode]', async (e, b) => {
    const ed = b.closest('[data-editor]'), ta = ed.querySelector('textarea'), pv = ed.querySelector('.preview');
    ed.querySelectorAll('[data-mode]').forEach((x) => x.classList.toggle('on', x === b));
    const preview = b.dataset.mode === 'preview';
    ta.hidden = preview; pv.hidden = !preview;
    if (preview) { pv.innerHTML = '<span class="faint">Rendering…</span>'; 
      try { const r = await api('/markdown', { method: 'POST', body: { text: ta.value } }); pv.innerHTML = r.html || '<span class="faint">Nothing to preview.</span>'; } catch (x) { pv.innerHTML = String(html`<span class="bad">${x.message}</span>`); } }
  });
}
const SEV = [['minor', 'Minor'], ['major', 'Major'], ['critical', 'Critical']];
const ISTATUS = [['investigating', 'Investigating'], ['identified', 'Identified'], ['monitoring', 'Monitoring'], ['resolved', 'Resolved']];
const seen = (v) => html`<span>${ic(v === 'public' ? 'globe' : 'lock')}${cap(v)}</span>`;

const sevTone = (i) => (i.status === 'resolved' ? 'up' : { critical: 'down', major: 'pending', minor: 'maint' }[i.severity]);
const searchBox = (value, label) => html`<div class="searchbox">${ic('search')}<input type="search" id="q" placeholder="Search" aria-label="${label}" value="${value}"></div>`;

// A date filter is either a preset like "7d" or a pair of days, "2026-12-01~2026-12-15".
const DATES = [['', 'Any time'], ['0d', 'Today'], ['7d', 'Last 7 days'], ['30d', 'Last 30 days'], ['90d', 'Last 90 days']];
const dayParam = (ts) => toLocalInput(ts).slice(0, 10);
const localDay = (s, add = 0) => { const [y, m, d] = s.split('-').map(Number); return new Date(y, m - 1, d + add).getTime(); };
function dateRange(v) {
  if (/^\d+d$/.test(v)) return { from: dayStart(Math.max(0, parseInt(v) - 1)) };
  const [a, b] = v.split('~');
  return { ...(a ? { from: localDay(a) } : {}), ...(b ? { to: localDay(b, 1) } : {}) };
}
function dateLabel(v) {
  const preset = DATES.find(([k]) => k === v); if (preset) return v ? preset[1] : 'Date';
  const [a, b] = v.split('~'), f = (x) => shortDay(localDay(x));
  return a && b ? (a === b ? f(a) : `${f(a)} to ${f(b)}`) : a ? `From ${f(a)}` : `Until ${f(b)}`;
}
function pickDates(btn, value, done) {
  if (btn.getAttribute('aria-expanded') === 'true') return closePopup();
  const [a = '', b = ''] = value.includes('~') ? value.split('~') : [];
  btn.setAttribute('aria-expanded', 'true');
  const p = popup(btn, html`<div class="menu">${DATES.map(([k, l]) => html`<button type="button" data-d="${k}"><span>${l}</span>${k === value ? ic('check') : ''}</button>`)}<hr>
    <form class="dates"><label><span>From</span><input type="date" name="a" value="${a}" max="${dayParam(Date.now())}"></label><label><span>To</span><input type="date" name="b" value="${b}"></label><button class="btn sm">Apply</button></form></div>`,
  { align: 'end', onClose: () => btn.setAttribute('aria-expanded', 'false') });
  on(p.el, 'click', '[data-d]', (e, x) => { p.close(); done(x.dataset.d); });
  $('form', p.el).onsubmit = (e) => { e.preventDefault(); let { a: x, b: y } = formData(e.target); if (x && y && y < x) [x, y] = [y, x]; p.close(); done(x || y ? `${x}~${y}` : ''); };
}

async function viewIncidents({ root, query }) {
  const f = { status: ['open', 'resolved', 'all'].includes(query.get('status')) ? query.get('status') : 'open', q: query.get('q') || '', tag: (query.get('tag') || '').split(',').filter(Boolean), date: query.get('date') || '' };
  const PAGE = 300;
  let d = null, asked = 0, want = PAGE;
  const load = async () => {
    const n = ++asked, { from, to } = dateRange(f.date), p = new URLSearchParams({ status: f.status, limit: PAGE });
    if (f.q) p.set('q', f.q); if (f.tag.length) p.set('tag', f.tag.join(',')); if (from) p.set('from', from); if (to) p.set('to', to);
    const r = await api(`/incidents?${p}`);
    // The rest comes in parts, each starting at the oldest one so far.
    for (let last = r; last.incidents.length === PAGE && r.incidents.length < want && n === asked;) {
      p.set('to', r.incidents.at(-1).incident.created_at + 1);
      last = await api(`/incidents?${p}`);
      const have = new Set(r.incidents.map((x) => x.incident.id)), more = last.incidents.filter((x) => !have.has(x.incident.id));
      if (!more.length) break;
      r.incidents.push(...more);
    }
    if (n === asked) d = r; // a slower, older answer never replaces a newer one
  };
  const narrowed = () => f.q || f.tag.length || f.date;
  const row = ({ incident: i, monitors, update_count, acknowledged_by_name }) => html`
    <a class="irow" href="/incidents/${i.id}"><span class="dot ${sevTone(i)}"></span>
      <div><h3>${i.title}${i.tags.map((t) => tag(t, `role="button" tabindex="0" data-tag="${esc(t)}" title="Show incidents tagged ${esc(t)}"`))}</h3>
        <div class="meta"><b>${cap(i.status)}</b><span class="sev ${i.severity}">${cap(i.severity)}</span>${seen(i.visibility)}
        ${monitors.length ? html`<span>${monitors.join(', ')}</span>` : ''}${i.source === 'auto' ? html`<span>Opened by nadi</span>` : ''}
        ${acknowledged_by_name || i.status === 'resolved' ? '' : html`<span class="warn">Not acknowledged</span>`}</div></div>
      <div class="right">${i.resolved_at ? `Lasted ${dur(i.resolved_at - i.created_at)}` : `Open for ${dur(Date.now() - i.created_at)}`}<div class="faint">${clock(i.created_at)}, ${plural(update_count, 'update')}</div></div></a>`;
  const tabs = () => html`${[['open', 'Open'], ['resolved', 'Resolved'], ['all', 'All']].map(([k, l]) => html`<button type="button" data-s="${k}" class="${k === f.status ? 'on' : ''}" aria-pressed="${k === f.status}">${l}<small class="${k === 'open' && d.counts.open ? 'down' : ''}">${d.counts[k]}</small></button>`)}`;
  const tools = () => html`${d.tags.length || f.tag.length ? html`<button type="button" class="btn ${f.tag.length ? 'set' : ''}" data-tags aria-haspopup="true" aria-expanded="false">${ic('tag')}<span>${f.tag.length ? f.tag[0] + (f.tag.length > 1 ? ` +${f.tag.length - 1}` : '') : 'Tags'}</span></button>` : ''}
    <button type="button" class="btn ${f.date ? 'set' : ''}" data-dates aria-haspopup="true" aria-expanded="false">${ic('calendar')}<span>${dateLabel(f.date)}</span></button>${f.tag.length || f.date ? html`<button type="button" class="icon-btn" data-clear title="Clear filters" aria-label="Clear filters">${ic('x')}</button>` : ''}`;
  const list = () => (d.incidents.length ? html`${dayGroups(d.incidents, (x) => x.incident.created_at, row, 'incident')}${d.incidents.length < d.counts[f.status] ? html`<div class="more-row"><span>Showing the latest ${d.incidents.length} of ${d.counts[f.status]}</span><button type="button" class="btn" data-older>Show more</button></div>` : ''}`
    : narrowed() ? html`<div class="empty slim"><p>No ${f.status === 'all' ? '' : `${f.status} `}incidents match these filters.</p><button type="button" class="btn" data-clear="all">Clear filters</button></div>`
      : blank('list', { icon: f.status === 'open' ? 'check' : 'incident', title: { open: 'No open incidents', resolved: 'No resolved incidents yet' }[f.status] || 'No incidents yet',
        text: f.status === 'resolved' ? 'Once an incident is over, it stays here with its report and timeline.' : 'nadi opens one by itself when a monitor goes down. You can also report a problem yourself.',
        act: f.status === 'resolved' || !can('editor') ? '' : html`<a class="btn" href="/incidents/new">${ic('plus')}Report incident</a>` }));
  const paint = () => keepFocus(root, () => { $('#tabs', root).innerHTML = String(tabs()); $('#tools', root).innerHTML = String(tools()); $('#list', root).innerHTML = String(list()); });
  const apply = async () => {
    if (!root.isConnected) return;
    want = PAGE;
    const p = new URLSearchParams(); if (f.status !== 'open') p.set('status', f.status); if (f.q) p.set('q', f.q); if (f.tag.length) p.set('tag', f.tag.join(',')); if (f.date) p.set('date', f.date);
    history.replaceState({}, '', `/incidents${p.size ? `?${p}` : ''}`);
    await load(); if (root.isConnected) paint();
  };
  await load();
  root.innerHTML = String(html`<div class="page">
    ${pageHead('Incidents', 'Outages and problems, with their reports and updates.', can('editor') ? html`<a class="btn primary" href="/incidents/new">${ic('plus')}Report incident</a>` : '')}
    <div class="mbar"><div class="tabs" id="tabs" role="group" aria-label="Filter by status"></div><div class="tools">${searchBox(f.q, 'Search incidents')}<div class="row" id="tools"></div></div></div><div id="list"></div></div>`);
  paint();
  on(root, 'input', '#q', (e) => { f.q = e.target.value.trim(); debounce('iq', apply, 200); });
  on(root, 'click', '[data-older]', async (e, b) => { want = d.incidents.length + PAGE; await busy(b, load); if (root.isConnected) paint(); });
  on(root, 'click', '[data-s]', (e, b) => { f.status = b.dataset.s; apply(); });
  const byTag = (e, b) => { e.preventDefault(); e.stopPropagation(); f.tag = [b.dataset.tag]; apply(); };
  on(root, 'click', '[data-tag]', byTag);
  on(root, 'keydown', '[data-tag]', (e, b) => { if (e.key === 'Enter' || e.key === ' ') byTag(e, b); });
  on(root, 'click', '[data-clear]', (e, b) => { f.tag = []; f.date = ''; if (b.dataset.clear) { f.q = ''; $('#q', root).value = ''; } apply(); });
  on(root, 'click', '[data-dates]', (e, b) => pickDates(b, f.date, (v) => { f.date = v; apply(); }));
  on(root, 'click', '[data-tags]', (e, b) => {
    if (b.getAttribute('aria-expanded') === 'true') return closePopup();
    b.setAttribute('aria-expanded', 'true');
    const all = [...d.tags, ...f.tag.filter((t) => !d.tags.some((x) => x.name === t)).map((name) => ({ name, count: 0 }))];
    const p = popup(b, html`<div class="tagpick">${all.map((t) => html`<label><input type="checkbox" value="${t.name}" ${raw(f.tag.includes(t.name) ? 'checked' : '')}>${tag(t.name)}<small>${t.count}</small></label>`)}</div>`,
      { align: 'end', onClose: () => { b.setAttribute('aria-expanded', 'false'); if (root.isConnected) $('#tools', root).innerHTML = String(tools()); } });
    // The button stays put while the list is open, so only the results are repainted.
    on(p.el, 'change', 'input', async () => {
      f.tag = $$('input:checked', p.el).map((i) => i.value);
      const keep = $('#tools', root).firstElementChild; await apply(); if (p.el.isConnected && !keep.isConnected) { $('#tools', root).firstElementChild.replaceWith(keep); $('span', keep).textContent = f.tag.length ? f.tag[0] + (f.tag.length > 1 ? ` +${f.tag.length - 1}` : '') : 'Tags'; keep.classList.toggle('set', !!f.tag.length); p.place(); }
    });
    $('input', p.el)?.focus({ preventScroll: true });
  });
  return keepFresh(root, async () => { await load(); if (root.isConnected) paint(); }, { on: { incident: true }, every: 60000 }).stop;
}

// ---- tag field: chips, plus a box that suggests tags already in use
const tagInput = (tags) => html`<div class="tagbox" data-tagbox><input type="hidden" name="tags" value="${tags.join(',')}"><span class="tb"></span>${combo('tags', 'placeholder="Add a tag" aria-label="Add a tag" maxlength="32"')}</div>`;
function mountTags(root, known) {
  const box = $('[data-tagbox]', root), store = $('input[type=hidden]', box), inp = $('.combo input', box);
  const get = () => store.value.split(',').filter(Boolean);
  const set = (t) => { store.value = t.join(','); $('.tb', box).innerHTML = String(html`${t.map((x) => html`<span class="tag h${hue(x)}">${x}<button type="button" data-untag="${x}" aria-label="Remove ${x}">${ic('x')}</button></span>`)}`); };
  const add = () => { const v = inp.value.split(',').map((x) => x.replace(/#/g, ' ').trim().replace(/\s+/g, ' ').toLowerCase()).filter(Boolean); inp.value = ''; if (v.length) set([...new Set([...get(), ...v])].slice(0, 10)); };
  combos.tags = () => known.filter((t) => !get().includes(t.name)).map((t) => ({ v: t.name, note: String(t.count) }));
  set(get());
  inp.addEventListener('change', add);
  inp.addEventListener('keydown', (e) => {
    if (e.key === ',' || (e.key === 'Enter' && !e.defaultPrevented)) { e.preventDefault(); closePopup(); add(); }
    if (e.key === 'Backspace' && !inp.value) set(get().slice(0, -1));
  });
  on(box, 'click', '[data-untag]', (e, b) => { set(get().filter((x) => x !== b.dataset.untag)); inp.focus(); });
}

async function viewIncident({ root, params }) {
  const id = +params.id;
  let d = await api(`/incidents/${id}`);
  let started = null; // the status when someone began to write an update
  const draw = () => {
    const i = d.incident, old = $('.inc-cols', root), writing = started && $('#upd', root);
    const fresh = root.cloneNode(false);
    fresh.innerHTML = String(html`<div class="page">
      ${bar([[i.title]], can('editor') ? html`${!i.acknowledged_at && i.status !== 'resolved' ? html`<button class="btn primary" data-act="ack">Acknowledge</button>` : ''}
          <button class="btn" data-act="share">${ic('link')}Share</button><a class="btn" href="/incidents/${id}/edit">${ic('edit')}Edit</a>
          <button class="icon-btn" data-act="more" aria-label="More actions">${ic('more')}</button>` : '')}
      <header class="ph"><h1>${i.title}</h1>
        <div class="row wrap" style="margin-top:10px;gap:6px"><span class="chip ${i.status}">${cap(i.status)}</span><span class="chip ${i.severity}">${cap(i.severity)}</span><span class="chip">${ic(i.visibility === 'public' ? 'globe' : 'lock')}${cap(i.visibility)}</span>${d.monitors.map((m) => html`<a class="chip outline" href="/monitors/${m.id}">${ic('monitor')}${m.name}</a>`)}${i.tags.map((t) => html`<a href="/incidents?status=all&tag=${encodeURIComponent(t)}">${tag(t)}</a>`)}</div></header>
      <dl class="facts"><div><dt>Opened</dt><dd>${dt(i.created_at)}<small>${i.source === 'auto' ? 'by nadi' : d.created_by_name ? `by ${d.created_by_name}` : ''}</small></dd></div>
        <div><dt>${i.resolved_at ? 'Resolved after' : 'Open for'}</dt><dd>${dur((i.resolved_at || Date.now()) - i.created_at)}</dd></div>
        <div><dt>Acknowledged</dt><dd class="${d.acknowledged_by_name || i.status === 'resolved' ? '' : 'warn'}">${d.acknowledged_by_name || (i.status === 'resolved' ? '—' : 'Not yet')}</dd></div></dl>
      ${d.public_urls.length ? html`<div class="note" style="margin-top:24px">${ic('globe')}<span>On your status page: ${d.public_urls.map((u) => html`<a href="${u}" target="_blank"><b>${bare(u)}</b></a> `)}</span></div>` : ''}
      <div class="cols inc-cols">
        <div>${secHead('Report')}${i.body.trim() ? html`<div class="md">${raw(d.body_html)}</div>` : blank('text', { slim: true, text: 'No report yet. It explains what happened, who was affected and what you did about it.', act: can('editor') ? html`<a class="btn sm" href="/incidents/${id}/edit">Write the report</a>` : '' })}
          ${secHead('Timeline')}<ol class="timeline">${d.updates.map((u) => html`<li class="${u.status}"><div class="tl-h"><b>${cap(u.status)}</b>${u.internal ? html`<em title="Only your team sees this">Internal</em>` : ''}<span>${dt(u.created_at)}${u.author ? `, ${u.author}` : ''}</span></div><div class="md">${raw(u.body_html)}</div></li>`)}</ol></div>
        ${can('editor') ? html`<div class="inc-side">${secHead('Post an update')}
          <form class="stack" id="upd">${field('Status', html`<select name="status">${options(ISTATUS, i.status === 'investigating' ? 'identified' : i.status)}</select>`)}
          ${field('Message', mdEditor('body', 'Message', '', i.visibility === 'public' ? 'What changed? Your customers will read this.' : 'What changed?'))}
          ${toggle('notify', true, 'Send notifications', i.visibility === 'public' ? 'To your channels and status page subscribers.' : 'To your channels only. This incident is internal.')}
          <button class="btn primary">Post update</button></form></div>` : ''}
      </div></div>`);
    if (!writing) return root.replaceChildren(...fresh.childNodes);
    // Everything but the form, so an update that is being written stays exactly as it is.
    const page = old.parentElement, cols = $('.inc-cols', fresh);
    old.firstElementChild.replaceWith(cols.firstElementChild);
    while (page.firstChild !== old) page.firstChild.remove();
    cols.remove();
    old.before(...$('.page', fresh).childNodes);
    $('.moved-on', writing)?.remove();
    if (i.status !== started) $('.btn.primary', writing).insertAdjacentHTML('beforebegin', String(html`<p class="hint warn moved-on" role="status">This incident is now ${i.status}. Check the status above before you post.</p>`));
  };
  draw();
  const refresh = async () => {
    try { d = await api(`/incidents/${id}`); } catch (e) {
      if (e.status === 404 && root.isConnected) { toast('This incident was deleted'); leave(root, '/incidents'); }
      throw e;
    }
    if (root.isConnected) keepFocus(root, draw);
  };
  for (const t of ['input', 'change']) on(root, t, '#upd', () => { started ||= d.incident.status; });
  mountEditors(root);
  on(root, 'submit', '#upd', async (e) => {
    e.preventDefault();
    await busy(e.target.querySelector('.btn.primary'), () => api(`/incidents/${id}/updates`, { method: 'POST', body: formData(e.target) }));
    toast('Update posted'); started = null; await refresh();
  });
  on(root, 'click', '[data-act]', async (e, b) => {
    const act = b.dataset.act;
    if (act === 'ack') { await busy(b, () => api(`/incidents/${id}/ack`, { method: 'POST' })); toast('Acknowledged'); await refresh(); }
    if (act === 'more') menu(b, [{ label: 'Delete incident', icon: 'trash', danger: true, act: async () => { if (await confirmDialog({ title: 'Delete this incident?', body: 'The report and its timeline will be removed permanently.' })) { live.stop(); await api(`/incidents/${id}`, { method: 'DELETE' }); toast('Incident deleted'); leave(root, '/incidents'); } } }]);
    if (act === 'share') {
      const line = (v, open) => html`<div class="copyline"><code>${v}</code>${open ? html`<a class="icon-btn" href="${v}" target="_blank" aria-label="Open">${ic('external')}</a>` : ''}<button type="button" class="icon-btn" data-cp="${v}" aria-label="Copy">${ic('copy')}</button></div>`;
      const show = () => {
        const m = modal(html`<div class="modal-h"><h3>Share incident</h3></div><div class="modal-b">
          ${field('Team link', line(`${location.origin}/incidents/${id}`), 'For people who can sign in to nadi.')}
          ${d.share_url ? field('Public link', line(d.share_url, true), 'Anyone with this link can read the report and timeline, even if the incident is internal.')
            : html`<div class="field"><span class="lbl">Public link</span><span class="hint">Off. Turn it on to share a read-only page with people who don't have an account.</span></div>`}</div>
          <div class="modal-f">${d.share_url ? html`<button class="btn ghost" data-off style="margin-right:auto">Turn off public link</button>` : html`<button class="btn" data-on style="margin-right:auto">Create public link</button>`}<button class="btn primary" data-close>Done</button></div>`);
        on(m.el, 'click', '[data-on],[data-off]', async (e2, x) => { const r = await busy(x, () => api(`/incidents/${id}/share`, { method: 'POST', body: { enabled: x.hasAttribute('data-on') } })); d.share_url = r.share_url; m.close(); show(); });
      };
      show();
    }
  });
  const live = keepFresh(root, refresh, { on: { incident: (x) => x.id === id }, gap: 400, every: 60000 });
  return live.stop;
}

function monitorChecklist(monitors, selected = [], name = 'monitor_ids') {
  if (!monitors.length) return html`<div class="note">${ic('monitor')}<span>No monitors yet.</span></div>`;
  return html`<div><input type="search" placeholder="Filter by name or group" aria-label="Filter monitors" data-filter style="margin-bottom:8px"><div class="checklist">${monitors.map(({ monitor: m, status }) =>
    html`<label data-name="${`${m.name} ${m.group_name}`.toLowerCase()}"><input type="checkbox" name="${name}" data-multi value="${m.id}" ${raw(selected.includes(m.id) ? 'checked' : '')}><span class="dot ${st(status).key}"></span><span>${m.name}</span><small>${m.group_name}</small></label>`)}</div></div>`;
}
function mountChecklistFilter(root) {
  on(root, 'input', '[data-filter]', (e, inp) => { const q = inp.value.toLowerCase(); $$('label[data-name]', inp.parentElement).forEach((l) => (l.hidden = !l.dataset.name.includes(q))); });
  on(root, 'keydown', '[data-filter]', (e) => { if (e.key === 'Enter') e.preventDefault(); }); // it filters, it doesn't send the form
}
async function viewIncidentForm({ root, params, query }) {
  if (!can('editor')) throw Object.assign(new Error("Viewers can't edit incidents"), { status: 403 });
  const editing = !!params.id;
  const i = editing ? (await api(`/incidents/${params.id}`)).incident : { title: '', body: '', severity: 'major', visibility: 'internal', status: 'investigating', tags: [], monitor_ids: query.get('monitor') ? [+query.get('monitor')] : [] };
  const [{ tags: known }, { monitors }] = await Promise.all([api('/incidents?limit=1'), api('/monitors')]);
  const back = editing ? `/incidents/${params.id}` : '/incidents';
  root.innerHTML = String(html`<div class="page">
    ${pageHead(editing ? 'Edit incident' : 'Report an incident', '', '', editing ? [[i.title, back], ['Edit']] : [['New']])}
    <form id="f">
      ${block('What happened', editing ? 'Post status changes from the incident page instead.' : '', html`
        ${field('Title', html`<input type="text" name="title" value="${i.title}" placeholder="Elevated error rates on the API" required autofocus>`)}
        <div class="grid2">${field('Severity', seg('severity', SEV, i.severity))}${editing ? '' : field('Status', html`<select name="status">${options(ISTATUS, i.status)}</select>`)}</div>
        ${field(opt('Tags'), tagInput(i.tags), 'Used to find and filter incidents. Only your team sees them.')}
        ${field(opt('Report'), mdEditor('body', 'Report', i.body, '## What happened\n\n## Impact\n\n## Resolution'))}`)}
      ${block('Who can see it', 'Public incidents appear on your status pages.', html`${seg('visibility', [['internal', 'Internal'], ['public', 'Public']], i.visibility)}
        ${editing ? '' : toggle('notify', true, 'Notify now', 'Your channels, and subscribers if it is public.')}`)}
      ${block(opt('Affected monitors'), '', monitorChecklist(monitors, i.monitor_ids))}
      <div class="sticky-actions"><a class="btn ghost" href="${back}">Cancel</a><button class="btn primary">${editing ? 'Save changes' : 'Open incident'}</button></div></form></div>`);
  mountEditors(root); mountChecklistFilter(root); mountTags(root, known);
  $('#f', root).onsubmit = async (e) => {
    e.preventDefault();
    const body = formData(e.target); body.monitor_ids ||= []; body.tags = body.tags.split(',').filter(Boolean);
    const r = await busy(e.target.querySelector('.btn.primary'), () => api(editing ? `/incidents/${params.id}` : '/incidents', { method: editing ? 'PUT' : 'POST', body }));
    toast(editing ? 'Incident saved' : 'Incident opened'); leave(root, `/incidents/${r.id}`);
  };
}

// ------------------------------------------------------------------ maintenance
async function viewMaintenance({ root, query }) {
  let maintenance, monitors, names;
  const load = async () => {
    [{ maintenance }, { monitors }] = await Promise.all([api('/maintenance'), api('/monitors')]);
    names = new Map(monitors.map((m) => [m.monitor.id, m.monitor.name]));
  };
  await load();
  const TABS = [['in_progress', 'Now', 'now'], ['scheduled', 'Upcoming', 'upcoming'], ['completed', 'Past', 'past'], ['all', 'All', 'all']];
  const has = (k) => maintenance.some((m) => m.state === k);
  let tab = TABS.find((t) => t[2] === query.get('tab'))?.[0] || (has('in_progress') || !has('scheduled') ? 'in_progress' : 'scheduled');
  let q = query.get('q') || '';
  const affected = (m) => m.monitor_ids.map((id) => names.get(id)).filter(Boolean);
  const item = (m) => {
    const live = m.state === 'in_progress', done = Math.min(100, ((Date.now() - m.starts_at) / (m.ends_at - m.starts_at)) * 100);
    return html`<div class="irow"><span class="dot ${{ in_progress: 'maint', scheduled: 'unknown', completed: 'up' }[m.state]}"></span>
      <div><h3>${m.title}</h3><div class="meta"><span>${dt(m.starts_at)} → ${new Date(m.starts_at).toDateString() === new Date(m.ends_at).toDateString() ? new Date(m.ends_at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }) : dt(m.ends_at)}</span><span>${dur(m.ends_at - m.starts_at)}</span>${m.notify ? '' : html`<span>Silent</span>`}</div>
        ${affected(m).length ? html`<div class="meta"><span>${ic('monitor')}${affected(m).join(', ')}</span></div>` : ''}
        ${live ? html`<div class="prog" role="progressbar" aria-valuenow="${Math.round(done)}" aria-valuemin="0" aria-valuemax="100" aria-label="Time passed"><i style="width:${done.toFixed(1)}%"></i></div>` : ''}</div>
      <div class="right">${m.state === 'scheduled' ? `Starts ${until(m.starts_at)}` : live ? `Ends ${until(m.ends_at)}` : `Ended ${ago(m.ends_at)}`}
        ${can('editor') ? html`<div class="row">${live ? html`<button class="btn sm" data-end="${m.id}">End now</button>` : ''}<button class="icon-btn" data-more="${m.id}" aria-label="Actions for ${m.title}">${ic('more')}</button></div>` : ''}</div></div>`;
  };
  const found = () => { const n = q.toLowerCase(); return maintenance.filter((m) => !n || [m.title, m.description, ...affected(m)].some((x) => x.toLowerCase().includes(n))); };
  const paint = () => {
    if (!root.isConnected) return;
    const all = found(), count = (k) => (k === 'all' ? all.length : all.filter((m) => m.state === k).length);
    $('#tabs', root).innerHTML = String(html`${TABS.map(([k, l]) => html`<button type="button" data-t="${k}" class="${k === tab ? 'on' : ''}" aria-pressed="${k === tab}">${l}<small class="${k === 'in_progress' && count(k) ? 'maint' : ''}">${count(k)}</small></button>`)}`);
    // Soonest first for what is still to come, latest first for the rest.
    const list = all.filter((m) => tab === 'all' || m.state === tab).sort((x, y) => (tab === 'scheduled' ? x.starts_at - y.starts_at : y.starts_at - x.starts_at));
    $('#list', root).innerHTML = String(list.length ? dayGroups(list, (m) => m.starts_at, item, 'window')
      : q ? html`<div class="empty slim"><p>Nothing matches “${q}” here.</p></div>`
        : blank('list', { icon: 'wrench', ...{ in_progress: { title: 'Nothing is running now', text: 'A window moves here when it starts, and shows how much time is left.' }, scheduled: { title: 'Nothing is planned', text: 'Plan a window before a deploy or migration so nobody gets paged for it.' }, completed: { title: 'Nothing finished yet', text: 'Windows move here when they end.' } }[tab],
          act: can('editor') && tab !== 'completed' ? html`<button type="button" class="btn" data-new>${ic('plus')}Schedule maintenance</button>` : '' }));
    const p = new URLSearchParams({ tab: TABS.find((t) => t[0] === tab)[2] }); if (q) p.set('q', q);
    history.replaceState({}, '', `/maintenance?${p}`);
  };
  const draw = () => {
    root.innerHTML = String(html`<div class="page">
    ${pageHead('Maintenance', 'Alerts stay quiet for the monitors you pick, and status pages show the work.', can('editor') ? html`<button class="btn primary" data-new>${ic('plus')}Schedule maintenance</button>` : '')}
    ${maintenance.length ? html`<div class="mbar"><div class="tabs" id="tabs" role="group" aria-label="Filter by time"></div><div class="tools">${searchBox(q, 'Search maintenance')}</div></div><div id="list"></div>`
      : blank('list', { icon: 'wrench', title: 'No maintenance yet', text: 'Plan a window before a deploy or migration so nobody gets paged for it.', act: addFirst('Schedule maintenance', 'data-new') })}</div>`);
    if (maintenance.length) paint();
  };
  draw();
  const refresh = async () => { await load(); if (root.isConnected) keepFocus(root, maintenance.length && $('#list', root) ? paint : draw); };
  on(root, 'input', '#q', (e) => { q = e.target.value.trim(); paint(); });
  on(root, 'click', '[data-t]', (e, b) => { tab = b.dataset.t; keepFocus(root, paint); });
  const form = (m) => {
    const now = Date.now() + 3600000 - (Date.now() % 900000);
    const x = m || { title: '', description: '', starts_at: now, ends_at: now + 3600000, monitor_ids: [], notify: true };
    const dlg = modal(html`<form id="mf"><div class="modal-h"><h3>${m ? 'Edit maintenance' : 'Schedule maintenance'}</h3></div><div class="modal-b">
      ${field('Title', html`<input type="text" name="title" value="${x.title}" placeholder="Database upgrade" required autofocus>`)}
      <div class="grid2">${field('Starts', html`<input type="datetime-local" name="starts_at" value="${toLocalInput(x.starts_at)}" required>`)}${field('Ends', html`<input type="datetime-local" name="ends_at" value="${toLocalInput(x.ends_at)}" required>`)}</div>
      ${field(opt('Details'), mdEditor('description', 'Details', x.description, 'What will happen and what users might notice. Markdown works here.'))}
      ${field('Affected monitors', monitorChecklist(monitors, x.monitor_ids))}
      ${toggle('notify', x.notify, 'Send notifications', 'When it is scheduled, starts and ends. Goes to your channels and subscribers.')}
    </div><div class="modal-f"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">${m ? 'Save' : 'Schedule'}</button></div></form>`, { wide: true });
    mountEditors(dlg.el); mountChecklistFilter(dlg.el);
    $('#mf', dlg.el).onsubmit = async (e) => {
      e.preventDefault();
      const b = formData(e.target); b.monitor_ids ||= [];
      b.starts_at = new Date(b.starts_at).getTime(); b.ends_at = new Date(b.ends_at).getTime();
      await busy(e.target.querySelector('.btn.primary'), () => api(m ? `/maintenance/${m.id}` : '/maintenance', { method: m ? 'PUT' : 'POST', body: b }));
      dlg.close(); toast(m ? 'Maintenance saved' : 'Maintenance scheduled'); await refresh();
    };
  };
  on(root, 'click', '[data-new]', () => form());
  on(root, 'click', '[data-end]', async (e, b) => { await busy(b, () => api(`/maintenance/${b.dataset.end}/end`, { method: 'POST' })); toast('Maintenance ended'); await refresh(); });
  on(root, 'click', '[data-more]', (e, b) => {
    const m = maintenance.find((x) => x.id === +b.dataset.more);
    menu(b, [m.state !== 'completed' && { label: 'Edit', icon: 'edit', act: () => form(m) },
      { label: 'Delete', icon: 'trash', danger: true, act: async () => { if (await confirmDialog({ title: `Delete ${m.title}?`, body: 'It disappears from your status pages too.' })) { await api(`/maintenance/${m.id}`, { method: 'DELETE' }); await refresh(); } } }]);
  });
  return keepFresh(root, refresh, { on: { maintenance: true }, every: 30000 }).stop;
}

// ------------------------------------------------------------------ status pages
/** Without a mail server the Subscribe button only offers a webhook, which few visitors can use. */
const mailNote = (what) => (S.auth.email_ready ? '' : html`<div class="note warn">${ic('mail')}<span><b>${what}</b> nadi has no mail server to send from yet. ${can('admin') ? html`<a href="/settings/email"><b>Set up email</b></a>` : 'Ask an Admin to add one in Settings, Email.'}</span></div>`);
async function deletePage(p, subscribers) {
  const lost = subscribers ? `${plural(subscribers, 'subscriber')} will stop receiving updates and the` : 'The';
  if (!(await confirmDialog({ title: `Delete ${p.title}?`, body: `${lost} address /status/${p.slug} will stop working. Your monitors and incidents stay.`, confirm: 'Delete page' }))) return false;
  await api(`/pages/${p.id}`, { method: 'DELETE' }); toast('Status page deleted'); return true;
}

async function viewPages({ root }) {
  const { pages } = await api('/pages');
  const pub = S.auth.public_url;
  root.innerHTML = String(html`<div class="page">
    ${pageHead('Status pages', S.auth.split_listeners ? html`Served at <b>${bare(pub)}</b>, separate from this private dashboard.` : 'Pages that show your customers what is up.', can('editor') ? html`<a class="btn primary" href="/status-pages/new">${ic('plus')}New status page</a>` : '')}
    ${pages.some(({ page: p }) => p.is_public && p.allow_subscribe) ? mailNote("Visitors can't subscribe by email.") : ''}
    ${pages.some(({ page: p }) => p.is_public) && !S.auth.public_named && can('admin') ? html`<div class="note warn">${ic('globe')}<span><b>Search engines can't list your pages correctly.</b> nadi doesn't know their public address, only ${bare(pub)}. <a href="/settings/general"><b>Set the address</b></a></span></div>` : ''}
    ${pages.length ? html`<div class="tw-x"><table class="table"><thead><tr><th>Page</th><th>Visible to</th><th>Monitors</th><th>Subscribers</th><th></th></tr></thead><tbody>
      ${pages.map(({ page: p, monitor_count, subscriber_count, url }) => html`<tr><td><a href="/status-pages/${p.id}"><b>${p.title}</b></a><div class="faint small">/status/${p.slug}</div></td>
        <td><span class="tag ${p.is_public ? 'h5' : 'gray'}">${p.is_public ? 'Everyone' : 'Team only'}</span></td><td>${monitor_count}</td><td>${subscriber_count}</td>
        <td class="actions"><a class="btn sm" target="_blank" href="${p.is_public ? url : `/preview/${p.slug}`}">Open${ic('external')}</a>${can('editor') ? html` <button type="button" class="icon-btn" data-page="${p.id}" aria-label="Actions for ${p.title}">${ic('more')}</button>` : ''}</td></tr>`)}
    </tbody></table></div>`
      : blank('pages', { icon: 'globe', title: 'No status pages yet', text: 'Show customers what is up, what is not, and what you are doing about it.', act: addFirst('New status page', 'href="/status-pages/new"') })}
    ${secHead('Read it as JSON', 'Every public page has a JSON version, so other tools can watch your health.')}
    ${codeBlock(`# full status\nGET ${pub}/api/public/status/<slug>\n\n# answers 503 when something is wrong (maintenance still counts as healthy)\nGET ${pub}/status/<slug>.json?strict=1`, 'http', { title: 'HTTP', copyText: `${pub}/api/public/status/${pages[0]?.page.slug || '<slug>'}` })}
  </div>`);
  on(root, 'click', '[data-page]', (e, b) => {
    const { page: p, subscriber_count, url } = pages.find((x) => x.page.id === +b.dataset.page);
    menu(b, [{ label: 'Edit', icon: 'edit', href: `/status-pages/${p.id}` }, p.is_public && { label: 'Copy link', icon: 'copy', act: () => copy(url, 'Link copied') }, '-',
      { label: 'Delete', icon: 'trash', danger: true, act: async () => { if (await deletePage(p, subscriber_count)) again(root); } }]);
  });
}

async function viewPageForm({ root, params }) {
  const editing = !!params.id;
  if (!editing && !can('editor')) throw Object.assign(new Error("Viewers can't add status pages"), { status: 403 });
  const [{ monitors }, existing] = await Promise.all([api('/monitors'), editing ? api(`/pages/${params.id}`) : null]);
  const p = existing?.page || { title: hasOwnName() ? S.auth.site_name : '', slug: '', description: '', is_public: true, show_incidents: true, allow_subscribe: true, footer: '', language: '', button_text: '', button_url: '', monitors: [] };
  let items = p.monitors.map((x) => ({ ...x }));
  const names = new Map(monitors.map((m) => [m.monitor.id, m]));
  const ro = !can('editor');
  combos.sections = () => [...new Set(items.map((i) => i.section).filter(Boolean))].map((v) => ({ v, note: plural(items.filter((i) => i.section === v).length, 'monitor') }));
  const itemsHtml = () => items.length ? html`<div class="events">${items.map((it, idx) => { const m = names.get(it.monitor_id); return html`<div class="pg-item">
      <span class="dot ${st(m?.status).key}"></span><b>${m?.monitor.name || 'Deleted monitor'}</b>
      <div class="sect">${combo('sections', html`value="${it.section}" placeholder="No section" aria-label="Section for ${m?.monitor.name}" data-section="${idx}" ${raw(ro ? 'disabled' : '')}`, { clear: 'No section' })}</div>
      ${ro ? '' : html`<div class="row" style="gap:0"><button type="button" class="icon-btn" data-up="${idx}" aria-label="Move up" ${raw(idx ? '' : 'disabled')}>${ic('up')}</button><button type="button" class="icon-btn" data-down="${idx}" aria-label="Move down" ${raw(idx < items.length - 1 ? '' : 'disabled')}>${ic('down')}</button><button type="button" class="icon-btn" data-rm="${idx}" aria-label="Remove">${ic('x')}</button></div>`}</div>`; })}</div>`
    : blank('picks', { slim: true, text: ro ? 'No monitors on this page yet.' : monitors.length ? 'Choose the monitors your customers should see.' : 'Add a monitor first, then choose it here.', act: ro || monitors.length ? '' : html`<a class="btn sm" href="/monitors/new">${ic('plus')}New monitor</a>` });
  const available = () => monitors.filter((m) => !items.some((i) => i.monitor_id === m.monitor.id));
  const href = editing && (p.is_public ? existing.url : `/preview/${p.slug}`);

  root.innerHTML = String(html`<div class="page">
    ${pageHead(editing ? p.title : 'New status page', editing ? `/status/${p.slug}` : 'Show customers what is up and what is not.', editing ? html`${ro ? '' : html`<button type="button" class="btn ghost" data-del>${ic('trash')}Delete</button>`}<a class="btn" target="_blank" href="${href}">View page${ic('external')}</a>` : '', [[editing ? p.title : 'New']])}
    <form id="f">
      ${block('Basics', '', html`<div class="grid2">${field('Title', html`<input type="text" name="title" value="${p.title}" placeholder="Acme Status" required>`)}
          ${field(opt('Address'), html`<input type="text" name="slug" value="${p.slug}" placeholder="acme" class="code">`, `${bare(S.auth.public_url)}/status/…`)}</div>
        ${field(opt('Description'), html`<input type="text" name="description" value="${p.description}" placeholder="Live status of our API and dashboard.">`, 'Shown at the top. Search engines and shared links use it too.')}
        ${field(opt('Footer text'), html`<input type="text" name="footer" value="${p.footer}" placeholder="Questions? support@acme.com">`, 'Shown next to the small nadi credit.')}`)}
      ${block(opt('Monitors'), 'Sections group them under a heading.', html`<div id="items">${itemsHtml()}</div>${ro ? '' : html`<select id="add" data-placeholder aria-label="Add a monitor" style="max-width:280px"></select>`}`)}
      ${block('Options', '', html`${toggle('is_public', p.is_public, 'Public', 'When off, only your team can open it.')}${toggle('show_incidents', p.show_incidents, 'Show incidents', 'Open incidents and recent history.')}${toggle('allow_subscribe', p.allow_subscribe, 'Let visitors subscribe', 'They get updates by email or webhook.')}<div id="mail" hidden>${mailNote("Visitors can only subscribe with a webhook.")}</div>
        <div class="grid2">${field('Language', html`<select name="language">${options([['', 'Same as the other pages'], ...LANGUAGES], p.language)}</select>`, 'Also for emails to subscribers. Your own text is not translated.')}</div>`)}
      ${block(opt('Button'), 'Your own button at the top of the page, next to Subscribe.', html`<div class="grid2">${field('Text', html`<input type="text" name="button_text" value="${p.button_text}" placeholder="Contact us" maxlength="40">`)}
          ${field('Opens', html`<input type="text" name="button_url" value="${p.button_url}" placeholder="https://acme.com/contact" class="code">`, 'A web address, an email address or tel:+62…')}</div>`)}
      ${ro ? '' : block(opt('Branding'), 'For this page only. Anything left empty follows the site branding.', raw('<div id="brand"></div>'))}
      ${ro ? '' : html`<div class="sticky-actions"><a class="btn ghost" href="/status-pages">Cancel</a><button class="btn primary">${editing ? 'Save changes' : 'Create page'}</button></div>`}
    </form>
    ${editing ? html`${secHead('Subscribers')}<div id="subs">${loading()}</div>` : ''}</div>`);

  const refreshAdd = () => { const sel = $('#add', root); if (sel) sel.innerHTML = '<option value="">Add a monitor</option>' + available().map((m) => `<option value="${m.monitor.id}" data-note="${esc(m.monitor.group_name)}">${esc(m.monitor.name)}</option>`).join(''); };
  const redraw = () => { $('#items', root).innerHTML = String(itemsHtml()); refreshAdd(); };
  refreshAdd();
  on(root, 'change', '#add', (e) => { if (!e.target.value) return; items.push({ monitor_id: +e.target.value, section: items.at(-1)?.section || '' }); redraw(); });
  on(root, 'input', '[data-section]', (e) => { items[+e.target.dataset.section].section = e.target.value; });
  on(root, 'click', '[data-rm]', (e, b) => { items.splice(+b.dataset.rm, 1); redraw(); ($(`[data-rm="${Math.min(+b.dataset.rm, items.length - 1)}"]`, root) || $('#items', root).parentElement.querySelector('.select'))?.focus(); });
  on(root, 'click', '[data-up],[data-down]', (e, b) => { const i = +(b.dataset.up ?? b.dataset.down), j = b.dataset.up !== undefined ? i - 1 : i + 1; if (j < 0 || j >= items.length) return; [items[i], items[j]] = [items[j], items[i]]; redraw();
    const [same, other] = b.dataset.up !== undefined ? ['up', 'down'] : ['down', 'up'], to = $(`[data-${same}="${j}"]`, root); (to.disabled ? $(`[data-${other}="${j}"]`, root) : to).focus(); });
  const brandEd = ro ? null : mountBrand($('#brand', root), p.brand, { site: S.auth.brand, title: () => $('[name=title]', root).value });
  $('[name=title]', root).addEventListener('input', () => brandEd?.paint());
  $('#f', root).onsubmit = async (e) => {
    e.preventDefault();
    const body = { ...formData(e.target), monitors: items, brand: brandEd.value };
    const r = await busy(e.target.querySelector('.btn.primary'), () => api(editing ? `/pages/${params.id}` : '/pages', { method: editing ? 'PUT' : 'POST', body }));
    toast(editing ? 'Status page saved' : 'Status page created'); leave(root, `/status-pages/${editing ? params.id : r.id}`);
  };
  const sub = $('[name=allow_subscribe]', root), warn = () => { $('#mail', root).hidden = !sub.checked; };
  sub.addEventListener('change', warn); warn();
  let followers = 0;
  on(root, 'click', '[data-del]', async () => { if (await deletePage(p, followers)) leave(root, '/status-pages'); });
  if (editing && can('editor')) {
    const loadSubs = async () => {
      let subscribers;
      try { ({ subscribers } = await api(`/pages/${params.id}/subscribers`)); } catch (e) {
        $('#subs', root).innerHTML = String(html`<div class="empty slim"><p>${e.message}</p><button type="button" class="btn" data-subs>Try again</button></div>`); return;
      }
      followers = subscribers.filter((x) => x.confirmed).length;
      $('#subs', root).innerHTML = String(subscribers.length ? html`<div class="tw-x"><table class="table"><thead><tr><th>Subscriber</th><th>By</th><th>Since</th><th></th></tr></thead><tbody>${subscribers.map((s) => html`<tr><td>${s.target}${s.confirmed ? '' : html` <span class="chip">Not confirmed</span>`}</td><td>${cap(s.kind)}</td><td class="muted">${dateOnly(s.created_at)}</td><td class="actions"><button class="icon-btn" data-unsub="${s.id}" aria-label="Remove ${s.target}">${ic('trash')}</button></td></tr>`)}</tbody></table></div>`
        : blank('people', { slim: true, text: p.allow_subscribe ? 'Nobody has subscribed yet. Visitors do it with the Subscribe button on the page.' : 'Turn on subscriptions above so visitors can follow this page.' }));
    };
    loadSubs();
    on(root, 'click', '[data-subs]', loadSubs);
    on(root, 'click', '[data-unsub]', async (e, b) => { if (await confirmDialog({ title: 'Remove this subscriber?', confirm: 'Remove' })) { await api(`/subscribers/${b.dataset.unsub}`, { method: 'DELETE' }); loadSubs(); } });
  } else if (editing) $('#subs', root).innerHTML = '<p class="muted">Editors can see subscribers.</p>';
}

// ------------------------------------------------------------------ branding editor
const COLORS = ['#2563EB', '#6D4AFF', '#DB2777', '#E5484D', '#F97316', '#EAB308', '#16A34A', '#0E7C86'];
const SLOTS = [['logo', 'Logo', 'for light backgrounds', ''], ['logo_dark', 'Logo', 'for dark backgrounds', 'dark'], ['icon', 'Browser icon', 'square', ''], ['share', 'Link preview', '1200 × 630', '']];
async function uploadImage(file) {
  if (file.size > 512 * 1024) throw new Error('Images can be up to 512 KB');
  const res = await reach('/api/brand/upload', { method: 'POST', body: file, credentials: 'same-origin' });
  const d = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(d.error || 'Upload failed');
  return d;
}
/**
 * Logo and color editor with live previews. `site` is the branding a status page inherits (null when editing the site itself).
 * Returns { value } with the current choices.
 */
function mountBrand(el, initial, { site = null, title = () => S.auth.site_name } = {}) {
  const v = { accent: '', logo: '', logo_dark: '', icon: '', share: '', logo_only: false, ...initial };
  const inherit = !!site;
  el.innerHTML = String(html`<div class="brand-ed"><div class="stack">
    <div class="field"><span class="lbl">Main color</span><div class="swatches">
      <button type="button" class="swatch def" data-c="" title="${inherit ? 'Use the site color' : 'Black & white'}" aria-label="${inherit ? 'Use the site color' : 'Black and white'}"></button>
      ${COLORS.map((c) => html`<button type="button" class="swatch" data-c="${c}" style="--sw:${c}" title="${c}" aria-label="${c}"></button>`)}
      <span class="pick"><input type="color" aria-label="Pick a color"><input type="text" class="code" data-hex placeholder="#1A73E8" maxlength="7" aria-label="Color code"></span></div>
      <span class="hint">${inherit ? 'The first swatch uses the site color from Settings. ' : ''}nadi adjusts the shade in light and dark so text always stays readable. Up, down and warning colors never change.</span></div>
    <div class="drops">${SLOTS.map(([k, l, sub, cls]) => html`<div class="drop" data-slot="${k}"><span class="lbl">${site ? l : opt(l)} <small>${sub}</small></span><div class="box ${cls}"></div>
      <div class="row"><button type="button" class="btn sm" data-up>Upload</button><button type="button" class="btn sm ghost" data-clear>Remove</button><input type="file" accept="image/svg+xml,image/png,image/jpeg,image/webp,image/gif" hidden></div></div>`)}</div>
    <span class="field"><span class="hint">SVG, PNG, JPG, WebP or GIF up to 512 KB. One logo is enough: it's used everywhere until you add the others.</span></span>
    ${toggle('__logo_only', v.logo_only, 'The logo already includes the name', 'Hides the title next to it.')}
    </div><div class="field"><span class="lbl">Preview</span><div class="previews"><div class="pv"></div><div class="pv dark"></div></div></div></div>`);
  const color = $('input[type=color]', el), hex = $('[data-hex]', el), only = $('[name=__logo_only]', el);
  only.removeAttribute('name');
  let seq = 0;
  const paint = async () => {
    $$('.swatch', el).forEach((s) => s.classList.toggle('on', s.dataset.c.toLowerCase() === v.accent.toLowerCase()));
    if (document.activeElement !== hex) hex.value = v.accent;
    color.value = v.accent || site?.accent || '#0a0a0b';
    for (const [k] of SLOTS) {
      const box = $(`[data-slot=${k}] .box`, el), fallback = k === 'logo_dark' ? v.logo : k === 'icon' ? v.logo || v.logo_dark : k === 'share' ? '' : v.logo_dark;
      const src = v[k] || fallback;
      box.innerHTML = String(src ? html`<img src="/brand/${src}" alt="" style="${v[k] ? '' : 'opacity:.35'}">` : k === 'share' ? 'Shown when someone shares a link. PNG or JPG' : inherit ? 'Uses the site logo' : 'Drop an image here');
      $(`[data-slot=${k}] [data-clear]`, el).hidden = !v[k];
    }
    const own = v.logo || v.logo_dark, eff = own ? v : site || v;
    only.checked = v.logo_only; only.closest('.switch').hidden = !own;
    const mine = ++seq, p = await api(`/brand/palette?accent=${encodeURIComponent(v.accent || site?.accent || '')}`).catch(() => null);
    if (!p || mine !== seq) return;
    $$('.pv', el).forEach((box, i) => {
      const t = i ? p.dark : p.light, img = i ? eff.logo_dark || eff.logo : eff.logo || eff.logo_dark;
      box.style.cssText = `--pf:${t.fill};--pg:${t.fg};--pt:${t.text}`;
      box.innerHTML = String(html`<div class="win"><i></i><i></i><i></i></div><div class="in"><div class="top">${img ? html`<img src="/brand/${img}" alt="">` : ''}${img && eff.logo_only ? '' : html`<b>${title() || 'Acme'}</b>`}<span class="cta">Subscribe</span></div><div class="ok">All systems operational</div>${['Website', 'API'].map((n, k) => html`<div class="sv"><span>${n}</span><em>Operational</em><div>${raw('<i></i>'.repeat(40))}</div></div>`)}<div class="ln">Links and charts look like this</div></div>`);
    });
  };
  const setColor = (c) => { v.accent = c; paint(); };
  const setFile = async (slot, file) => {
    if (!file) return;
    if (slot === 'share' && file.type === 'image/svg+xml') return toast('Use a PNG or JPG here. Other apps don’t show SVG in link previews.', 'err');
    const btn = $(`[data-slot=${slot}] [data-up]`, el);
    const { id, url } = await busy(btn, () => uploadImage(file));
    v[slot] = id;
    // Wide logos nearly always contain the company name already.
    if (slot.startsWith('logo')) await new Promise((done) => { const im = new Image(); im.onload = () => { v.logo_only = im.naturalWidth > im.naturalHeight * 2.2; done(); }; im.onerror = done; im.src = url; });
    paint();
  };
  on(el, 'click', '.swatch', (e, b) => setColor(b.dataset.c));
  color.oninput = () => setColor(color.value);
  hex.oninput = () => { const t = hex.value.trim(); if (!t || /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.test(t)) setColor(t && !t.startsWith('#') ? `#${t}` : t); };
  hex.onblur = () => paint();
  only.onchange = () => { v.logo_only = only.checked; paint(); };
  on(el, 'click', '[data-up]', (e, b) => $('input[type=file]', b.parentNode).click());
  on(el, 'change', 'input[type=file]', (e, i) => { setFile(i.closest('.drop').dataset.slot, i.files[0]).catch(() => {}); i.value = ''; });
  on(el, 'click', '[data-clear]', (e, b) => { v[b.closest('.drop').dataset.slot] = ''; if (!v.logo && !v.logo_dark) v.logo_only = false; paint(); });
  on(el, 'dragover', '.box', (e, b) => { e.preventDefault(); b.classList.add('over'); });
  on(el, 'dragleave', '.box', (e, b) => b.classList.remove('over'));
  on(el, 'drop', '.box', (e, b) => { e.preventDefault(); b.classList.remove('over'); setFile(b.closest('.drop').dataset.slot, e.dataTransfer.files[0]).catch(() => {}); });
  paint();
  return { value: v, paint };
}
// ------------------------------------------------------------------ notification channels
const KINDS = {
  slack: { name: 'Slack', help: 'https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/', desc: 'Incoming webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://hooks.slack.com/services/…'], ['mention', 'Mention on outages', 'mention', '@channel', html`Pick one, or paste a member ID like <b>U012AB3CD</b>: open the person’s profile in Slack, then <b>⋮</b> and <b>Copy member ID</b>. A group ID starts with <b>S</b>. “Send test” mentions nobody.`, true]] },
  webhook: { name: 'Webhook', desc: 'Any service with an HTTP API', fields: [['url', 'Endpoint URL', 'url', 'https://ops.example.com/hooks/nadi'], ['method', 'Method', 'select', ['POST', 'PUT', 'GET']], ['format', 'Message', 'select', [['nadi', "nadi's JSON"], ['json', 'My own JSON'], ['form', 'My own form fields'], ['text', 'My own text']]], ['body', 'Your message', 'body', '{\n  "text": "{{emoji}} {{title}}\\n{{message}}\\n{{url}}"\n}'], ['expect', 'The answer must contain', 'more', '"status": true', 'For services that say OK even when sending failed.', true], ['secret', 'Signing secret', 'text', 'A long random text', 'Adds X-Nadi-Signature: sha256=HMAC(secret, timestamp + "." + body).', true], ['headers', 'Extra headers', 'textarea', 'X-Api-Key: …', '', true]] },
  email: { name: 'Email', desc: 'Via your SMTP server', fields: [['to', 'Recipients', 'text', 'oncall@acme.com, cto@acme.com', 'Separate addresses with commas.']] },
  discord: { name: 'Discord', help: 'https://support.discord.com/hc/en-us/articles/228383668-Intro-to-Webhooks', desc: 'Channel webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://discord.com/api/webhooks/…'], ['mention', 'Mention on outages', 'mention', '@here', 'Pick one, or paste a user ID. For a role, put & before its ID. “Send test” mentions nobody.', true]] },
  telegram: { name: 'Telegram', help: 'https://core.telegram.org/bots/tutorial', desc: 'Bot message', fields: [['bot_token', 'Bot token', 'text', '123456:ABC-DEF…'], ['chat_id', 'Chat ID', 'text', '-1001234567890'], ['mention', 'Mention on outages', 'mention', '@budi, @ann', 'Usernames of people in the chat. “Send test” mentions nobody.', true]] },
  teams: { name: 'Microsoft Teams', help: 'https://support.microsoft.com/en-us/workflows/send-messages-in-teams-using-incoming-webhooks', desc: 'Workflow / incoming webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://…webhook.office.com/…']] },
  google_chat: { name: 'Google Chat', help: 'https://developers.google.com/workspace/chat/quickstart/webhooks', desc: 'Space webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://chat.googleapis.com/v1/spaces/…'], ['mention', 'Mention on outages', 'mention', '@all', 'Pick @all, or paste a user ID. “Send test” mentions nobody.', true]] },
  mattermost: { name: 'Mattermost', desc: 'Incoming webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://mattermost.example.com/hooks/…'], ['mention', 'Mention on outages', 'mention', '@channel', 'Pick one, or type a username. “Send test” mentions nobody.', true]] },
  rocketchat: { name: 'Rocket.Chat', desc: 'Incoming webhook', fields: [['webhook_url', 'Webhook URL', 'url', 'https://chat.example.com/hooks/…'], ['mention', 'Mention on outages', 'mention', '@all', 'Pick one, or type a username. “Send test” mentions nobody.', true]] },
  pagerduty: { name: 'PagerDuty', help: 'https://docs.pagerduty.com/incident-management/services/services-and-integrations', desc: 'Events API v2 · auto-resolves', fields: [['routing_key', 'Integration / routing key', 'text', 'R0123…']] },
  opsgenie: { name: 'Opsgenie', desc: 'Alerts API · auto-closes', fields: [['api_key', 'API key', 'text', ''], ['region', 'Region', 'select', ['us', 'eu']]] },
  ntfy: { name: 'ntfy', help: 'https://docs.ntfy.sh/', desc: 'Push to phone & desktop', fields: [['server', 'Server', 'url', 'https://ntfy.sh', '', true], ['topic', 'Topic', 'text', 'acme-alerts'], ['token', 'Access token', 'text', 'tk_…', '', true]] },
  gotify: { name: 'Gotify', desc: 'Self-hosted push', fields: [['server', 'Server', 'url', 'https://gotify.example.com'], ['token', 'App token', 'text', '']] },
  pushover: { name: 'Pushover', desc: 'Mobile push', fields: [['user_key', 'User key', 'text', ''], ['app_token', 'App token', 'text', '']] },
};
/** The service's own logo. Webhook and email aren't services, so they get plain icons. */
const kindLogo = (k) => html`<span class="klogo" aria-hidden="true">${k === 'webhook' || k === 'email' || !KINDS[k] ? ic(k === 'email' ? 'mail' : 'code') : html`<img src="/assets/channels/${k}.${k === 'google_chat' ? 'png' : 'svg'}" alt="">`}</span>`;

const [EVERYONE, ONLINE] = ['Everyone in the channel', 'Everyone who is online'];
const MENTIONS = { slack: [['@channel', EVERYONE], ['@here', ONLINE]], discord: [['@everyone', EVERYONE], ['@here', ONLINE]], google_chat: [['@all', 'Everyone in the space']],
  mattermost: [['@channel', EVERYONE], ['@here', ONLINE]], rocketchat: [['@all', EVERYONE], ['@here', ONLINE]] };
for (const [k, list] of Object.entries(MENTIONS)) combos[`mention-${k}`] = () => list.map(([v, note]) => ({ v, note }));
/** Slack and Google Chat used to be written in their own code. */
const plainMention = (v = '') => v.replace(/<!(\w+)>/g, '@$1').replace(/<!subteam\^(\w+)[^>]*>/g, '$1').replace(/<@&(\d+)>/g, '&$1').replace(/<@(\w+)>/g, '$1').replace(/<users\/(\w+)>/g, (_, x) => (x === 'all' ? '@all' : x)).trim().split(/[\s,]+/).filter(Boolean).join(', ');

/** The settings of one kind of channel. `brief` leaves out the advanced ones. */
const channelFields = (kind, cfg, { brief = false } = {}) => KINDS[kind].fields.filter((f) => !brief || !(['textarea', 'body', 'more', 'mention'].includes(f[2]) || f[0] === 'format')).map(([key, label, type, ph, hint, spare]) => field(spare ? opt(label) : label,
  type === 'select' ? html`<select name="cfg.${key}">${options(ph.map((o) => [o].flat().length > 1 ? o : [o, o]), cfg[key] || [ph[0]].flat()[0])}</select>`
    : type === 'mention' ? combo(`mention-${kind}`, html`name="cfg.${key}" value="${plainMention(cfg[key])}" placeholder="${ph}" class="code" spellcheck="false"`, { many: true })
    : type === 'body' ? codeEditor(`cfg.${key}`, cfg[key] || '', { placeholder: ph, label })
    : type === 'textarea' ? codeEditor(`cfg.${key}`, headerLines(cfg[key]), { lang: 'headers', placeholder: ph, label })
      : html`<input type="${type === 'url' ? 'url' : 'text'}" name="cfg.${key}" value="${cfg[key] || ''}" placeholder="${ph}" class="code" autocomplete="off">`, hint || ''));
/** Ready-made requests for services that nadi has no channel for. The parts in capitals are the reader's own. */
const EXAMPLES = [
  ['WhatsApp with Fonnte', { url: 'https://api.fonnte.com/send', method: 'POST', format: 'form', headers: 'Authorization: YOUR_TOKEN', body: 'target=0812XXXXXXXX\nmessage={{emoji}} *{{title}}*\\n{{message}}\\n{{url}}', expect: '"status": true' }],
  ['SMS with Twilio', { url: 'https://ACCOUNT_SID:AUTH_TOKEN@api.twilio.com/2010-04-01/Accounts/ACCOUNT_SID/Messages.json', method: 'POST', format: 'form', headers: '', body: 'To=+62812XXXXXXXX\nFrom=+1XXXXXXXXXX\nBody={{title}}. {{message}}', expect: '' }],
  ['LINE', { url: 'https://api.line.me/v2/bot/message/push', method: 'POST', format: 'json', headers: 'Authorization: Bearer YOUR_TOKEN', body: '{\n  "to": "USER_OR_GROUP_ID",\n  "messages": [\n    { "type": "text", "text": "{{emoji}} {{title}}\\n{{message}}\\n{{url}}" }\n  ]\n}', expect: '' }],
  ['Something else, as JSON', { method: 'POST', format: 'json', body: '{\n  "text": "{{emoji}} {{title}}\\n{{message}}\\n{{url}}"\n}' }],
];
/** The webhook form: its message only shows when it is written by hand, with the placeholders to click. */
function mountWebhook(form, names) {
  const el = (n) => form.elements[`cfg.${n}`], row = (n) => el(n).closest('.field');
  const set = (n, v) => { el(n).value = v; el(n).dispatchEvent(new Event('change', { bubbles: true })); };
  row('body').insertAdjacentHTML('beforeend', String(html`<div class="phs">${names.map((n) => html`<button type="button" class="chip mono" data-ph="${n}">${n}</button>`)}</div><span class="hint">Click one to add it. nadi fills in the real value, and leaves it empty when an alert doesn't have it.</span>`));
  row('format').insertAdjacentHTML('beforeend', String(html`<span class="hint"><button type="button" class="linkish" data-ex>Start from an example</button>, like WhatsApp, SMS or LINE.</span>`));
  const paint = () => {
    const get = el('method').value === 'GET', own = !get && el('format').value !== 'nadi';
    row('format').hidden = get; row('body').hidden = !own;
  };
  el('method').addEventListener('change', paint); el('format').addEventListener('change', paint);
  on(form, 'click', '[data-ph]', (e, b) => { const t = el('body'); t.focus(); if (!document.execCommand('insertText', false, `{{${b.dataset.ph}}}`)) { t.setRangeText(`{{${b.dataset.ph}}}`, t.selectionStart, t.selectionEnd, 'end'); t.dispatchEvent(new Event('input')); } });
  on(form, 'click', '[data-ex]', (e, b) => menu(b, EXAMPLES.map(([label, cfg]) => ({ label, act: () => Object.entries(cfg).forEach(([k, v]) => set(k, v)) })), { align: 'start' }));
  paint();
}
const channelConfig = (form) => Object.fromEntries(Object.entries(formData(form)).filter(([k]) => k.startsWith('cfg.')).map(([k, v]) => [k.slice(4), v]));
const showSent = (el, r) => { el.className = `result ${r.ok ? 'ok' : 'bad'}`; el.innerHTML = String(html`${ic(r.ok ? 'check' : 'alert')}<span title="${r.error || ''}">${r.ok ? 'Sent. Check that it arrived.' : r.error}</span>`); };

const span = (n) => (n % 60 ? plural(n, 'minute') : plural(n / 60, 'hour'));
/** Choices in minutes, including a value that was set over the API. */
const minutes = (now, off, label) => [[0, off], ...[...new Set([5, 10, 15, 30, 60, 120, now])].filter(Boolean).sort((a, b) => a - b).map((n) => [n, label(n)])];

async function viewChannels({ root }) {
  const { channels, reminders: rem, placeholders } = await api('/channels');
  root.innerHTML = String(html`<div class="page">
    ${pageHead('Notifications', 'Where nadi sends outages, recoveries, incidents, maintenance and expiring certificates.')}
    ${channels.length ? html`<div class="tw-x"><table class="table"><thead><tr><th>Channel</th><th>Monitors</th><th>Last delivery</th><th></th></tr></thead><tbody>
      ${channels.map(({ channel: c, last_ok, last_at, last_error, monitor_count, waiting }) => html`<tr>
        <td><div class="row">${kindLogo(c.kind)}<div><b>${c.name}</b><div class="faint small">${KINDS[c.kind]?.name || c.kind}${c.is_default ? ', used for new monitors' : ''}</div></div></div></td>
        <td>${monitor_count}</td>
        <td>${!c.enabled ? html`<span class="faint">Turned off</span>` : last_at ? html`<span class="dot ${last_ok ? 'up' : 'down'}"></span> ${last_ok ? 'Delivered' : html`<b class="bad">Failed</b>`} <span class="faint">${ago(last_at)}</span>${last_ok ? '' : html`<div class="faint small">${last_error}</div>`}` : html`<span class="faint">Nothing sent yet</span>`}${waiting ? html`<div class="small warn">${plural(waiting, 'alert')} waiting to be sent</div>` : ''}</td>
        <td class="actions">${can('editor') ? html`<button class="btn sm" data-test="${c.id}">Send test</button> ` : ''}<button class="icon-btn" data-more="${c.id}" aria-label="Actions for ${c.name}">${ic('more')}</button></td></tr>`)}
    </tbody></table></div>` : blank('channels', { slim: true, icon: 'bell', title: 'No channels yet', text: can('editor') ? 'Choose a service below. nadi sends it a message when something goes down and when it recovers.' : 'Ask an Editor or Admin to add the first one.' })}
    ${can('editor') && channels.length ? html`<form id="rf">${block('When nobody reacts', html`An outage stays quiet once someone acknowledges its incident, writes an update there, or the monitor recovers.`, html`
      ${rem.auto_incidents ? '' : html`<p class="note">${ic('alert')}<span>This needs incidents that open by themselves. An Admin can turn that on in Settings, General.</span></p>`}
      <div class="grid2">${field('Repeat the alert', html`<select name="remind_every_min">${options(minutes(rem.remind_every_min, 'Never', (n) => `Every ${span(n)}`), rem.remind_every_min)}</select>`, 'To the channels that got it first.')}
        ${field('Also alert someone else', html`<select name="escalate_after_min">${options(minutes(rem.escalate_after_min, 'Never', (n) => `After ${span(n)}`), rem.escalate_after_min)}</select>`, 'For example a phone, when nobody saw the chat.')}</div>
      <div id="second">${field('Which channels', html`<div class="checklist">${channels.map(({ channel: c }) => html`<label><input type="checkbox" name="escalate_channels" data-multi value="${c.id}" ${raw(rem.escalate_channels.includes(c.id) ? 'checked' : '')}><span>${c.name}</span><small>${KINDS[c.kind]?.name || c.kind}${c.enabled ? '' : ', turned off'}</small></label>`)}</div>`)}</div>
      <div><button class="btn primary">Save</button></div>`)}</form>` : ''}
    ${can('editor') ? html`${secHead('Add a channel')}<div class="kinds">${Object.entries(KINDS).map(([k, x]) => html`<button type="button" class="kind" data-add="${k}">${kindLogo(k)}<span><b>${x.name}</b><small>${x.desc}</small></span>${ic('plus')}</button>`)}</div>` : ''}
    ${secHead('Webhook payload', html`Use <code>event</code> and <code>dedup_key</code> to route, group and resolve alerts in your own tools.`)}
    ${codeBlock(JSON.stringify({ event: 'monitor.down', title: 'API is down', message: 'HTTP 503 (expected 200-299)', severity: 'critical', url: `${S.auth.base_url}/incidents/42`, monitor: { id: 7, name: 'API', kind: 'http', target: 'https://api.acme.com/health', group: 'Production' }, dedup_key: 'nadi-monitor-7', timestamp: 1767225600000, source: { name: S.auth.site_name, app: 'nadi', version: S.auth.version } }, null, 2), 'json', { title: 'POST, application/json' })}
    <p class="muted small">Events: monitor.down, monitor.reminder, monitor.up, monitor.cert_expiring, incident.created, incident.updated, incident.resolved, maintenance.scheduled, maintenance.started, maintenance.completed, test</p>
  </div>`);

  const rf = $('#rf', root);
  if (rf) {
    const paint = () => { $('#second', rf).hidden = rf.elements.escalate_after_min.value === '0'; };
    rf.elements.escalate_after_min.addEventListener('change', paint); paint();
    rf.onsubmit = async (e) => {
      e.preventDefault();
      const f = formData(rf);
      await busy(rf.querySelector('.btn.primary'), () => api('/channels/reminders', { method: 'PUT', body: { remind_every_min: +f.remind_every_min, escalate_after_min: +f.escalate_after_min, escalate_channels: f.escalate_channels || [] } }));
      toast('Saved'); again(root);
    };
  }

  const form = (kind, existing) => {
    const def = KINDS[kind];
    const m = modal(html`<form id="cf"><div class="modal-h">${kindLogo(kind)}<h3>${existing ? existing.name : `Add ${def.name}`}</h3></div><div class="modal-b">
      ${field('Name', html`<input type="text" name="name" value="${existing?.name || def.name}" required autofocus>`)}
      ${def.help ? html`<a class="ext" href="${def.help}" target="_blank" rel="noopener">How to set this up in ${def.name}</a>` : ''}
      ${kind === 'email' ? mailNote("These emails can't be sent.") : ''}
      ${channelFields(kind, existing?.config || {})}
      ${toggle('is_default', existing ? existing.is_default : true, 'Use for new monitors', 'Also receives maintenance and incident alerts.')}
      ${existing ? toggle('enabled', existing.enabled, 'Turned on') : toggle('apply_to_all', true, 'Use for all existing monitors')}
    </div><div class="modal-f"><button type="button" class="btn" id="ctest">Send test</button><div id="cres" class="result" role="status"></div><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">${existing ? 'Save changes' : 'Add channel'}</button></div></form>`);
    if (kind === 'webhook') mountWebhook($('#cf', m.el), placeholders);
    const payload = () => { const f = formData($('#cf', m.el)); return { name: f.name, kind, config: channelConfig($('#cf', m.el)), is_default: f.is_default, enabled: f.enabled ?? true, apply_to_all: f.apply_to_all }; };
    $('#ctest', m.el).onclick = async (e) => {
      showSent($('#cres', m.el), await busy(e.currentTarget, () => api('/channels/test', { method: 'POST', body: payload() })));
    };
    $('#cf', m.el).onsubmit = async (e) => {
      e.preventDefault();
      await busy(e.target.querySelector('.btn.primary'), () => api(existing ? `/channels/${existing.id}` : '/channels', { method: existing ? 'PUT' : 'POST', body: payload() }));
      m.close(); toast(existing ? 'Channel saved' : `${def.name} added`); again(root);
    };
  };
  const showLog = async (id) => {
    const { log } = await api(`/channels/${id}/log`);
    modal(html`<div class="modal-h"><h3>Delivery log</h3></div><div class="modal-b">${log.length ? html`<table class="table"><tbody>${log.map((l) => html`<tr><td class="${l.ok ? '' : 'bad'}">${l.ok ? 'Delivered' : 'Failed'}</td><td class="mono">${l.event}</td><td class="faint">${dt(l.ts)}</td><td class="muted small">${l.error}</td></tr>`)}</tbody></table>` : blank('log', { slim: true, text: 'Nothing sent yet. Use Send test to try this channel.' })}</div><div class="modal-f"><button class="btn" data-close>Close</button></div>`, { wide: true });
  };
  on(root, 'click', '[data-add]', (e, b) => form(b.dataset.add));
  on(root, 'click', '[data-test]', async (e, b) => { const r = await busy(b, () => api(`/channels/${b.dataset.test}/test`, { method: 'POST' })); r.ok ? toast('Test sent') : toast(r.error, 'err'); });
  on(root, 'click', '[data-more]', (e, b) => {
    const c = channels.find((x) => x.channel.id === +b.dataset.more).channel;
    menu(b, [can('editor') && { label: 'Edit', icon: 'edit', act: () => form(c.kind, c) }, { label: 'Delivery log', icon: 'clock', act: () => showLog(c.id) },
      can('editor') && '-', can('editor') && { label: 'Remove', icon: 'trash', danger: true, act: async () => { if (await confirmDialog({ title: `Remove ${c.name}?`, body: 'Monitors using it stop sending alerts there.', confirm: 'Remove' })) { await api(`/channels/${c.id}`, { method: 'DELETE' }); again(root); } } }]);
  });
}

// ------------------------------------------------------------------ settings: team
const ROLE_HUE = { admin: 'h1', editor: 'h0', viewer: 'gray' };
const roleSelect = (name, value) => html`<select name="${name}">${options([['viewer', 'Viewer: read-only'], ['editor', 'Editor: manages monitoring'], ['admin', 'Admin: everything']], value)}</select>`;

async function viewTeam({ root }) {
  const admin = can('admin');
  const [{ users }, { teams }, { invites }] = await Promise.all([api('/users'), api('/teams'), admin ? api('/invites') : { invites: [] }]);
  root.innerHTML = String(html`<div class="page">
    ${pageHead('Team', 'Admins control everything, Editors manage monitoring, Viewers can only look.', admin ? html`<button class="btn primary" data-invite>${ic('plus')}Invite</button>` : '')}
    <div class="tw-x"><table class="table"><thead><tr><th>Member</th><th>Role</th><th>Teams</th><th>Last sign-in</th><th></th></tr></thead><tbody>
      ${users.map((u) => html`<tr><td><div class="row">${avatar(u.name, u.id)}<div><b>${u.name}</b>${u.id === me().id ? html` <span class="faint">(you)</span>` : ''}<div class="faint small">${u.email}</div></div></div></td>
        <td><span class="tag ${ROLE_HUE[u.role]}">${cap(u.role)}</span></td><td>${u.teams.length ? u.teams.join(', ') : html`<span class="faint">None</span>`}</td><td class="muted">${u.last_login_at ? ago(u.last_login_at) : 'Never'}</td>
        <td class="actions">${admin ? html`<button class="icon-btn" data-u="${u.id}" aria-label="Actions for ${u.name}">${ic('more')}</button>` : ''}</td></tr>`)}
      ${invites.map((i) => html`<tr><td><div class="row"><span class="avatar wait">${ic('mail')}</span><div><b>${i.email}</b><div class="faint small">Invited ${ago(i.created_at)}, link expires ${until(i.expires_at)}</div></div></div></td>
        <td><span class="tag ${ROLE_HUE[i.role]}">${cap(i.role)}</span></td><td></td><td class="muted">Not joined yet</td><td class="actions"><button class="icon-btn" data-i="${i.id}" aria-label="Actions for ${i.email}">${ic('more')}</button></td></tr>`)}
    </tbody></table></div>
    ${secHead('Teams', 'A team gives its role to everyone in it. The highest role wins.', admin ? html`<button class="btn sm" data-team>${ic('plus')}New team</button>` : '')}
    ${teams.length ? html`<div class="tw-x"><table class="table"><thead><tr><th>Team</th><th>Gives role</th><th>Members</th><th></th></tr></thead><tbody>${teams.map((t) => html`<tr><td><div class="row">${avatar(t.name, t.id + 3, 'sq')}<div><b>${t.name}</b><div class="faint small">${t.description}</div></div></div></td><td><span class="tag ${ROLE_HUE[t.role]}">${cap(t.role)}</span></td>
      <td>${t.member_ids.length ? html`<div class="row"><span class="avs">${t.member_ids.map((id) => users.find((u) => u.id === id)).filter(Boolean).slice(0, 5).map((u) => avatar(u.name, u.id, 'sm'))}</span><span>${t.member_ids.map((id) => users.find((u) => u.id === id)?.name).filter(Boolean).join(', ')}</span></div>` : html`<span class="faint">Nobody yet</span>`}</td>
      <td class="actions">${admin ? html`<button class="icon-btn" data-t="${t.id}" aria-label="Actions for ${t.name}">${ic('more')}</button>` : ''}</td></tr>`)}</tbody></table></div>` : blank('teams', { slim: true, title: 'No teams yet', text: 'Group people, like on-call or support, and give them a role together.', act: admin ? html`<button type="button" class="btn" data-team>${ic('plus')}New team</button>` : '' })}
  </div>`);

  const userForm = (u) => {
    const m = modal(html`<form id="uf"><div class="modal-h"><h3>Edit ${u.name}</h3></div><div class="modal-b">
      <div class="grid2">${field('Name', html`<input type="text" name="name" value="${u.name}" required autofocus>`)}${field('Email', html`<input type="email" name="email" value="${u.email}" required>`)}</div>
      ${field('Role', roleSelect('role', u.own_role || u.role))}
      ${newPassword('New password', 'name="password" minlength="8" placeholder="Leave empty to keep the current one" autocomplete="new-password"')}
    </div><div class="modal-f"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">Save changes</button></div></form>`);
    $('#uf', m.el).onsubmit = async (e) => { e.preventDefault(); await busy(e.target.querySelector('.btn.primary'), () => api(`/users/${u.id}`, { method: 'PUT', body: formData(e.target) })); m.close(); toast('Member saved'); again(root); };
  };
  const showLinks = (list) => modal(html`<div class="modal-h"><h3>${list.length > 1 ? 'Invite links' : `Invite link for ${list[0].email}`}</h3></div><div class="modal-b">${inviteList(list)}<p class="muted small">${list.length > 1 ? "Each link works once, for 7 days. You can't see them again after closing this, but you can make new ones." : "It works once, for 7 days. You can't see it again after closing this, but you can make a new one."}</p></div><div class="modal-f"><button class="btn primary" data-close>Done</button></div>`, { onClose: () => again(root) });
  const inviteForm = () => {
    const made = [];
    const m = modal(html`<form id="if"><div class="modal-h"><h3>Invite to ${hasOwnName() ? S.auth.site_name : 'nadi'}</h3></div><div class="modal-b">${inviteFields()}</div>
      <div class="modal-f"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">Create invite link</button></div></form>`, { onClose: () => made.length && root.isConnected && showLinks(made) }); // also after Cancel, when only some went through
    const mails = mountEmails($('#if', m.el));
    $('#if', m.el).onsubmit = async (e) => {
      e.preventDefault();
      made.push(...await createInvites(e.target, mails));
      if (made.length && !mails.left()) m.close();
    };
  };
  const teamForm = (t) => {
    const m = modal(html`<form id="tf"><div class="modal-h"><h3>${t ? `Edit ${t.name}` : 'New team'}</h3></div><div class="modal-b">
      <div class="grid2">${field('Name', html`<input type="text" name="name" value="${t?.name || ''}" placeholder="Platform" required autofocus>`)}${field('Gives role', roleSelect('role', t?.role || 'editor'))}</div>
      ${field(opt('Description'), html`<input type="text" name="description" value="${t?.description || ''}" placeholder="On-call engineers">`)}
      ${field(opt('Members'), html`<div class="checklist">${users.map((u) => html`<label><input type="checkbox" name="member_ids" data-multi value="${u.id}" ${raw(t?.member_ids.includes(u.id) ? 'checked' : '')}><span>${u.name}</span><small>${u.email}</small></label>`)}</div>`)}
    </div><div class="modal-f"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">${t ? 'Save changes' : 'Create team'}</button></div></form>`);
    $('#tf', m.el).onsubmit = async (e) => { e.preventDefault(); const b = formData(e.target); b.member_ids ||= []; await busy(e.target.querySelector('.btn.primary'), () => api(t ? `/teams/${t.id}` : '/teams', { method: t ? 'PUT' : 'POST', body: b })); m.close(); toast('Team saved'); again(root); };
  };
  on(root, 'click', '[data-invite]', inviteForm);
  on(root, 'click', '[data-i]', (e, b) => {
    const i = invites.find((x) => x.id === +b.dataset.i);
    menu(b, [
      { label: 'New link', icon: 'link', act: async () => { const r = await api('/invites', { method: 'POST', body: { email: i.email, role: i.role } }); showLinks([{ ...i, url: location.origin + r.path, emailed: r.emailed }]); } },
      { label: 'Cancel invite', icon: 'trash', danger: true, act: async () => { await api(`/invites/${i.id}`, { method: 'DELETE' }); again(root); } },
    ]);
  });
  on(root, 'click', '[data-team]', () => teamForm());
  on(root, 'click', '[data-u]', (e, b) => {
    const u = users.find((x) => x.id === +b.dataset.u);
    menu(b, [{ label: 'Edit', icon: 'edit', act: () => userForm(u) }, u.id !== me().id && { label: 'Remove', icon: 'trash', danger: true, act: async () => { if (await confirmDialog({ title: `Remove ${u.name}?`, body: 'They lose access immediately.', confirm: 'Remove' })) { await api(`/users/${u.id}`, { method: 'DELETE' }); again(root); } } }]);
  });
  on(root, 'click', '[data-t]', (e, b) => {
    const t = teams.find((x) => x.id === +b.dataset.t);
    menu(b, [{ label: 'Edit', icon: 'edit', act: () => teamForm(t) }, { label: 'Delete', icon: 'trash', danger: true, act: async () => { if (await confirmDialog({ title: `Delete ${t.name}?`, body: 'Members keep their own role.' })) { await api(`/teams/${t.id}`, { method: 'DELETE' }); again(root); } } }]);
  });
}

// ------------------------------------------------------------------ settings: API & MCP
const TOOLS = {
  'Read': ['nadi_status', 'list_monitors', 'get_monitor', 'get_response_times', 'list_incidents', 'get_incident', 'list_maintenance'],
  'Change': ['create_monitor', 'pause_monitor', 'resume_monitor', 'create_incident', 'update_incident', 'acknowledge_incident', 'schedule_maintenance'],
};
async function viewApi({ root }) {
  const { tokens } = await api('/tokens');
  const base = S.auth.base_url || location.origin, token = 'nadi_your_token';
  const connect = (t) => `claude mcp add --transport http nadi ${base}/mcp \\\n  --header "Authorization: Bearer ${t}"`;
  const curl = (path, body) => `curl ${base}/api${path} \\\n  -H "Authorization: Bearer ${token}"${body ? ` \\\n  -H "Content-Type: application/json" \\\n  -d '${body}'` : ''}`;
  root.innerHTML = String(html`<div class="page">
    ${pageHead('API and MCP', `A token acts as you, with your role (${me().role}).`, html`<button class="btn primary" data-new>${ic('plus')}New token</button>`)}
    ${tokens.length ? html`<div class="tw-x"><table class="table"><thead><tr><th>Token</th><th>Starts with</th><th>Created</th><th>Last used</th><th></th></tr></thead><tbody>${tokens.map((t) => html`<tr><td><b>${t.name}</b></td><td class="mono">${t.prefix}…</td><td class="muted">${dateOnly(t.created_at)}</td><td class="muted">${t.last_used_at ? ago(t.last_used_at) : 'Never'}</td><td class="actions"><button class="btn sm ghost" data-revoke="${t.id}">Revoke</button></td></tr>`)}</tbody></table></div>`
        : blank('tokens', { slim: true, icon: 'key', title: 'No tokens yet', text: 'Create one for a script or an AI assistant, then use it in the examples below.', act: html`<button type="button" class="btn primary" data-new>${ic('plus')}New token</button>` })}

    ${block('Connect an AI assistant', html`nadi has a built-in MCP server. Ask things like “what is down right now?” or “schedule maintenance for the database tonight at 22:00”.${S.auth.split_listeners ? ' It is only reachable on the private dashboard address.' : ''}`, html`
      ${codeBlock(connect(token), 'bash', { title: 'Claude Code' })}
      ${codeBlock(JSON.stringify({ mcpServers: { nadi: { type: 'http', url: `${base}/mcp`, headers: { Authorization: `Bearer ${token}` } } } }, null, 2), 'json', { title: 'Other clients, mcp.json' })}
      ${Object.entries(TOOLS).map(([k, l]) => html`<div class="field"><span class="lbl">${k === 'Read' ? 'Tools every role can use' : 'Tools for Editors and Admins'}</span><div class="row wrap" style="gap:6px">${l.map((t) => html`<span class="chip mono">${t}</span>`)}</div></div>`)}`)}
    ${block('REST API', 'Everything the dashboard does, you can do over HTTP.', html`
      ${codeBlock(curl('/monitors'), 'bash', { title: 'List monitors' })}
      ${codeBlock(curl('/monitors', '{"name":"API","kind":"http","target":"https://api.acme.com/health","interval_s":60}'), 'bash', { title: 'Create a monitor' })}
      ${codeBlock(curl('/incidents/42/updates', '{"status":"monitoring","body":"Fix deployed, watching error rates."}'), 'bash', { title: 'Post an incident update' })}`)}
  </div>`);
  on(root, 'click', '[data-revoke]', async (e, b) => { if (await confirmDialog({ title: 'Revoke this token?', body: 'Anything using it stops working immediately.', confirm: 'Revoke' })) { await api(`/tokens/${b.dataset.revoke}`, { method: 'DELETE' }); again(root); } });
  on(root, 'click', '[data-new]', () => {
    const m = modal(html`<form id="tf"><div class="modal-h"><h3>New token</h3></div><div class="modal-b">${field('Name', raw('<input type="text" name="name" placeholder="Claude Code on my laptop" required autofocus>'), 'So you can recognize it later.')}</div>
      <div class="modal-f"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary">Create token</button></div></form>`);
    $('#tf', m.el).onsubmit = async (e) => {
      e.preventDefault();
      const { token: t } = await busy(e.target.querySelector('.btn.primary'), () => api('/tokens', { method: 'POST', body: formData(e.target) }));
      m.close();
      modal(html`<div class="modal-h"><h3>Copy your token now</h3></div><div class="modal-b"><p class="muted">You won't be able to see it again.</p>
        <div class="copyline"><code>${t}</code><button type="button" class="btn sm" data-cp="${t}">${ic('copy')}Copy</button></div>
        ${codeBlock(connect(t), 'bash', { title: 'Connect Claude Code' })}</div>
        <div class="modal-f"><button class="btn primary" data-close>Done</button></div>`, { onClose: () => again(root) });
    };
  });
}

// ------------------------------------------------------------------ settings: workspace (admins)
async function adminSettings() {
  if (!can('admin')) throw Object.assign(new Error('Only admins can change these settings'), { status: 403 });
  return api('/settings');
}
/** The name, logo or colors may be different now, so paint the whole dashboard again. */
async function repaintAll(root, done) {
  S.auth = await api('/auth/state');
  if (root.isConnected) { document.body.innerHTML = ''; await render(); }
  toast(done);
}
/** Each settings page sends its own fields. The server leaves the others as they are. */
function saveOn(root, form, fix = (b) => b) {
  form.onsubmit = async (e) => {
    e.preventDefault();
    await busy(form.querySelector('.btn.primary'), () => api('/settings', { method: 'PUT', body: fix(formData(form)) }));
    await repaintAll(root, 'Settings saved');
  };
}
const saveBar = raw('<div class="sticky-actions"><button class="btn primary">Save changes</button></div>');

async function viewGeneral({ root }) {
  const d = await adminSettings(), s = d.settings;
  root.innerHTML = String(html`<div class="page">${pageHead('General', 'Your organization, addresses and how long history is kept.')}<form id="f">
    ${block('Organization', 'Shown in the dashboard, on status pages and in emails.', field(opt('Name'), html`<input type="text" name="site_name" value="${s.site_name}" placeholder="nadi">`))}
    ${block('Language', 'For status pages and the emails to their subscribers. A page can have its own.', field('Status pages', html`<select name="language">${options(LANGUAGES, s.language)}</select>`))}
    ${block('Addresses', 'Used to build links in alerts and emails. Leave empty to detect them.', html`
      ${field(opt('Dashboard'), html`<input type="url" name="base_url" value="${s.base_url}" placeholder="${d.effective_base_url}" class="code">`, 'Can be private.')}
      ${field(opt('Status pages'), html`<input type="url" name="public_url" value="${s.public_url}" placeholder="${d.effective_public_url}" class="code">`, 'Must be reachable by your visitors.')}`)}
    ${block('Incidents', '', toggle('auto_incidents', s.auto_incidents, 'Open incidents automatically', 'When a monitor goes down, nadi opens an internal incident and resolves it on recovery.'))}
    ${block('History', 'Daily uptime is kept for 400 days either way.', field('Keep every check for', html`<select name="retention_days">${options([...new Set([7, 14, 30, 60, 90, 180, 365, s.retention_days])].sort((a, b) => a - b).map((n) => [n, plural(n, 'day')]), s.retention_days)}</select>`))}
    ${block('Updates', '', toggle('check_updates', s.check_updates, 'Look for new versions', 'nadi asks GitHub once a day and shows admins a “New” badge. Nothing about your server or monitors is sent.'))}
    ${saveBar}</form></div>`);
  saveOn(root, $('#f', root), (b) => ({ ...b, retention_days: +b.retention_days }));
}

const LANGUAGES = [['en', 'English'], ['id', 'Bahasa Indonesia']];

/** What guards nadi itself: someone who notices when it stops, and a second pair of eyes. */
async function viewReliability({ root }) {
  const d = await adminSettings(), s = d.settings;
  const last = (c, fine) => (c ? html`<p class="lastcall ${c.error ? 'bad' : 'ok'}">${ic(c.error ? 'alert' : 'check')}<span>${c.error ? c.error : fine}, ${ago(c.at)}</span></p>` : '');
  root.innerHTML = String(html`<div class="page">${pageHead('Reliability', 'Who notices when nadi stops, and who confirms an outage before you are woken up.')}<form id="f">
    ${block(opt('When nadi itself stops'), 'nadi can’t report that its own server went down. It calls an address every minute instead, and whoever is behind it raises the alarm when the calls stop.', html`
      ${field('Address to call', html`<input type="url" name="heartbeat_url" value="${s.heartbeat_url}" placeholder="https://hc-ping.com/your-code" class="code" autocomplete="off">`, 'From a service such as Healthchecks.io, or a Heartbeat monitor in a nadi on another server.')}
      <div class="row wrap"><button type="button" class="btn" data-try="heartbeat">Test</button>${last(d.last_sign_of_life, 'Called')}</div>`)}
    ${block(opt('Second location'), 'Another nadi checks too before you get an alert. When it works from there, the problem is probably your server’s network, so nadi waits 10 minutes first.', html`
      <div class="grid2">${field('Address of the other nadi', html`<input type="url" name="location_url" value="${s.location_url}" placeholder="https://nadi-sg.example.com" class="code" autocomplete="off">`)}
        ${field(opt('What to call it'), html`<input type="text" name="location_name" value="${s.location_name}" placeholder="Singapore">`)}</div>
      ${field('Key', passwordInput(`name="location_key" placeholder="${d.location_key_set ? 'Saved. Type to replace it.' : 'nadi_loc_…'}" autocomplete="new-password"`), 'Create it there, under Settings, Reliability. Only addresses on the public internet are checked from the second location.')}
      <div class="row wrap"><button type="button" class="btn" data-try="location">Test</button>${last(d.last_second_opinion, 'Answered')}</div>`)}
    ${saveBar}</form>
    ${block('Check for another nadi', 'Make this nadi the second location of another one. The key only allows checks: nobody can see or change anything here with it.', html`<div id="mine"></div>`)}</div>`);
  saveOn(root, $('#f', root));
  const mine = (on_, made) => {
    $('#mine', root).innerHTML = String(made ? html`<div class="stack">
        ${field('Address', html`<div class="copyline"><code>${made.url}</code><button type="button" class="icon-btn" data-cp="${made.url}" aria-label="Copy">${ic('copy')}</button></div>`)}
        ${field('Key', html`<div class="copyline"><code>${made.key}</code><button type="button" class="icon-btn" data-cp="${made.key}" aria-label="Copy">${ic('copy')}</button></div>`, 'Copy it now. It is not shown again.')}</div>`
      : html`<div class="row wrap"><button type="button" class="btn" data-key>${on_ ? 'Create a new key' : 'Create key'}</button>${on_ ? html`<button type="button" class="btn ghost" data-key-off>Turn off</button><span class="muted">Another nadi can check from here.</span>` : ''}</div>`);
  };
  mine(d.location_for_others_set);
  on(root, 'click', '[data-key]', async (e, b) => {
    if (d.location_for_others_set && !(await confirmDialog({ title: 'Create a new key?', body: 'The old key stops working right away.', confirm: 'Create key', danger: false }))) return;
    const made = await busy(b, () => api('/settings/location-key', { method: 'POST' }));
    d.location_for_others_set = true; mine(true, made);
  });
  on(root, 'click', '[data-key-off]', async (e, b) => { await busy(b, () => api('/settings/location-key', { method: 'DELETE' })); d.location_for_others_set = false; mine(false); toast('Turned off'); });
  on(root, 'click', '[data-try]', async (e, b) => {
    const f = $('#f', root).elements, which = b.dataset.try;
    const body = which === 'heartbeat' ? { url: f.heartbeat_url.value } : { url: f.location_url.value, key: f.location_key.value };
    const r = await busy(b, () => api(`/settings/test-${which}`, { method: 'POST', body }));
    r.ok ? toast(which === 'heartbeat' ? 'It answered' : 'The other nadi answered and accepts the key') : toast(r.error, 'err');
  });
}

async function viewBranding({ root }) {
  const { settings: s } = await adminSettings();
  root.innerHTML = String(html`<div class="page">${pageHead('Branding', 'Used in the dashboard, on status pages and in emails. A status page can have its own. The small © nadi credit always stays.')}
    <form id="look"><div id="brand" class="full"></div>${saveBar}</form></div>`);
  const ed = mountBrand($('#brand', root), s.brand);
  $('#look', root).onsubmit = async (e) => {
    e.preventDefault();
    setBrand(await busy(e.target.querySelector('.btn.primary'), () => api('/brand', { method: 'PUT', body: ed.value })));
    await repaintAll(root, 'Branding saved');
  };
}

async function viewEmail({ root }) {
  const d = await adminSettings(), s = d.settings;
  root.innerHTML = String(html`<div class="page">${pageHead('Email', 'Needed for email alerts and for visitors who subscribe by email.')}<form id="f">
    ${block('Mail server', 'Any SMTP provider works.', html`
      <div class="grid2">${field('Host', html`<input type="text" name="smtp_host" value="${s.smtp_host}" placeholder="smtp.postmarkapp.com" class="code">`)}
        <div class="grid2">${field('Port', html`<input type="number" name="smtp_port" value="${s.smtp_port}">`)}${field('Security', html`<select name="smtp_security">${options([['starttls', 'STARTTLS'], ['tls', 'TLS'], ['none', 'None']], s.smtp_security)}</select>`)}</div></div>
      <div class="grid2">${field(opt('Username'), html`<input type="text" name="smtp_user" value="${s.smtp_user}" autocomplete="off">`)}
        ${field(opt('Password'), passwordInput(`name="smtp_pass" placeholder="${d.smtp_pass_set ? 'Saved. Type to replace it.' : ''}" autocomplete="new-password"`))}</div>
      ${field('Send from', html`<input type="text" name="smtp_from" value="${s.smtp_from}" placeholder="Acme Status &lt;status@acme.com&gt;">`)}`)}
    ${block('Try it', 'Save first, then send yourself a message.', html`<div class="row"><input type="email" id="testto" aria-label="Send the test to" value="${me().email}"><button type="button" class="btn" id="testmail">Send test</button></div>`)}
    ${saveBar}</form></div>`);
  saveOn(root, $('#f', root), (b) => ({ ...b, smtp_port: +b.smtp_port || 587 }));
  $('#testto', root).onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); $('#testmail', root).click(); } };
  $('#testmail', root).onclick = async (e) => { const r = await busy(e.currentTarget, () => api('/settings/test-email', { method: 'POST', body: { to: $('#testto', root).value } })); r.ok ? toast('Test email sent') : toast(r.error, 'err'); };
}

// ------------------------------------------------------------------ settings: import and export
// Uptime Kuma 2 has no backup button, so its file comes straight from the database.
const KUMA_COLS = 'id,name,type,active,parent,url,method,hostname,port,interval,timeout,maxretries,keyword,invert_keyword,ignore_tls,upside_down,maxredirects,accepted_statuscodes_json,json_path,json_path_operator,expected_value,dns_resolve_type,dns_resolve_server,push_token,headers,body,http_body_encoding,auth_method,basic_auth_user,basic_auth_pass,proxy_id,conditions';
const jsonRows = (table, cols) => `(SELECT json_group_array(json_object(${cols.split(',').map((c) => `'${c}',${c}`).join(',')})) FROM ${table})`;
const KUMA_SQL = `SELECT json_object('monitorList',${jsonRows('monitor', KUMA_COLS)},'notificationList',${jsonRows('notification', 'id,name,active,is_default,config')},'monitorNotification',${jsonRows('monitor_notification', 'monitor_id,notification_id')})`;
const SOURCES = [
  ['Uptime Kuma 2', html`Version 2 has no backup button. Run this where Uptime Kuma runs in Docker. It only reads.`, `docker exec uptime-kuma sqlite3 -readonly /app/data/kuma.db "${KUMA_SQL}" > uptime-kuma.json`],
  ['Uptime Kuma 1', html`Open <b>Settings, Backup</b> and choose <b>Export</b>.`],
  ['UptimeRobot', html`Create a read-only API key under <b>Integrations &amp; API</b>, put it in this command and run it.`, 'curl "https://api.uptimerobot.com/v3/monitors?limit=200" \\\n  -H "Authorization: Bearer YOUR_API_KEY" > uptimerobot.json'],
  ['Better Stack', html`Create an API token in the settings of your team, put it in this command and run it.`, 'curl "https://incidents.betterstack.com/api/v6/monitors?per_page=250" \\\n  -H "Authorization: Bearer YOUR_API_TOKEN" > better-stack.json'],
  ['Another nadi', html`Open <b>Settings, Import and export</b> there and choose <b>Download</b>.`],
  ['Something else', html`Write a list like this. Only an address is required.`, JSON.stringify([{ name: 'Website', url: 'https://example.com' }, { name: 'Database', type: 'tcp', url: 'db.example.com:5432', group: 'Production', interval: 30 }], null, 2), 'json'],
];
const MAX_FILE = 10 * 1024 * 1024;

function viewTransfer({ root }) {
  if (!can('editor')) return viewNotFound({ root });
  const start = () => {
    root.innerHTML = String(html`<div class="page">${pageHead('Import and export', 'Bring your monitors from another tool, or take everything with you.')}
      ${block('Import', 'You see what will be added before anything changes. What is already here stays as it is.', html`
        <label class="dropfile"><input type="file" accept=".json,application/json">${ic('up')}<b>Choose a JSON file</b><span>or drop it here</span></label>
        <div id="err" class="result bad" role="alert" hidden></div>
        <div class="field"><span class="lbl">Where to get the file</span><div class="srcs">${SOURCES.map(([name, how, code, lang = 'bash']) => html`<details class="adv"><summary>${ic('chevron')}${name}</summary><div class="body"><p class="muted">${how}</p>${code ? codeBlock(code, lang, { title: lang === 'json' ? 'monitors.json' : 'Terminal' }) : ''}</div></details>`)}</div></div>`)}
      ${block('Export', 'One JSON file with your monitors, notification channels and status pages. History, incidents and people are not in it.', html`
        ${toggle('secrets', true, 'Include passwords and notification channels', 'Needed to move to another nadi. Anyone with the file can read them, so keep it private.')}
        <div><a class="btn" id="dl" download>Download</a></div>`)}
    </div>`);
    const secrets = $('[name=secrets]', root), dl = $('#dl', root);
    (secrets.onchange = () => { dl.href = `/api/export?secrets=${secrets.checked}`; })();
    const zone = $('.dropfile', root), input = $('input', zone), err = $('#err', root);
    const read = async (file) => {
      if (!file) return;
      err.hidden = true; zone.classList.add('busy');
      try {
        if (file.size > MAX_FILE) throw new Error('This file is over 10 MB, which is more than nadi reads.');
        let data;
        try { data = JSON.parse(await file.text()); } catch { throw new Error('This file isn’t valid JSON. Was it saved completely?'); }
        const r = await api('/import', { method: 'POST', body: { data, dry_run: true } });
        if (root.contains(zone)) preview(file.name, data, r);
      } catch (e) {
        err.innerHTML = String(html`${ic('alert')}<span>${e.message}</span>`); err.hidden = false;
      } finally { zone.classList.remove('busy'); input.value = ''; }
    };
    input.onchange = () => read(input.files[0]);
    for (const t of ['dragover', 'dragleave', 'drop']) zone.addEventListener(t, (e) => { e.preventDefault(); zone.classList.toggle('over', t === 'dragover'); if (t === 'drop') read(e.dataTransfer.files[0]); });
  };

  const preview = (name, data, { source, notes, plan }) => {
    const PARTS = [['monitors', 'Monitors', 'monitor'], ['channels', 'Notification channels', 'channel'], ['pages', 'Status pages', 'status page']];
    const rows = (part, action) => plan[part].map((r, i) => ({ ...r, i })).filter((r) => r.action === action);
    const all = (action) => PARTS.flatMap(([part]) => rows(part, action).map((r) => ({ ...r, part })));
    const what = (r) => (r.part === 'channels' ? KINDS[r.kind]?.name || cap(r.kind || 'channel') : r.part === 'pages' ? 'Status page' : KIND_META[r.kind]?.[0] || cap(r.kind));
    const left = all('unsupported'), here = all('exists'), some = all('add').length > 0;
    const section = ([part, title]) => {
      const list = rows(part, 'add');
      return list.length ? html`<div class="tw-x"><table class="table imp"><thead><tr><th><label class="pickall"><input type="checkbox" data-all="${part}" checked>${title}</label></th><th>${part === 'monitors' ? 'Checks' : part === 'pages' ? 'Address' : 'Service'}</th>${part === 'monitors' ? raw('<th>Group</th>') : ''}</tr></thead><tbody>
        ${list.map((r) => html`<tr><td><label><input type="checkbox" data-part="${part}" value="${r.i}" checked><span><b>${r.name}</b>${r.paused ? html` <span class="chip">${part === 'channels' ? 'Turned off' : 'Paused'}</span>` : ''}${r.notes.map((n) => html`<small class="warn">${n}</small>`)}</span></label></td>
          <td>${part === 'monitors' ? what({ ...r, part }) : ''}${part === 'channels' ? KINDS[r.kind]?.name : ''}${r.detail ? html`<small class="mono">${bare(r.detail)}</small>` : ''}</td>${part === 'monitors' ? html`<td class="muted">${r.group}</td>` : ''}</tr>`)}</tbody></table></div>` : '';
    };
    root.innerHTML = String(html`<div class="page">${pageHead(`Import from ${source}`, some ? 'Nothing is added until you choose Import.' : 'There is nothing new to add from this file.', html`<button type="button" class="btn" id="other">${ic('up')}Choose another file</button>`, [[name]])}
      ${notes.map((n) => html`<div class="note">${ic('alert')}<span>${n}</span></div>`)}
      <form id="f">${PARTS.map(section)}
      ${left.length ? html`${secHead(`Can’t be imported (${left.length})`)}<div class="tw-x"><table class="table imp"><tbody>${left.map((r) => html`<tr><td><b>${r.name || 'No name'}</b></td><td>${what(r)}</td><td class="muted">${r.notes[0]}</td></tr>`)}</tbody></table></div>` : ''}
      ${here.length ? html`${secHead(`Already in nadi (${here.length})`, 'These stay as they are.')}<p class="muted already">${here.map((r) => r.name).join(', ')}</p>` : ''}
      ${some ? html`<div class="sticky-actions"><span class="stay">${toggle('paused', false, 'Add monitors paused')}</span><button class="btn primary" id="go"></button></div>` : ''}</form></div>`);
    const f = $('#f', root), chosen = (part) => $$(`[data-part=${part}]:checked`, f).map((x) => +x.value);
    const paint = () => {
      const n = PARTS.map(([part, , one]) => [chosen(part).length, one]).filter(([k]) => k);
      for (const a of $$('[data-all]', f)) { const [k, t] = [chosen(a.dataset.all).length, $$(`[data-part=${a.dataset.all}]`, f).length]; a.checked = k === t; a.indeterminate = k > 0 && k < t; }
      const b = $('#go', f); if (b) { b.disabled = !n.length; b.textContent = n.length ? `Import ${n.map(([k, one]) => plural(k, one)).join(', ')}` : 'Import'; }
    };
    paint(); scrollTo(0, 0);
    $('#other', root).onclick = start;
    on(f, 'change', '[data-all]', (e, a) => { for (const x of $$(`[data-part=${a.dataset.all}]`, f)) x.checked = a.checked; });
    f.addEventListener('change', paint);
    f.onsubmit = async (e) => {
      e.preventDefault();
      const only = Object.fromEntries(PARTS.map(([part]) => [part, chosen(part)]));
      const { added } = await busy($('#go', f), () => api('/import', { method: 'POST', body: { data, only, paused: $('[name=paused]', f).checked } }));
      const done = PARTS.map(([part, , one]) => [added[part], one]).filter(([k]) => k).map(([k, one]) => plural(k, one)).join(', ');
      toast(done ? `Imported ${done}` : 'Everything was already here');
      go(added.monitors ? '/monitors' : added.channels ? '/integrations' : added.pages ? '/status-pages' : '/settings/import');
    };
  };
  start();
}

async function viewSystem({ root }) {
  const d = await adminSettings();
  const line = (k, v) => html`<tr><td class="muted" style="width:220px">${k}</td><td>${v}</td></tr>`;
  root.innerHTML = String(html`<div class="page">${pageHead('System', 'This nadi server.')}<table class="table"><tbody>
    ${line('Version', d.version)}${line('Updates', d.update ? html`<a href="${d.update.url}" target="_blank" rel="noopener"><b>${d.update.version} is available</b></a>` : !d.settings.check_updates ? html`Turned off in <a href="/settings/general"><b>General</b></a>` : d.update_checked_at ? `Up to date, checked ${ago(d.update_checked_at)}` : 'Not checked yet')}${line('Running for', dur(d.uptime_s * 1000))}${line('Active checks', d.monitors_running)}
    ${line('Dashboard listens on', html`<code>${d.admin_listen}</code>`)}${line('Status pages listen on', d.public_listen ? html`<code>${d.public_listen}</code>` : 'The same address')}
    ${line('Data folder', html`<code>${d.data_dir}</code>`)}</tbody></table></div>`);
}

// ------------------------------------------------------------------ settings: profile
async function viewProfile({ root }) {
  const u = me();
  root.innerHTML = String(html`<div class="page">${pageHead('Profile', `${cap(u.role)}${u.role !== u.own_role ? ` through a team. Your own role is ${u.own_role}.` : ''}`)}
    <form id="p">${block('You', '', html`<div class="grid2">${field('Name', html`<input type="text" name="name" value="${u.name}" required>`)}${field('Email', html`<input type="email" name="email" value="${u.email}" required>`)}</div><div class="form-actions"><button class="btn primary">Save changes</button></div>`)}</form>
    <form id="pw">${block('Password', 'At least 8 characters.', html`<div class="grid2">${field('Current password', passwordInput('name="current_password" placeholder="Your password now" required autocomplete="current-password"'))}${newPassword('New password', 'name="new_password" minlength="8" placeholder="At least 8 characters" required autocomplete="new-password"')}</div><div class="form-actions"><button class="btn">Change password</button></div>`)}</form></div>`);
  $('#p', root).onsubmit = async (e) => { e.preventDefault(); await busy(e.target.querySelector('.btn'), () => api('/me', { method: 'PUT', body: formData(e.target) })); await repaintAll(root, 'Profile saved'); };
  $('#pw', root).onsubmit = async (e) => { e.preventDefault(); await busy(e.target.querySelector('.btn'), () => api('/me', { method: 'PUT', body: formData(e.target) })); e.target.reset(); toast('Password changed. Other devices were signed out.'); };
}
