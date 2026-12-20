'use strict';

const atmosphere = (() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const coarse = matchMedia('(pointer: coarse)');
  const sky = document.querySelector('.sky');
  const echo = document.querySelector('.footer-sky');
  const draft = document.querySelector('.draft');
  const cinema = document.querySelector('.cinema');
  const canvas = document.createElement('canvas');
  const footer = document.createElement('canvas');
  const mirror = footer.getContext('2d');
  const craft = landscape.craft();
  sky.append(canvas);
  echo.append(footer);

  function gpu(gl) {
    const program = gl.createProgram();
    function attach(type, code) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, code);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
    }
    attach(gl.VERTEX_SHADER, `#version 300 es
      out vec2 uv;
      void main() {
        vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1);
        gl_Position = vec4(p*2.-1.,0.,1.);
        uv = vec2(p.x,1.-p.y);
      }`);
    attach(gl.FRAGMENT_SHADER, worldShader);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
    gl.useProgram(program);
    const u = {};
    for (let i = 0; i < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); i++) {
      const { name } = gl.getActiveUniform(program, i);
      u[name] = gl.getUniformLocation(program, name);
    }
    const textures = ['uFrom','uTo','uCraft','uNoise','uFromFront','uToFront'].map((name, i) => {
      const tex = gl.createTexture();
      gl.uniform1i(u[name], i);
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      if (name !== 'uNoise') {
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      }
      return tex;
    });
    let seed = 1551;
    const noise = new Uint8Array(256 * 256 * 4);
    for (let i = 0; i < noise.length; i++) noise[i] = (seed = seed * 16807 % 2147483647) & 255;
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 256, 256, 0, gl.RGBA, gl.UNSIGNED_BYTE, noise);
    function bind(i) {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, textures[i]);
    }
    function upload(i, map) {
      bind(i);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, map);
    }
    let stateDirty = true;
    let baked = false;
    // Ground behind the vehicles in one unit, foreground pines in another.
    function uploadLayers(map) {
      upload(1, map.ground);
      upload(5, map.front);
      map.ground.close?.();
      map.front.close?.();
      baked = true;
    }
    function syncSamplers() {
      gl.uniform1i(u.uFrozen, false);
      // Both samplers must be complete, including on the very first frame.
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, textures[1]);
      gl.activeTexture(gl.TEXTURE4);
      gl.bindTexture(gl.TEXTURE_2D, textures[5]);
    }
    upload(2, craft);
    return {
      hasTerrain() { return baked; },
      resize(syncBake = true) {
        gl.viewport(0, 0, canvas.width, canvas.height);
        if (syncBake || !baked) uploadLayers(landscape.map(to, width, scale));
        syncSamplers();
        gl.uniform1f(u.uWidth, width);
        stateDirty = true;
      },
      change(interrupted) {
        if (interrupted) {
          // Repaint before copying: the default framebuffer isn't preserved
          // between frames. Keep the exact half-exposed image on rapid clicks.
          this.draw();
          bind(0);
          gl.copyTexImage2D(gl.TEXTURE_2D, 0, gl.RGB, 0, 0, canvas.width, canvas.height, 0);
        } else {
          [textures[0], textures[1]] = [textures[1], textures[0]];
          [textures[4], textures[5]] = [textures[5], textures[4]];
          bind(0);
          bind(4);
        }
        gl.uniform1i(u.uFrozen, interrupted);
        stateDirty = true;
      },
      prepare(map) { uploadLayers(map); stateDirty = true; },
      replace(map) { uploadLayers(map); syncSamplers(); stateDirty = true; },
      markDirty() { stateDirty = true; },
      draw() {
        if (stateDirty) {
          gl.uniform4fv(u.fromState, from);
          gl.uniform4fv(u.toState, to);
          gl.uniform2fv(u.uOrigin, origin);
          gl.uniform2fv(u.uPulse, ripple);
          gl.uniform1f(u.uWidth, width);
          stateDirty = false;
        }
        gl.uniform1f(u.uTransition, progress);
        gl.uniform2f(u.uPointer, pointer[0], pointer[1]);
        gl.uniform1f(u.uAge, time - pulseAt);
        gl.uniform1f(u.uTime, time);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      }
    };
  }

  function fallback(output) {
    const ctx = output.getContext('2d');
    let previous, current;
    function draw(map, state) {
      const [hour, ride, place, weather] = state;
      if (place === 1) {
        ctx.fillStyle = landscape.palettes[hour].sea;
        ctx.fillRect(0, 0, width, 760);
        ctx.fillStyle = landscape.palettes[hour].light + 'aa';
        for (let i = 0; i < 145; i++) {
          const x = width * (hour === 2 ? .83 : .69) + Math.sin(i*17) * (i % 96);
          ctx.fillRect(x + Math.sin(i + time) * 7, 313 + i, 8 + i % 23, .85);
        }
      }
      ctx.drawImage(map.ground, 0, 0, width, 760);
      const x = ((ride === 2 ? .62 : .21) * width + time * [36,52,22][ride]) % (width + 310);
      if (ride === 1) {
        // Same pivot as the shader: midway between the wheels, on the road.
        const cx = x - 24;
        ctx.save();
        ctx.translate(cx, landscape.road(cx));
        ctx.rotate(Math.atan(landscape.roadSlope(cx)));
        ctx.drawImage(craft, 0, 128, 640, 128, -276, -32, 320, 64);
        ctx.restore();
      } else {
        const y = ride ? 97 - 12 * x / width : 386;
        ctx.drawImage(craft, 0, ride * 128, 640, 128, x - 300, y - 32, 320, 64);
      }
      // Foreground pines pass in front of the train and car.
      ctx.drawImage(map.front, 0, 0, width, 760);
      if (weather) precipitation(weather, hour);
      else motes();
    }
    // Fixed random drops in a few depth planes: each has its own place,
    // speed, length and strength, so nothing lines up in rows or columns.
    const drops = Array.from({ length: 420 }, (_, i) => {
      const r = n => { const v = Math.sin(i * 127.1 + n * 311.7) * 43758.5453; return v - Math.floor(v); };
      const depth = i % 4;
      return { x: r(1), y: r(2), depth, speed: .78 + .44 * r(3), len: .6 + .8 * r(4) * r(4), alpha: .4 + .6 * r(5), sway: r(6) * 6.28 };
    });
    function precipitation(weather, hour) {
      const rain = weather === 1;
      ctx.lineCap = 'round';
      for (const d of drops) {
        if (!rain && d.depth === 3 && d.x > .5) continue;
        const fall = time * d.speed * (rain ? [250,410,540,790][d.depth] : [22,31,44,60][d.depth]);
        const y = ((d.y * 860 + fall) % 860) - 50;
        const drift = rain ? -.22 * y : 14 * Math.sin(y * .0047 + time * .23 + d.sway) - .22 * fall + 9 * Math.sin(time * (.8 + d.speed) + d.sway);
        const x = (((d.x * (width + 300) + drift) % (width + 300)) + width + 300) % (width + 300) - 150;
        if (rain) {
          const len = [14,28,43,69][d.depth] * d.len;
          ctx.strokeStyle = hour === 1 ? '#5c6a7e' : '#c4d4ff';
          ctx.globalAlpha = Math.min(1, outerAlpha * d.alpha * [.16,.24,.3,.38][d.depth] * (hour === 1 ? .9 : 1));
          ctx.lineWidth = [.5,.7,.9,1.3][d.depth];
          ctx.beginPath();
          ctx.moveTo(x + .22 * len, y - len);
          ctx.lineTo(x, y);
          ctx.stroke();
        } else {
          ctx.fillStyle = '#f5f8ff';
          ctx.globalAlpha = outerAlpha * d.alpha * .8;
          ctx.beginPath();
          ctx.arc(x, y, [.6,1.1,1.8,2.6][d.depth] * (.6 + .6 * d.len), 0, 6.283);
          ctx.fill();
        }
      }
      ctx.globalAlpha = outerAlpha;
    }
    function motes() {
      ctx.fillStyle = '#ffe3a899';
      for (let i = 0; i < width / 3; i++) {
        const v = time * 8 * (1 + i % 4 * .2);
        const dx = (i * 371.4 + width - v * .22 % width) % width;
        const dy = (i * i * .73 + v) % 760;
        ctx.fillRect(dx, dy, 1, 1);
      }
    }
    let outerAlpha = 1;
    return {
      hasTerrain() { return Boolean(current); },
      resize(syncBake = true) {
        if (output !== canvas) { output.width = canvas.width; output.height = canvas.height; }
        if (syncBake || !current) current = landscape.map(to, width, scale);
      },
      change() { previous?.ground.close?.(); previous?.front.close?.(); previous = current; },
      prepare(map) { current = map; },
      replace(map) {
        current?.ground.close?.();
        current?.front.close?.();
        current = map;
      },
      markDirty() {},
      draw() {
        ctx.setTransform(canvas.width / width, 0, 0, canvas.height / 760, 0, 0);
        outerAlpha = 1;
        if (progress < 1 && previous) draw(previous, from);
        outerAlpha = ctx.globalAlpha = progress * progress * (3 - 2 * progress);
        draw(current, to);
        outerAlpha = ctx.globalAlpha = 1;
      }
    };
  }

  function renderer() {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'default' });
    if (!gl) return fallback(canvas);
    try { return gpu(gl); } catch (error) {
      console.warn('Landscape shader unavailable:', error.message);
      const replacement = document.createElement('canvas');
      canvas.replaceWith(replacement);
      return fallback(replacement);
    }
  }

  // Let the same soft wave that lights the mountains change the ink above
  // them. Its radius is measured in CSS pixels from the actual word.
  const lettering = [...document.querySelectorAll('.brand, .intro h1, .intro p')];
  let wash;
  function expose(rect) {
    const backdrop = getSkyRect();
    const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    const radius = Math.hypot(Math.max(x, backdrop.width - x),
      Math.max(y - backdrop.top, backdrop.bottom - y));
    const previous = desired[0] === 1 ? '#2e2539' : '#fff5e7';
    const now = performance.now();
    // Batch layout reads before style writes.
    const boxes = lettering.map(el => el.getBoundingClientRect());
    const priors = wash ? lettering.map((el, i) => (wash.front > y - boxes[i].bottom - 74 ? getComputedStyle(el).backgroundImage : null)) : null;
    for (let i = 0; i < lettering.length; i++) {
      const el = lettering[i], box = boxes[i];
      if (!wash) el.style.setProperty('--prior', `linear-gradient(${previous},${previous})`);
      else if (priors[i]) el.style.setProperty('--prior', priors[i]);
      el.style.setProperty('--source', Math.round(x - box.left) + 'px ' + Math.round(y - box.top) + 'px');
      el.style.setProperty('--front', '-100px');
      el.classList.add('exposing');
    }
    wash = { radius, start: now, front: -100, lastPx: -100 };
  }
  function develop(now) {
    const t = Math.min(1, Math.max(0, (now - wash.start) / 850));
    wash.front = wash.radius * (1.46 * t*t*(3-2*t) - .23);
    const px = Math.round(wash.front);
    const done = t === 1 || still.matches;
    if (done || px !== wash.lastPx) {
      wash.lastPx = px;
      for (const el of lettering) {
        el.style.setProperty('--front', px + 'px');
        if (done) {
          el.classList.remove('exposing');
          el.style.removeProperty('--prior');
        }
      }
    }
    if (done) wash = null;
  }

  let engine = renderer();
  let width, scale, frame, last, start, time = 0, pulseAt = -1, progress = 1;
  let from = [0,0,0,0], to = from;
  let origin = [.5,.8], ripple = origin;
  const pointer = [.5,.5], target = [.5,.5];
  const visible = new Set([sky]);
  let cinemaPlaying = false;
  let lastFooterDraw = 0;
  let resScale = 1;
  let slowFrames = 0;

  // Cache sky bounds so pointermove never forces synchronous layout.
  let skyRect = null;
  let skyRectDirty = true;
  function getSkyRect() {
    if (skyRectDirty || !skyRect) {
      skyRect = sky.getBoundingClientRect();
      skyRectDirty = false;
    }
    return skyRect;
  }
  addEventListener('scroll', () => { skyRectDirty = true; }, { passive: true });

  function center(rect) {
    const bounds = getSkyRect();
    return [(rect.left + rect.width / 2 - bounds.left) / bounds.width,
      (rect.top + rect.height / 2 - bounds.top) / bounds.height];
  }
  function stopLoop() {
    if (frame) {
      cancelAnimationFrame(frame);
      frame = null;
    }
    last = null;
  }
  function render(now) {
    frame = null;
    if (wash) develop(now);
    if (!visible.size || document.hidden || cinemaPlaying) { last = null; return; }
    const heroInView = visible.has(sky);
    const echoInView = visible.has(echo);
    const dtMs = last ? now - last : 16.67;
    if (!still.matches) {
      // Adaptive resolution governor: step down gently only under sustained heavy load.
      if (heroInView && progress === 1 && last) {
        if (dtMs > 28) {
          if (++slowFrames >= 18 && resScale > .72) {
            slowFrames = 0;
            resScale = Math.max(.72, +(resScale - .14).toFixed(2));
            resize(true);
          }
        } else {
          slowFrames = 0;
        }
      }
      // Footer-only echo runs smoothly at ~30fps when idle to halve GPU/readback cost.
      if (!heroInView && echoInView && progress === 1 && lastFooterDraw && (now - lastFooterDraw) < 31) {
        schedule();
        return;
      }
      time += last ? Math.min(.05, dtMs / 1000) : 0;
      last = now;
      pointer[0] += .065 * (target[0] - pointer[0]);
      pointer[1] += .065 * (target[1] - pointer[1]);
      if (progress < 1) progress = Math.max(0, Math.min(1, (now - start) / 850));
    }
    engine.draw();
    if (echoInView) {
      mirror.drawImage(sky.firstChild, 0, 0, footer.width, footer.height);
      lastFooterDraw = now;
    }
    if (!still.matches) schedule();
  }
  function schedule() {
    if (document.hidden || cinemaPlaying || !visible.size) {
      if (!wash) stopLoop();
      return;
    }
    frame ??= requestAnimationFrame(render);
  }
  // Discard out-of-order work, including any map made at a stale size.
  let desired = to, generation = 0;
  let pendingKind = null;
  let rebakeTimer = 0;
  let worker = null;
  let workerDisabled = !(window.OffscreenCanvas && window.Worker && location.protocol !== 'file:');
  function cancelRebake() {
    if (rebakeTimer) {
      clearTimeout(rebakeTimer);
      rebakeTimer = 0;
    }
  }
  function applyRebake(layers) {
    pendingKind = null;
    to = desired;
    progress = 1;
    engine.replace(layers);
    if (visible.size && !document.hidden && !cinemaPlaying) {
      engine.draw();
      if (visible.has(echo)) {
        mirror.drawImage(sky.firstChild, 0, 0, footer.width, footer.height);
        lastFooterDraw = performance.now();
      }
    }
    if (!still.matches) schedule();
  }
  function scheduleRebake(id) {
    cancelRebake();
    pendingKind = 'resize';
    rebakeTimer = setTimeout(() => {
      rebakeTimer = 0;
      if (id !== generation || pendingKind !== 'resize') return;
      const w = ensureWorker();
      if (w) w.postMessage({ id, indices: desired, width, scale });
      else applyRebake(landscape.map(desired, width, scale));
    }, 90);
  }
  function resize(force = false) {
    skyRectDirty = true;
    const draftTop = draft.getBoundingClientRect().top;
    const skyTop = getSkyRect().top;
    const echoRect = echo.getBoundingClientRect();
    const echoVisible = visible.has(echo) || (echoRect.bottom > -100 && echoRect.top < innerHeight + 100);
    const height = Math.round((draftTop - skyTop) / .585);
    const w = sky.clientWidth;
    if (!w || !height) return;
    // Phones sit 3x Retina pixels per CSS px: 1.75x keeps arches, windows and stars crisp
    // at ~1/3 of native fill-rate. Desktop stays at 1.25x; the governor still steps down.
    const maxDpr = (w <= 700 || coarse.matches) ? 1.75 : 1.25;
    const density = Math.min(maxDpr, devicePixelRatio || 1, 2560 / w) * resScale;
    const cw = Math.max(1, Math.round(w * density));
    const ch = Math.max(1, Math.round(height * density));
    if (!force && canvas.width === cw && canvas.height === ch) return;
    const syncBake = !engine.hasTerrain();
    sky.style.height = height + 'px';
    skyRectDirty = true;
    canvas.width = cw;
    canvas.height = ch;
    // Footer sky sits behind a soft mask at 0.53 opacity: 1.25x is sharp there and cheap to mirror.
    const echoScale = Math.min(1, 1.25 * resScale / density);
    footer.width = Math.max(1, Math.round(cw * echoScale));
    footer.height = Math.max(1, Math.round(ch * echoScale));
    width = w / height * 760;
    scale = ch / 760;
    progress = 1;
    if (syncBake) to = desired;
    generation++;
    lastFooterDraw = 0;
    engine.resize(syncBake);
    engine.draw();
    if (echoVisible) {
      mirror.drawImage(sky.firstChild, 0, 0, footer.width, footer.height);
      lastFooterDraw = performance.now();
    }
    if (syncBake) {
      cancelRebake();
      pendingKind = null;
    } else {
      scheduleRebake(generation);
    }
    schedule();
  }
  function ensureWorker() {
    if (worker || workerDisabled) return worker;
    try {
      // Same URL, version stamp included, as the page's own landscape.js: the
      // worker can never bake a road from a different release than the car.
      worker = new Worker(document.querySelector('script[src*="landscape.js"]').src);
      worker.onmessage = ({ data: { id, layers } }) => {
        if (id !== generation) {
          layers.ground.close();
          layers.front.close();
          return;
        }
        if (pendingKind === 'resize') applyRebake(layers);
        else commit(layers);
      };
      worker.onerror = () => {
        worker.terminate();
        worker = null;
        workerDisabled = true;
        if (pendingKind === 'resize') applyRebake(landscape.map(desired, width, scale));
        else if (to !== desired) commit(landscape.map(desired, width, scale));
      };
    } catch {
      workerDisabled = true;
    }
    return worker;
  }
  // Warm worker on first editor interaction so initial page load never double-fetches landscape.js.
  draft.addEventListener('pointerdown', ensureWorker, { once: true, passive: true });

  resize();
  const sizing = new ResizeObserver(() => resize());
  sizing.observe(document.querySelector('.intro'));
  sizing.observe(document.querySelector('.draft-wrap'));
  const observer = new IntersectionObserver(entries => {
    for (const e of entries) {
      if (e.isIntersecting) visible.add(e.target); else visible.delete(e.target);
    }
    if (visible.size) schedule(); else if (!wash) stopLoop();
  }, { rootMargin: '100px' });
  observer.observe(sky);
  observer.observe(echo);
  if (cinema) {
    cinema.addEventListener('play', () => { cinemaPlaying = true; stopLoop(); }, true);
    const resumeCinema = () => {
      cinemaPlaying = [...cinema.querySelectorAll('video')].some(v => !v.paused && !v.ended);
      if (!cinemaPlaying) schedule();
    };
    cinema.addEventListener('pause', resumeCinema, true);
    cinema.addEventListener('ended', resumeCinema, true);
  }
  addEventListener('pointermove', e => {
    if (!still.matches && visible.has(sky) && !cinemaPlaying) {
      const bounds = getSkyRect();
      target[0] = (e.clientX - bounds.left) / bounds.width;
      target[1] = (e.clientY - bounds.top) / bounds.height;
    }
  }, { passive: true });
  canvas.addEventListener('webglcontextlost', e => { e.preventDefault(); stopLoop(); });
  canvas.addEventListener('webglcontextrestored', () => { engine = renderer(); resize(true); });
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) stopLoop(); else schedule();
  });
  still.addEventListener('change', () => {
    time = 0;
    pulseAt = -1;
    pointer[0] = pointer[1] = target[0] = target[1] = .5;
    progress = 1;
    engine.markDirty();
    schedule();
  });
  function pulse(rect) {
    if (still.matches) return;
    pulseAt = time;
    ripple = center(rect);
    engine.markDirty();
  }
  let source, requestedAt;
  function commit(map) {
    pendingKind = null;
    engine.change(progress < 1);
    from = to;
    to = desired;
    engine.prepare(map);
    origin = source;
    lastFooterDraw = 0;
    progress = still.matches ? 1 : 0;
    start = requestedAt;
    schedule();
  }
  function change(indices, rect) {
    if (!still.matches && (wash || (desired[0] === 1) !== (indices[0] === 1))) expose(rect);
    source = center(rect);
    requestedAt = performance.now();
    pulse(rect);
    desired = indices.slice();
    cancelRebake();
    pendingKind = 'change';
    generation++;
    const w = ensureWorker();
    if (w) w.postMessage({ id: generation, indices: desired, width, scale });
    else commit(landscape.map(desired, width, scale));
  }
  return { change, pulse };
})();
