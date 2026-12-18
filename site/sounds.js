'use strict';

// The native defaults (src/prefs/sound.rs): Classic ticks and Liquid / Airy Silk.
const draftSounds = (() => {
  const cinema = document.querySelector('.cinema');
  const muted = () => document.hidden || cinema.querySelector('video[aria-hidden=false]').muted;
  const ticks = new Map();
  const clips = new Map();
  let context, burst, lens;

  function unlock() {
    if (muted() || !window.AudioContext || navigator.userActivation?.isActive === false) return false;
    try {
      context ??= new AudioContext({ sampleRate: 48000 });
      if (context.state !== 'running') context.resume().catch(() => {});
      return true;
    } catch {
      return false; // The demo also works without an audio device.
    }
  }

  // Opening the audio device can take longer than a frame. Start on the
  // press, so the first release can play the tick and start the GPU wash.
  document.querySelector('.draft').addEventListener('pointerdown', unlock, { once: true });

  // src/sound.rs::tick: sample the triangle directly (a browser oscillator is band-limited).
  function classicTick(hz) {
    const buffer = context.createBuffer(1, 2400, 48000);
    const samples = buffer.getChannelData(0);
    for (let i = 0; i < samples.length; i++) {
      const t = i / 48000;
      if (t >= .034) break;
      const level = t < .003 ? .3 * t / .003
        : t < .03 ? .3 * (.001 / .3) ** ((t - .003) / .027)
        : .001 * (1 - (t - .03) / .004);
      const p = (hz * t) % 1;
      samples[i] = level * (p < .25 ? 4 * p : p < .75 ? 2 - 4 * p : 4 * p - 4);
    }
    return buffer;
  }

  function tick(part, from, to) {
    const now = performance.now();
    if (burst?.part !== part || now - burst.last > 1750) burst = { part, home: from };
    burst.last = now;
    if (!unlock()) return;
    const hz = to === burst.home ? 1500 : 1900;
    if (!ticks.has(hz)) ticks.set(hz, classicTick(hz));
    const source = context.createBufferSource();
    source.buffer = ticks.get(hz);
    source.connect(context.destination);
    source.start();
  }

  const cosine = x => .5 * (1 - Math.cos(Math.PI * x));

  // Match sound_audio.rs's 20ms AAC seam correction. Subtract the DC offset
  // once afterwards, since the seam only depends on the endpoint difference.
  function smoothLoop(buffer) {
    const edge = buffer.sampleRate * .02;
    for (let c = 0; c < buffer.numberOfChannels; c++) {
      const data = buffer.getChannelData(c);
      const last = data.length - 1;
      const delta = (data[last] - data[0]) / 2;
      for (let i = 0; i < edge; i++) {
        const correction = delta * (1 - cosine(i / edge));
        data[i] += correction;
        data[last - i] -= correction;
      }
      const dc = data.reduce((sum, value) => sum + value, 0) / data.length;
      for (let i = 0; i < data.length; i++) data[i] -= dc;
    }
  }

  function clip(name) {
    if (!clips.has(name)) {
      const pending = fetch(`./assets/audio/beam_airy_silk_${name}.m4a`)
        .then(response => response.arrayBuffer())
        .then(bytes => context.decodeAudioData(bytes))
        .then(buffer => {
          if (name === 'loop') smoothLoop(buffer);
          return buffer;
        })
        .catch(() => { clips.delete(name); }); // Unsupported codec or offline.
      clips.set(name, pending);
    }
    return clips.get(name);
  }

  function fade(gain, level, from, to, start, duration) {
    gain.cancelScheduledValues(start);
    gain.setValueAtTime(level * cosine(from), start);
    for (let i = 1; i <= 32; i++) {
      const progress = i / 32;
      gain.linearRampToValueAtTime(level * cosine(from + (to - from) * progress), start + duration * progress);
    }
  }

  async function playLens(loop) {
    const cue = lens = { loop };
    const buffer = await clip(loop ? 'loop' : 'reveal');
    if (!buffer || lens !== cue || muted() || context.state !== 'running') return;
    const source = cue.source = context.createBufferSource();
    source.buffer = buffer;
    source.loop = loop;
    const volume = context.createGain();
    source.connect(volume).connect(context.destination);
    cue.gain = volume.gain;
    cue.start = context.currentTime;
    if (loop) fade(cue.gain, .72, 0, 1, cue.start, .25);
    else cue.gain.value = .88;
    source.onended = () => { if (lens === cue) lens = null; };
    source.start(cue.start);
  }

  function stop() {
    const cue = lens;
    lens = null; // Also invalidates any in-flight fetch/decode.
    if (!cue?.source) return;
    const now = context.currentTime;
    const progress = cue.loop ? Math.min(1, (now - cue.start) / .25) : 1;
    const duration = cue.loop ? .3 * progress : .025;
    fade(cue.gain, cue.loop ? .72 : .88, progress, 0, now, duration);
    cue.source.stop(now + duration);
  }

  function finish() {
    // Let an audible reveal ring out, but don't play a late network response.
    if (!lens?.source || lens.loop) stop();
  }

  function scan(reducedMotion = false) {
    stop();
    if (!unlock()) return;
    clip('reveal');
    playLens(!reducedMotion);
  }

  // As in window_lab.rs, crossfade when results arrive, before marks appear.
  function reveal() {
    if (!lens?.loop) return;
    stop();
    playLens(false);
  }

  document.addEventListener('visibilitychange', () => { if (document.hidden) stop(); });
  cinema.addEventListener('volumechange', () => { if (muted()) stop(); }, true);
  return { tick, scan, reveal, finish, stop };
})();
