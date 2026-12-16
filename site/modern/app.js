(() => {
  'use strict';

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
  const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const wrap = (i, n) => ((i % n) + n) % n;

  const initTablist = (root, attr, onPick) => {
    const tabs = $$('[role="tab"]', root);
    const select = (tab, moveFocus) => {
      tabs.forEach((t) => {
        const active = t === tab;
        t.setAttribute('aria-selected', String(active));
        t.tabIndex = active ? 0 : -1;
      });
      if (moveFocus) tab.focus();
      onPick(tab.dataset[attr], tab);
    };
    tabs.forEach((tab, idx) => {
      tab.addEventListener('click', () => select(tab, false));
      tab.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        e.preventDefault();
        e.stopPropagation();
        const next = wrap(idx + (e.key === 'ArrowRight' ? 1 : -1), tabs.length);
        select(tabs[next], true);
      });
    });
    return (value) => {
      const target = tabs.find((t) => t.dataset[attr] === value);
      if (target) select(target, false);
    };
  };

  // Sticky nav hairline
  const nav = $('#nav');
  if (nav) {
    const onScroll = () => nav.classList.toggle('stuck', scrollY > 16);
    addEventListener('scroll', onScroll, { passive: true });
    onScroll();
  }

  // Hero Obsidian / Warm Archival Paper iris transition
  const heroStage = $('#heroStage');
  const setHeroTheme = (theme) => {
    if (!heroStage) return;
    heroStage.dataset.theme = theme;
    $$('.theme-btn', heroStage).forEach((btn) => {
      btn.setAttribute('aria-pressed', String(btn.dataset.setTheme === theme));
    });
  };
  if (heroStage) {
    $$('.theme-btn', heroStage).forEach((btn) => {
      btn.addEventListener('click', () => setHeroTheme(btn.dataset.setTheme));
    });
  }

  // Interactive Drafting Workbench (Word/Sentence/Paragraph alternatives, Ghosting, Overflow)
  const wb = $('#workbench');
  let wbApi = null;
  if (wb) {
    const scopes = ['word', 'sentence', 'paragraph'];
    const units = Object.fromEntries(
      $$('.alt-span', wb).map((el) => [
        el.dataset.scope,
        { el, variants: el.dataset.variants.split('|'), i: 0, ghost: false },
      ])
    );

    const wbBody = $('#wbBody');
    const wbCanvas = $('.wb-canvas', wb);
    const wbWords = $('#wbWords');
    const wbIndex = $('#wbIndex');
    const wbDots = $$('#wbDots i', wb);
    const wbGhostBadge = $('#wbGhostBadge');
    const ghostBtn = $('#ghostToggle');
    const ghostLabel = $('#ghostToggleLabel');
    const ovfBtn = $('#overflowToggle');
    const ovfDrawer = $('#wbOverflow');
    const ovfItems = $$('.ovf-item', wb);
    const ovfSlot = $('#ovfSlot');

    let scope = 'word';
    let overflowOpen = false;
    let hoveredOvf = null;
    let droppedOvf = null;

    const countVisibleWords = () => {
      let total = 0;
      $$('p:not(.wb-doc-title)', wbCanvas).forEach((p) => {
        if (p.classList.contains('ghost')) return;
        const clone = p.cloneNode(true);
        $$('.ghost', clone).forEach((g) => g.remove());
        $$('.ovf-cursor-slot.preview', clone).forEach((s) => s.remove());
        const words = clone.textContent.trim().split(/\s+/).filter(Boolean);
        total += words.length;
      });
      return total;
    };

    const paintOverflow = () => {
      ovfDrawer.hidden = !overflowOpen;
      wbBody.classList.toggle('open', overflowOpen);
      ovfBtn.setAttribute('aria-expanded', String(overflowOpen));

      ovfItems.forEach((btn) => {
        const id = Number(btn.dataset.ovfId);
        const isDropped = droppedOvf === id;
        btn.setAttribute('aria-pressed', String(isDropped));
        const label = $('.ovf-action', btn);
        if (label) label.textContent = isDropped ? 'Stash back' : 'Drop in';
      });

      if (droppedOvf !== null) {
        const text = $('.ovf-text', ovfItems[droppedOvf]).textContent;
        ovfSlot.textContent = ` ${text}`;
        ovfSlot.className = 'ovf-cursor-slot used';
      } else if (overflowOpen) {
        const previewIdx = hoveredOvf !== null ? hoveredOvf : 0;
        const text = $('.ovf-text', ovfItems[previewIdx]).textContent;
        ovfSlot.textContent = ` ${text}`;
        ovfSlot.className = 'ovf-cursor-slot preview';
      } else {
        ovfSlot.textContent = '';
        ovfSlot.className = 'ovf-cursor-slot';
      }

      const n = countVisibleWords();
      wbWords.textContent = n === 1 ? '1 word' : `${n} words`;
    };

    const paint = () => {
      const active = units[scope];
      scopes.forEach((s) => {
        units[s].el.classList.toggle('on', s === scope);
        units[s].el.classList.toggle('ghost', units[s].ghost);
      });
      wbIndex.textContent = String(active.i + 1);
      wbDots.forEach((d, idx) => d.classList.toggle('on', idx === active.i));
      wbGhostBadge.hidden = !active.ghost;
      ghostBtn.setAttribute('aria-pressed', String(active.ghost));
      ghostLabel.textContent = active.ghost ? 'Revive line' : 'Fade line';
      paintOverflow();
    };

    const pickScope = initTablist($('.seg', wb), 'scope', (nextScope) => {
      scope = nextScope;
      paint();
    });

    const pop = (el) => {
      if (reduceMotion) return;
      el.classList.remove('pop');
      void el.offsetWidth;
      el.classList.add('pop');
    };

    const step = (delta) => {
      const u = units[scope];
      u.i = wrap(u.i + delta, u.variants.length);
      u.el.textContent = u.variants[u.i];
      pop(u.el);
      paint();
    };

    const toggleGhost = () => {
      units[scope].ghost = !units[scope].ghost;
      paint();
    };

    const toggleOverflow = (forceState) => {
      overflowOpen = typeof forceState === 'boolean' ? forceState : !overflowOpen;
      if (!overflowOpen) hoveredOvf = null;
      paintOverflow();
    };

    const pressKey = (key) => {
      const cap = $(`.cap[data-key="${key}"]`, wb);
      if (cap) {
        cap.classList.add('down');
        setTimeout(() => cap.classList.remove('down'), 120);
      }
      if (key === 'ArrowRight') step(1);
      if (key === 'ArrowLeft') step(-1);
      if (key === 'ArrowDown') pickScope(scopes[wrap(scopes.indexOf(scope) + 1, scopes.length)]);
      if (key === 'ArrowUp') pickScope(scopes[wrap(scopes.indexOf(scope) - 1, scopes.length)]);
    };

    wb.addEventListener('keydown', (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key === '/') {
        e.preventDefault();
        toggleGhost();
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === 'd') {
        e.preventDefault();
        toggleOverflow();
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && overflowOpen) {
        e.preventDefault();
        const target = hoveredOvf !== null ? hoveredOvf : 0;
        droppedOvf = droppedOvf === target ? null : target;
        paintOverflow();
        return;
      }
      if (!e.key.startsWith('Arrow') || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      pressKey(e.key);
    });

    $$('.cap', wb).forEach((cap) => {
      cap.addEventListener('click', () => pressKey(cap.dataset.key));
    });
    scopes.forEach((s) => {
      units[s].el.addEventListener('click', () => {
        pickScope(s);
        step(1);
      });
    });
    ghostBtn.addEventListener('click', toggleGhost);
    ovfBtn.addEventListener('click', () => toggleOverflow());

    ovfItems.forEach((btn) => {
      const id = Number(btn.dataset.ovfId);
      btn.addEventListener('mouseenter', () => {
        hoveredOvf = id;
        if (droppedOvf === null) paintOverflow();
      });
      btn.addEventListener('focus', () => {
        hoveredOvf = id;
        if (droppedOvf === null) paintOverflow();
      });
      btn.addEventListener('mouseleave', () => {
        hoveredOvf = null;
        if (droppedOvf === null) paintOverflow();
      });
      btn.addEventListener('click', () => {
        droppedOvf = droppedOvf === id ? null : id;
        paintOverflow();
      });
    });

    paint();
    wbApi = { pickScope, step, toggleGhost, toggleOverflow };
  }

  // Lens optical scan + phase tabs
  const lensDemo = $('#lensDemo');
  let lensApi = null;
  if (lensDemo) {
    const stage = $('#lensStage');
    const video = $('#lensVideo');
    const notes = $$('[data-note]', lensDemo);
    const rescanBtn = $('#rescanBtn');
    let userPicked = false;

    const playVideo = () => {
      if (reduceMotion) return;
      const desired = matchMedia('(max-width: 640px)').matches ? video.dataset.narrow : video.dataset.wide;
      if (video.getAttribute('src') !== desired) video.setAttribute('src', desired);
      video.currentTime = 0;
      const promise = video.play();
      if (promise) promise.catch(() => video.classList.remove('live'));
    };

    const showPhase = (phase, tabEl) => {
      stage.dataset.phase = phase;
      if (tabEl) stage.setAttribute('aria-labelledby', tabEl.id);
      notes.forEach((n) => { n.hidden = n.dataset.note !== phase; });
      if (phase === 'scan') playVideo();
      else video.pause();
    };

    const pickPhase = initTablist($('.seg', lensDemo), 'phase', (phase, tabEl) => {
      userPicked = true;
      showPhase(phase, tabEl);
    });

    video.addEventListener('playing', () => video.classList.add('live'));
    video.addEventListener('ended', () => {
      if (stage.dataset.phase === 'scan') {
        pickPhase('marks');
        userPicked = false;
      }
    });

    const triggerRescan = () => {
      rescanBtn.classList.remove('spin');
      void rescanBtn.offsetWidth;
      rescanBtn.classList.add('spin');
      pickPhase('scan');
    };
    rescanBtn.addEventListener('click', triggerRescan);

    if ('IntersectionObserver' in window) {
      const io = new IntersectionObserver(
        (entries) => {
          if (entries.some((en) => en.isIntersecting) && !userPicked) {
            io.disconnect();
            showPhase('scan');
          }
        },
        { threshold: 0.4 }
      );
      io.observe(stage);
    }

    lensApi = { pickPhase, triggerRescan };
  }

  // Local vs Cloud AI switcher
  const aiDemo = $('#aiDemo');
  let aiApi = null;
  if (aiDemo) {
    const panel = $('#aiPanel');
    const pickMode = initTablist($('.seg', aiDemo), 'mode', (mode, tabEl) => {
      aiDemo.dataset.mode = mode;
      panel.setAttribute('aria-labelledby', tabEl.id);
      $$('[data-facts]', aiDemo).forEach((el) => {
        el.hidden = el.dataset.facts !== mode;
      });
    });
    aiApi = { pickMode };
  }

  // Working Command Palette (⌘P from anywhere + inline interactive execution)
  const pal = $('#palette');
  if (pal) {
    const commands = [
      { name: 'Cycle Word Alternative', group: 'Drafting', keys: '⌥ ]', run: () => { jump('#drafting'); wbApi?.pickScope('word'); wbApi?.step(1); } },
      { name: 'Cycle Sentence Alternative', group: 'Drafting', keys: '⌥ ]', run: () => { jump('#drafting'); wbApi?.pickScope('sentence'); wbApi?.step(1); } },
      { name: 'Cycle Paragraph Alternative', group: 'Drafting', keys: '⌥ ]', run: () => { jump('#drafting'); wbApi?.pickScope('paragraph'); wbApi?.step(1); } },
      { name: 'Ghost or Revive Line', group: 'Drafting', keys: '⌘ /', run: () => { jump('#drafting'); wbApi?.toggleGhost(); } },
      { name: 'Toggle Overflow Drawer', group: 'Drafting', keys: '⇧ ⌘ D', run: () => { jump('#drafting'); wbApi?.toggleOverflow(true); } },
      { name: 'Lens: Run Optical Scan', group: 'Lens', keys: '⌘ K', run: () => { jump('#lens'); lensApi?.triggerRescan(); } },
      { name: 'Lens: Show Typos Pass', group: 'Lens', keys: '⌘ 1', run: () => { jump('#lens'); lensApi?.pickPhase('typos'); } },
      { name: 'Lens: Show Marks Pass', group: 'Lens', keys: '⌘ 2', run: () => { jump('#lens'); lensApi?.pickPhase('marks'); } },
      { name: 'Lens: Show 10% Trim', group: 'Lens', keys: '⌘ 3', run: () => { jump('#lens'); lensApi?.pickPhase('trim'); } },
      { name: 'AI Settings: Local Models', group: 'Models', keys: '⌘ ,', run: () => { jump('#models'); aiApi?.pickMode('local'); } },
      { name: 'AI Settings: Cloud & Fallback', group: 'Models', keys: '⌘ ,', run: () => { jump('#models'); aiApi?.pickMode('cloud'); } },
      { name: 'Toggle Obsidian / Warm Paper', group: 'Appearance', keys: '⇧ ⌘ T', run: () => { jump('#top'); setHeroTheme(heroStage?.dataset.theme === 'paper' ? 'obsidian' : 'paper'); } },
    ];

    const input = $('#palInput');
    const list = $('#palList');
    const status = $('#palStatus');
    let shown = commands;
    let selected = 0;

    const jump = (sel) => {
      const target = $(sel);
      if (target) target.scrollIntoView({ behavior: reduceMotion ? 'auto' : 'smooth', block: 'start' });
    };

    const renderKeys = (str) => str.split(' ').filter(Boolean).map((k) => `<kbd>${k}</kbd>`).join('');

    const render = () => {
      if (!shown.length) {
        list.innerHTML = '<li class="none">No command matches.</li>';
        input.setAttribute('aria-activedescendant', '');
        status.textContent = '0 commands';
        return;
      }
      list.innerHTML = shown
        .map(
          (cmd, i) =>
            `<li role="option" id="pal-opt-${i}" data-i="${i}" aria-selected="${i === selected}">` +
            `<span class="pal-name"><span>${cmd.name}</span><span class="pal-group">${cmd.group}</span></span>` +
            `<span class="pal-sc">${renderKeys(cmd.keys)}</span></li>`
        )
        .join('');
      input.setAttribute('aria-activedescendant', `pal-opt-${selected}`);
      status.textContent = shown.length === 1 ? '1 command' : `${shown.length} commands`;

      const active = $('[aria-selected="true"]', list);
      if (active) {
        const top = active.offsetTop;
        const bottom = top + active.offsetHeight;
        if (top < list.scrollTop) list.scrollTop = top - 6;
        else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight + 6;
      }
    };

    const filter = () => {
      const q = input.value.trim().toLowerCase();
      shown = q
        ? commands.filter((c) => c.name.toLowerCase().includes(q) || c.group.toLowerCase().includes(q))
        : commands;
      selected = 0;
      render();
    };

    const execute = (idx) => {
      const cmd = shown[idx];
      if (cmd) cmd.run();
    };

    const focusPalette = () => {
      pal.scrollIntoView({ behavior: reduceMotion ? 'auto' : 'smooth', block: 'center' });
      input.focus({ preventScroll: true });
      input.select();
    };

    input.addEventListener('input', filter);
    input.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        selected = wrap(selected + 1, shown.length || 1);
        render();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        selected = wrap(selected - 1, shown.length || 1);
        render();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        execute(selected);
      } else if (e.key === 'Escape') {
        input.value = '';
        filter();
      }
    });

    list.addEventListener('click', (e) => {
      const li = e.target.closest('li[data-i]');
      if (!li) return;
      selected = Number(li.dataset.i);
      render();
      execute(selected);
    });

    list.addEventListener('mousemove', (e) => {
      const li = e.target.closest('li[data-i]');
      if (!li) return;
      const idx = Number(li.dataset.i);
      if (idx !== selected) {
        selected = idx;
        render();
      }
    });

    const navCmd = $('#navCmd');
    if (navCmd) navCmd.addEventListener('click', focusPalette);

    addEventListener('keydown', (e) => {
      if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'p' || e.shiftKey || e.altKey) return;
      e.preventDefault();
      focusPalette();
    });

    render();
  }
})();
