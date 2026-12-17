'use strict';

// Each reel keeps its own playhead. Only the selected one drives the transport.
function setupCinema(player) {
  const reels = [...player.querySelectorAll('video')];
  const glass = player.querySelector('.play-glass');
  const play = player.querySelector('.play-toggle');
  const sound = player.querySelector('.sound-toggle');
  const full = player.querySelector('.full-toggle');
  const seek = player.querySelector('input');
  const [elapsed, total] = player.querySelectorAll('.timecode span');
  const status = player.querySelector('.film-status');
  let video = reels[0];
  let idleTimer;

  function clock(seconds) {
    return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
  }

  function showControls() {
    player.classList.remove('idle');
    clearTimeout(idleTimer);
    if (!video.paused) {
      idleTimer = setTimeout(() => player.classList.add('idle'), 2000);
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
    player.style.setProperty('--played', (100 * video.currentTime / seek.max) + '%');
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
    player.style.setProperty('--buffered', (100 * buffered / duration) + '%');
    syncTime();
  }

  function showPlaybackError() {
    video.pause();
    status.textContent = 'Could not play this film. Try again.';
    syncControls();
  }

  async function togglePlay() {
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

  function select(index) {
    const next = reels[index];
    if (next !== video) {
      video.pause();
      next.muted = video.muted;
      video = next;
    }
    for (const reel of reels) reel.setAttribute('aria-hidden', String(reel !== video));
    status.textContent = '';
    syncTrack();
    syncControls();
  }
  select(0);
  return select;
}
