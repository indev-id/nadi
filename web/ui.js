// nadi dashboard: popovers, selects, comboboxes, code editor and syntax highlighting.
import { html, raw, esc, $, $$, on, ic, copy, toast } from './lib.js';

// ---------------------------------------------------------------- popover
let open = null;
export const closePopup = () => open?.close();

/** Show `content` next to `anchor`. Lives in the top layer, so it also works inside modals. */
export function popup(anchor, content, { align = 'start', side = 'bottom', match = false, cls = '', onClose, keep } = {}) {
  closePopup();
  const el = document.createElement('div');
  el.className = `popup ${cls}`;
  el.popover = 'manual';
  el.innerHTML = String(content);
  (anchor.closest('dialog') || document.body).append(el);
  el.showPopover();
  const place = () => {
    if (!anchor.isConnected) return;
    const a = anchor.getBoundingClientRect(), gap = 6, pad = 8;
    if (match) el.style.minWidth = a.width + 'px';
    el.style.maxHeight = '';
    const w = el.offsetWidth, h = el.offsetHeight, below = innerHeight - a.bottom - gap - pad, above = a.top - gap - pad;
    const up = side === 'top' ? above >= Math.min(h, 160) || above > below : h > below && above > below;
    el.style.maxHeight = Math.min(up ? above : below, 380) + 'px';
    el.style.top = (up ? a.top - gap - Math.min(h, above, 380) : a.bottom + gap) + 'px';
    el.style.left = Math.max(pad, Math.min(innerWidth - w - pad, align === 'end' ? a.right - w : a.left)) + 'px';
  };
  place();
  const away = (e) => { if (!el.contains(e.target) && !anchor.contains(e.target) && !keep?.contains(e.target)) close(); };
  const esckey = (e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); anchor.focus?.(); } };
  const moved = (e) => { if (!el.contains(e.target)) place(); };
  document.addEventListener('pointerdown', away, true);
  document.addEventListener('keydown', esckey, true);
  addEventListener('scroll', moved, true);
  addEventListener('resize', place);
  const self = { el, place, close };
  function close() {
    if (open === self) open = null;
    document.removeEventListener('pointerdown', away, true);
    document.removeEventListener('keydown', esckey, true);
    removeEventListener('scroll', moved, true);
    removeEventListener('resize', place);
    el.remove();
    onClose?.();
  }
  return (open = self);
}

/** Dropdown menu. Items: { label, icon, href, target, act, danger, note } | '-' | raw html. */
export function menu(anchor, items, opts = {}) {
  if (open?.anchor === anchor) return closePopup();
  const p = popup(anchor, html`<div class="menu" role="menu">${items.filter(Boolean).map((i, n) => i === '-' ? raw('<hr>') : i.s !== undefined ? i
    : i.href ? html`<a role="menuitem" href="${i.href}" ${raw(i.target ? 'target="_blank"' : '')}>${i.icon ? ic(i.icon) : ''}<span>${i.label}</span></a>`
      : html`<button type="button" role="menuitem" data-n="${n}" class="${i.danger ? 'danger' : ''}">${i.icon ? ic(i.icon) : ''}<span>${i.label}</span></button>`)}</div>`,
  { align: 'end', ...opts, onClose: () => { anchor.setAttribute('aria-expanded', 'false'); opts.onClose?.(); } });
  p.anchor = anchor;
  anchor.setAttribute('aria-expanded', 'true');
  const list = items.filter(Boolean), els = $$('[role=menuitem]', p.el);
  on(p.el, 'click', '[role=menuitem]', (e, b) => { const it = list[+b.dataset.n]; p.close(); if (b.dataset.n !== undefined) { anchor.focus?.({ preventScroll: true }); it.act?.(); } });
  p.el.addEventListener('keydown', (e) => {
    const d = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (!d) return;
    e.preventDefault(); els[(els.indexOf(document.activeElement) + d + els.length) % els.length].focus();
  });
  els[0]?.focus({ preventScroll: true });
  return p;
}

// Shared list behaviour for select and combobox popups.
const optionList = (items, active) => html`<div class="opts" role="listbox" id="opts">${items.length ? items.map((o, i) => html`<div class="opt ${i === active ? 'at' : ''} ${o.cls || ''}" role="option" id="opt-${i}" data-i="${i}" aria-selected="${!!o.on}"><span>${o.label}</span>${o.note ? html`<small>${o.note}</small>` : ''}${o.on ? ic('check') : ''}</div>`) : html`<div class="none">Nothing matches</div>`}</div>`;
const markActive = (el, i) => $$('.opt', el).forEach((o, n) => { o.classList.toggle('at', n === i); if (n === i) o.scrollIntoView({ block: 'nearest' }); });
/** Focus stays on the control while the arrows move through the list, so tell screen readers which option is current. */
const pointAt = (ctl, i, isOpen = true) => {
  ctl.setAttribute('aria-expanded', isOpen);
  if (isOpen) ctl.setAttribute('aria-controls', 'opts'); else ctl.removeAttribute('aria-controls');
  if (isOpen && i >= 0) ctl.setAttribute('aria-activedescendant', `opt-${i}`); else ctl.removeAttribute('aria-activedescendant');
};

// ---------------------------------------------------------------- select
/** Replace a native <select> with a styled one. The native element keeps the value, so forms work unchanged. */
function mountSelect(sel) {
  sel.dataset.on = ''; sel.hidden = true;
  const btn = document.createElement('button');
  btn.type = 'button'; btn.className = 'select ' + sel.className; btn.style.cssText = sel.style.cssText;
  btn.setAttribute('role', 'combobox'); btn.setAttribute('aria-haspopup', 'listbox'); btn.setAttribute('aria-expanded', 'false');
  const label = sel.closest('.field')?.querySelector('.lbl')?.textContent || sel.getAttribute('aria-label') || '';
  sel.before(btn);
  const paint = () => { const t = sel.selectedOptions[0]?.textContent || ''; btn.innerHTML = String(html`<span>${t}</span>${ic('updown')}`); btn.setAttribute('aria-label', label ? `${label}: ${t}` : t); };
  paint();
  sel.addEventListener('change', paint);
  new MutationObserver(paint).observe(sel, { childList: true });
  let p = null, items = [], at = 0, typed = '', typedAt = 0, ctl = btn;
  const choose = (i) => { const o = items[i]; if (!o) return; p.close(); btn.focus(); if (sel.value !== o.v) { sel.value = o.v; sel.dispatchEvent(new Event('change', { bubbles: true })); } };
  const show = () => {
    const all = [...sel.options].filter((o) => !o.hidden && !(sel.dataset.placeholder !== undefined && o.value === '')).map((o) => ({ v: o.value, label: o.textContent, note: o.dataset.note, on: o.selected }));
    const search = all.length > 9;
    items = all; at = Math.max(0, all.findIndex((o) => o.on));
    p = popup(btn, html`${search ? html`<div class="find">${ic('search')}<input type="text" role="combobox" aria-autocomplete="list" placeholder="Search" aria-label="Search"></div>` : ''}<div data-list>${optionList(items, at)}</div>`,
      { match: true, cls: 'list', align: sel.dataset.align || 'start', onClose: () => { p = null; pointAt(btn, -1, false); } });
    on(p.el, 'click', '.opt', (e, o) => choose(+o.dataset.i));
    on(p.el, 'mousemove', '.opt', (e, o) => { if (at !== +o.dataset.i) { at = +o.dataset.i; $$('.opt', p.el).forEach((x, n) => x.classList.toggle('at', n === at)); pointAt(ctl, at); } });
    const q = $('.find input', p.el); ctl = q || btn;
    if (q) {
      q.focus();
      q.oninput = () => { const n = q.value.toLowerCase(); items = all.filter((o) => (o.label + ' ' + (o.note || '')).toLowerCase().includes(n)); at = 0; $('[data-list]', p.el).innerHTML = String(optionList(items, 0)); pointAt(q, items.length ? 0 : -1); p.place(); };
      q.onkeydown = key;
    }
    pointAt(btn, at); mark();
  };
  const mark = () => { markActive(p.el, at); pointAt(ctl, items.length ? at : -1); };
  const key = (e) => {
    if (!p) { if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) { e.preventDefault(); show(); } return; }
    const move = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
    if (move !== undefined) { e.preventDefault(); at = Math.max(0, Math.min(items.length - 1, move)); mark(); }
    else if (e.key === 'Enter' || (e.key === ' ' && e.target === btn)) { e.preventDefault(); choose(at); }
    else if (e.key === 'Tab') p.close();
    else if (e.key.length === 1 && e.target === btn) {
      typed = Date.now() - typedAt > 700 ? e.key : typed + e.key; typedAt = Date.now();
      const i = items.findIndex((o) => o.label.toLowerCase().startsWith(typed.toLowerCase()));
      if (i >= 0) { at = i; mark(); }
    }
  };
  btn.addEventListener('click', () => (p ? p.close() : show()));
  btn.addEventListener('keydown', key);
}

// ---------------------------------------------------------------- combobox (pick an existing value or type a new one)
/** Suggestion sources by name: () => [{ v, note }]. With `many`, the field holds a list with commas: picking adds to it or takes out again. */
export const combos = {};
export const combo = (source, attrs, { clear = '', many = false } = {}) => html`<div class="combo"><input type="text" ${raw(attrs)} data-combo="${source}" ${raw(many ? 'data-many' : '')} data-clear="${clear}" role="combobox" aria-autocomplete="list" aria-expanded="false" autocomplete="off">${ic('updown')}</div>`;

function mountCombo(inp) {
  inp.dataset.on = '';
  let p = null, items = [], at = -1, typing = false;
  const many = inp.dataset.many !== undefined, parts = () => inp.value.split(',').map((x) => x.trim()).filter(Boolean);
  const buildMany = (filter) => {
    const all = combos[inp.dataset.combo]?.() || [], has = parts(), n = filter ? inp.value.split(',').pop().trim().toLowerCase() : '';
    typing = !!n;
    items = all.filter((o) => !n || o.v.toLowerCase().startsWith(n) || o.note.toLowerCase().includes(n)).map((o) => ({ v: o.v, label: o.v, note: o.note, on: has.includes(o.v) }));
    at = -1; // what was typed counts, so Enter only picks what the arrows chose
  };
  const build = (filter) => {
    const cur = inp.value.trim(), n = filter ? cur.toLowerCase() : '';
    const all = (combos[inp.dataset.combo]?.() || []);
    items = all.filter((o) => o.v.toLowerCase().includes(n)).map((o) => ({ v: o.v, label: o.v, note: o.note, on: o.v === cur }));
    if (cur && !all.some((o) => o.v.toLowerCase() === cur.toLowerCase())) items.push({ v: cur, label: html`Create “${cur}”`, cls: 'new' });
    if (cur && inp.dataset.clear && !filter) items.push({ v: '', label: inp.dataset.clear, cls: 'clear' });
    at = filter ? 0 : items.findIndex((o) => o.on);
  };
  const paint = () => { if (!items.length) return p?.close(); if (!p) return; p.el.innerHTML = String(optionList(items, at)); pointAt(inp, at); p.place(); };
  const show = (filter) => {
    (many ? buildMany : build)(filter);
    if (!items.length) return p?.close();
    if (!p) {
      p = popup(inp, '', { match: true, cls: 'list', onClose: () => { p = null; pointAt(inp, -1, false); } });
      p.el.addEventListener('pointerdown', (e) => e.preventDefault()); // keep focus in the field
      on(p.el, 'click', '.opt', (e, o) => choose(+o.dataset.i));
    }
    paint();
  };
  const chooseMany = (i) => {
    const o = items[i]; if (!o) return;
    const has = parts(); if (typing) has.pop();
    inp.value = (has.includes(o.v) ? has.filter((x) => x !== o.v) : [...has, o.v]).join(', ');
    inp.dispatchEvent(new Event('input', { bubbles: true })); inp.dispatchEvent(new Event('change', { bubbles: true }));
    inp.setSelectionRange(inp.value.length, inp.value.length); show(false); at = items.findIndex((x) => x.v === o.v); markActive(p.el, at); pointAt(inp, at);
  };
  const choose = (i) => { if (many) return chooseMany(i); const o = items[i]; if (!o) return; inp.value = o.v; p?.close(); inp.dispatchEvent(new Event('input', { bubbles: true })); p?.close(); inp.dispatchEvent(new Event('change', { bubbles: true })); };
  inp.addEventListener('click', () => { if (!p) show(false); });
  inp.addEventListener('input', (e) => { if (e.isTrusted) show(true); });
  inp.addEventListener('blur', () => p?.close());
  inp.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault(); if (!p) return show(false);
      at = at < 0 ? (e.key === 'ArrowDown' ? 0 : items.length - 1) : (at + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length; markActive(p.el, at); pointAt(inp, at);
    } else if (e.key === 'Enter' && p) { e.preventDefault(); at >= 0 ? choose(at) : p.close(); }
  });
}

// ---------------------------------------------------------------- highlighting
const lexer = (rules) => {
  const re = new RegExp(rules.map(([r]) => `(${r})`).join('|'), 'gm');
  return (code) => {
    let out = '', last = 0;
    for (const m of code.matchAll(re)) {
      const k = m.slice(1).findIndex((x) => x !== undefined);
      out += esc(code.slice(last, m.index)) + `<span class="c-${rules[k][1]}">${esc(m[0])}</span>`;
      last = m.index + m[0].length;
    }
    return out + esc(code.slice(last));
  };
};
const STR = '"(?:\\\\.|[^"\\\\\\n])*"';
const LEX = {
  json: lexer([[`${STR}(?=\\s*:)`, 'key'], [STR, 'str'], ['-?\\b\\d+(?:\\.\\d+)?(?:[eE][+-]?\\d+)?\\b', 'num'], ['\\b(?:true|false|null)\\b', 'kw'], ['[{}\\[\\],:]', 'pun']]),
  headers: lexer([['^[!#$%&\'*+.^_`|~0-9A-Za-z-]+(?=\\s*:)', 'key'], ['(?<=:[^\\n]*)\\b(?:Bearer|Basic|Token)\\b', 'kw'], ['(?<=^[^:\\n]+:).+$', 'str'], ['(?<=^[^:\\n]+):', 'pun']]),
  bash: lexer([['(?<=^|\\s)#.*$', 'com'], ["'[^']*'|\"(?:\\\\.|[^\"\\\\])*\"", 'str'], ['^(?:curl|claude|docker|nadi|npx)\\b', 'kw'], ['(?<=\\s)--?[A-Za-z][\\w-]*', 'key'], ['https?://[^\\s"\']+', 'num'], ['\\\\$', 'pun']]),
  http: lexer([['^(?:GET|POST|PUT|DELETE)\\b', 'kw'], ['<[^>]+>', 'num'], ['\\?.*$', 'key']]),
  xml: lexer([['<!--[\\s\\S]*?-->', 'com'], ['</?[\\w:.-]+|/?>', 'key'], ['"[^"]*"', 'str']]),
  text: (c) => esc(c),
};
export const highlight = (code, lang) => (LEX[lang] || LEX.text)(code);

/** Read-only snippet: always on a dark surface, highlighted, with a copy button. */
export const codeBlock = (code, lang = 'bash', { title = '', copyText = code } = {}) => html`<figure class="code"><figcaption><span>${title}</span><button type="button" class="cp" data-cp="${copyText}">${ic('copy')}Copy</button></figcaption><pre tabindex="0"><code>${raw(highlight(code, lang))}</code></pre></figure>`;
document.addEventListener('click', (e) => { const b = e.target.closest('[data-cp]'); if (b) copy(b.dataset.cp); });

// ---------------------------------------------------------------- code editor
/** `{{placeholders}}` become numbers while the JSON around them is checked or formatted. */
const HOLE = /\{\{\s*[\w.]+\s*\}\}/g;
const unhole = (s) => s.replace(HOLE, '0');
function formatWithHoles(src) {
  const kept = [];
  const out = formatJson(src.replace(HOLE, (h) => `77${1e9 + kept.push(h) - 1}77`));
  return out.replace(/77(1\d{9})77/g, (all, n) => kept[n - 1e9] ?? all);
}
/** Re-indent JSON without re-encoding it, so big numbers and escapes survive exactly as typed. */
export function formatJson(src) {
  JSON.parse(src);
  const t = src.match(/"(?:\\.|[^"\\])*"|[{}[\],:]|[^\s{}[\],:"]+/g) || [];
  let out = '', d = 0;
  const nl = () => '\n' + '  '.repeat(d);
  t.forEach((x, i) => {
    if (x === '{' || x === '[') { const empty = t[i + 1] === '}' || t[i + 1] === ']'; out += x; if (!empty) { d++; out += nl(); } }
    else if (x === '}' || x === ']') { if (t[i - 1] !== '{' && t[i - 1] !== '[') { d--; out += nl(); } out += x; }
    else if (x === ',') out += ',' + nl();
    else if (x === ':') out += ': ';
    else out += x;
  });
  return out;
}
/** One `Name: value` per line. Also accepts a pasted JSON object. */
export function formatHeaders(src) {
  if (src.trim().startsWith('{')) return Object.entries(JSON.parse(src)).map(([k, v]) => `${k}: ${v}`).join('\n');
  return src.split('\n').map((l) => l.trim()).filter(Boolean).map((l) => { const i = l.indexOf(':'); return i < 1 ? l : `${l.slice(0, i).trim()}: ${l.slice(i + 1).trim()}`; }).join('\n');
}
const detect = (s) => { const c = s.trimStart()[0]; return /^\s*\{\{/.test(s) ? 'text' : c === '{' || c === '[' ? 'json' : c === '<' ? 'xml' : 'text'; };
const LANG = { json: 'JSON', xml: 'XML', text: 'Plain text', headers: 'One per line' };
function check(src, lang) {
  if (!src.trim()) return null;
  if (lang === 'json') {
    src = unhole(src);
    try { JSON.parse(src); return { ok: true, msg: 'Valid JSON' }; } catch (e) {
      const pos = /position (\d+)/.exec(e.message), line = /line (\d+)/.exec(e.message)?.[1] || (pos ? src.slice(0, +pos[1]).split('\n').length : src.split('\n').length);
      return { ok: false, line: +line, msg: `Invalid JSON on line ${line}` };
    }
  }
  if (lang === 'headers') {
    if (src.trim().startsWith('{')) { try { JSON.parse(src); return { ok: true, msg: 'Press Format to convert from JSON' }; } catch { return { ok: false, line: 1, msg: 'Use one “Name: value” per line' }; } }
    const lines = src.split('\n'), bad = lines.findIndex((l) => l.trim() && !/^\s*[!#$%&'*+.^_`|~0-9A-Za-z-]+\s*:/.test(l));
    if (bad >= 0) return { ok: false, line: bad + 1, msg: `Line ${bad + 1} needs “Name: value”` };
    const n = lines.filter((l) => l.trim()).length; return { ok: true, msg: `${n} header${n === 1 ? '' : 's'}` };
  }
  return null;
}
export const codeEditor = (name, value, { lang = 'auto', placeholder = '', label = '' } = {}) => html`<div class="ced" data-ced="${lang}"><div class="ced-h"><span class="ced-l"></span><span class="ced-m" role="status"></span><button type="button" data-fmt>Format</button></div>
  <div class="ced-b"><div class="ced-n" aria-hidden="true"></div><div class="ced-c"><pre aria-hidden="true"></pre><textarea name="${name}" aria-label="${label}" placeholder="${placeholder}" spellcheck="false" autocapitalize="off" autocomplete="off" wrap="off">
${value}</textarea></div></div></div>`;

function mountCode(el) {
  el.dataset.on = '';
  const ta = $('textarea', el), pre = $('pre', el), nums = $('.ced-n', el), msg = $('.ced-m', el), fmt = $('[data-fmt]', el);
  const lang = () => (el.dataset.ced === 'auto' ? detect(ta.value) : el.dataset.ced);
  const paint = () => {
    const l = lang(), v = ta.value, c = check(v, l);
    pre.innerHTML = highlight(v, l) + '\n';
    const rows = Math.max(v.split('\n').length, (ta.placeholder || '').split('\n').length);
    nums.innerHTML = Array.from({ length: rows }, (_, i) => `<i class="${c && !c.ok && c.line === i + 1 ? 'bad' : ''}">${i + 1}</i>`).join('');
    $('.ced-l', el).textContent = v.trim() || l === 'headers' ? LANG[l] : 'JSON, XML or text';
    msg.textContent = c?.msg || ''; msg.className = 'ced-m ' + (c ? (c.ok ? 'ok' : 'bad') : '');
    fmt.hidden = !(l === 'json' || l === 'headers') || !v.trim();
  };
  // execCommand keeps the browser's own undo history.
  const insert = (text) => { if (!document.execCommand('insertText', false, text)) { ta.setRangeText(text, ta.selectionStart, ta.selectionEnd, 'end'); paint(); } };
  ta.addEventListener('input', paint);
  ta.addEventListener('change', paint);
  let leave = false;
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { // Esc, then Tab moves on. In a dialog the first Esc must not close it.
      if (!leave && ta.closest('dialog')) e.preventDefault();
      leave = true; return;
    }
    if (e.key === 'Tab' && !e.shiftKey && !leave) { e.preventDefault(); insert('  '); }
    else if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey) {
      const before = ta.value.slice(0, ta.selectionStart).split('\n').pop(), pad = /^\s*/.exec(before)[0];
      const opens = /[{[]\s*$/.test(before), closes = /^\s*[}\]]/.test(ta.value.slice(ta.selectionEnd));
      if (pad || opens) { e.preventDefault(); insert('\n' + pad + (opens ? '  ' : '')); if (opens && closes) { const p = ta.selectionStart; insert('\n' + pad); ta.setSelectionRange(p, p); } }
    }
    leave = false;
  });
  fmt.addEventListener('click', () => {
    let v; try { v = lang() === 'headers' ? formatHeaders(ta.value) : formatWithHoles(ta.value); } catch { return toast(check(ta.value, lang())?.msg || 'Could not format this', 'err'); }
    if (v === ta.value) return;
    ta.focus(); ta.select(); insert(v); ta.setSelectionRange(0, 0);
  });
  paint();
}

// ---------------------------------------------------------------- enhance anything that gets added to the page
function enhance(root) {
  const each = (s, fn) => { if (root.matches?.(s)) fn(root); $$(s, root).forEach(fn); };
  each('select:not([data-on])', mountSelect);
  each('input[data-combo]:not([data-on])', mountCombo);
  each('[data-ced]:not([data-on])', mountCode);
}
new MutationObserver((list) => { for (const m of list) for (const n of m.addedNodes) if (n.nodeType === 1 && n.isConnected) enhance(n); }).observe(document.documentElement, { childList: true, subtree: true });
