// The design of the desktop on a web page: letters that lie exactly on the dots of the screen, so that nothing is blurred,
// square edges, and buttons and fields like those of the desktop. What a page does stays as it is.
// FONTS: [kind, height, woff2]; PIXEL: the desktop's own letters, nine dots high; UNIT: so many dots of the screen are one
// of the desktop's; APP: the page is a program here, and has the desktop's own letters everywhere; TURN: light pages are made dark
(() => {
  if (window.__deskDots) window.__deskDots.off();
  if (innerWidth < 160 && window.top !== window) return;
  const fonts = FONTS, unit = UNIT, app = APP, turn = TURN, css = CSS, known = new Set(), A = 'desk-d', B = 'desk-b', T = 'desk-t';
  const bytes = t => Uint8Array.from(atob(t), c => c.charCodeAt(0));
  const need = k => {
    if (known.has(k)) return;
    known.add(k);
    const [kind, px] = k.split('-'), f = kind === '3' ? [3, 9, PIXEL] : fonts.find(f => f[0] == kind && f[1] == px);
    try { const face = new FontFace('desk' + (kind === '3' ? 3 : k), bytes(f[2])); document.fonts.add(face); face.load() } catch { }
  };
  const heights = [0, 1, 2].map(k => fonts.filter(f => f[0] === k).map(f => f[1]));
  const nearest = (all, v) => all.reduce((a, b) => Math.abs(b - v) < Math.abs(a - v) ? b : a);
  const sheet = new CSSStyleSheet();
  // the rules say how large a font is in the page's own measure, and that depends on how large it is shown
  let zoom = 0;
  const rules = () => {
    zoom = devicePixelRatio;
    const one = (k, px, more) => `[${A}="${k}"]{font-family:${more},"Noto Color Emoji","Apple Color Emoji","Noto Sans",sans-serif!important;font-size:${px / zoom}px!important;font-weight:400!important;font-style:normal!important;font-stretch:normal!important;letter-spacing:0!important;word-spacing:0!important;font-feature-settings:normal!important;font-variation-settings:normal!important;text-shadow:none!important;-moz-osx-font-smoothing:grayscale;-webkit-font-smoothing:none}`;
    // while letters are measured nothing may be on its way from one size to another
    let t = `:root{--dot:${unit / zoom}px}:root[desk-m] *{transition:none!important}` + css.replaceAll('1dot', 'var(--dot)');
    for (const [kind, px] of fonts) for (const by of kind < 2 && px > 12 ? [1, 2] : [1]) t += one(`${kind}-${px * by}`, px * by, `"desk${kind}-${px}"`);
    for (let k = 1; k < 13; k++) t += one(`3-${k}`, 9 * k, '"desk3"');
    sheet.replaceSync(t);
  };
  const ICON = /icon|symbol|awesome|glyph|material|fontello|codicon|dingbat|emoji/i, MONO = /mono|courier|consol|menlo|code/i, FIELD = 'input,textarea,select';
  const plain = e => /^(text|search|email|url|tel|password|number|)$/.test(e.getAttribute('type') || '');
  let done = new WeakSet(), some = new Set();
  // first everything is measured, then everything is written: the page is laid out once, not once for each letter
  const choose = e => {
    const s = getComputedStyle(e), px = parseFloat(s.fontSize) * zoom, family = s.fontFamily;
    if (!px || ICON.test(family.split(',')[0])) return null;
    const heavy = +s.fontWeight >= 600;
    if (app) return px / zoom < 12.6 ? `0-${nearest(heights[0], px)}` : `3-${Math.max(unit, Math.round(px / 13))}`;
    if (MONO.test(family.split(',')[0]) && px < 21) return `2-${nearest(heights[2], px)}`;
    if (px > 30 || px >= 19 && e.closest('h1,h2,h3')) return `3-${Math.max(2, Math.round(px / 10.5))}`;
    const kind = heavy ? 1 : 0, all = heights[kind].concat(heights[kind].filter(h => h > 12).map(h => h * 2));
    return `${kind}-${nearest(all, px)}`;
  };
  const button = e => {
    const r = e.getBoundingClientRect();
    if (r.width < 24 || r.height < 16 || r.height > 90) return null;
    const s = getComputedStyle(e), c = (s.backgroundColor.match(/[\d.]+/g) || []).map(Number);
    const filled = c.length > 2 && !(c[3] < .3), lined = parseFloat(s.borderTopWidth) > 0 && parseFloat(s.borderLeftWidth) > 0 && s.borderTopStyle !== 'none';
    if (!filled && !lined) return null;
    return filled && Math.max(c[0], c[1], c[2]) - Math.min(c[0], c[1], c[2]) > 60 || filled && !turn && c[0] * .3 + c[1] * .59 + c[2] * .11 < 90 ? 'main' : 'yes';
  };
  const wait = new Set();
  const gather = root => {
    if (root.nodeType === 3) { if (root.parentElement) take(root.parentElement, root); return }
    if (root.nodeType !== 1 && root.nodeType !== 11) return;
    const w = document.createTreeWalker(root, 5);
    for (let n = root.nodeType === 1 ? root : w.nextNode(); n; n = w.nextNode()) {
      if (n.nodeType === 3) { take(n.parentElement, n); continue }
      if (n.matches(FIELD) || !app && n.matches('button,[role=button]')) put(n);
      if (n.shadowRoot && !shades.has(n.shadowRoot)) shade(n.shadowRoot);
    }
  };
  const SKIP = /^(SCRIPT|STYLE|NOSCRIPT|TITLE|TEXT|TSPAN)$/i;
  const take = (e, n) => { if (e && !SKIP.test(e.tagName) && /[A-Za-z0-9\u00c0-\u024f]/.test(n.data)) put(e) };
  const put = e => { if (!done.has(e)) { done.add(e); wait.add(e); ask() } };
  let asked = 0, many = true;
  const ask = () => { if (!asked) asked = setTimeout(work, 12) };
  let held = [];
  const write = l => {
    for (const [e, k, b] of l) {
      if (k) {
        const [kind, px] = k.split('-');
        need(kind === '3' ? '3-9' : +px > 24 || !heights[kind].includes(+px) ? `${kind}-${px / 2}` : k);
      }
      for (const [n, v] of [[A, k], [B, b]]) if (v) { if (e.getAttribute(n) !== v) e.setAttribute(n, v) } else if (e.hasAttribute(n)) e.removeAttribute(n);
      if (k || b) some.add(new WeakRef(e));
    }
  };
  // each time something is written the whole page is laid out anew: so what can be seen is dressed in one go, and then
  // all the rest in another, after it was measured bit by bit
  const work = () => {
    asked = 0;
    if (!on) return;
    let now = [];
    if (many) {
      many = false;
      write(held); held = [];
      const far = [];
      for (const e of wait) { const r = e.getBoundingClientRect(); (r.bottom > -300 && r.top < innerHeight + 600 ? now : far).push(e) }
      wait.clear(); for (const e of far) wait.add(e);
    }
    const seen = now.length > 0;
    for (const e of wait) { if (now.length >= 500) break; now.push(e); wait.delete(e) }
    // those that were dressed before are measured as the page made them, and have it back before anyone sees it
    const old = now.map(e => [e, e.getAttribute(A), e.getAttribute(B)]).filter(o => o[1] || o[2]);
    const top = document.documentElement;
    if (old.length) top.setAttribute('desk-m', '');
    for (const [e] of old) { e.removeAttribute(A); e.removeAttribute(B) }
    getComputedStyle(top).fontSize;
    const t = performance.now(), todo = [];
    now.forEach((e, i) => {
      if (!e.isConnected) return;
      if (i > 50 && performance.now() - t > (seen ? 120 : 25)) { wait.add(e); return }
      const typed = e.matches(FIELD) && plain(e) && e.tagName !== 'SELECT';
      let b = app ? null : e.matches('button,[role=button],input[type=submit],input[type=button]') ? button(e) : null;
      if (!b && !app && typed && e.getBoundingClientRect().width > 40) b = 'field';
      todo.push([e, e.matches('input') && !e.value && !e.placeholder && !plain(e) ? null : choose(e), b]);
    });
    for (const [e, a, b] of old) { if (a) e.setAttribute(A, a); if (b) e.setAttribute(B, b) }
    if (seen || !wait.size && todo.length + held.length < 300) write(todo); else held.push(...todo);
    if (old.length) { getComputedStyle(old[0][0]).fontSize; top.removeAttribute('desk-m') }
    if (!wait.size) { write(held); held = [] }
    if (wait.size) ask();
  };
  const moved = () => { if (wait.size || held.length) { many = true; ask() } };
  const WATCH = { childList: true, subtree: true };
  let sheets = -1, late = 0;
  const see = new MutationObserver(l => {
    for (const m of l) for (const n of m.addedNodes) gather(n);
    const n = document.styleSheets.length;
    if (n !== sheets) { sheets = n; clearTimeout(late); late = setTimeout(again, 350) }
  });
  const shades = new Set();
  const shade = r => { shades.add(r); try { r.adoptedStyleSheets = [...r.adoptedStyleSheets, sheet] } catch { } see.observe(r, WATCH); gather(r) };
  const clear = () => { for (const r of some) { const e = r.deref(); if (e) { e.removeAttribute(A); e.removeAttribute(B) } } some = new Set(); done = new WeakSet(); wait.clear(); held = [] };
  const again = () => { if (!on) return; done = new WeakSet(); some = new Set(); wait.clear(); held = []; many = true; rules(); tone(); gather(document.body); for (const s of shades) gather(s) };
  const light = e => { const c = (getComputedStyle(e).backgroundColor.match(/[\d.]+/g) || []).map(Number); return c.length < 3 || c[3] < .5 ? -1 : c[0] * .3 + c[1] * .59 + c[2] * .11 };
  // a page that is light is turned to dark afterwards, a dark one on a light desktop stays dark: each gets what ends in our tones
  const tone = () => { let l = light(document.body); if (l < 0) l = light(document.documentElement); document.documentElement.setAttribute(T, l >= 0 && l < 110 ? 'dark' : 'light') };
  let on = true;
  const size = () => { if (devicePixelRatio !== zoom) again(); else { clearTimeout(late); late = setTimeout(again, 400) } };
  const begin = () => {
    if (!document.body || !on) return;
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    sheets = document.styleSheets.length;
    rules(); tone(); gather(document.body); see.observe(document.documentElement, WATCH);
    if (document.readyState !== 'complete') addEventListener('load', again, { once: true });
    addEventListener('resize', size);
    addEventListener('scroll', moved, { capture: true, passive: true });
  };
  window.__deskDots = { off() { on = false; see.disconnect(); clearTimeout(late); removeEventListener('resize', size); removeEventListener('scroll', moved, { capture: true }); clear(); document.documentElement.removeAttribute(T); document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== sheet); window.__deskDots = null } };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', begin, { once: true }); else begin();
})();
