(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const wrap = (i, n) => ((i % n) + n) % n;

  const setDots = (dots, i) => $$('i', dots).forEach((d, k) => d.classList.toggle('on', k === i));

  // Swap text with a short fade so the change reads as a switch, not a jump.
  const swap = (el, text) => {
    if (reduce) { el.textContent = text; return; }
    el.classList.add('swapping');
    setTimeout(() => { el.textContent = text; el.classList.remove('swapping'); }, 110);
  };

  // Hero headline: three real versions from the app's welcome document.
  const title = $('#altTitle');
  if (title) {
    const versions = ['Write it more than one way', 'Say it more than one way', 'Keep every version'];
    const text = $('#altTitleText');
    const dots = $('#altTitleDots');
    let i = 0;
    const go = (d) => { i = wrap(i + d, versions.length); swap(text, versions[i]); setDots(dots, i); };
    $('#altPrev').addEventListener('click', () => go(-1));
    $('#altNext').addEventListener('click', () => go(1));
    title.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowRight') { e.preventDefault(); go(1); }
      if (e.key === 'ArrowLeft') { e.preventDefault(); go(-1); }
    });
    title.addEventListener('click', () => go(1));
  }

  // Alternatives demo: the page and the file it saves.
  const demo = $('#demoText');
  if (demo) {
    const body = $('#fileBody');
    const live = $('#demoLive');
    // Dots are decoration inside the button, so strip them from the file text.
    const renderFile = () => {
      const c = demo.cloneNode(true);
      $$('.dots', c).forEach((d) => d.remove());
      body.textContent = c.textContent.replace(/\s+/g, ' ').trim();
    };
    const words = $$('.alt', demo);
    words.forEach((btn) => {
      const variants = btn.dataset.variants.split('|');
      const word = $('.alt-word', btn);
      const dots = $('.dots', btn);
      const active = $('#act-' + btn.dataset.group);
      let i = 0;
      const go = (d) => {
        i = wrap(i + d, variants.length);
        word.textContent = variants[i];
        setDots(dots, i);
        active.textContent = String(i);
        active.classList.remove('flash');
        void active.offsetWidth;
        active.classList.add('flash');
        renderFile();
        live.textContent = `Now reads: ${variants[i]}. Version ${i + 1} of ${variants.length}.`;
      };
      btn.addEventListener('click', () => go(1));
      btn.addEventListener('keydown', (e) => {
        if (e.key === 'ArrowRight' || e.key === 'ArrowDown') { e.preventDefault(); go(1); }
        if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') { e.preventDefault(); go(-1); }
      });
      btn.addEventListener('mouseenter', () => btn.focus({ preventScroll: true }));
    });
    renderFile();
  }

  // Lens tabs.
  const tabs = $$('.lens-tabs [role="tab"]');
  const select = (tab, focus) => {
    tabs.forEach((t) => {
      const on = t === tab;
      t.setAttribute('aria-selected', String(on));
      t.tabIndex = on ? 0 : -1;
      $('#' + t.getAttribute('aria-controls')).hidden = !on;
    });
    if (focus) tab.focus();
  };
  tabs.forEach((t, k) => {
    t.addEventListener('click', () => select(t));
    t.addEventListener('keydown', (e) => {
      const d = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
      if (d) { e.preventDefault(); select(tabs[wrap(k + d, tabs.length)], true); }
    });
  });

  // Theme compare slider.
  const cmp = $('#compare');
  if (cmp) {
    const range = $('#compareRange');
    const set = () => cmp.style.setProperty('--pos', range.value + '%');
    range.addEventListener('input', set);
    set();
  }

  // Scroll reveals.
  const targets = $$('.sec-head, .demo, .pair, .window.wide, .steps, .lens, .cell, .agents, .stats, .compare, .dl');
  if (reduce || !('IntersectionObserver' in window)) {
    targets.forEach((t) => t.classList.add('in'));
  } else {
    const io = new IntersectionObserver((entries) => {
      entries.forEach((en) => { if (en.isIntersecting) { en.target.classList.add('in'); io.unobserve(en.target); } });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    targets.forEach((t) => { t.classList.add('rv'); io.observe(t); });
  }
})();
