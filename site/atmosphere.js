'use strict';

const atmosphere = (() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const sky = document.querySelector('.sky');
  const echo = document.querySelector('.footer-sky');
  const draft = document.querySelector('.draft');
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
    const textures = ['uFrom','uTo','uCraft','uNoise'].map((name, i) => {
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
    const noise = Uint8Array.from({ length: 256*256*4 }, () => (seed = seed * 16807 % 2147483647) & 255);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 256, 256, 0, gl.RGBA, gl.UNSIGNED_BYTE, noise);
    function bind(i) {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, textures[i]);
    }
    function upload(i, map) {
      bind(i);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, map);
    }
    upload(2, craft);
    return {
      resize() {
        gl.viewport(0, 0, canvas.width, canvas.height);
        upload(1, landscape.map(to, width, scale));
        gl.uniform1i(u.uFrozen, false);
        // Both samplers must be complete, including on the very first frame.
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, textures[1]);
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
          bind(0);
        }
        gl.uniform1i(u.uFrozen, interrupted);
      },
      prepare(map) { upload(1, map); map.close?.(); },
      draw() {
        gl.uniform4fv(u.fromState, from);
        gl.uniform4fv(u.toState, to);
        gl.uniform1f(u.uTransition, progress);
        gl.uniform2fv(u.uOrigin, origin);
        gl.uniform2fv(u.uPointer, pointer);
        gl.uniform2fv(u.uPulse, ripple);
        gl.uniform1f(u.uAge, time - pulseAt);
        gl.uniform1f(u.uWidth, width);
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
      ctx.drawImage(map, 0, 0, width, 760);
      const x = ((ride === 2 ? .62 : .21) * width + time * [36,52,22][ride]) % (width + 310);
      const y = [386, landscape.road(x / width, width), 97 - 12 * x / width][ride];
      ctx.drawImage(craft, 0, ride * 128, 640, 128, x - 300, y - 32, 320, 64);
      ctx.fillStyle = weather ? '#ffffffe5' : '#ffe3a899';
      for (let i = 0; i < width / 3; i++) {
        const v = time * [8,324,30][weather] * (1 + i % 4 * .2);
        const dx = (i * 371.4 + width - v * .22 % width) % width;
        const dy = (i * i * .73 + v) % 760;
        ctx.fillRect(dx, dy, 1, [1,9,2][weather]);
      }
    }
    return {
      resize() { output.width = canvas.width; output.height = canvas.height; current = landscape.map(to, width, scale); },
      change() { previous?.close?.(); previous = current; },
      prepare(map) { current = map; },
      draw() {
        ctx.setTransform(canvas.width / width, 0, 0, canvas.height / 760, 0, 0);
        if (progress < 1) draw(previous, from);
        ctx.globalAlpha = progress * progress * (3 - 2 * progress);
        draw(current, to);
        ctx.globalAlpha = 1;
      }
    };
  }

  function renderer() {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false });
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
    const backdrop = sky.getBoundingClientRect();
    const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    const radius = Math.hypot(Math.max(x, backdrop.width - x),
      Math.max(y - backdrop.top, backdrop.bottom - y));
    const previous = desired[0] === 1 ? '#2e2539' : '#fff5e7';
    const now = performance.now();
    for (const el of lettering) {
      const box = el.getBoundingClientRect();
      // A quick second edit starts from the partial exposure, not a flash
      // of the previous destination colour. Skip fronts still below the ink.
      if (!wash) el.style.setProperty('--prior', `linear-gradient(${previous},${previous})`);
      else if (wash.front > y - box.bottom - 74) {
        el.style.setProperty('--prior', getComputedStyle(el).backgroundImage);
      }
      el.style.setProperty('--source', (x - box.left) + 'px ' + (y - box.top) + 'px');
      el.style.setProperty('--front', '-100px');
      el.classList.add('exposing');
    }
    wash = { radius, start: now, front: -100 };
  }
  function develop(now) {
    const t = Math.min(1, Math.max(0, (now - wash.start) / 850));
    wash.front = wash.radius * (1.46 * t*t*(3-2*t) - .23);
    for (const el of lettering) {
      el.style.setProperty('--front', wash.front + 'px');
      if (t === 1 || still.matches) {
        el.classList.remove('exposing');
        el.style.removeProperty('--prior');
      }
    }
    if (t === 1 || still.matches) wash = null;
  }

  let engine = renderer(), mirrorDirty = true;
  let width, scale, frame, last, start, time = 0, pulseAt = -1, progress = 1;
  let from = [0,0,0,0], to = from;
  let origin = [.5,.8], ripple = origin;
  let pointer = [.5,.5], target = pointer;
  const visible = new Set([sky]);
  function center(rect) {
    const bounds = sky.getBoundingClientRect();
    return [(rect.left + rect.width / 2 - bounds.left) / bounds.width,
      (rect.top + rect.height / 2 - bounds.top) / bounds.height];
  }
  function render(now) {
    frame = null;
    if (wash) develop(now);
    if (!visible.size || document.hidden) { last = null; return; }
    if (!still.matches) {
      time += last ? Math.min(.05, (now - last) / 1000) : 0;
      last = now;
      pointer = pointer.map((v, i) => v + .065 * (target[i] - v));
      if (progress < 1) progress = Math.max(0, Math.min(1, (now - start) / 850));
    }
    engine.draw();
    if (visible.has(echo) || (mirrorDirty && progress === 1)) {
      mirror.drawImage(sky.firstChild, 0, 0, footer.width, footer.height);
      mirrorDirty = false;
    }
    if (!still.matches) schedule();
  }
  function schedule() { frame ??= requestAnimationFrame(render); }
  function resize(force = false) {
    const height = Math.round((draft.getBoundingClientRect().top - sky.getBoundingClientRect().top) / .585);
    const w = sky.clientWidth;
    if (!w || !height) return;
    const density = Math.min(2, devicePixelRatio, 4096 / w);
    const cw = Math.round(w * density), ch = Math.round(height * density);
    if (!force && canvas.width === cw && canvas.height === ch) return;
    sky.style.height = height + 'px';
    canvas.width = footer.width = cw;
    canvas.height = footer.height = ch;
    width = w / height * 760;
    scale = ch / 760;
    progress = 1;
    to = desired;
    generation++;
    mirrorDirty = true;
    engine.resize();
    schedule();
  }
  // Discard out-of-order work, including any map made at a stale size.
  let desired = to, generation = 0;
  let worker;
  if (window.OffscreenCanvas && window.Worker && location.protocol !== 'file:') {
    worker = new Worker('landscape.js');
    worker.onmessage = ({ data: { id, image } }) => {
      if (id === generation) commit(image);
      else image.close();
    };
    worker.onerror = () => {
      worker.terminate();
      worker = null;
      if (to !== desired) commit(landscape.map(desired, width, scale));
    };
  }
  resize();
  const sizing = new ResizeObserver(() => resize());
  sizing.observe(document.querySelector('.intro'));
  sizing.observe(document.querySelector('.draft-wrap'));
  const observer = new IntersectionObserver(entries => {
    for (const e of entries) {
      if (e.isIntersecting) visible.add(e.target); else visible.delete(e.target);
    }
    schedule();
  }, { rootMargin: '100px' });
  observer.observe(sky);
  observer.observe(echo);
  addEventListener('pointermove', e => {
    if (!still.matches && visible.has(sky)) target = center({ left: e.clientX, top: e.clientY, width: 0, height: 0 });
  }, { passive: true });
  canvas.addEventListener('webglcontextlost', e => { e.preventDefault(); cancelAnimationFrame(frame); frame = null; });
  canvas.addEventListener('webglcontextrestored', () => { engine = renderer(); resize(true); });
  document.addEventListener('visibilitychange', schedule);
  still.addEventListener('change', () => {
    time = 0;
    pulseAt = -1;
    pointer = target = [.5,.5];
    progress = 1;
    schedule();
  });
  function pulse(rect) {
    if (still.matches) return;
    pulseAt = time;
    ripple = center(rect);
  }
  let source, requestedAt;
  function commit(map) {
    engine.change(progress < 1);
    from = to;
    to = desired;
    engine.prepare(map);
    origin = source;
    mirrorDirty = true;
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
    generation++;
    if (worker) worker.postMessage({ id: generation, indices: desired, width, scale });
    else commit(landscape.map(desired, width, scale));
  }
  return { change, pulse };
})();
