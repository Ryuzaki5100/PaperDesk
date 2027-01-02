// What only the chat knows: a message that has come or gone. When another talk is opened many come at once: that is none.
(() => {
  const l = window.__deskLayer;
  if (!l || l.news) return;
  // it knows a light and a dark look by one word, and does not ask the desktop
  const look = () => { const b = document.body; if (b && b.classList.contains('dark') !== l.dark) b.classList.toggle('dark', l.dark) };
  const begin = () => { look(); new MutationObserver(look).observe(document.body, { attributes: true, attributeFilter: ['class'] }) };
  if (document.body) begin(); else addEventListener('DOMContentLoaded', begin, { once: true });
  // what has no name in the page gets one, for the look: see chat.css
  const A = 'desk-c', mark = (e, k) => { if (e && e.getAttribute(A) !== k) e.setAttribute(A, k) };
  const filled = e => { const c = (getComputedStyle(e).backgroundColor.match(/[\d.]+/g) || []).map(Number); return c.length === 3 || c[3] > .4 };
  const say = m => {
    if (m.querySelector('[' + A + '=in],[' + A + '=out]')) return;
    // the sheet it is written on: the first thing in it that has a ground of its own
    let at = [m];
    for (let deep = 0; deep < 7 && at.length; deep++) {
      const next = [];
      for (const e of at) for (const c of e.children) { if (filled(c) && c.clientWidth > 40 && c.clientHeight > 18) return mark(c, m.matches('.message-out') ? 'out' : 'in'); next.push(c) }
      at = next;
    }
  };
  let soon = 0;
  const names = () => {
    soon = 0;
    document.querySelectorAll('.message-in,.message-out').forEach(say);
    document.querySelectorAll('#pane-side span[aria-label*="unread" i]').forEach(e => mark(e, 'new'));
    const find = document.querySelector('#side [contenteditable],#side input');
    for (let e = find, n = 0; e && n < 7; e = e.parentElement, n++) if (e.clientWidth > find.clientWidth + 20 && e.clientHeight > 26 && e.clientHeight < 64) { mark(e, 'field'); break }
    const main = document.querySelector('#main');
    if (main) for (const e of main.querySelectorAll(':scope>div,:scope>div>div')) if (/url/.test(getComputedStyle(e).backgroundImage)) mark(e, 'wall');
    for (const v of document.querySelectorAll('#side header svg,#app header svg')) { const r = v.getBoundingClientRect(); if (r.width > 70 && r.width > r.height * 3) mark(v.parentElement, 'word') }
  };
  const later = () => { if (!soon) soon = setTimeout(names, 60) };
  const watch = () => { new MutationObserver(later).observe(document.body, { childList: true, subtree: true }); later() };
  if (document.body) watch(); else addEventListener('DOMContentLoaded', watch, { once: true });
  let many = 0;
  l.news = (list, tell, move) => {
    const all = [];
    for (const m of list) for (const e of m.addedNodes) {
      if (e.nodeType !== 1) continue;
      if (e.matches('.message-in,.message-out')) all.push(e); else if (e.childElementCount < 30) all.push(...e.querySelectorAll('.message-in,.message-out'));
    }
    if (!all.length) return;
    const now = performance.now();
    if (all.length > 2) { many = now + 700; return }
    if (now < many) return;
    for (const e of all) {
      const mine = e.classList.contains('message-out');
      move(e, [{ translate: mine ? '24px 8px' : '-24px 8px', scale: .9 }, { translate: '0 -4px', scale: 1.03, offset: .65 }, { translate: '0 0', scale: 1 }], 260, 8);
      tell(mine ? 'sent' : 'came');
    }
  };
})();
