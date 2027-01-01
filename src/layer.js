// What every page gets that is shown on the desktop: it answers the hand, moves a little, tells the desktop what happened
// (that makes the small sounds) and which link lies under the pointer. It changes nothing of what a page does, but for films on a small computer.
// SMALL: whether the computer is one like the Pi. LIVELY: whether things move. DARK: the look of the desktop. APP: whether the page is a program here. __say: a word to the desktop.
(() => {
  // a small computer unpacks films by itself: it asks for the kind that is quick to unpack, if the browser knows it, and for
  // no more than 30 pictures a second. The glow round a film is drawn as often as the film, and is left out.
  if (SMALL && !window.__deskLight && /(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname)) {
    window.__deskLight = true;
    const M = window.MediaSource, knows = M && M.isTypeSupported.bind(M);
    const heavy = t => /webm|vp0?[89]|av01/i.test(t) && /video/i.test(t) || +(/framerate=(\d+)/.exec(t) || [])[1] > 30;
    if (knows && knows('video/mp4; codecs="avc1.4d401f"')) M.isTypeSupported = t => !heavy(String(t)) && knows(t);
    const quiet = () => { const s = document.createElement('style'); s.textContent = '#cinematics,#cinematic-container{display:none!important}'; document.documentElement.append(s) };
    document.documentElement ? quiet() : addEventListener('DOMContentLoaded', quiet, { once: true });
  }
  if (window.top !== window || window.__deskLayer) return;
  const tell = typeof __say === 'function' ? __say : () => {};
  const layer = window.__deskLayer = { lively: LIVELY, dark: DARK, app: APP };
  const CLICK = 'a[href],button,[role=button],[role=tab],[role=menuitem],[role=option],[role=link],[role=listitem],[role=row],summary,label,select,input[type=submit],input[type=button]';
  const SWITCH = 'input[type=checkbox],input[type=radio],[role=switch],[role=checkbox],[role=radio],[role=menuitemcheckbox]';
  const POP = 'dialog,[role=dialog],[role=menu],[role=listbox],[role=tooltip],[role=alert],[role=status],[popover]';
  const near = (e, what) => e && e.closest ? e.closest(what) : null;
  const move = (e, frames, ms, steps) => { if (layer.lively && e.animate) try { return e.animate(frames, { duration: ms, easing: `steps(${steps})` }) } catch { } };

  // what is pressed gives way; what is large would only jump about, and is left alone
  const press = e => {
    const r = e.getBoundingClientRect();
    if (r.width < 4 || r.width * r.height > innerWidth * innerHeight / 4) return;
    const k = r.width > 260 ? .985 : .93;
    move(e, [{ scale: 1 }, { scale: k, offset: .3 }, { scale: 1 + (1 - k) / 2, offset: .7 }, { scale: 1 }], 200, 6);
  };
  // a few points fly off where a switch or a main button was pressed
  const burst = (x, y) => {
    if (!layer.lively) return;
    for (let i = 0; i < 6; i++) {
      const d = document.createElement('i'), a = i * 1.047 + .4, far = 16 + i % 2 * 8;
      d.style.cssText = `all:initial;position:fixed;left:${x - 2}px;top:${y - 2}px;width:4px;height:4px;background:INK;pointer-events:none;z-index:2147483646`;
      document.documentElement.append(d);
      const m = d.animate([{ transform: 'none', opacity: 1 }, { transform: `translate(${Math.cos(a) * far}px,${Math.sin(a) * far}px)`, opacity: 0 }], { duration: 260, easing: 'steps(6)' });
      m.onfinish = m.oncancel = () => d.remove();
    }
  };
  addEventListener('pointerdown', e => {
    if (e.button) return;
    const s = near(e.target, SWITCH), b = near(e.target, CLICK);
    if (s || b) press(s || b);
    if (!s && b) tell('press');
    if (s || b && near(b, 'button,[role=button],input')) burst(e.clientX, e.clientY);
  }, { capture: true, passive: true });
  addEventListener('change', e => { const t = e.target; if (t.matches && t.matches(SWITCH)) tell(t.checked ? 'on' : 'off'); else if (t.tagName === 'SELECT') tell('on') }, { capture: true, passive: true });
  addEventListener('click', e => { const s = near(e.target, '[role=switch],[role=checkbox]'); if (s && s.tagName !== 'INPUT') setTimeout(() => tell(s.getAttribute('aria-checked') === 'true' ? 'on' : 'off'), 60) }, { capture: true, passive: true });
  addEventListener('submit', () => tell('send'), { capture: true, passive: true });
  // whether something plays here: then its tab shows it, and never sleeps
  let sings = false;
  const hear = () => { const now = [...document.querySelectorAll('video,audio')].some(m => !m.paused && !m.muted && m.volume > 0); if (now !== sings) tell((sings = now) ? 'plays' : 'rests') };
  for (const k of ['play', 'pause', 'ended', 'volumechange', 'emptied']) addEventListener(k, () => setTimeout(hear, 50), { capture: true, passive: true });
  addEventListener('copy', () => tell('copy'), { capture: true, passive: true });

  if (layer.app) {
    // letters are heard as they fall, and what opens beside a list slides in from there
    addEventListener('input', e => { if (e.inputType !== 'insertFromPaste') tell('key') }, { capture: true, passive: true });
    let main = null;
    setInterval(() => {
      if (document.hidden) return;
      const m = document.querySelector('main,#main,[role=main]');
      if (m && m !== main && main !== null) move(m, [{ translate: '28px 0', opacity: .3 }, { translate: '-3px 0', opacity: 1, offset: .7 }, { translate: '0 0', opacity: 1 }], 200, 7);
      main = m || false;
    }, 120);
    // a photo that has come pops up in its place, once
    const shown = new WeakSet();
    addEventListener('load', e => { const t = e.target; if (t.tagName !== 'IMG' || shown.has(t)) return; shown.add(t); if (t.clientWidth > 90 && t.clientWidth < innerWidth * .8) move(t, [{ scale: .92, opacity: .3 }, { scale: 1.02, opacity: 1, offset: .7 }, { scale: 1, opacity: 1 }], 180, 6) }, { capture: true, passive: true });
  }

  // the link under the pointer
  let link = '';
  addEventListener('pointerover', e => { const a = near(e.target, 'a[href]'), to = a && /^(https?|mailto|tel):/.test(a.href) ? a.href : ''; if (to !== link) tell('link ' + (link = to)) }, { capture: true, passive: true });

  // what comes up: menus, questions, hints; in a program also new lines in a list
  let quiet = performance.now() + 1500;
  const seen = new WeakSet();
  const came = list => {
    let n = 0;
    for (const m of list) for (const e of m.addedNodes) {
      if (e.nodeType !== 1 || n > 3) continue;
      const p = e.matches(POP) ? e : e.childElementCount && e.childElementCount < 40 ? e.querySelector(POP) : null;
      if (p && !seen.has(p)) {
        seen.add(p); n++;
        const r = p.getBoundingClientRect();
        if (r.width > 30 && r.height > 12 && r.width * r.height < innerWidth * innerHeight * .8) {
          move(p, [{ translate: '0 10px', opacity: .2 }, { translate: '0 -3px', opacity: 1, offset: .7 }, { translate: '0 0', opacity: 1 }], 180, 6);
          if (performance.now() > quiet) tell(p.matches('[role=tooltip]') ? '' : 'show');
        }
      }
    }
    if (layer.app && performance.now() > quiet && layer.news) layer.news(list, tell, move);
  };
  const begin = () => new MutationObserver(came).observe(document.body, { childList: true, subtree: true });
  if (document.body) begin(); else addEventListener('DOMContentLoaded', begin, { once: true });
})();
