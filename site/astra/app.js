'use strict';

const $ = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const wrap = (index, length) => (index + length) % length;

// Each group has one selected button, including when a command changes it.
function choices(selector, change) {
  const buttons = all(selector + ' button');
  function select(index) {
    buttons.forEach((button, i) => button.setAttribute('aria-pressed', i === index));
    change(index);
  }
  buttons.forEach((button, i) => {
    button.onclick = () => select(i);
    button.onkeydown = event => {
      if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
      event.preventDefault();
      event.stopPropagation();
      const next = wrap(i + (event.key === 'ArrowRight' ? 1 : -1), buttons.length);
      buttons[next].focus();
      select(next);
    };
  });
  return select;
}

const draft = $('.draft');
const parts = all('[data-part]');
const versions = [
  [parts[0].textContent, 'wound', 'vanished'],
  [parts[1].textContent, 'I could see inside each carriage.', 'Every window held a different life.'],
  [parts[2].textContent, 'In the last one, a man looked up and waved.', 'In the last window I saw my own reflection.']
];
const indices = [0, 0, 0];
let scope = 0;
const fade = $('#fade');
const overflow = $('#overflow');
const drawer = $('#drawer');
const landing = $('#landing');
let inserted = false;

function highlight() {
  parts.forEach((part, i) => part.classList.toggle('current', i === scope));
  $('#count').textContent = (indices[scope] + 1) + ' of ' + versions[scope].length;
  const faded = parts[scope].classList.contains('faded');
  fade.setAttribute('aria-pressed', faded);
  $('#fade span').textContent = faded ? 'Revive' : 'Fade';
}
const selectScope = choices('#scope', index => {
  scope = index;
  highlight();
});
function cycle(step) {
  const part = parts[scope];
  indices[scope] = wrap(indices[scope] + step, versions[scope].length);
  const text = part.querySelector('span') || part;
  text.textContent = versions[scope][indices[scope]];
  highlight();
  if (!reduced.matches) part.animate([{ opacity: .3 }, {}], { duration: 180 });
}
parts.forEach((part, i) => {
  part.onclick = () => {
    selectScope(i);
    cycle(1);
  };
});
$('#prev').onclick = () => cycle(-1);
$('#next').onclick = () => cycle(1);
fade.onclick = () => {
  parts[scope].classList.toggle('faded');
  highlight();
};
highlight();

function showOverflow(open) {
  drawer.hidden = !open;
  overflow.setAttribute('aria-expanded', open);
  $('#spare').hidden = inserted;
  $('#empty').hidden = !inserted;
  $('#insert').textContent = inserted ? 'Stash again' : 'Insert at cursor';
  landing.textContent = open || inserted ? $('#spare').textContent : '';
  landing.classList.toggle('preview', open && !inserted);
}
overflow.onclick = () => showOverflow(drawer.hidden);
$('#insert').onclick = () => {
  inserted = !inserted;
  showOverflow(true);
};
draft.onkeydown = event => {
  if (event.altKey || event.metaKey || event.ctrlKey) return;
  if (event.key === 'Escape' && !drawer.hidden) {
    showOverflow(false);
    overflow.focus();
  }
  if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
    event.preventDefault();
    cycle(event.key === 'ArrowRight' ? 1 : -1);
  }
};
for (const link of all('a[href="#alternatives"]')) {
  link.onclick = () => draft.focus({ preventScroll: true });
}

// Keep a still underneath the film for reduced motion and blocked playback.
const film = $('video');
function stopFilm() {
  film.pause();
  film.hidden = true;
}
function play() {
  film.currentTime = 0;
  film.play().catch(() => {
    if (film.paused) film.hidden = true;
  });
}
film.onplaying = () => { film.hidden = false; };
film.onended = stopFilm;
reduced.onchange = stopFilm;
const observer = new IntersectionObserver(entries => {
  if (!entries[0].isIntersecting) return;
  observer.disconnect();
  if (!reduced.matches) play();
}, { threshold: .35 });
observer.observe($('.film'));

function show(selector, index) {
  all(selector).forEach((element, i) => { element.hidden = i !== index; });
}
const pass = choices('#passes', index => {
  observer.disconnect();
  stopFilm();
  show('.film picture', index);
  show('#lens .detail p', index);
  if (!index && !reduced.matches) play();
});
$('#replay').onclick = () => {
  pass(0);
  // Explicit replay is still available when automatic motion is off.
  if (reduced.matches) play();
};
matchMedia('(max-width: 700px)').onchange = () => {
  stopFilm();
  film.load();
};
const service = choices('#service', index => {
  show('.settings img', index);
  show('#local .detail p', index);
});

// Palette commands run the demos instead of just linking to a section.
const palette = $('dialog');
const input = $('input');
const results = $('#results');
const commands = [
  ['Next alternative', '⌥ ]', draft, () => cycle(1)],
  ['Previous alternative', '⌥ [', draft, () => cycle(-1)],
  ['Ghost or revive text', '⌘ /', draft, () => fade.click()],
  ['Toggle Overflow', '⇧ ⌘ D', draft, () => overflow.click()],
  ['Scan with Lens', '⌘ K', $('#lens'), () => pass(0)],
  ['Lens: Typos', '', $('#lens'), () => pass(1)],
  ['Lens: Marks', '', $('#lens'), () => pass(2)],
  ['Lens: Trim', '', $('#lens'), () => pass(3)],
  ['Local AI', '', $('#local'), () => service(0)],
  ['Cloud AI', '', $('#local'), () => service(1)],
  ['Keyboard and Vim', '', $('#keyboard')],
  ['Native speed', '', $('#speed')]
];
let matches = [];
let selected = 0;
function choose(index) {
  selected = index;
  for (const [i, row] of [...results.children].entries()) {
    row.setAttribute('aria-selected', i === index);
  }
  const row = results.children[index];
  if (!row) {
    input.removeAttribute('aria-activedescendant');
    return;
  }
  input.setAttribute('aria-activedescendant', row.id);
  row.scrollIntoView({ block: 'nearest', behavior: 'instant' });
}
function run(index) {
  if (!matches[index]) return;
  const [, , target, action] = matches[index];
  palette.close();
  action?.();
  if (target !== draft) target.tabIndex = -1;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'center' });
}
function filter() {
  const query = input.value.trim().toLowerCase();
  matches = commands.filter(([name]) => name.toLowerCase().includes(query));
  $('#none').hidden = matches.length > 0;
  results.replaceChildren(...matches.map(([name, keys], i) => {
    const row = document.createElement('li');
    row.id = 'command-' + i;
    row.setAttribute('role', 'option');
    row.textContent = name;
    const shortcut = document.createElement('kbd');
    shortcut.textContent = keys;
    row.append(shortcut);
    row.onclick = () => run(i);
    row.onpointermove = () => { if (selected !== i) choose(i); };
    return row;
  }));
  choose(0);
}
function openPalette() {
  palette.showModal();
  input.value = '';
  filter();
  input.focus();
}
for (const button of all('[data-open]')) button.onclick = openPalette;
$('#close').onclick = () => palette.close();
palette.onclick = event => {
  if (event.target === palette) palette.close();
};
input.oninput = filter;
input.onkeydown = event => {
  if (event.isComposing || !matches.length) return;
  if (event.key === 'Enter') run(selected);
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    choose(wrap(selected + (event.key === 'ArrowDown' ? 1 : -1), matches.length));
  }
};
document.addEventListener('keydown', event => {
  const key = event.key.toLowerCase();
  const cmd = event.metaKey || event.ctrlKey;
  if (cmd && key === 'p' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    if (!event.repeat) palette.open ? palette.close() : openPalette();
    return;
  }
  if (palette.open) return;
  if (cmd && key === 'k' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    pass(0);
    $('#lens').scrollIntoView({ block: 'center' });
    return;
  }
  const bounds = draft.getBoundingClientRect();
  if (bounds.top >= innerHeight || bounds.bottom <= 0) return;
  if (event.altKey && ['BracketLeft', 'BracketRight'].includes(event.code)) {
    event.preventDefault();
    cycle(event.code === 'BracketLeft' ? -1 : 1);
  }
  if (!cmd || event.altKey) return;
  if (key === '/') {
    event.preventDefault();
    fade.click();
  } else if (event.shiftKey && key === 'd') {
    event.preventDefault();
    overflow.click();
  } else if (key === 'enter' && !drawer.hidden) {
    event.preventDefault();
    $('#insert').click();
  }
});
