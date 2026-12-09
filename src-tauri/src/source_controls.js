// Called only on an HTTPS page matched by an explicitly installed local source pack.
(steps => {
  if (window.__hiltDownloadControls) return;
  window.__hiltDownloadControls = true;
  const used = new Set();
  const clicked = new WeakSet();
  const label = el => (el.innerText || el.value || el.getAttribute('aria-label') || '').replace(/\s+/g, ' ').trim().toLowerCase();
  const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === 'visible' &&
    !el.disabled && !el.closest('[inert],[aria-disabled="true"],[hidden]');
  const near = (el, text) => {
    for (let row = el.parentElement, i = 0; row && i < 5; row = row.parentElement, i++) {
      const labels = [...row.querySelectorAll('span,strong,h2,h3,h4,p,div')];
      if (labels.some(n => n.children.length === 0 && label(n) === text.toLowerCase()) &&
          [...row.querySelectorAll('button,a[href]')].filter(n => visible(n) && label(n) === label(el)).length === 1) return true;
    }
    return false;
  };
  const click = () => {
    for (let i = steps.length - 1; i >= 0; i--) {
      if (used.has(i)) continue;
      const s = steps[i];
      let nodes = [...document.querySelectorAll(s.selector || 'button,a[href],input[type="submit"],[role="button"]')].filter(el =>
        visible(el) && !clicked.has(el) && (!s.label || label(el) === s.label.toLowerCase()) &&
        (!s.near || near(el,s.near)) && (!s.withoutDialog || !el.closest('dialog,[role="dialog"],[aria-modal="true"]')));
      if (nodes.length > 1 && s.preferNear) {
        nodes = nodes.filter(el => [...el.parentElement.children].some(sibling =>
          sibling !== el && label(sibling) === s.preferNear.toLowerCase()));
      }
      if (nodes.length !== 1) continue;
      // Do not act on a background button covered by a verification prompt or another window.
      const el = nodes[0]; el.scrollIntoView({block:'nearest'});
      const r=el.getBoundingClientRect(), top=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);
      if (!top || !el.contains(top)) continue;
      used.add(i); clicked.add(el); el.click(); return;
    }
  };
  let queued = false;
  const schedule = () => { if (!queued) { queued=true; requestAnimationFrame(() => {queued=false;click();}); } };
  const observer = new MutationObserver(schedule);
  observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,characterData:true});
  schedule();
  setTimeout(() => observer.disconnect(), 180000);
})
