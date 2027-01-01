// What only the chat knows: a message that has come or gone. When another talk is opened many come at once: that is none.
(() => {
  const l = window.__deskLayer;
  if (!l || l.news) return;
  // it knows a light and a dark look by one word, and does not ask the desktop
  const look = () => { const b = document.body; if (b && b.classList.contains('dark') !== l.dark) b.classList.toggle('dark', l.dark) };
  const begin = () => { look(); new MutationObserver(look).observe(document.body, { attributes: true, attributeFilter: ['class'] }) };
  if (document.body) begin(); else addEventListener('DOMContentLoaded', begin, { once: true });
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
