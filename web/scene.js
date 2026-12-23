// nadi dashboard: the moving picture next to the sign-in form. Sample data only, it never reads anything real.
import { html, raw, $, $$, ic } from './lib.js';

const ROWS = [
  { name: 'Website', note: 'HTTP, every 30s', base: 84 },
  { name: 'Public API', note: 'HTTP, every 30s', base: 46 },
  { name: 'Checkout', note: 'HTTP, every 30s', base: 132 },
  { name: 'Database', note: 'TCP, every 60s', base: 9 },
];
const BARS = 26, POINTS = 34, TICK = 1000;
// One loop of the story, in ticks: calm, a failed check, an outage, recovery.
const LOOP = 24, SLOW = 8, DOWN = 9, BACK = 16;
const stateAt = (t) => (t === SLOW ? 'pending' : t >= DOWN && t < BACK ? 'down' : 'up');
const NOTES = {
  up: ['check', 'up', 'All monitors are up', 'Last check just now'],
  down: ['alert', 'down', 'Checkout is down', 'HTTP 503. Sent to #incidents'],
  back: ['check', 'up', 'Checkout is back up', 'It was down for 3m 12s'],
};
const near = (base) => Math.round(base * (0.8 + Math.random() * 0.45));
const bar = (state, ms, base) => raw(`<i class="${state === 'up' ? '' : state}" style="height:${state === 'up' ? Math.round(24 + 46 * (ms / (base * 1.25))) : 100}%"></i>`);

export const sceneHtml = () => html`<div class="stage">
  <div class="note-slot"></div>
  <div class="sc-card"><div class="sc-h"><b>Production</b><span data-sum></span></div>
    ${ROWS.map((r) => html`<div class="sc-row"><span class="dot up"></span><div><b>${r.name}</b><small>${r.note}</small></div><div class="sc-bars">${Array.from({ length: BARS }, () => bar('up', near(r.base), r.base))}</div><em>${r.base} ms</em></div>`)}</div>
  <div class="sc-pair">
    <div class="sc-card"><div class="sc-h"><b>Response time</b><span data-ms></span></div><div class="sc-line"><svg viewBox="1 0 ${POINTS - 2} 40" preserveAspectRatio="none"><g><path class="ar"/><path class="ln"/></g></svg></div></div>
    <div class="sc-card"><div class="sc-h"><b>Uptime</b><span>30 days</span></div><div class="sc-up"><strong>99.98%</strong><div>${Array.from({ length: 30 }, (_, i) => raw(`<i class="${i === 11 ? 'pending' : ''}" style="animation-delay:${i * 35}ms"></i>`))}</div></div></div>
  </div></div>`;

export function playScene(root) {
  const rows = $$('.sc-row', root), slot = $('.note-slot', root), g = $('.sc-line g', root);
  const line = Array.from({ length: POINTS }, (_, i) => 22 + 7 * Math.sin(i / 3.1) + Math.random() * 5);
  let t = 0;
  const note = (k) => {
    const [icon, tone, title, text] = NOTES[k], old = $('.sc-note:not(.out)', slot);
    if (old) { old.classList.add('out'); setTimeout(() => old.remove(), 500); }
    slot.insertAdjacentHTML('beforeend', String(html`<div class="sc-note ${tone}"><span class="glyph">${ic(icon)}</span><div><b>${title}</b><small>${text}</small></div><time>now</time></div>`));
  };
  const draw = () => {
    const d = line.map((v, i) => `${i ? 'L' : 'M'}${i} ${(40 - v).toFixed(1)}`).join('');
    $('.ln', g).setAttribute('d', d); $('.ar', g).setAttribute('d', `${d}V40H0Z`);
    $('[data-ms]', root).textContent = `${Math.round(line.at(-1) * 3.4)} ms`;
  };
  const paintState = (k) => {
    const row = rows[2]; $('.dot', row).className = `dot live ${k}`; row.classList.toggle('bad', k === 'down');
    const sum = $('[data-sum]', root); sum.textContent = k === 'down' ? '1 of 4 down' : k === 'pending' ? 'Checking again' : 'All 4 up'; sum.className = k === 'up' ? '' : k === 'down' ? 'bad' : 'warn';
  };
  note('up'); draw(); paintState('up');
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  const step = () => {
    if (!root.isConnected) return clearInterval(timer);
    // Skip while nobody can see it.
    if (document.hidden || !root.offsetParent) return;
    t = (t + 1) % LOOP;
    const k = stateAt(t);
    rows.forEach((el, i) => setTimeout(() => {
      const s = i === 2 ? k : 'up', ms = near(ROWS[i].base), bars = $('.sc-bars', el);
      bars.firstElementChild.remove(); bars.insertAdjacentHTML('beforeend', String(bar(s, ms, ROWS[i].base)));
      $('em', el).textContent = s === 'down' ? 'Down' : s === 'pending' ? 'Timeout' : `${ms} ms`;
      if (i === 2) paintState(k);
    }, i * 130));
    if (t === DOWN) note('down'); if (t === BACK) note('back'); if (t === 0) note('up');
    line.shift(); line.push(Math.max(8, Math.min(35, line.at(-1) + (22 - line.at(-1)) * 0.25 + (Math.random() - 0.5) * 11)));
    draw();
    // The line has moved one point to the left: start one point to the right and glide back.
    g.animate([{ transform: 'translateX(1px)' }, { transform: 'none' }], { duration: TICK, easing: 'linear' });
  };
  const timer = setInterval(step, TICK);
}
