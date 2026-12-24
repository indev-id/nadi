// nadi dashboard — tiny helpers. No framework, no build step.
import { WORD, WORD_BOX } from './brand.js';

// ---------------------------------------------------------------- html
export class Raw { constructor(s) { this.s = s; } toString() { return this.s; } }
export const raw = (s) => new Raw(String(s ?? ''));
export const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const part = (v) => v == null || v === false ? '' : v instanceof Raw ? v.s : Array.isArray(v) ? v.map(part).join('') : esc(v);
/** Tagged template: interpolations are escaped unless wrapped in raw(). */
export function html(strings, ...vals) {
  let out = strings[0];
  for (let i = 0; i < vals.length; i++) out += part(vals[i]) + strings[i + 1];
  return new Raw(out);
}
export const $ = (s, r = document) => r.querySelector(s);
export const $$ = (s, r = document) => [...r.querySelectorAll(s)];
export function on(root, type, selector, fn) {
  root.addEventListener(type, (e) => {
    const t = e.target.closest(selector);
    if (t && root.contains(t)) fn(e, t);
  });
}

// ---------------------------------------------------------------- api
/** Browsers call every network problem "Failed to fetch", which helps nobody. */
export const reach = (...a) => fetch(...a).catch(() => { throw new ApiError("Can't reach nadi. Check your connection, then try again.", 0); });
export class ApiError extends Error { constructor(msg, status) { super(msg); this.status = status; } }
export async function api(path, { method = 'GET', body } = {}) {
  const res = await reach('/api' + path, {
    method,
    headers: body !== undefined ? { 'content-type': 'application/json' } : {},
    body: body !== undefined ? JSON.stringify(body) : undefined,
    credentials: 'same-origin',
  });
  let data = null;
  try { data = await res.json(); } catch { /* empty */ }
  if (!res.ok) {
    if (res.status === 401 && !path.startsWith('/auth')) window.dispatchEvent(new Event('nadi:unauthorized'));
    throw new ApiError(data?.error || `Request failed (${res.status})`, res.status);
  }
  return data;
}

// Anything that failed without telling the person gets a message. 401 opens the sign-in dialog instead.
addEventListener('unhandledrejection', (e) => {
  if (!(e.reason instanceof ApiError)) return;
  e.preventDefault();
  if (!e.reason.shown && e.reason.status !== 401) toast(e.reason.message, 'err');
});

/** Small choices kept in this browser. Storage can be blocked or full, and nothing here is worth failing for. */
export const store = {
  get(k) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch { /* not remembered */ } },
};

/**
 * Run `fn` soon, at most once per `gap` ms and never twice at a time. Calls in between count as one, and more calls
 * don't push it back. When `fn` returns false it wasn't a good moment, and it is tried again a little later.
 */
export function throttle(fn, gap) {
  let timer = null, working = false, again = false, off = false;
  const plan = (ms) => { timer ??= setTimeout(work, ms); };
  const work = async () => {
    timer = null; working = true;
    let done = true;
    try { done = await fn(); } finally {
      working = false;
      if (!off && (again || done === false)) { again = false; plan(done === false ? Math.max(gap, 1000) : gap); }
    }
  };
  const run = () => { if (off) return; if (working) again = true; else plan(gap); };
  run.stop = () => { off = true; clearTimeout(timer); };
  return run;
}

/** Repaint part of the page and put the keyboard focus back on the same control. */
export function keepFocus(root, draw) {
  const a = document.activeElement;
  if (!a || a === root || !root.contains(a)) return draw();
  const sel = a.tagName.toLowerCase() + [...a.attributes].filter((x) => /^(id|href|name|value|data-)/.test(x.name) && x.name !== 'data-on').map((x) => `[${x.name}="${CSS.escape(x.value)}"]`).join('');
  const n = $$(sel, root).indexOf(a);
  draw();
  if (a.isConnected) return;
  const same = $$(sel, root); (same[n] || same[0])?.focus({ preventScroll: true });
}

// ---------------------------------------------------------------- brand
export let brand = window.NADI_BRAND || {};
/** Apply site branding to the running dashboard (used after saving it in Settings). */
export function setBrand(b) {
  brand = b || {};
  $('#brand-css').textContent = brand.css || '';
  $('#favicon').href = brand.icon_url || '/assets/favicon.svg';
}
/** An uploaded logo as a pair of images; CSS shows the one that fits the theme. */
export const brandImg = (b) => {
  const light = b.logo || b.logo_dark, dark = b.logo_dark || b.logo;
  return light ? html`<img class="on-light" src="/brand/${light}" alt=""><img class="on-dark" src="/brand/${dark}" alt="">` : null;
};
export const logoHtml = (name = 'nadi') => {
  const img = brandImg(brand);
  return img ? html`<span class="logo own">${img}${brand.logo_only ? '' : html`<b>${name}</b>`}</span>` : logoSvg();
};
export const logoSvg = (cls = 'logo') => raw(`<svg class="${cls}" viewBox="${WORD_BOX}" role="img" aria-label="nadi"><path fill="currentColor" d="${WORD}"/></svg>`);
export const loading = (text = 'Loading') => html`<div class="loading"><span class="beat" aria-hidden="true"><i></i><i></i><i></i></span><span>${text}</span></div>`;

// ---------------------------------------------------------------- feedback
export function toast(msg, kind = 'ok') {
  // An open dialog covers the page and makes the rest of it unreachable, so the message goes inside the dialog.
  const home = $$('dialog[open]').at(-1) || document.documentElement;
  let host = [...home.children].find((x) => x.className === 'toasts');
  if (!host) { host = document.createElement('div'); host.className = 'toasts'; host.popover = 'manual'; host.setAttribute('role', 'status'); home.append(host); }
  if (host.matches(':popover-open')) host.hidePopover();
  host.showPopover(); // again, so it ends up above everything opened since
  const el = document.createElement('div');
  el.className = `toast ${kind}`; if (kind === 'err') el.setAttribute('role', 'alert');
  el.innerHTML = `${kind === 'err' ? icon('alert') : icon('check')}<span>${esc(msg)}</span>`;
  host.append(el);
  requestAnimationFrame(() => el.classList.add('in'));
  setTimeout(() => { el.classList.remove('in'); setTimeout(() => { el.remove(); if (!host.children.length && host.isConnected && host.matches(':popover-open')) host.hidePopover(); }, 300); }, kind === 'err' ? 5000 : 2800);
}

/** Open a modal. `content` is html; returns { el, close }. With `stay` only its own buttons close it. */
export function modal(content, { wide = false, stay = false, onClose } = {}) {
  const d = document.createElement('dialog');
  d.className = 'modal' + (wide ? ' wide' : '') + (stay ? ' stay' : '');
  d.innerHTML = String(content);
  document.body.append(d);
  const close = () => { d.close(); };
  d.addEventListener('close', () => { d.remove(); onClose?.(); });
  // A click outside closes it, but not one that began inside, as when selecting text, and never over something typed.
  // Nor the second click of a double-click on the button that opened it.
  let outside = false, typed = false;
  const born = performance.now();
  d.addEventListener('pointerdown', (e) => { outside = e.target === d && performance.now() - born > 400; });
  d.addEventListener('input', (e) => { if (!e.target.matches('[data-filter]')) typed = true; });
  d.addEventListener('click', (e) => { if (e.target.closest('[data-close]') || (e.target === d && outside && !typed && !stay)) close(); });
  if (stay) { d.addEventListener('cancel', (e) => e.preventDefault()); d.addEventListener('keydown', (e) => { if (e.key === 'Escape') e.preventDefault(); }); }
  d.showModal();
  d.querySelector('[autofocus]')?.focus();
  return { el: d, close };
}

export function confirmDialog({ title, body = '', confirm = 'Delete', danger = true }) {
  return new Promise((resolve) => {
    let done = false;
    const m = modal(html`<div class="modal-h"><h3>${title}</h3></div><div class="modal-b"><p class="muted">${body}</p></div>
      <div class="modal-f"><button class="btn ghost" data-close>Cancel</button><button class="btn ${danger ? 'danger' : 'primary'}" data-ok autofocus>${confirm}</button></div>`,
      { onClose: () => !done && resolve(false) });
    m.el.querySelector('[data-ok]').onclick = () => { done = true; resolve(true); m.close(); };
  });
}

export async function copy(text, label = 'Copied') {
  try { await navigator.clipboard.writeText(text); } catch {
    // Browsers only offer the clipboard over https or localhost, and a new install is often plain http on an IP address.
    const t = document.createElement('textarea'), host = $('dialog[open]') || document.body, back = document.activeElement;
    t.value = text; t.style.cssText = 'position:fixed;opacity:0'; host.append(t); t.select();
    const ok = document.execCommand('copy');
    t.remove(); back?.focus?.();
    if (!ok) return toast("Couldn't copy. Select the text and copy it yourself.", 'err');
  }
  toast(label);
}

/** Disable a button while an async action runs; shows errors as toasts. */
export async function busy(btn, fn) {
  if (btn) { btn.disabled = true; btn.classList.add('busy'); }
  try { return await fn(); } catch (e) { if (e.status !== 401) toast(e.message || String(e), 'err'); e.shown = true; throw e; } finally { if (btn) { btn.disabled = false; btn.classList.remove('busy'); } }
}

// ---------------------------------------------------------------- formatting
export const STATUS = {
  0: { key: 'down', label: 'Down' }, 1: { key: 'up', label: 'Up' }, 2: { key: 'pending', label: 'Degraded' },
  3: { key: 'maint', label: 'Maintenance' }, [-1]: { key: 'unknown', label: 'Pending' }, [-2]: { key: 'paused', label: 'Paused' },
};
export const st = (s) => STATUS[s] ?? STATUS[-1];
export function dur(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  if (d) return `${d}d ${h}h`; if (h) return `${h}h ${m}m`; if (m) return `${m}m`; return `${s}s`;
}
export function ago(ts) {
  if (!ts) return '—';
  const diff = Date.now() - ts;
  if (diff < 5000) return 'just now';
  if (diff < 0) return 'in ' + dur(-diff);
  return dur(diff) + ' ago';
}
export const until = (ts) => ts > Date.now() ? 'in ' + dur(ts - Date.now()) : dur(Date.now() - ts) + ' ago';
export const pct = (v, d = 2) => v == null ? '—' : (v >= 99.995 && v < 100 ? '99.99' : Number(v).toFixed(v === 100 ? 0 : d)) + '%';
export const ms = (v) => v == null ? '—' : v >= 1000 ? (v / 1000).toFixed(2) + ' s' : Math.round(v) + ' ms';
// Making a formatter is slow and a page can show thousands of times, so there is one of each.
const F = (opts) => { const f = new Intl.DateTimeFormat(undefined, opts); return (ts) => f.format(ts); };
const moment = F({ month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }), fullDay = F({ month: 'short', day: 'numeric', year: 'numeric' });
export const clock = F({ hour: '2-digit', minute: '2-digit' }), shortDay = F({ month: 'short', day: 'numeric' });
const utcDay = F({ month: 'short', day: 'numeric', timeZone: 'UTC' });
export const dt = (ts) => ts ? moment(ts) : '—';
export const dateOnly = (ts) => ts ? fullDay(ts) : '—';
export const toLocalInput = (ts) => { const d = new Date(ts - new Date(ts).getTimezoneOffset() * 60000); return d.toISOString().slice(0, 16); };
export const intervalLabel = (s) => s % 3600 === 0 ? `${s / 3600}h` : s % 60 === 0 ? `${s / 60}m` : `${s}s`;
export const uptimeClass = (v) => v == null ? 'muted' : v >= 99.9 ? 'good' : v >= 99 ? 'ok' : v >= 95 ? 'warn' : 'bad';

// ---------------------------------------------------------------- color and dates
/** A steady color slot (0 to 7) for a person, team or tag: the same one gets the same color everywhere. */
export const hue = (x) => (typeof x === 'number' ? x : [...String(x)].reduce((h, c) => (h * 31 + c.codePointAt(0)) >>> 0, 7)) % 8;
export const initials = (name) => name.split(/\s+/).filter(Boolean).map((p) => p[0]).slice(0, 2).join('').toUpperCase();
export const avatar = (name, id, cls = '') => html`<span class="avatar a${hue(id)} ${cls}" title="${name}" aria-hidden="true">${initials(name)}</span>`;
export const tag = (t, attrs = '') => html`<span class="tag h${hue(t)}" ${raw(attrs)}>${t}</span>`;

const midnight = (ts) => new Date(ts).setHours(0, 0, 0, 0);
export const dayStart = (daysAgo = 0) => { const d = new Date(); d.setHours(0, 0, 0, 0); d.setDate(d.getDate() - daysAgo); return d.getTime(); };
/** ["Today", "Wednesday, Dec 23"] */
export function dayLabel(ts) {
  const n = Math.round((midnight(ts) - dayStart()) / 86400000), d = new Date(ts);
  const full = d.toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric', ...(d.getFullYear() === new Date().getFullYear() ? {} : { year: 'numeric' }) });
  const near = { 0: 'Today', 1: 'Tomorrow', [-1]: 'Yesterday' }[n];
  return near ? [near, full] : [full, ''];
}
/** Split an already sorted list into runs of the same local day. */
export function byDay(list, at) {
  const out = [];
  for (const x of list) { const k = midnight(at(x)); if (out.at(-1)?.k !== k) out.push({ k, items: [] }); out.at(-1).items.push(x); }
  return out;
}
export const dayGroups = (list, at, row, word) => html`<div class="ilist">${byDay(list, at).map(({ k, items }) => { const [a, b] = dayLabel(k); return html`<section><div class="dgrp"><h2>${a}</h2>${b ? html`<span>${b}</span>` : ''}<small>${items.length} ${word}${items.length === 1 ? '' : 's'}</small></div>${items.map(row)}</section>`; })}</div>`;

// ---------------------------------------------------------------- charts
/**
 * Pulse strip of the most recent checks (oldest to newest). Healthy checks are quiet ink ticks whose
 * height follows the response time; anything else is full height and in color.
 */
export function pulse(recent = [], n = 40) {
  const list = recent.slice(-n), max = Math.max(1, ...list.map((b) => b.l || 0));
  const pad = Array(Math.max(0, n - list.length)).fill(null);
  return html`<div class="pulse">${[...pad, ...list].map((b) => {
    if (!b) return raw('<i class="none"></i>');
    const k = st(b.s).key, h = k !== 'up' ? 100 : b.l == null ? 40 : Math.round(20 + 62 * Math.sqrt(b.l / max));
    return raw(`<i class="${k}" style="height:${h}%" title="${esc(`${dt(b.t)}, ${st(b.s).label}${b.l != null ? ', ' + ms(b.l) : ''}`)}"></i>`);
  })}</div>`;
}

/** Response-time area chart with downtime bands; call mountChart(el, points) to enable hover. */
export function latencyChart(points, { h = 220, w = 1000, from, to, bucket_ms = 60000 } = {}) {
  const W = Math.max(280, Math.round(w)), H = h, P = { t: 12, r: 8, b: 24, l: 44 };
  if (!points.some((p) => p.l != null)) return html`<div class="blank slim" style="height:${H}px"><div class="ghost" aria-hidden="true"><svg viewBox="0 0 1000 200" preserveAspectRatio="none" width="100%" height="${H}"><path d="M0 130 C60 120 90 70 150 84 S250 150 320 128 S430 60 500 76 S620 146 690 118 S800 50 860 72 S960 120 1000 98 V200 H0Z"/></svg></div><div class="empty"><p>${points.length ? 'No check succeeded in this period, so there are no response times to show.' : 'No checks in this period yet. The chart starts with the first one.'}</p></div></div>`;
  const vals = points.map((p) => p.l).filter((v) => v != null);
  const max = niceMax(Math.max(10, ...vals));
  // A monitor that just started has a single point, so show at least the last hour.
  const t1 = to ?? points[points.length - 1].t, t0 = from ?? Math.min(points[0].t, t1 - 3600000);
  const x = (t) => P.l + ((t - t0) / Math.max(1, t1 - t0)) * (W - P.l - P.r);
  const y = (v) => P.t + (1 - v / max) * (H - P.t - P.b);
  // contiguous runs of measured latency; gaps (failed checks) break the line
  const segs = []; let cur = null;
  for (const p of points) { if (p.l == null) { cur = null; continue; } if (!cur) segs.push((cur = [])); cur.push(p); }
  const half = Math.max(3, (W - P.l - P.r) / Math.max(points.length, 60) / 2);
  let line = '', area = '';
  for (const sg of segs) {
    const pts = sg.length === 1 ? [[x(sg[0].t) - half, y(sg[0].l)], [x(sg[0].t) + half, y(sg[0].l)]] : sg.map((p) => [x(p.t), y(p.l)]);
    const d = pts.map(([X, Y], i) => `${i ? 'L' : 'M'}${X.toFixed(1)} ${Y.toFixed(1)}`).join('');
    line += d;
    area += `${d}L${pts[pts.length - 1][0].toFixed(1)} ${y(0)}L${pts[0][0].toFixed(1)} ${y(0)}Z`;
  }
  // Each point covers `bucket_ms`, however few points there are.
  const bw = Math.max(2, (bucket_ms / Math.max(1, t1 - t0)) * (W - P.l - P.r));
  const bands = points.filter((p) => p.down > 0).map((p) => `<rect class="down" x="${Math.min(x(p.t), W - P.r - 2).toFixed(1)}" y="${P.t}" width="${Math.max(2, Math.min(bw, W - P.r - x(p.t))).toFixed(1)}" height="${H - P.t - P.b}"/>`).join('');
  const grid = [0, 0.25, 0.5, 0.75, 1].map((f) => { const v = max * f; return `<line x1="${P.l}" x2="${W - P.r}" y1="${y(v)}" y2="${y(v)}"/><text x="${P.l - 8}" y="${y(v) + 4}" text-anchor="end">${v >= 1000 ? (v / 1000).toFixed(1) + 's' : Math.round(v)}</text>`; }).join('');
  const span = t1 - t0, ticks = W < 520 ? 3 : 6;
  const xt = Array.from({ length: ticks }, (_, i) => t0 + (span * i) / (ticks - 1)).map((t, i) =>
    `<text x="${x(t)}" y="${H - 6}" text-anchor="${i === 0 ? 'start' : i === ticks - 1 ? 'end' : 'middle'}">${span > 2 * 86400000 ? shortDay(t) : clock(t)}</text>`).join('');
  return raw(`<div class="chart" data-w="${W}" data-t0="${t0}" data-t1="${t1}"><svg viewBox="0 0 ${W} ${H}" width="${W}" height="${H}">
    <g class="grid">${grid}</g>${bands}<path class="area" d="${area}"/><path class="line" d="${line}"/>
    <line class="cursor" x1="0" x2="0" y1="${P.t}" y2="${H - P.b}"/><g class="xt">${xt}</g></svg><div class="tip"></div></div>`);
}
function niceMax(v) { const p = 10 ** Math.floor(Math.log10(v)); const n = v / p; return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * p; }

export function mountChart(root, points) {
  const el = root.querySelector('.chart'); if (!el) return;
  const svg = el.querySelector('svg'), tip = el.querySelector('.tip'), cur = el.querySelector('.cursor');
  const W = +el.dataset.w, t0 = +el.dataset.t0, t1 = +el.dataset.t1;
  el.addEventListener('mousemove', (e) => {
    const r = svg.getBoundingClientRect();
    const fx = (e.clientX - r.left) / r.width;
    const t = t0 + ((fx * W - 44) / (W - 52)) * (t1 - t0);
    let best = points[0];
    for (const p of points) if (Math.abs(p.t - t) < Math.abs(best.t - t)) best = p;
    const X = 44 + ((best.t - t0) / Math.max(1, t1 - t0)) * (W - 52);
    cur.setAttribute('x1', X); cur.setAttribute('x2', X); cur.style.opacity = 1;
    tip.innerHTML = `<b>${best.l != null ? ms(best.l) : 'No response'}</b><span>${dt(best.t)}</span>${best.down ? `<span class="bad">${best.down} failed check${best.down > 1 ? 's' : ''}</span>` : ''}`;
    tip.style.opacity = 1;
    const px = (X / W) * r.width;
    tip.style.left = Math.min(r.width - 150, Math.max(0, px + 12)) + 'px';
  });
  el.addEventListener('mouseleave', () => { tip.style.opacity = 0; cur.style.opacity = 0; });
}

/** 90 daily bars (uptime per day). */
export function dayBars(daily = [], days = 90, [good, fair] = [100, 98]) {
  const byDay = new Map(daily.map((d) => [Math.floor(d.day / 86400000), d]));
  const today = Math.floor(Date.now() / 86400000);
  const out = [];
  for (let i = days - 1; i >= 0; i--) {
    const d = byDay.get(today - i);
    const date = utcDay((today - i) * 86400000); // the server counts days in UTC
    if (!d || d.uptime == null) out.push(html`<i class="none" data-tip="${date} · No data"></i>`);
    else out.push(html`<i class="${d.uptime >= good ? 'ok' : d.uptime >= fair ? 'warn' : 'bad'}" data-tip="${date} · ${pct(d.uptime)}${d.avg_latency != null ? ' · ' + ms(d.avg_latency) : ''}"></i>`);
  }
  return html`<div class="daybars">${out}</div>`;
}

/** When the current state began. `live.since` ignores short dips, so a degraded monitor goes by its recent checks. */
export function sinceOf(live, status) {
  if (status !== 2) return live.since;
  let t = null;
  for (let i = live.recent.length - 1; i >= 0 && live.recent[i].s === 2; i--) t = live.recent[i].t;
  return t ?? live.since;
}

/** Incidents opened per local day, stacked by severity. */
export function incidentColumns(opened, days = 30) {
  const SEV = ['critical', 'major', 'minor'], cols = [];
  for (let i = days - 1; i >= 0; i--) {
    const from = dayStart(i), to = dayStart(i - 1), n = {};
    for (const o of opened) if (o.t >= from && o.t < to) n[o.severity] = (n[o.severity] || 0) + 1;
    cols.push({ from, n, total: SEV.reduce((a, s) => a + (n[s] || 0), 0) });
  }
  const max = Math.max(4, ...cols.map((c) => c.total)), sum = (s) => cols.reduce((a, c) => a + (c.n[s] || 0), 0);
  return html`<div class="cols-c"><div class="plot"><span class="mx">${max}</span>${cols.map((c) => {
    const date = shortDay(c.from);
    return html`<i data-tip="${date} · ${c.total ? SEV.filter((s) => c.n[s]).map((s) => `${c.n[s]} ${s}`).join(', ') : 'No incidents'}">${SEV.filter((s) => c.n[s]).map((s) => html`<u class="${s}" style="height:${(c.n[s] / max) * 100}%"></u>`)}</i>`;
  })}</div><div class="axis"><span>${days} days ago</span><span>Today</span></div>
    <div class="legend">${SEV.map((s) => html`<span><i class="${s}"></i>${cap(s)} <b>${sum(s)}</b></span>`)}</div></div>`;
}

// ---------------------------------------------------------------- icons (stroke, 24px grid)
const P = {
  monitor: '<path d="M3 12h4l3-8 4 16 3-8h4"/>',
  dashboard: '<rect x="3.5" y="3.5" width="7" height="9" rx="1.5"/><rect x="13.5" y="3.5" width="7" height="5" rx="1.5"/><rect x="13.5" y="11.5" width="7" height="9" rx="1.5"/><rect x="3.5" y="15.5" width="7" height="5" rx="1.5"/>',
  calendar: '<rect x="3.5" y="5" width="17" height="15.5" rx="2"/><path d="M3.5 10h17M8 3v4M16 3v4"/>',
  tag: '<path d="M3.5 11.5v-7a1 1 0 0 1 1-1h7l9 9-8 8z"/><path d="M8 8v.01"/>',
  incident: '<path d="M12 3 2 20h20L12 3z"/><path d="M12 10v4M12 17.5v.01"/>',
  alert: '<circle cx="12" cy="12" r="9"/><path d="M12 7.5v5.5M12 16.5v.01"/>',
  wrench: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/>',
  globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>',
  bell: '<path d="M6 8a6 6 0 1 1 12 0c0 7 3 8 3 8H3s3-1 3-8"/><path d="M10 20a2 2 0 0 0 4 0"/>',
  users: '<circle cx="9" cy="8" r="3.5"/><path d="M2.5 20a6.5 6.5 0 0 1 13 0"/><path d="M16 4.5a3.5 3.5 0 0 1 0 7M18.5 14.5A6.5 6.5 0 0 1 21.5 20"/>',
  settings: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
  pause: '<rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/>',
  play: '<path d="M7 4.5v15l12-7.5z"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16v4z"/><path d="m13.5 6.5 4 4"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a1 1 0 0 1 1-1h10"/>',
  external: '<path d="M14 4h6v6M20 4l-9 9M19 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h5"/>',
  check: '<path d="m5 12 5 5 9-10"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  moon: '<path d="M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  logout: '<path d="M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3M10 17l-5-5 5-5M5 12h11"/>',
  key: '<circle cx="8" cy="15" r="4"/><path d="m11 12 9-9M17 6l3 3M15 8l2 2"/>',
  bolt: '<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
  more: '<circle cx="5" cy="12" r="1.3"/><circle cx="12" cy="12" r="1.3"/><circle cx="19" cy="12" r="1.3"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  swap: '<path d="M7 20V5M3.5 8.5L7 5l3.5 3.5M17 4v15M13.5 15.5L17 19l3.5-3.5"/>',
  updown: '<path d="m8 10 4-4 4 4M8 14l4 4 4-4"/>',
  up: '<path d="M12 19V5M6 11l6-6 6 6"/>',
  down: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  user: '<circle cx="12" cy="8" r="4"/><path d="M4.5 20.5a7.5 7.5 0 0 1 15 0"/>',
  palette: '<path d="M12 3a9 9 0 1 0 0 18c1.2 0 1.8-.8 1.8-1.7 0-1.3-1-1.5-1-2.6 0-.9.7-1.5 1.7-1.5H17a4 4 0 0 0 4-4C21 6.6 17 3 12 3z"/><path d="M7.5 11.5v.01M10 7.5v.01M14.5 7.5v.01"/>',
  server: '<rect x="3.5" y="4" width="17" height="7" rx="1.5"/><rect x="3.5" y="13" width="17" height="7" rx="1.5"/><path d="M7 7.5v.01M7 16.5v.01"/>',
  monitorScreen: '<rect x="3" y="4" width="18" height="12" rx="1.5"/><path d="M9 20h6M12 16v4"/>',
  chevron: '<path d="m9 6 6 6-6 6"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
  shield: '<path d="M12 3 4 6v6c0 5 3.5 8 8 9 4.5-1 8-4 8-9V6z"/>',
  ack: '<path d="M7 11v8H4v-8zM7 11l4-8a2 2 0 0 1 2 2v4h5.5a2 2 0 0 1 2 2.3l-1.2 6.5a2 2 0 0 1-2 1.7H7"/>',
  eyeOff: '<path d="M10.6 5.1A10 10 0 0 1 12 5c6.5 0 10 7 10 7a17 17 0 0 1-3 3.8M6.5 6.6A16.500 16.500 0 0 0 2 12s3.500 7 10 7a9.600 9.600 0 0 0 5-1.400M9.900 9.900a3 3 0 0 0 4.200 4.200M3 3l18 18"/>',
  eye: '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  lock: '<rect x="4.5" y="10.5" width="15" height="10" rx="2"/><path d="M8 10.5V7a4 4 0 0 1 8 0v3.5"/>',
  mail: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3 7 9 6 9-6"/>',
  code: '<path d="m8 8-5 4 5 4M16 8l5 4-5 4M14 4l-4 16"/>',
  zap: '<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
  heart: '<path d="M3 12h4l2-5 4 10 2-5h6"/>',
  star: '<path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9-4.3-4.1 5.9-.8z"/>',
  sidebar: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="M9.5 4.5v15"/>',
  menu: '<path d="M4 7h16M4 12h16M4 17h16"/>',
};
export const icon = (n, cls = 'i') => `<svg class="${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${P[n] || ''}</svg>`;
export const ic = (n, cls) => raw(icon(n, cls));

// ---------------------------------------------------------------- forms
export function formData(form) {
  const o = {};
  for (const el of form.elements) {
    if (!el.name || el.disabled) continue;
    if (el.type === 'checkbox') {
      if (el.dataset.multi !== undefined) { (o[el.name] ||= []); if (el.checked) o[el.name].push(isNaN(+el.value) ? el.value : +el.value); }
      else o[el.name] = el.checked;
    } else if (el.type === 'radio') { if (el.checked) o[el.name] = el.value; }
    else if (el.type === 'number') o[el.name] = el.value === '' ? null : +el.value;
    else o[el.name] = el.value;
  }
  return o;
}
/** A password box with a button that shows what was typed. */
export const passwordInput = (attrs) => html`<span class="pw"><input type="password" ${raw(attrs)}><button type="button" data-eye aria-label="Show password" aria-pressed="false">${ic('eye')}</button></span>`;
on(document, 'click', '[data-eye]', (e, b) => {
  const i = b.previousElementSibling, show = i.type === 'password';
  i.type = show ? 'text' : 'password';
  b.innerHTML = String(ic(show ? 'eyeOff' : 'eye')); b.setAttribute('aria-pressed', show); b.setAttribute('aria-label', show ? 'Hide password' : 'Show password');
  i.focus();
});
/** A field for choosing a new password, with a button that makes a strong one, shows it and offers to copy it. */
export const newPassword = (label, attrs) => html`<div class="pw-f gen">${field(label, passwordInput(attrs))}<button type="button" data-gen>Generate password</button></div>`;
const PW_CHARS = 'abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_!*'; // 60, without look-alikes
function generatePassword(length = 20) {
  let out = '';
  while (out.length < length) for (const n of crypto.getRandomValues(new Uint8Array(32))) if (n < 240 && out.length < length) out += PW_CHARS[n % 60]; // 240 = 4 * 60, so every character is equally likely
  return out;
}
on(document, 'click', '[data-gen]', (e, b) => {
  const box = $('.pw', b.parentElement), i = $('input', box);
  i.value = generatePassword(); i.dispatchEvent(new Event('input', { bubbles: true }));
  if (i.type === 'password') $('[data-eye]', box).click();
  if (!$('[data-cpw]', box)) box.insertAdjacentHTML('beforeend', String(html`<button type="button" data-cpw aria-label="Copy password" title="Copy password">${ic('copy')}</button>`));
  box.classList.add('made');
});
on(document, 'click', '[data-cpw]', (e, b) => copy($('input', b.parentElement).value, 'Password copied'));
document.addEventListener('reset', (e) => $$('.pw', e.target).forEach((box) => {
  if ($('input', box).type === 'text') $('[data-eye]', box).click();
  box.classList.remove('made'); $('[data-cpw]', box)?.remove(); document.activeElement.blur();
}));
/** A label or section title of something that may stay empty. */
export const opt = (label) => html`${label} <em class="lbl-opt">optional</em>`;
/** Label + control. Composite controls get a plain wrapper, since a <label> would forward clicks into them. */
export const field = (label, control, hint = '') => {
  const tag = raw(/<select|data-ced|data-editor|data-emails|class="(seg|checklist|combo)|data-filter|data-cp/.test(String(control)) ? 'div' : 'label');
  return html`<${tag} class="field"><span class="lbl">${label}</span>${control}${hint ? html`<span class="hint">${hint}</span>` : ''}</${tag}>`;
};
/** One row of a settings-style form: what it is on the left, the controls on the right. */
export const block = (title, desc, body, id = '') => html`<section class="fs" ${raw(id ? `id="${id}"` : '')}><div class="fs-t"><h2>${title}</h2>${desc ? html`<p>${desc}</p>` : ''}</div><div class="fs-b">${body}</div></section>`;
export const cap = (s) => { s = String(s ?? '').replace(/_/g, ' '); return s.charAt(0).toUpperCase() + s.slice(1); };
export const seg = (name, options, value) => html`<div class="seg">${options.map(([v, l]) => html`<label><input type="radio" name="${name}" value="${v}" ${v === value ? raw('checked') : ''}><span>${l}</span></label>`)}</div>`;
export const toggle = (name, checked, label, hint = '') => html`<label class="switch"><input type="checkbox" name="${name}" ${checked ? raw('checked') : ''}><span class="track"></span><span class="sw-t"><b>${label}</b>${hint ? html`<small>${hint}</small>` : ''}</span></label>`;
