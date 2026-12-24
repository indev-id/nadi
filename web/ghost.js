// Empty states: a faint outline of what the page will hold, with what to do next on top of it.
import { html, raw, ic } from './lib.js';

const times = (n, fn) => Array.from({ length: n }, (_, i) => fn(i));
const g = (w, h = 9) => raw(`<i class="g" style="width:${typeof w === 'number' ? `${w}px` : w};height:${h}px"></i>`);
const dot = raw('<i class="g dot"></i>');
// Uneven widths, so the lines read as names rather than as a grid.
const W = [168, 124, 196, 142, 110, 180, 136, 158];
const lines = (i) => html`<div class="g2">${g(W[i % 8])}${g(Math.round(W[(i + 3) % 8] * 0.68), 7)}</div>`;
const beats = (seed) => html`<div class="pulse">${times(40, (i) => raw(`<i style="height:${Math.round(38 + 26 * Math.sin((i + seed * 7) * 0.9) + 18 * Math.sin((i + seed) * 0.37))}%"></i>`))}</div>`;

const row = (i) => html`<div class="mgrid mrow">${dot}${lines(i)}<span class="c-p">${beats(i)}</span><span class="v c-u">${g(48)}</span><span class="v">${g(42)}</span><span></span></div>`;
const group = (i) => html`<div class="mgrid mgrp-h"><span></span>${g(W[i] - 30, 10)}<span class="c-p">${g(74)}</span><span class="v c-u">${g(48)}</span><span class="v">${g(42)}</span><span></span></div>`;
const day = (i) => html`<div class="dgrp">${g(W[i] - 40, 10)}${g(58, 7)}</div>`;
const item = (i) => html`<div class="irow">${dot}<div class="g2">${g(W[i % 8] + 60, 10)}<div class="g-r">${g(64, 7)}${g(52, 7)}${g(96, 7)}</div></div><div class="g2 end">${g(84)}${g(64, 7)}</div></div>`;
const events = (n) => html`<div class="events">${times(n, (i) => html`<div class="g-e">${dot}${lines(i + n)}${g(34, 7)}</div>`)}</div>`;
const table = (cols, n, pic) => html`<table class="table"><thead><tr>${times(cols, (c) => html`<th>${g(c ? 52 : 64, 7)}</th>`)}</tr></thead><tbody>
  ${times(n, (i) => html`<tr>${times(cols, (c) => html`<td>${c ? g(c === cols - 1 ? 58 : 40 + ((i + c) % 3) * 14) : pic ? html`<div class="g-r">${raw(`<i class="g pic ${pic}"></i>`)}${lines(i)}</div>` : lines(i)}</td>`)}</tr>`)}</tbody></table>`;

const LAYOUTS = {
  monitors: () => html`<div class="mgrid mcols"><span></span><span></span><span class="c-p">${g(74, 7)}</span><span class="c-u">${g(62, 7)}</span><span>${g(52, 7)}</span><span></span></div>${group(0)}${times(3, row)}${group(3)}${times(3, (i) => row(i + 3))}`,
  dashboard: () => html`<div class="g-top">${raw('<i class="g pic lg"></i>')}<div class="g2">${g(220, 13)}${g(160)}</div></div><div class="g-pad">${g('100%', 12)}</div>
    <dl class="facts">${times(5, (i) => html`<div class="g2">${g(76, 7)}${g(62, 14)}${g(54, 7)}</div>`)}</dl>
    <div class="cols even">${times(2, (i) => html`<div><div class="g-h">${g(118, 10)}</div>${events(4)}</div>`)}</div>
    <div class="cols even">${times(2, (i) => html`<div><div class="g-h">${g(96 + i * 30, 10)}</div>${beats(i + 2)}</div>`)}</div>`,
  list: () => html`${day(2)}${times(2, item)}${day(5)}${times(3, (i) => item(i + 2))}`,
  pages: () => table(5, 5),
  channels: () => table(4, 3, 'sq'),
  teams: () => table(4, 3, 'sq'),
  tokens: () => table(5, 3),
  people: () => table(4, 3),
  log: () => table(4, 4),
  events: () => events(3),
  bars: () => html`<div class="g2 text wide">${[92, 70, 54, 38].map((w, i) => html`${g(W[i] - 20)}${g(`${w}%`, 6)}`)}</div>`,
  picks: () => html`${times(3, (i) => html`<div class="pg-item">${dot}${g(W[i])}<span></span>${g(120, 26)}</div>`)}`,
  text: () => html`<div class="g2 text">${g('92%')}${g('100%')}${g('68%')}</div><div class="g2 text">${g('96%')}${g('54%')}</div>`,
};

/**
 * An empty page or section. `layout` names the outline, `title` and `text` say what goes here, `act` is the button to add the first one.
 * `slim` is for a section inside a page that has other content.
 */
export const blank = (layout, { icon = '', title = '', text = '', act = '', slim = false }) => html`<div class="blank ${slim ? 'slim' : ''}">
  <div class="ghost" aria-hidden="true">${LAYOUTS[layout]()}</div>
  <div class="empty">${icon ? html`<span class="glyph">${ic(icon)}</span>` : ''}${title ? html`<h3>${title}</h3>` : ''}${text ? html`<p>${text}</p>` : ''}${act ? html`<div class="acts">${act}</div>` : ''}</div></div>`;
