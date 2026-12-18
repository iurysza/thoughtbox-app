'use strict';

// Each reel keeps its own playhead. Only the selected one drives the transport.
function setupCinema(player) {
  const screening = player.closest('.screening');
  const reels = [...player.querySelectorAll('video')];
  const glass = player.querySelector('.play-glass');
  const play = player.querySelector('.play-toggle');
  const sound = player.querySelector('.sound-toggle');
  const full = player.querySelector('.full-toggle');
  const timeline = player.querySelector('.timeline');
  const seek = timeline.querySelector('input');
  const preview = timeline.querySelector('.seek-preview');
  const [elapsed, total] = player.querySelectorAll('.timecode span');
  const status = player.querySelector('.film-status');
  let video = reels[0];
  let idleTimer;
  let frame;
  let warmed = false;

  // Keep initial page load at zero video/poster bytes; hydrate posters & metadata near viewport.
  function warmReel(reel) {
    if (reel.dataset.poster && !reel.poster) reel.poster = reel.dataset.poster;
    if (reel.preload === 'none') reel.preload = 'metadata';
  }
  function warmCinema() {
    if (warmed) return;
    warmed = true;
    screening?.classList.add('is-ready');
    for (const reel of reels) {
      if (reel.dataset.poster && !reel.poster) reel.poster = reel.dataset.poster;
    }
    warmReel(video);
  }
  if ('IntersectionObserver' in window) {
    const cinemaObserver = new IntersectionObserver(entries => {
      if (entries.some(e => e.isIntersecting)) {
        warmCinema();
        cinemaObserver.disconnect();
      }
    }, { rootMargin: '400px' });
    cinemaObserver.observe(screening || player);
  } else {
    warmCinema();
  }

  function clock(seconds) {
    return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
  }

  // Media timeupdate events alone can be a quarter second apart.
  function drawPlayhead() {
    timeline.style.setProperty('--played', video.currentTime / seek.max);
    if (!video.paused && !player.classList.contains('idle')) {
      frame = requestAnimationFrame(drawPlayhead);
    } else {
      frame = null;
    }
  }

  function showControls() {
    player.classList.remove('idle');
    clearTimeout(idleTimer);
    if (!video.paused) {
      if (!frame) drawPlayhead();
      idleTimer = setTimeout(() => player.classList.add('idle'), 1800);
    }
  }

  function label(button, action, shortcut) {
    button.setAttribute('aria-label', action);
    button.title = action + ' (' + shortcut + ')';
  }

  function syncControls() {
    const playing = !video.paused;
    player.classList.toggle('playing', playing);
    player.classList.toggle('muted', video.muted);
    glass.setAttribute('aria-label', 'Play ' + video.getAttribute('aria-label'));
    glass.inert = playing;
    label(play, playing ? 'Pause' : 'Play', 'Space');
    label(sound, video.muted ? 'Unmute' : 'Mute', 'M');
    label(full, document.fullscreenElement === player ? 'Exit fullscreen' : 'Enter fullscreen', 'F');
    showControls();
  }

  function syncTime() {
    elapsed.textContent = video.ended ? total.textContent : clock(video.currentTime);
    seek.value = video.currentTime;
    seek.setAttribute('aria-valuetext', elapsed.textContent + ' of ' + total.textContent);
    if (!frame) drawPlayhead();
  }

  function syncTrack() {
    // Metadata can be deferred until the first tap on mobile.
    const duration = video.duration || Number(video.dataset.seconds);
    seek.max = duration;
    total.textContent = clock(Math.round(duration));
    let buffered = 0;
    for (let i = 0; i < video.buffered.length; i++) {
      if (video.buffered.start(i) <= video.currentTime) buffered = video.buffered.end(i);
    }
    timeline.style.setProperty('--buffered', buffered / duration);
    syncTime();
  }

  function showPlaybackError() {
    video.pause();
    status.textContent = 'Could not play this film. Try again.';
    syncControls();
  }

  async function togglePlay() {
    warmCinema();
    warmReel(video);
    if (!video.paused && !video.error) {
      video.pause();
      return;
    }
    status.textContent = '';
    if (document.activeElement === glass) player.focus({ preventScroll: true });
    const reel = video;
    try {
      // play() alone reuses a failed resource without making another request.
      if (reel.error) reel.load();
      await reel.play();
    } catch (error) {
      if (reel === video && error.name !== 'AbortError') showPlaybackError();
    }
  }

  function toggleMute() {
    video.muted = !video.muted;
  }

  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement === player) await document.exitFullscreen();
      else if (document.fullscreenEnabled) await player.requestFullscreen();
      else video.webkitEnterFullscreen();
    } catch {
      status.textContent = 'Fullscreen is unavailable.';
    }
  }

  for (const reel of reels) {
    for (const event of ['play', 'pause', 'volumechange', 'ended']) {
      reel.addEventListener(event, () => { if (reel === video) syncControls(); });
    }
    for (const event of ['loadedmetadata', 'progress', 'seeked']) {
      reel.addEventListener(event, () => { if (reel === video) syncTrack(); });
    }
    reel.addEventListener('timeupdate', () => { if (reel === video) syncTime(); });
    reel.addEventListener('error', () => {
      if (reel === video && player.classList.contains('playing')) showPlaybackError();
    });
    reel.onclick = togglePlay;
  }

  glass.onclick = play.onclick = togglePlay;
  sound.onclick = toggleMute;
  full.onclick = toggleFullscreen;
  full.hidden = !document.fullscreenEnabled && !video.webkitEnterFullscreen;
  document.addEventListener('fullscreenchange', syncControls);
  seek.oninput = () => {
    video.currentTime = seek.valueAsNumber;
    syncTime();
    showControls();
  };
  function previewTime(event) {
    const { left, width } = seek.getBoundingClientRect();
    const fraction = Math.max(0, Math.min(1, (event.clientX - left) / width));
    timeline.style.setProperty('--preview', (fraction * 100) + '%');
    preview.textContent = fraction === 1 ? total.textContent : clock(fraction * seek.max);
    preview.hidden = false;
  }

  function hidePreview() {
    preview.hidden = true;
    timeline.style.removeProperty('--preview');
  }

  seek.onpointerenter = seek.onpointerdown = seek.onpointermove = previewTime;
  seek.onkeydown = hidePreview;
  seek.onpointerleave = seek.onpointercancel = hidePreview;
  seek.onpointerup = event => { if (event.pointerType === 'touch') hidePreview(); };
  player.onpointermove = player.onfocusin = showControls;
  player.onkeydown = event => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    // Space still activates the specific button a keyboard user tabbed to.
    if (key === ' ' && event.target.closest('button')) return;
    if (![' ', 'm', 'f'].includes(key)) return;
    event.preventDefault();
    if (event.repeat) return;
    if (key === ' ') togglePlay();
    if (key === 'm') toggleMute();
    if (key === 'f') toggleFullscreen();
  };

  function select(index, initial = false) {
    const next = reels[index];
    if (next !== video) {
      video.pause();
      next.muted = video.muted;
      video = next;
    }
    if (!initial) {
      warmCinema();
      warmReel(video);
    }
    for (const reel of reels) reel.setAttribute('aria-hidden', String(reel !== video));
    status.textContent = '';
    hidePreview();
    syncTrack();
    syncControls();
  }
  select(0, true);
  return index => select(index, false);
}
