'use strict';

let glState = null;

// Authentic Thoughtbox Build 124 Metal ScanShader Port (Liquid + Prism Optics)
// + True Elastic-Pendulum Ping-Pong Choreography (src/lab_scan.rs)
// ---------------------------------------------------------------------------
const VERT_SRC = `
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  v_uv.y = 1.0 - v_uv.y;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAG_SRC = `
precision mediump float;
varying vec2 v_uv;
uniform sampler2D u_tex;
uniform float u_time;
uniform float u_beam_y;
uniform float u_strip_half;
uniform float u_strength;
uniform float u_alpha;
uniform float u_dir;
uniform float u_vel_norm;
uniform float u_bloom;
uniform bool u_paper;
uniform vec2 u_text_x;
uniform vec2 u_scan_x;
uniform vec2 u_texel;

vec4 sampleBlur(vec2 uv, float radius) {
  vec2 mn = u_texel * 0.5;
  vec2 mx = vec2(1.0) - mn;
  vec2 c = clamp(uv, mn, mx);
  if (radius <= 0.12) return texture2D(u_tex, c);
  vec2 o = u_texel * radius;
  vec2 d = o * 0.7071;
  vec4 acc = texture2D(u_tex, c) * 0.24;
  acc += texture2D(u_tex, clamp(uv + vec2( o.x,  0.0), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2(-o.x,  0.0), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0,  o.y), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0, -o.y), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( d.x,  d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2(-d.x,  d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2( d.x, -d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2(-d.x, -d.y), mn, mx)) * 0.08;
  return acc;
}

void main() {
  // signed_y > 0 above beam (behind downward travel), < 0 below beam
  float signed_y = (u_beam_y - v_uv.y) / max(0.001, u_strip_half);
  float dist = abs(signed_y);
  if (dist >= 1.0 || u_alpha <= 0.001) {
    gl_FragColor = vec4(0.0);
    return;
  }

  // Exact horizontal coverage across [u_text_x.x, u_text_x.y] with outer margin feather
  float left_span = max(0.004, u_text_x.x - u_scan_x.x);
  float right_span = max(0.004, u_scan_x.y - u_text_x.y);
  float left_t = clamp((v_uv.x - u_scan_x.x) / left_span, 0.0, 1.0);
  float right_t = clamp((u_scan_x.y - v_uv.x) / right_span, 0.0, 1.0);
  float edge_x = smoothstep(0.0, 1.0, left_t) * smoothstep(0.0, 1.0, right_t);
  float warp_edge_x = smoothstep(0.0, 0.55, left_t) * smoothstep(0.0, 0.55, right_t);
  if (edge_x <= 0.001) {
    gl_FragColor = vec4(0.0);
    return;
  }

  float vx = clamp((v_uv.x - u_scan_x.x) / max(0.01, u_scan_x.y - u_scan_x.x), 0.0, 1.0);
  float strength = u_strength * (1.0 + clamp(u_bloom, 0.0, 1.0) * 0.35);

  // Authentic Build 124 palette: LAB_DARK (#c81042) & ACCENT_DARK (#817cd4)
  vec3 u_lab = vec3(0.784, 0.063, 0.259);
  vec3 u_accent = vec3(0.506, 0.486, 0.831);
  vec3 cool_fringe = mix(u_accent, vec3(0.45, 0.88, 0.98), 0.44);
  vec3 warm_fringe = mix(u_lab, vec3(1.0, 0.48, 0.66), 0.28);

  // Liquid waves + directional optical wake
  float wA = sin(vx * 14.5 + u_time * 3.1 + signed_y * 4.2);
  float wB = cos(vx * 23.0 - u_time * 2.35 - signed_y * 5.4);
  float wC = sin(vx * 8.5 - u_time * 1.55 + wA * 0.85);
  float crest = pow(max(0.0, 0.5 + 0.5 * (wA * 0.55 + wB * 0.45)), 2.2);

  float behind = signed_y * (u_dir >= 0.0 ? 1.0 : -1.0);
  float wake_len = mix(0.42, 0.92, clamp(u_vel_norm, 0.2, 1.0));
  float wake = smoothstep(-0.04, 0.06, behind) * pow(max(0.0, 1.0 - behind / wake_len), 2.1);

  // Razor-crisp optical core + tight chromatic shoulder (matches lens_s080.png & lens-running.webp)
  float trail = pow(max(0.0, 1.0 - dist), 2.55);
  float core = exp(-dist * 15.0);
  float glint_pos = fract(u_time * 0.46);
  float glint = exp(-pow((vx - glint_pos) * 7.6, 2.0));

  // Cool cyan-violet upper fringe -> crimson-rose core & lower fringe
  float side_split = smoothstep(-0.35, 0.35, -signed_y);
  float wave_mix = clamp(0.5 + 0.5 * sin(vx * 5.2 - u_time * 1.2 + signed_y * 3.0), 0.0, 1.0);
  vec3 glow_col = mix(warm_fringe, cool_fringe, clamp(side_split * 0.62 + wave_mix * 0.28 + wake * 0.24, 0.0, 1.0));
  glow_col = mix(glow_col, vec3(1.0, 0.93, 0.96), clamp(core * (0.58 + 0.25 * glint) + 0.22 * crest * trail, 0.0, 0.92));

  float glow_intensity = (
    core * (0.76 + 0.30 * glint) +
    trail * (0.34 + 0.42 * crest) +
    wake * 0.26
  ) * edge_x * strength;

  float warp_env = pow(1.0 - smoothstep(0.12, 1.0, dist), 1.35) * warp_edge_x * u_alpha;
  float replace_mask = (1.0 - smoothstep(0.18, 1.0, dist)) * warp_edge_x * u_alpha;

  // Liquid-glass glyph refraction + RGB chromatic aberration split
  vec2 disp = vec2(
    wA * 3.4 + wC * 1.9,
    wB * 2.8 - wA * 1.4 - signed_y * exp(-dist * dist * 4.5) * 3.0
  ) * strength * warp_env * u_texel;
  vec2 chroma = vec2(2.0 + 1.8 * glint, 0.55) * strength * warp_env * u_texel;
  float blur_r = (1.2 + 1.15 * (0.5 + 0.5 * wA)) * strength * warp_env;
  vec2 warped = v_uv + disp;

  vec4 r = sampleBlur(warped - chroma, blur_r);
  vec4 g = sampleBlur(warped, blur_r * 0.85);
  vec4 b = sampleBlur(warped + chroma, blur_r);
  vec3 refracted = vec3(r.r, g.g, b.b);

  vec3 lit = clamp(refracted + glow_col * glow_intensity * 0.68, 0.0, 1.0);
  // Paper reflects the beam. A subtractive violet shoulder keeps the
  // dispersion legible on a bright ground without clipping to white.
  if (u_paper) {
    vec3 dye = mix(vec3(0.56, 0.31, 0.53), vec3(0.35, 0.33, 0.77), side_split);
    lit = mix(refracted, refracted * dye, min(0.75, glow_intensity * 0.65));
    lit = mix(lit, vec3(1.0, 0.99, 0.94), core * edge_x * (0.76 + 0.22 * glint));
  }
  gl_FragColor = vec4(lit, clamp(replace_mask, 0.0, 1.0));
}
`;

function initWebGL(canvas) {
  if (glState) return glState;
  const gl = canvas.getContext('webgl', { alpha: true, antialias: true, premultipliedAlpha: false });
  if (!gl) return null;

  const compile = (type, src) => {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) return null;
    return sh;
  };
  const vs = compile(gl.VERTEX_SHADER, VERT_SRC);
  const fs = compile(gl.FRAGMENT_SHADER, FRAG_SRC);
  if (!vs || !fs) return null;

  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return null;

  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);

  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

  glState = {
    gl,
    prog,
    buf,
    tex,
    aPos: gl.getAttribLocation(prog, 'a_pos'),
    uTex: gl.getUniformLocation(prog, 'u_tex'),
    uPaper: gl.getUniformLocation(prog, 'u_paper'),
    uTime: gl.getUniformLocation(prog, 'u_time'),
    uBeamY: gl.getUniformLocation(prog, 'u_beam_y'),
    uStripHalf: gl.getUniformLocation(prog, 'u_strip_half'),
    uStrength: gl.getUniformLocation(prog, 'u_strength'),
    uAlpha: gl.getUniformLocation(prog, 'u_alpha'),
    uDir: gl.getUniformLocation(prog, 'u_dir'),
    uVelNorm: gl.getUniformLocation(prog, 'u_vel_norm'),
    uBloom: gl.getUniformLocation(prog, 'u_bloom'),
    uTextX: gl.getUniformLocation(prog, 'u_text_x'),
    uScanX: gl.getUniformLocation(prog, 'u_scan_x'),
    uTexel: gl.getUniformLocation(prog, 'u_texel')
  };
  return glState;
}

// Snapshot the live Thoughtbox prose stage pixel-for-pixel into a 2D canvas for WebGL refraction.
function snapshotProse(width, height, dpr) {
  const off = document.createElement('canvas');
  off.width = Math.max(1, Math.round(width * dpr));
  off.height = Math.max(1, Math.round(height * dpr));
  const ctx = off.getContext('2d');
  ctx.scale(dpr, dpr);

  ctx.fillStyle = getComputedStyle(draft).backgroundColor;
  ctx.fillRect(0, 0, width, height);

  const wsRect = workspace.getBoundingClientRect();
  // Match tinted Markdown blocks before refracting their ink.
  for (const el of proseStage.querySelectorAll('blockquote, .doc-heading button')) {
    const r = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    ctx.fillStyle = style.backgroundColor;
    ctx.fillRect(r.left - wsRect.left, r.top - wsRect.top, r.width, r.height);
    ctx.fillStyle = style.borderLeftColor;
    ctx.fillRect(r.left - wsRect.left, r.top - wsRect.top, parseFloat(style.borderLeftWidth), r.height);
  }
  const walker = document.createTreeWalker(proseStage, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  ctx.textBaseline = 'alphabetic';

  let node;
  while ((node = walker.nextNode())) {
    const str = node.nodeValue;
    if (!str || !str.trim()) continue;
    const el = node.parentElement.closest('button') || node.parentElement;
    const style = getComputedStyle(el);
    ctx.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    ctx.letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing;
    ctx.fillStyle = style.color;
    ctx.globalAlpha = parseFloat(style.opacity) || 1;

    const ascent = ctx.measureText('M').fontBoundingBoxAscent;
    const tokens = str.match(/\S+|\s+/g) || [];
    let offset = 0;
    for (const token of tokens) {
      const end = offset + token.length;
      if (token.trim()) {
        range.setStart(node, offset);
        range.setEnd(node, end);
        const r = range.getBoundingClientRect();
        if (r.width > 0 && r.height > 0) {
          ctx.fillText(token, r.left - wsRect.left, r.top - wsRect.top + ascent);
        }
      }
      offset = end;
    }

    if (el.matches('[data-part]')) {
      range.selectNodeContents(el);
      ctx.strokeStyle = style.textDecorationColor;
      ctx.lineWidth = 1.2;
      for (const r of range.getClientRects()) {
        const ux = r.left - wsRect.left;
        const uy = r.bottom - wsRect.top + 3;
        ctx.beginPath();
        ctx.moveTo(ux, uy);
        ctx.lineTo(ux + r.width, uy);
        ctx.stroke();
      }
    }
  }
  ctx.globalAlpha = 1;
  return off;
}

function drawFallbackBeam(ctx, width, height, beamY, stripHalfNorm, alpha, scanLeftNorm, scanRightNorm) {
  ctx.clearRect(0, 0, width, height);
  const cy = beamY * height;
  const band = Math.max(8, stripHalfNorm * height);
  const x0 = scanLeftNorm * width;
  const x1 = scanRightNorm * width;
  const w = x1 - x0;

  const grad = ctx.createLinearGradient(0, cy - band, 0, cy + band);
  grad.addColorStop(0, 'rgba(129,124,212,0)');
  grad.addColorStop(0.28, `rgba(115,224,250,${0.26 * alpha})`);
  grad.addColorStop(0.48, `rgba(200,16,66,${0.62 * alpha})`);
  grad.addColorStop(0.52, `rgba(255,226,238,${0.86 * alpha})`);
  grad.addColorStop(0.72, `rgba(200,16,66,${0.26 * alpha})`);
  grad.addColorStop(1, 'rgba(200,16,66,0)');
  ctx.fillStyle = grad;
  ctx.fillRect(x0, cy - band, w, band * 2);
}
