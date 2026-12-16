(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const wrap = (i, n) => ((i % n) + n) % n;

  // Alternatives demo: three sizes, three versions each, all from the app's welcome document.
  const alt = $('#alt');
  if (alt) {
    const scopes = ['word', 'sentence', 'paragraph'];
    const tabs = $$('.seg [role="tab"]', alt);
    const units = Object.fromEntries($$('.v', alt).map((el) => [el.dataset.scope, { el, variants: el.dataset.variants.split('|'), i: 0 }]));
    const count = $('#altN');
    let scope = 'word';

    const paint = () => {
      tabs.forEach((t) => {
        const on = t.dataset.scope === scope;
        t.setAttribute('aria-selected', String(on));
        t.tabIndex = on ? 0 : -1;
      });
      scopes.forEach((s) => units[s].el.classList.toggle('on', s === scope));
      count.textContent = String(units[scope].i + 1);
    };
    const step = (d) => {
      const u = units[scope];
      u.i = wrap(u.i + d, u.variants.length);
      u.el.textContent = u.variants[u.i];
      if (!reduce) {
        u.el.classList.remove('pop');
        void u.el.offsetWidth;
        u.el.classList.add('pop');
      }
      paint();
    };
    const resize = (d) => { scope = scopes[wrap(scopes.indexOf(scope) + d, scopes.length)]; paint(); };
    const press = (key) => {
      const cap = $(`.cap[data-key="${key}"]`, alt);
      if (cap) { cap.classList.add('down'); setTimeout(() => cap.classList.remove('down'), 140); }
      if (key === 'ArrowRight') step(1);
      if (key === 'ArrowLeft') step(-1);
      if (key === 'ArrowDown') resize(1);
      if (key === 'ArrowUp') resize(-1);
    };

    alt.addEventListener('keydown', (e) => {
      if (!e.key.startsWith('Arrow') || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      press(e.key);
    });
    $$('.cap', alt).forEach((c) => c.addEventListener('click', () => press(c.dataset.key)));
    tabs.forEach((t) => t.addEventListener('click', () => { scope = t.dataset.scope; paint(); }));
    scopes.forEach((s) => units[s].el.addEventListener('click', () => { scope = s; step(1); }));
    paint();
  }

  // Command palette: real commands and their default shortcuts. Return jumps to a section.
  const pal = $('#pal');
  if (pal) {
    const commands = [
      ['Alternatives', '⇧ ⌘ A', '#alternatives'],
      ['AI Alternatives', '⇧ ⌘ G', '#alternatives'],
      ['Next Alternative', '⌥ ]', '#alternatives'],
      ['Ghost or Revive', '⌘ /', '#alternatives'],
      ['Overflow', '⇧ ⌘ D', '#overflow'],
      ['Stash in Overflow', '⇧ ⌘ X', '#overflow'],
      ['Use Overflow Selection', '⌘ ↩', '#overflow'],
      ['Lens', '⌘ K', '#lens'],
      ['Lens: Apply All', '⌘ ↩', '#lens'],
      ['Lens: Walk Through', '⇧ ⌘ ↩', '#lens'],
      ['Review Sidebar', '⇧ ⌘ C', '#review'],
      ['Read Mode', '⇧ ⌘ R', '#top'],
      ['Export', '⇧ ⌘ E', '#download'],
      ['Export to Obsidian', '⇧ ⌘ O', '#download'],
      ['Settings', '⌘ ,', '#ai'],
      ['Pick Theme', '', '#top'],
      ['Toggle Vim Mode', '', '#palette'],
    ];
    const input = $('#palInput');
    const list = $('#palList');
    const status = $('#palStatus');
    let shown = commands;
    let sel = 0;

    const keys = (s) => s.split(' ').filter(Boolean).map((k) => `<kbd>${k}</kbd>`).join('');
    const render = () => {
      list.innerHTML = shown.map(([name, sc], i) =>
        `<li role="option" id="pal-${i}" data-i="${i}" aria-selected="${i === sel}"><span>${name}</span><span class="sc">${keys(sc)}</span></li>`).join('')
        || '<li class="none">No command matches.</li>';
      input.setAttribute('aria-activedescendant', shown.length ? `pal-${sel}` : '');
      status.textContent = shown.length === 1 ? '1 command' : `${shown.length} commands`;
      const on = $('[aria-selected="true"]', list);
      if (on) {
        const top = on.offsetTop, bottom = top + on.offsetHeight;
        if (top < list.scrollTop) list.scrollTop = top - 6;
        else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight + 6;
      }
    };
    const filter = () => {
      const q = input.value.trim().toLowerCase();
      shown = commands.filter(([name]) => name.toLowerCase().includes(q));
      sel = 0;
      render();
    };
    const run = (i) => {
      const cmd = shown[i];
      if (!cmd) return;
      const target = $(cmd[2]);
      if (target) target.scrollIntoView({ behavior: reduce ? 'auto' : 'smooth', block: 'start' });
    };
    input.addEventListener('input', filter);
    input.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') { e.preventDefault(); sel = wrap(sel + 1, shown.length || 1); render(); }
      if (e.key === 'ArrowUp') { e.preventDefault(); sel = wrap(sel - 1, shown.length || 1); render(); }
      if (e.key === 'Enter') { e.preventDefault(); run(sel); }
      if (e.key === 'Escape') { input.value = ''; filter(); }
    });
    list.addEventListener('click', (e) => {
      const li = e.target.closest('li[data-i]');
      if (li) { sel = Number(li.dataset.i); render(); run(sel); }
    });
    list.addEventListener('mousemove', (e) => {
      const li = e.target.closest('li[data-i]');
      if (li && Number(li.dataset.i) !== sel) { sel = Number(li.dataset.i); render(); }
    });
    render();
  }

  // Nav gets a firmer surface once the page has scrolled.
  const nav = $('.nav');
  const onScroll = () => nav.classList.toggle('stuck', scrollY > 24);
  addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  // Scroll reveals.
  const targets = $$('.head, .alt, .card, .pal-stage, .traits, .stats, .dl');
  if (reduce || !('IntersectionObserver' in window)) {
    targets.forEach((t) => t.classList.add('in'));
  } else {
    const io = new IntersectionObserver((entries) => {
      entries.forEach((en) => { if (en.isIntersecting) { en.target.classList.add('in'); io.unobserve(en.target); } });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    targets.forEach((t) => { t.classList.add('rv'); io.observe(t); });
  }
})();
