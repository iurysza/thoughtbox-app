'use strict';

// The two windows share a clock and a light source. Paint the expensive
// projections only on resize. At night only the narrow train strip redraws.
const atmosphere = (() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const views = ['.sky', '.footer-sky'].map(selector => {
    const host = document.querySelector(selector);
    const plate = document.createElement('div');
    const print = document.createElement('canvas');
    const flare = document.createElement('div');
    plate.className = 'plate';
    flare.className = 'flare';
    plate.append(print);
    host.append(plate, flare);
    return { host, plate, print, flare, footer: selector === '.footer-sky' };
  });
  let paper = false, frame = 0, last = 0, elapsed = 0, impulse = 0;
  let x = 0, y = 0, aimX = 0, aimY = 0;

  function glow(ctx, cx, cy, radius, stops) {
    const g = ctx.createRadialGradient(cx, cy, 0, cx, cy, radius);
    for (const [at, color] of stops) g.addColorStop(at, color);
    ctx.fillStyle = g;
    ctx.fillRect(cx - radius, cy - radius, 2 * radius, 2 * radius);
  }

  function daylight(ctx, w, h, footer) {
    // Fixed seed: the same plane tree at both ends of the page, including
    // when the viewport changes or the reader requests a still frame.
    let seed = 1931;
    const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    const shade = ctx.createLinearGradient(0, 0, w * .88, h * .53);
    ['#cebaba', '#f7e1d6', '#fff4e3', '#fbe5da', '#ddc6c1'].forEach((color, i) => shade.addColorStop(i / 4, color));
    ctx.fillStyle = shade;
    ctx.fillRect(0, 0, w, h);

    ctx.save();
    ctx.translate(0, footer ? h * .2 : 0);
    ctx.transform(1, -.28, -.58, 1, 0, 0);
    const pitch = Math.max(168, w * .26);
    for (let i = 0; i < 7; i++) {
      const left = pitch * (i - .52);
      const pane = ctx.createLinearGradient(left, 0, left + pitch, 0);
      for (const [at, color] of [[0, '#673f6326'], [.09, '#673f631f'], [.18, '#fff8de66'], [.27, '#fff1c933'], [.86, '#fffbe940'], [1, '#673f6326']]) {
        pane.addColorStop(at, color);
      }
      ctx.fillStyle = pane;
      ctx.fillRect(left, -h, pitch + 1, h * 4);
    }
    ctx.fillStyle = '#72465b1f';
    ctx.fillRect(-w, h * .49, w * 4, 22);
    ctx.fillStyle = '#fff6db70';
    ctx.fillRect(-w, h * .49 + 22, w * 4, 10);
    ctx.restore();

    // Draw the negative space of daylight through overlapping leaves.
    function twig(px, py, angle, length, level) {
      const dx = Math.cos(angle) * length, dy = Math.sin(angle) * length;
      ctx.beginPath();
      ctx.moveTo(px, py);
      ctx.quadraticCurveTo(px + dx * .6, py + dy * .4, px + dx, py + dy);
      ctx.strokeStyle = '#48294838';
      ctx.lineWidth = level ** 1.8;
      ctx.stroke();
      if (level > 1) {
        for (const dir of [-1, 1]) twig(px + dx, py + dy, angle + dir * (.16 + random() * .66), length * (.65 + random() * .26), level - 1);
      } else {
        for (let j = 0; j < 11; j++) {
          const lx = px + dx + (random() - .5) * 114, ly = py + dy + (random() - .5) * 94;
          ctx.fillStyle = random() < .18 ? '#fff9d985' : '#53355632';
          ctx.beginPath();
          ctx.ellipse(lx, ly, 13 + random() * 28, 5 + random() * 8, angle + random() * 2, 0, 2 * Math.PI);
          ctx.fill();
        }
      }
    }
    twig(-55, h * .58, -.92, Math.min(163, w * .15), 5);
    twig(w + 20, -45, 2.15, Math.min(141, w * .14), 5);
    glow(ctx, w * .49, h * .22, w * .41, [[0, '#fff5e3ee'], [.5, '#fff5e3ae'], [1, '#fff5e300']]);
    glow(ctx, w * .17, h * .32, 235, [[0, '#fffad6a1'], [.48, '#ffd29737'], [1, '#fc935000']]);
  }

  function train(view, time) {
    const { print, compact } = view;
    const ctx = print.getContext('2d');
    const w = print.width, h = print.height;
    ctx.clearRect(0, 0, w, h);
    // Endpoints are the two cuttings in the original illustration.
    const left = compact ? .13 : .051, right = compact ? .883 : .343;
    const car = w * (compact ? .071 : .023);
    const span = (right - left) * w + 9 * car;
    const head = left * w + ((5.5 + time * .38) * car % span);
    ctx.save();
    ctx.beginPath();
    ctx.rect(left * w, 0, (right - left) * w, h);
    ctx.clip();
    ctx.translate(head, h / 2);
    ctx.scale(car / 80, car / 80);
    const lx = 1 + .18 * Math.sin(time * 2.1) + impulse;
    ctx.fillStyle = '#160e26';
    for (let i = 0; i < 9; i++) {
      ctx.save();
      ctx.translate(-80 * (i + 1), 0);
      ctx.fillStyle = '#271a31';
      ctx.beginPath();
      ctx.roundRect(1, -22, 79, 22, [5, i ? 5 : 20, 1, 1]);
      ctx.fill();
      ctx.fillStyle = '#e79c6d';
      ctx.fillRect(3, -20, i ? 75 : 63, 1.8);
      ctx.fillRect(2, -4, 77, 1);
      for (let k = 0; k < 7; k++) {
        ctx.fillStyle = (k + i * 5) % 8 ? '#fff7c0' : '#a66c55';
        ctx.fillRect(6 + k * 9.5, -16, 7.5, 8);
      }
      ctx.translate(38, -11);
      ctx.scale(1.7, .74);
      glow(ctx, 0, 0, 42, [[0, '#ffb348a8'], [.5, '#ff8e3966'], [1, '#ed453700']]);
      ctx.restore();
    }
    glow(ctx, 0, -8, 61 * lx, [[0, '#fffde8'], [.08, '#fff2ad'], [.22, '#ffb44699'], [1, '#ff7b1300']]);
    ctx.restore();
  }

  function prepare(view) {
    const { host, plate, print, footer } = view;
    const w = host.clientWidth + 48;
    const compact = view.compact = w <= 748;
    const h = paper ? host.clientHeight + 80 : compact ? Math.min(w * 1.69, 830) : Math.min(Math.max(640, w * .55), 900);
    const track = footer ? host.clientHeight * .74 : document.querySelector('.draft-wrap').offsetTop + document.querySelector('.mast').offsetHeight - (compact ? 27 : 36);
    plate.style.height = h + 'px';
    view.offset = paper ? -40 : track - h * .66;
    print.style.height = (paper ? h : 64) + 'px';
    print.style.transform = `translateY(${paper ? 0 : h * .66 - 32}px)`;
    // Diffuse shadows need very little resolution. Keep the train at Retina.
    const scale = paper ? .4 : Math.min(2, devicePixelRatio);
    print.width = Math.round(w * scale);
    print.height = Math.round((paper ? h : 64) * scale);
    if (paper) {
      const ctx = print.getContext('2d');
      ctx.scale(scale, scale);
      daylight(ctx, w, h, footer);
    }
    paint(view, still.matches ? 0 : elapsed);
  }

  function paint(view, time) {
    const { plate, flare, footer } = view;
    if (!paper) train(view, time);
    const depth = still.matches ? 0 : Math.min(1, (footer ? document.body.scrollHeight - scrollY - innerHeight : scrollY) / innerHeight);
    const drift = paper ? Math.sin(time * .22) * 7 : 0;
    plate.style.transform = `translate3d(${drift - x * 10}px,${view.offset + depth * 16 - y * 7}px,0) skewX(${paper ? x * .9 + drift * .07 : 0}deg)`;
    flare.style.transform = `translate3d(${x * 41}vw,${y * 17 + depth * 10}%,0) scale(${1 + impulse * .35})`;
    flare.style.opacity = .58 + impulse * .42;
  }

  function tick(now) {
    const dt = Math.min(.05, (now - last) / 1000);
    elapsed += dt;
    last = now;
    x += (aimX - x) * (1 - Math.exp(-dt * 4));
    y += (aimY - y) * (1 - Math.exp(-dt * 4));
    impulse *= Math.exp(-dt * 2.8);
    for (const view of views) if (view.visible) paint(view, elapsed);
    frame = requestAnimationFrame(tick);
  }

  function schedule() {
    cancelAnimationFrame(frame);
    if (still.matches) {
      x = y = impulse = 0;
      for (const view of views) paint(view, 0);
    } else if (!document.hidden && views.some(view => view.visible)) {
      last = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  const observer = new IntersectionObserver(entries => {
    for (const entry of entries) views.find(view => view.host === entry.target).visible = entry.isIntersecting;
    schedule();
  });
  const resize = new ResizeObserver(() => views.forEach(prepare));
  for (const { host } of views) {
    observer.observe(host);
    resize.observe(host);
  }
  resize.observe(document.querySelector('.intro'));
  still.addEventListener('change', schedule);
  document.addEventListener('visibilitychange', schedule);
  document.addEventListener('pointermove', event => {
    aimX = event.clientX / innerWidth * 2 - 1;
    aimY = event.clientY / innerHeight * 2 - 1;
  }, { passive: true });
  return {
    setScene(id) {
      paper = id === 'essay';
      views.forEach(prepare);
    },
    pulse() { if (!still.matches) impulse = 1; }
  };
})();
