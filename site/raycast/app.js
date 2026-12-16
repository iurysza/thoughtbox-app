(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const wrap = (i, n) => ((i % n) + n) % n;

  // A tablist: click or arrow keys pick a tab, then `onPick` gets its data value.
  const tablist = (root, attr, onPick) => {
    const tabs = $$('[role="tab"]', root);
    const select = (tab, focus) => {
      tabs.forEach((t) => {
        const on = t === tab;
        t.setAttribute('aria-selected', String(on));
        t.tabIndex = on ? 0 : -1;
      });
      if (focus) tab.focus();
      onPick(tab.dataset[attr], tab);
    };
    tabs.forEach((t, i) => {
      t.addEventListener('click', () => select(t, false));
      t.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        e.preventDefault();
        e.stopPropagation();
        select(tabs[wrap(i + (e.key === 'ArrowRight' ? 1 : -1), tabs.length)], true);
      });
    });
    return (value) => { const t = tabs.find((x) => x.dataset[attr] === value); if (t) select(t, false); };
  };

  // Alternatives: three sizes, three versions each, a fade toggle, and the Overflow drawer.
  const alt = $('#alt');
  if (alt) {
    const scopes = ['word', 'sentence', 'paragraph'];
    const units = Object.fromEntries($$('.v', alt).map((el) => [el.dataset.scope, { el, variants: el.dataset.variants.split('|'), i: 0, ghost: false }]));
    const count = $('#altN');
    const dots = $$('#altDots i');
    const state = $('#altState');
    const ghostBtn = $('#ghostBtn');
    const ghostLabel = $('#ghostLabel');
    let scope = 'word';

    const paint = () => {
      const u = units[scope];
      scopes.forEach((s) => {
        units[s].el.classList.toggle('on', s === scope);
        units[s].el.classList.toggle('ghost', units[s].ghost);
      });
      count.textContent = String(u.i + 1);
      dots.forEach((d, i) => d.classList.toggle('on', i === u.i));
      state.hidden = !u.ghost;
      ghostBtn.setAttribute('aria-pressed', String(u.ghost));
      ghostLabel.textContent = u.ghost ? 'bring it back' : 'fade it out';
    };
    const pickScope = tablist($('.seg', alt), 'scope', (s) => { scope = s; paint(); });
    const pop = (el) => {
      if (reduce) return;
      el.classList.remove('pop');
      void el.offsetWidth;
      el.classList.add('pop');
    };
    const step = (d) => {
      const u = units[scope];
      u.i = wrap(u.i + d, u.variants.length);
      u.el.textContent = u.variants[u.i];
      pop(u.el);
      paint();
    };
    const ghost = () => { units[scope].ghost = !units[scope].ghost; paint(); };
    const press = (key) => {
      const cap = $(`.cap[data-key="${key}"]`, alt);
      if (cap) { cap.classList.add('down'); setTimeout(() => cap.classList.remove('down'), 140); }
      if (key === 'ArrowRight') step(1);
      if (key === 'ArrowLeft') step(-1);
      if (key === 'ArrowDown') pickScope(scopes[wrap(scopes.indexOf(scope) + 1, 3)]);
      if (key === 'ArrowUp') pickScope(scopes[wrap(scopes.indexOf(scope) - 1, 3)]);
    };

    // Overflow: opening the drawer previews its line at the cursor. Using it drops it in.
    const body = $('.alt-body', alt);
    const drawer = $('#ovf');
    const slot = $('#ovfSlot');
    const line = $('#ovfLine');
    const empty = $('#ovfEmpty');
    const ovfBtn = $('#ovfBtn');
    const useBtn = $('#ovfUse');
    const spare = line.textContent;
    let open = false;
    let used = false;
    const paintOverflow = () => {
      drawer.hidden = !open;
      body.classList.toggle('open', open);
      ovfBtn.setAttribute('aria-expanded', String(open));
      line.hidden = used;
      empty.hidden = !used;
      useBtn.innerHTML = used
        ? '<kbd>⇧</kbd><kbd>⌘</kbd><kbd>X</kbd><span>stash it again</span>'
        : '<kbd>⌘</kbd><kbd>↩</kbd><span>use it</span>';
      const show = used || open;
      const was = slot.className;
      slot.textContent = show ? ` ${spare}` : '';
      slot.className = `ovf-slot${used ? ' used' : open ? ' preview' : ''}`;
      if (reduce || was === slot.className) slot.style.animation = 'none';
      else slot.style.animation = '';
    };
    const toggleOverflow = () => { open = !open; paintOverflow(); };
    const useOverflow = () => { used = !used; paintOverflow(); };

    alt.addEventListener('keydown', (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key === '/') { e.preventDefault(); ghost(); return; }
      if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && open) { e.preventDefault(); useOverflow(); return; }
      if (!e.key.startsWith('Arrow') || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      press(e.key);
    });
    $$('.cap', alt).forEach((c) => c.addEventListener('click', () => press(c.dataset.key)));
    scopes.forEach((s) => units[s].el.addEventListener('click', () => { pickScope(s); step(1); }));
    ghostBtn.addEventListener('click', ghost);
    ovfBtn.addEventListener('click', toggleOverflow);
    useBtn.addEventListener('click', useOverflow);
    paint();
    paintOverflow();
  }

  // Lens: a real capture of the scan plays once in view, then the three results sit behind tabs.
  const lens = $('#lensDemo');
  if (lens) {
    const stage = $('#lensStage');
    const video = $('#lensVideo');
    const notes = $$('[data-note]', lens);
    const rescan = $('#rescan');
    let touched = false;

    const play = () => {
      if (reduce) return;
      if (!video.src) video.src = matchMedia('(max-width: 640px)').matches ? video.dataset.narrow : video.dataset.wide;
      video.currentTime = 0;
      const p = video.play();
      if (p) p.catch(() => video.classList.remove('live'));
    };
    const show = (phase, tab) => {
      stage.dataset.phase = phase;
      if (tab) stage.setAttribute('aria-labelledby', tab.id);
      notes.forEach((n) => { n.hidden = n.dataset.note !== phase; });
      if (phase === 'scan') play(); else video.pause();
    };
    const pick = tablist($('.seg', lens), 'phase', (phase, tab) => { touched = true; show(phase, tab); });

    video.addEventListener('playing', () => video.classList.add('live'));
    // The film ends on the marks it found, so hand over to that still.
    video.addEventListener('ended', () => { if (stage.dataset.phase === 'scan') { pick('marks'); touched = false; } });
    rescan.addEventListener('click', () => {
      rescan.classList.remove('spin');
      void rescan.offsetWidth;
      rescan.classList.add('spin');
      pick('scan');
    });
    if ('IntersectionObserver' in window) {
      const io = new IntersectionObserver((entries) => {
        if (entries.some((en) => en.isIntersecting) && !touched) { io.disconnect(); show('scan'); }
      }, { threshold: 0.45 });
      io.observe(stage);
    }
  }

  // Local or Cloud: the copy and the Settings capture switch together.
  const ai = $('#aiDemo');
  if (ai) {
    const panel = $('#aiPanel');
    tablist($('.seg', ai), 'mode', (mode, tab) => {
      ai.dataset.mode = mode;
      panel.setAttribute('aria-labelledby', tab.id);
      $$('[data-facts]', ai).forEach((f) => { f.hidden = f.dataset.facts !== mode; });
    });
  }

  // Command palette: real commands and their default shortcuts. Return jumps to a section.
  const pal = $('#pal');
  if (pal) {
    const commands = [
      ['Alternatives', '⇧ ⌘ A', '#alternatives'],
      ['AI Alternatives', '⇧ ⌘ G', '#alternatives'],
      ['Next Alternative', '⌥ ]', '#alternatives'],
      ['Previous Alternative', '⌥ [', '#alternatives'],
      ['Ghost or Revive', '⌘ /', '#alternatives'],
      ['Overflow', '⇧ ⌘ D', '#alternatives'],
      ['Stash in Overflow', '⇧ ⌘ X', '#alternatives'],
      ['Lens', '⌘ K', '#lens'],
      ['Lens: Apply All', '⌘ ↩', '#lens'],
      ['Lens: Walk Through', '⇧ ⌘ ↩', '#lens'],
      ['Settings', '⌘ ,', '#local'],
      ['Command Palette', '⌘ P', '#keyboard'],
      ['Toggle Vim Mode', '', '#keyboard'],
      ['Read Mode', '⇧ ⌘ R', '#top'],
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
    // Command P opens the palette here too, as it does in the app.
    addEventListener('keydown', (e) => {
      if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'p' || e.shiftKey || e.altKey) return;
      e.preventDefault();
      pal.scrollIntoView({ behavior: reduce ? 'auto' : 'smooth', block: 'center' });
      input.focus({ preventScroll: true });
    });
    render();
  }

  // Nav gets a firmer surface once the page has scrolled.
  const nav = $('.nav');
  const onScroll = () => nav.classList.toggle('stuck', scrollY > 24);
  addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  // Scroll reveals.
  const targets = $$('.head, .alt, .lens, .ai, .pal-stage, .traits, .stats, .dl');
  if (reduce || !('IntersectionObserver' in window)) {
    targets.forEach((t) => t.classList.add('in'));
  } else {
    const io = new IntersectionObserver((entries) => {
      entries.forEach((en) => { if (en.isIntersecting) { en.target.classList.add('in'); io.unobserve(en.target); } });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    targets.forEach((t) => { t.classList.add('rv'); io.observe(t); });
  }
})();
