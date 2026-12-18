'use strict';

// Draw the slow geometry once per change, at the display's resolution. Both
// renderers use these same maps. Coordinates are in a 760-unit high world.
const landscape = (() => {
  const palettes = [
    {
      sky: ['#050b20', '#161c3b', '#574c70', '#e39684', '#ffc692'],
      hills: ['#81677c', '#574961', '#3c3552', '#24253f', '#141932', '#090f23'],
      haze: '#fba582', light: '#ffcb8b', stone: '#151831', edge: '#95636b', sea: '#655572'
    },
    {
      sky: ['#a7c7d7', '#d2e0e0', '#f9e3ce', '#ffe8bd', '#ffedca'],
      hills: ['#b2a5ab', '#9291a0', '#707c8c', '#516476', '#3c4c5c', '#283748'],
      haze: '#ffe2b7', light: '#fffbc7', stone: '#4c4a59', edge: '#d49b76', sea: '#80b3b9'
    },
    {
      sky: ['#020519', '#08132e', '#142851', '#354c79', '#8596bb'],
      hills: ['#42587f', '#30446b', '#20335a', '#15254a', '#0b1632', '#070e23'],
      haze: '#8faedb', light: '#c4e7ff', stone: '#0b1431', edge: '#596c9e', sea: '#263a64'
    }
  ];

  function surface(w, h, scale) {
    const canvas = typeof document === 'undefined' ? new OffscreenCanvas(1, 1) : document.createElement('canvas');
    canvas.width = Math.round(w * scale);
    canvas.height = Math.round(h * scale);
    const ctx = canvas.getContext('2d');
    ctx.scale(canvas.width / w, canvas.height / h);
    return ctx;
  }

  function brush(ctx) {
    function glow(x, y, rx, ry, color) {
      ctx.save();
      ctx.translate(x, y);
      ctx.scale(rx, ry);
      const g = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
      g.addColorStop(0, color);
      g.addColorStop(1, color.slice(0, 7) + '00');
      ctx.fillStyle = g;
      ctx.fillRect(-1, -1, 2, 2);
      ctx.restore();
    }
    function wash(y, end, ...colors) {
      const g = ctx.createLinearGradient(0, y, 0, end);
      colors.forEach((c, i) => g.addColorStop(i / (colors.length - 1), c));
      return g;
    }
    function path(points, color, width) {
      ctx.beginPath();
      for (const [x, y] of points) ctx.lineTo(x, y);
      if (width) {
        ctx.lineWidth = width;
        ctx.strokeStyle = color;
        ctx.stroke();
      } else {
        ctx.fillStyle = color;
        ctx.fill();
      }
    }
    function disc(x, y, r, color) {
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fill();
    }
    return { glow, wash, path, disc };
  }

  // Bisect a hand-composed skyline. Roughness falls with scale, not depth,
  // so a phone gets as distinct a silhouette as a wide window.
  function relief(points, strength, random) {
    const result = [];
    function split(a, b) {
      const span = b[0] - a[0];
      if (span < 1.3) { result.push(a); return; }
      const m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2 + strength * (random() - .5) * span ** .72];
      split(a, m);
      split(m, b);
    }
    for (let i = 1; i < points.length; i++) split(points[i - 1], points[i]);
    result.push(points.at(-1));
    return result;
  }

  // Rolling hills in world units, never stretched by aspect ratio: the
  // grade stays under ~6.5 degrees on phones and wide windows alike.
  // The one source of the road: the baked map, the Canvas fallback and the
  // shader's car (roadGlsl) all read these numbers, so they cannot disagree.
  const [base, a1, k1, p1, a2, k2, p2] = [393, 7.4, .008267, .6, 2.8, .01904, 2.1];
  function road(x) { return base - a1 * Math.sin(x * k1 + p1) - a2 * Math.sin(x * k2 + p2); }
  function roadSlope(x) { return -a1 * k1 * Math.cos(x * k1 + p1) - a2 * k2 * Math.cos(x * k2 + p2); }
  const f = n => n.toFixed(8);
  const roadGlsl = `float roadY(float x) { return ${f(base)}-${f(a1)}*sin(x*${f(k1)}+${f(p1)})-${f(a2)}*sin(x*${f(k2)}+${f(p2)}); }
float roadSlope(float x) { return -${f(a1 * k1)}*cos(x*${f(k1)}+${f(p1)})-${f(a2 * k2)}*cos(x*${f(k2)}+${f(p2)}); }`;

  // Two layers: everything behind the vehicles, and the foreground ridge
  // with its pines, which the renderers composite over the train and car.
  function map([time, ride, place], w, scale) {
    let c = surface(w, 760, scale);
    let { glow, wash, path, disc } = brush(c);
    let seed = 8723;
    const rand = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    const { sky, hills, light, haze, edge, stone } = palettes[time];
    const compact = w < 890;
    const sun = (time === 2 ? .83 : place === 1 ? .69 : time === 0 ? .145 : .83) * w;
    const sy = [313, 230, compact ? 94 : 150][time];
    c.fillStyle = wash(0, 345, ...sky);
    c.fillRect(0, 0, w, 760);
    glow(sun, sy, w * .46, 290, haze + (time === 2 ? '52' : 'bd'));
    glow(sun, sy, compact ? 104 : 173, compact ? 86 : 130, light + 'a0');
    glow(sun, sy, 68, 68, light + 'bc');
    disc(sun, sy, time === 2 ? 15 : 23, time === 2 ? '#deedff' : '#fffad3');
    if (time === 2) {
      for (let i = 0; i < 36; i++) {
        const a = rand() * 6.28, r = rand() * 12;
        glow(sun + r * Math.cos(a), sy + r * Math.sin(a), 4, 3, '#6375a329');
      }
    }
    if (time !== 1) {
      for (let i = 0; i < w * (time ? 1.5 : .48); i++) {
        const x = rand() * w, y = rand() * 275, v = rand() ** 5;
        c.globalAlpha = (.18 + .8 * rand()) * (1 - y / 315);
        disc(x, y, .35 + v, i % 4 ? '#cbe0ff' : '#ffe5bc');
        if (v > .7) glow(x, y, 5, 5, '#d6e8ff83');
      }
      c.globalAlpha = 1;
    }
    // Long cloud banks catching the last sliver of direct light.
    for (let i = 0; i < 54; i++) {
      const x = rand() * w, y = 110 + rand() * 202, len = rand() * 157;
      glow(x, y, len, 1 + rand() * 6, (i % 3 ? light : hills[0]) + (time === 2 ? '0c' : '23'));
    }
    seed = 961;
    function pine(x, y, h, ink) {
      const lean = (rand() - .5) * .09;
      const spine = [[x + h * lean, y - h]];
      for (const side of [-1, 1]) {
        for (let i = 1; i < 12; i++) {
          const u = i / 12, spread = h * u * side * (.09 + .13 * rand());
          const px = x + h * lean * (1 - u), py = y - h * (1 - u);
          const needles = [[px + spread * .42, py - h * .08], [px + spread, py + h * rand() * .08]];
          if (side < 0) spine.push(...needles); else spine.unshift(...needles.reverse());
        }
      }
      path(spine, ink);
      c.fillStyle = ink;
      c.fillRect(x - h * .012, y - .18 * h, h * .024, h * .22);
    }
    function ridge(points, layer, roughness, trees = 0, rock = false) {
      const line = relief(points.map(([x, y]) => [x * w, y]), roughness, rand);
      const ink = hills[layer];
      path([...line, [line.at(-1)[0], 760], [line[0][0], 760]], ink);
      if (rock) {
        c.save();
        c.clip();
        // Broken strata catch light only on the sun-facing slopes.
        for (let i = 5; i < line.length - 5; i++) {
          const [x, y] = line[i];
          const facing = (line[i + 5][1] - line[i - 5][1]) * Math.sign(sun - x);
          const len = 12 + rand() * 64;
          const dx = (Math.sin(x * .051) * .24 + Math.sign(sun - x) * .52) * len;
          const color = facing > 2 ? light : hills[4];
          path([[x - 3, y - 3], [x + 2, y - 5], [x + dx * .44 + rand() * 6, y + len * .37], [x + dx, y + len]],
            wash(y, y + len, color + (facing > 2 ? '13' : '0c'), color + '00'));
        }
        path(line, light + '52', 1.6);
        c.restore();
      }
      if (trees) {
        for (let i = 0; i < line.length; i += Math.max(1, Math.floor(trees * .066))) {
          const [x, y] = line[i];
          pine(x, y + 3, 5 + trees * (.22 + rand() ** 2), ink);
        }
      }
      const valley = Math.max(...points.map(p => p[1]));
      if (layer < 5) {
        glow(sun, valley, w * .53, 147, haze + (layer < 3 ? '91' : '60'));
        glow(w * .47, valley, w * .59, 75, haze + '49');
      }
      return line;
    }
    if (place === 0) {
      ridge([[0,237],[.09,290],[.15,320],[.23,226],[.26,243],[.29,220],[.4,337],[.53,315],[.61,346],[.73,235],[.76,255],[.82,195],[.86,224],[.92,159],[1,251]], 0, 1.3, 0, true);
      ridge([[0,266],[.08,313],[.14,345],[.22,301],[.266,260],[.31,287],[.395,349],[.48,304],[.52,342],[.6,362],[.72,281],[.8,306],[.9,201],[.93,238],[.97,202],[1,255]], 1, 1.1, 0, true);
      ridge([[0,280],[.14,364],[.235,329],[.304,272],[.41,360],[.56,405],[.66,347],[.79,279],[.88,330],[1,246]], 2, .84, 5);
      ridge([[0,315],[.2,410],[.33,346],[.43,400],[.67,430],[.82,340],[.9,362],[1,275]], 3, .61, 10);
      ridge([[0,369],[.14,450],[.22,398],[.41,485],[.64,430],[.87,389],[1,331]], 4, .44, 16);
    } else if (place === 2) {
      for (let i = 0; i < 5; i++) {
        const points = Array.from({ length: 11 }, (_, j) => [j / 10,
          220 + 38 * i + 99 * Math.sin(j * .31) + 32 * Math.sin(i * 2.92 + j * 1.24)]);
        ridge(points, i, .6, 10 + i * i * 2.8);
      }
    } else {
      // Alpha is the ocean mask. Leave the cliff faces and their foamy
      // tidelines opaque so the GPU can animate water right up to the rock.
      c.clearRect(0, 313, w, 447);
      for (let i = 0; i < 4; i++) {
        const dir = i % 2 ? -1 : 1, x = dir === 1 ? 0 : w;
        const reach = [.50, .204, .36, .12][i] * w, y = 319 + i * 17;
        const points = [[0,-96],[.34,-64],[.48,-55],[.52,-32],[.7,-29],[.78,-13],[.93,-10],[1,0]]
          .map(([u, v]) => [x + u * reach * dir, y + v * (1 + i * .16)]).sort((a,b) => a[0]-b[0]);
        const face = relief(points, .64, rand);
        path([...face, [face.at(-1)[0], y], [face[0][0], y]], wash(y - 80, y, hills[i], hills[i+1]));
        path(face, light + '66', 1.1);
        for (const [px, py] of face) {
          if (rand() < .32) path([[px,py],[px+dir*6,y],[px+dir*rand()*19,y]], wash(py,y,haze+'13',haze+'00'));
        }
        glow(x + dir * reach * .55, y, reach * .65, 3, light + 'b5');
      }
    }
    // Preserve a quiet field for the masthead and discovery cue.
    glow(w / 2, 251, w * (compact ? .68 : .41), 203, time === 1 ? '#fff4dbc9' : '#060b23fc');
    if (ride === 0) {
      const pitch = compact ? 43 : 56;
      for (let x = -pitch; x < w; x += pitch) {
        const r = pitch * .405, middle = x + pitch / 2;
        c.fillStyle = wash(388, 540, stone, hills[5]);
        c.beginPath();
        c.moveTo(x, 388);
        c.lineTo(x + pitch + .5, 388);
        c.lineTo(x + pitch + .5, 650);
        c.lineTo(middle + r - 5, 650);
        c.arc(middle, 401 + r, r, 0, Math.PI, true);
        c.lineTo(middle - r + 5, 650);
        c.lineTo(x, 650);
        c.fill();
        c.strokeStyle = edge + '85';
        c.lineWidth = 1;
        c.beginPath();
        c.arc(middle, 401 + r, r + 2.5, Math.PI, 2 * Math.PI);
        c.stroke();
        c.fillStyle = edge + '55';
        c.fillRect(x - pitch * .085, 398 + r, pitch * .23, 3);
      }
      c.fillStyle = stone;
      c.fillRect(0, 386, w, 10);
      c.fillStyle = edge;
      c.fillRect(0, 386, w, 1.5);
      c.fillRect(0, 390, w, .65);
      for (let i = 0; i < w; i += 9) c.fillRect(i, 382, 1, 4);
      c.fillRect(0, 382, w, .55);
    } else if (ride === 1) {
      const line = Array.from({ length: 301 }, (_, i) => [w * i / 300, road(w * i / 300)]);
      path([...line, [w,760],[0,760]], wash(381, 485, hills[3], hills[5]));
      path(line, stone, 14);
      path(line, edge + 'ce', 1.1);
      for (const dy of [-7, 7]) path(line.map(([x,y]) => [x, y + dy]), light + 'a7', 1.35);
      for (let i = 0; i < w; i += 23) {
        c.fillStyle = stone;
        c.fillRect(i, road(i) - 11, 1.5, 5);
      }
    }
    const ground = c.canvas;
    c = surface(w, 760, scale);
    ({ glow, wash, path, disc } = brush(c));
    const line = ridge([[0,349],[.029,405],[.105,495],[.3,558],[.48,457],[.59,425],[.76,487],[.94,448],[1,366]], 5, .61, place === 2 ? 73 : 25);
    // A few sentinel pines close to the camera whose tips rise just past the
    // deck, so vehicles visibly pass behind them. Tip heights are in world
    // units: the deck sits at 386, carriage roofs at 369.
    seed = 5113 + place;
    const stands = [
      [[.045, 352], [.072, 371], [.235, 361], [.262, 379], [.585, 356], [.612, 374], [.83, 349], [.857, 368], [.96, 360]],
      [[.03, 366], [.055, 380], [.93, 358], [.958, 375]],
      [[.14, 344], [.165, 362], [.4, 352], [.68, 340], [.705, 360], [.9, 349]]
    ][place];
    for (const [u, tip] of stands) {
      const x = u * w;
      const y = line.reduce((best, p) => Math.abs(p[0] - x) < Math.abs(best[0] - x) ? p : best)[1] + 4;
      pine(x, y, y - tip + rand() * 6, hills[5]);
    }
    return { ground, front: c.canvas };
  }

  // One strip per vehicle, facing right. The shader adds headlight scatter,
  // a beacon and the slipstream without repainting the geometry each frame.
  function craft() {
    const c = surface(320, 192, 2);
    const { glow, wash, path, disc } = brush(c);
    for (let i = 0; i < 6; i++) {
      const x = 7 + i * 49;
      c.fillStyle = wash(14,32,'#967470','#4d3441','#17182a');
      c.beginPath();
      c.roundRect(x, 15, 48, 15, [4, i === 5 ? 13 : 4, 2, 2]);
      c.fill();
      c.fillStyle = '#18172b';
      c.fillRect(x + 3, 30, 42, 2);
      c.fillStyle = '#f9bc73';
      c.fillRect(x + 1, 26, 46, .7);
      glow(x + 23, 22, 38, 17, '#ffa33899');
      for (let j = 0; j < 8; j++) {
        c.fillStyle = ['#ffc158','#ffde87','#fff9c1','#b77448'][(j * 3 + i * i) % 4];
        c.fillRect(x + 4 + j * 5, 19, 3.2, 5);
      }
    }
    disc(298, 26, 2.6, '#fffbd5');
    glow(298,26,21,21,'#ffb234ed');
    path([[252,89],[261,87],[270,80],[284,80],[292,87],[300,90],[300,95],[252,95]], '#252139');
    path([[266,87],[272,81],[282,81],[289,87]], '#edac75');
    path([[252,89],[261,87],[270,80],[284,80],[292,87],[300,90]], '#ffd693', .95);
    path([[278,81],[279,87]], '#292137', 1.4);
    for (const x of [261,291]) {
      disc(x,95,3.8,'#110e23');
      disc(x,95,1.8,'#89696a');
    }
    glow(253,91,10,5,'#ff2821a6');
    disc(253,91,2,'#ff3623');
    disc(297,91,2.1,'#ffebbe');
    disc(301,92,2,'#fffef2');
    path([[209,159],[202,143],[209,143],[223,155],[282,155],[295,159],[299,162],[292,165],[227,164]], '#152039');
    path([[236,158],[213,139],[221,139],[261,157],[265,163],[221,185],[213,185],[239,163]], '#222b41');
    path([[215,155],[282,155],[294,159]], '#ffd59c', 1);
    path([[213,139],[221,139],[261,157]], '#9baccb', .9);
    path([[221,185],[265,163],[291,164]], '#9baccb', .85);
    path([[202,143],[209,143],[223,155]], '#abbfd1', .85);
    for (let x = 226; x < 280; x += 5) disc(x,159,1.15,'#ffdb98');
    disc(295,161,1.6,'#fff3bb');
    disc(215,184,1.4,'#ff5844');
    return c.canvas;
  }
  return { map, craft, road, roadSlope, roadGlsl, palettes };
})();

// Transfer finished terrain, never the thousands of individual brush strokes.
if (typeof document === 'undefined') {
  self.onmessage = ({ data: { id, indices, width, scale } }) => {
    const { ground, front } = landscape.map(indices, width, scale);
    const layers = { ground: ground.transferToImageBitmap(), front: front.transferToImageBitmap() };
    self.postMessage({ id, layers }, [layers.ground, layers.front]);
  };
}
