/* Status pages work without this file. It adds the theme switch, cards on hover, local times and the dialog. */
const root = document.documentElement, $$ = (s, el = document) => [...el.querySelectorAll(s)];
const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text) n.textContent = text; return n; };
const icon = (kind) => {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), u = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  s.setAttribute('class', `ico ${kind}`); s.setAttribute('aria-hidden', 'true'); u.setAttribute('href', `#i-${kind}`); s.append(u); return s;
};

// ---- light and dark
// The page follows the system. Picking what the system already uses goes back to following it.
const dark = matchMedia('(prefers-color-scheme: dark)');
const isDark = () => (root.dataset.theme ? root.dataset.theme === 'dark' : dark.matches);
for (const b of $$('[data-theme-switch]')) {
  b.hidden = false;
  b.addEventListener('click', () => {
    const next = isDark() ? 'light' : 'dark', own = next !== (dark.matches ? 'dark' : 'light');
    if (own) root.dataset.theme = next; else delete root.dataset.theme;
    try { own ? localStorage.setItem('nadi-page-theme', next) : localStorage.removeItem('nadi-page-theme'); } catch { /* storage is blocked */ }
  });
}

// ---- times as the visitor is used to
for (const t of $$('time[data-ts]')) {
  const d = new Date(+t.dataset.ts), old = d.getFullYear() !== new Date().getFullYear();
  t.textContent = d.toLocaleString(root.lang === 'en' ? undefined : root.lang, { month: 'short', day: 'numeric', year: old ? 'numeric' : undefined, hour: '2-digit', minute: '2-digit' });
  t.title = d.toString(); t.dateTime = d.toISOString();
}

// ---- the card for one day
const KIND = { ok: 'up', warn: 'down', bad: 'down', maint: 'maint', none: 'none' };
let card = null, shown = null;
const hide = () => { if (!shown) return; shown.classList.remove('on'); shown = null; card.hidden = true; };
const show = (bar) => {
  if (bar === shown) return;
  shown?.classList.remove('on'); shown = bar; bar.classList.add('on');
  if (!card) { card = el('div', 'card'); card.setAttribute('role', 'status'); document.body.append(card); }
  const [date, state, ...facts] = bar.dataset.tip.split('\n'), kind = KIND[bar.className.split(' ')[0]];
  const head = el('div', `card-h st ${kind}`); head.append(icon(kind), el('b', '', state), el('span', '', date));
  card.replaceChildren(head);
  if (facts.length) { const p = el('p'); facts.forEach((f) => p.append(el('span', '', f))); card.append(p); }
  const notes = [['m', 'maint'], ['i', 'pending']].flatMap(([k, ic]) => (bar.dataset[k] || '').split('\n').filter(Boolean).map((t) => [ic, t]));
  if (notes.length) { const ul = el('ul'); for (const [ic, t] of notes) { const li = el('li', `st ${ic}`); li.append(icon(ic), el('span', '', t)); ul.append(li); } card.append(ul); }
  card.hidden = false;
  const b = bar.getBoundingClientRect(), c = card.getBoundingClientRect(), mid = b.left + b.width / 2;
  const left = Math.max(10, Math.min(mid - c.width / 2, root.clientWidth - c.width - 10)), above = b.top - c.height - 12 > 8;
  card.style.left = `${left}px`; card.style.top = `${above ? b.top - c.height - 12 : b.bottom + 12}px`;
  card.style.setProperty('--x', `${Math.max(14, Math.min(mid - left, c.width - 14))}px`); card.classList.toggle('below', !above);
};
for (const row of $$('.bars[tabindex]')) {
  row.addEventListener('pointermove', (e) => {
    // The gaps between the bars belong to the nearest one, so the card doesn't flicker.
    const list = row.children, first = $$('i', row).findIndex((i) => i.offsetWidth), r = row.getBoundingClientRect(), n = list.length - first;
    show(list[first + Math.max(0, Math.min(n - 1, Math.floor(((e.clientX - r.left) / r.width) * n)))]);
  });
  row.addEventListener('pointerleave', (e) => { if (e.pointerType === 'mouse') hide(); });
  row.addEventListener('blur', hide);
  row.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') return hide();
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (!step) return;
    e.preventDefault();
    const list = $$('i', row).filter((i) => i.offsetWidth), at = list.indexOf(shown);
    show(list[at < 0 ? list.length - 1 : Math.max(0, Math.min(list.length - 1, at + step))]);
  });
}
addEventListener('scroll', hide, { passive: true });
document.addEventListener('pointerdown', (e) => { if (!e.target.closest('.bars')) hide(); });

// ---- subscribe
document.addEventListener('click', (e) => {
  const open = e.target.closest('[data-open]'); if (open) document.getElementById(open.dataset.open).showModal();
  e.target.closest('[data-close]')?.closest('dialog').close();
});
for (const b of $$('[data-tab]')) b.addEventListener('click', () => {
  const f = b.closest('form');
  $$('[data-tab]', f).forEach((x) => x.classList.toggle('on', x === b));
  f.querySelector('[name=kind]').value = b.dataset.tab;
  $$('[data-pane]', f).forEach((p) => { p.hidden = p.dataset.pane !== b.dataset.tab; });
});

// ---- stay up to date, but not while someone is reading or typing
if ('refresh' in root.dataset) {
  const later = (s) => setTimeout(() => (document.querySelector('dialog[open]') || shown ? later(10) : location.reload()), s * 1000);
  later(60);
}
