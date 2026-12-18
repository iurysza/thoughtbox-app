'use strict';

const worldShader = `#version 300 es
precision highp float;
in vec2 uv;
out vec4 pixel;
uniform sampler2D uFrom, uTo, uCraft, uNoise, uFromFront, uToFront;
uniform vec4 fromState, toState;
uniform vec2 uOrigin, uPointer, uPulse;
uniform float uTransition, uTime, uAge, uWidth;
uniform bool uFrozen;

// A repeating lattice with independent random channels, interpolated by
// the texture unit. Rotate the octaves to break up the grid in the sky.
float fog(vec2 p) {
  mat2 m = mat2(1.7,1.2,-1.2,1.7);
  return dot(vec4(texture(uNoise,p).r, texture(uNoise,m*p).g,
    texture(uNoise,m*m*p).b, texture(uNoise,m*m*m*p).r), vec4(.51,.27,.15,.07));
}
float bell(vec2 p) { return exp(-dot(p,p)); }

vec3 water(vec2 p, float hour) {
  float d = max(0.,p.y-313.);
  float x = p.x - (hour==2. ? .83 : .69)*uWidth;
  vec2 q = vec2(x/(16.+d*.17), 41.*log(1.+d*.12));
  float chop = texture(uNoise,(q+vec2(.4,-1.)*uTime)*.0039).r;
  float roll = texture(uNoise,(q*vec2(.57,2.)+vec2(chop,uTime))*.0039).b;
  float wave = .42*chop + .58*roll;
  float path = exp(-abs(x)/(.058*uWidth+40.*wave));
  float glint = smoothstep(.53,.87,wave+.14*path);
  vec3 light = hour==2. ? vec3(.79,.91,1.) : vec3(1.,.79,.47);
  vec3 sea = hour==1. ? vec3(.29,.59,.65) : hour==2. ? vec3(.08,.14,.29) : vec3(.31,.28,.46);
  float horizon = exp(-.029*d);
  sea += (wave-.5)*.19 + .11*glint;
  sea = mix(sea,light,(.27+.35*path)*horizon);
  return sea + path*(.14+.91*glint)*light;
}

// Rolling hills in world units (760 high), generated from landscape.js so the
// car rides exactly the curve the terrain map baked, on every aspect ratio.
${landscape.roadGlsl}

vec3 travel(vec3 color, vec2 p, float ride, out vec3 glow) {
  glow = vec3(0.);
  // Fast vertical band rejection skips trig, mod and sprite fetches on >80% of fragments.
  if (ride==0.) {
    if (abs(p.y-386.)>42.) return color;
  } else if (ride==1.) {
    if (p.y<320. || p.y>466.) return color;
  } else {
    if (p.y<43. || p.y>139.) return color;
  }
  float tail = ride==0. ? 300. : ride==1. ? 58. : 106.;
  float speed = ride==0. ? 36. : ride==1. ? 52. : 22.;
  float x = mod(uTime*speed + (ride==2. ? .62 : .21)*uWidth, uWidth+tail);
  float f = p.x/uWidth;
  vec2 offset;
  if (ride==1.) {
    // Pivot the car on the road midway between its wheels, in world units,
    // so both tyres sit on the same curve the terrain map drew.
    float cx = x-24.;
    // The headlight reaches the bend just before the next vehicle enters.
    if (p.x-cx < -uWidth-tail+179.) cx -= uWidth+tail;
    vec2 fwd = normalize(vec2(1.,roadSlope(cx)));
    vec2 d = p-vec2(cx,roadY(cx));
    offset = vec2(dot(d,fwd)-24., dot(d,vec2(-fwd.y,fwd.x)));
  } else {
    offset = p-vec2(x, ride==0. ? 386. : 97.-12.*f);
    if (offset.x < -uWidth-tail+155.) offset.x += uWidth+tail;
  }
  if (abs(offset.y)>42. || offset.x < -310. || offset.x>156.) return color;
  vec2 sprite = offset+vec2(300.,32.);
  if (sprite.x>=0. && sprite.x<320. && sprite.y>=0. && sprite.y<64.) {
    vec4 ink = texture(uCraft,vec2(sprite.x, sprite.y+ride*64.)/vec2(320.,192.));
    color = mix(color,ink.rgb,ink.a);
  }
  vec2 lamp = offset + vec2(0., ride==0. ? 6. : ride==1. ? 4. : 0.);
  float pulse = ride==2. ? .18+.7*pow(max(0.,cos(uTime*4.)),12.) : 1.;
  float halo = .36*bell(lamp/vec2(22.,15.))+.84*bell(lamp/5.);
  if (ride!=2. && lamp.x>0.) {
    halo += .63*bell(lamp/vec2(66.,2.+.16*lamp.x));
  }
  if (ride==1.) {
    // Warm pool on the asphalt ahead and a faint ruby taillight.
    halo += .2*bell(vec2((offset.x-44.)/46.,(offset.y-1.5)/3.2));
    color += vec3(1.,.13,.1)*.12*bell((offset-vec2(-48.,-3.))/vec2(7.,3.5));
  }
  glow = vec3(1.,.69,.27)*halo*pulse;
  return color + glow;
}

float particles(vec2 p, float size, float speed) {
  p.y -= uTime*speed;
  p.x += sin(p.y*.008+uTime*.7)*12.+uTime*speed*.27;
  vec2 cell = floor(p/size);
  vec3 rnd = texture(uNoise,(cell+.5)/256.).rgb;
  vec2 v = mod(p,size)-size*(.2+.6*rnd.xy);
  float radius = (.45+rnd.z*rnd.z*1.9)*(size/64.);
  float d2 = dot(v,v)/(radius*radius);
  // Outside 3-sigma halo (0.15*exp(-54/9) < 0.0004): skip both exp() and sin().
  if (d2>54.) return 0.;
  float light = .53+.46*sin(rnd.y*22.+uTime*1.7);
  return (exp(-d2)+.15*exp(-d2*.1111111))*light*.55;
}

// Integer-lattice hashes (Dave Hoskins): no sin(), no visible structure.
vec3 hash32(vec2 p) {
  vec3 q = fract(p.xyx*vec3(.1031,.1030,.0973));
  q += dot(q,q.yxz+33.33);
  return fract((q.xxy+q.yzz)*q.zyx);
}
float hash12(vec2 p) {
  vec3 q = fract(p.xyx*.1031);
  q += dot(q,q.yzx+33.33);
  return fract((q.x+q.y)*q.z);
}

// One depth plane of rain. Each column falls at its own speed from its own
// phase, so rows never line up; each cell keeps a drop only by chance and
// places it anywhere inside, with its own length, width and strength.
// A drop's trail reaches up into the cell above, so both rows are checked.
float rainLayer(vec2 p, vec2 cell, float fall, vec2 len, float wide, float seed, float keep) {
  p.x -= p.y*(.2+.02*seed) + 9.*sin(uTime*.31+seed*1.7+p.y*.0011);
  float col = floor(p.x/cell.x);
  float cs = hash12(vec2(col,seed*17.3));
  float y = p.y - uTime*fall*(.78+.44*cs) - cs*cell.y*7.;
  float row = floor(y/cell.y);
  float sum = 0.;
  for (int k=0; k<2; k++) {
    vec2 id = vec2(col,row+float(k)) + seed*vec2(71.,113.);
    vec3 h = hash32(id);
    if (h.x>keep) continue;
    float g = hash12(id.yx+.5);
    float l = mix(len.x,len.y,h.y*h.y);
    float w = wide*(.65+.7*g);
    vec2 tip = vec2((col+.12+.76*fract(h.z*7.13))*cell.x, (row+float(k)+.15+.85*h.z)*cell.y);
    float dy = tip.y-y;  // distance up the trail from the tip
    if (dy < -2.5 || dy > l) continue;
    float t = clamp(dy/l,0.,1.);
    float dx = (p.x-tip.x)/(w*(.55+.45*(1.-t)));
    float body = pow(1.-t,1.7)*exp(-dx*dx);
    float head = exp(-dot(vec2(dx,dy/1.6),vec2(dx,dy/1.6)))*.55;
    sum += (body+head)*(.45+.55*fract(h.y*13.7+g));
  }
  return sum;
}

float rain(vec2 p) {
  return .14*rainLayer(p,vec2(5.3,47.9),250.,vec2(8.,20.),.42,1.,.55)
    + .26*rainLayer(p+vec2(311.,0.),vec2(13.7,97.3),410.,vec2(18.,38.),.55,2.,.5)
    + .34*rainLayer(p+vec2(97.,0.),vec2(23.9,151.1),540.,vec2(28.,58.),.68,3.,.45)
    + .46*rainLayer(p+vec2(53.,0.),vec2(57.1,241.7),790.,vec2(46.,92.),1.05,4.,.32);
}

// One depth plane of snow: sparse random flakes, per-column fall speed and
// per-flake flutter, sized from the plane's depth.
float snowLayer(vec2 p, float cell, float fall, float r, float seed, float keep) {
  p.x += 14.*sin(p.y*.0047+uTime*.23+seed) - uTime*fall*.22;
  float col = floor(p.x/cell);
  float cs = hash12(vec2(col,seed*29.1));
  float y = p.y - uTime*fall*(.7+.6*cs) - cs*cell*9.;
  vec2 id = vec2(col,floor(y/cell)) + seed*vec2(53.,97.);
  vec3 h = hash32(id);
  if (h.x>keep) return 0.;
  float size = r*(.55+.9*h.y*h.y);
  float amp = .18*cell;
  vec2 at = (floor(vec2(col,y/cell))+.5+(vec2(h.z,fract(h.y*9.31))-.5)*.5)*cell;
  at.x += amp*sin(uTime*(.8+1.3*h.z)+h.y*40.);
  vec2 v = vec2(p.x,y)-at;
  float d2 = dot(v,v)/(size*size);
  if (d2>40.) return 0.;
  return (exp(-d2)+.12*exp(-d2*.12))*(.55+.45*h.z);
}

float snow(vec2 p) {
  return .5*snowLayer(p,13.3,20.,.75,1.,.6)
    + .7*snowLayer(p+vec2(173.,0.),27.9,28.,1.25,2.,.55)
    + .85*snowLayer(p+vec2(41.,0.),53.7,38.,2.,3.,.5)
    + .95*snowLayer(p+vec2(311.,0.),109.3,52.,3.1,4.,.38);
}

vec3 scene(sampler2D terrain, sampler2D front, vec4 state, vec2 p) {
  float hour = state.x;
  bool day = hour==1.;
  bool night = hour==2.;
  vec2 size = vec2(uWidth,760.);
  vec2 loc = p/size;
  vec4 ground = texture(terrain,loc);
  vec3 color = ground.rgb;
  if (state.z==1. && ground.a<1.) color = mix(water(p,hour),color,ground.a);
  vec3 light = night ? vec3(.62,.77,1.) : vec3(1.,.67,.43);
  // Mist and motes veil both layers alike, so the pines keep their old look.
  vec3 veil = vec3(0.);
  if (p.y<520.) {
    float dissolve = 1.-smoothstep(390.,520.,p.y);
    vec2 breeze = (p+vec2(3.*uTime,0.))/vec2(29000.,4600.);
    float mist = fog(breeze);
    float band = dissolve*bell(vec2(0.,(p.y-325.)/82.));
    veil += light*(mist-.45)*(band*(state.z==2. ? .62 : .16)+.10*dissolve);
    if (day) {
      if (band>.003) {
        float caustic = fog(vec2((p.x+.51*p.y)/13500.-uTime*.0008,.2));
        veil += vec3(1.,.82,.54)*.19*smoothstep(.44,.8,caustic)*band;
      }
    } else {
      veil += particles(p,63.,0.)*vec3(.69,.78,1.)*.45*dissolve;
    }
  }
  vec3 glow;
  color = travel(color+veil,p,state.y,glow);
  // Foreground pines stand between the camera and the vehicle. Headlight
  // scatter wraps their needle edges like backlit mist; the cores stay dark.
  vec4 near = texture(front,loc);
  if (near.a>0.) {
    color = mix(color,near.rgb+veil,near.a);
    if (glow.r>.004) {
      vec2 r = vec2(2.6)/size;
      float cover = .25*(texture(front,loc+vec2(r.x,0.)).a+texture(front,loc-vec2(r.x,0.)).a
        +texture(front,loc+vec2(0.,r.y)).a+texture(front,loc-vec2(0.,r.y)).a);
      color += glow*near.a*(.08+.5*(1.-cover));
    }
  }
  if (state.w==1.) {
    color = mix(color,vec3(.18,.26,.39),.18);
    float dew = texture(uNoise,p/1250.).b;
    color += .075*smoothstep(.80,1.,dew)*(.7+.3*sin(uTime*2.+dew*9.));
  }
  if (state.w==1.) {
    float r = rain(p);
    float lum = dot(color,vec3(.3,.59,.11));
    // Morning: cool translucent slate on the bright sky, silver on the hills.
    // Dusk and midnight: backlit silver-blue. Headlights warm the drops.
    vec3 drop = day ? mix(vec3(.93,.96,1.),vec3(.4,.47,.58),smoothstep(.45,.75,lum)) : vec3(.72,.82,1.);
    color = mix(color,drop,clamp(r*(day ? 1.35 : .9),0.,.65)) + glow*r*1.6;
  } else if (state.w==2.) {
    float s = snow(p);
    color = mix(color,vec3(.96,.98,1.),clamp(s*(day ? 1. : .95),0.,.92)) + glow*s*.8;
  } else if (loc.y>.26) {
    // Still air: a few warm motes low in the frame.
    float field = particles(p,56.,-7.)+particles(p+123.,83.,-10.15);
    color += light*field*smoothstep(.26,.65,loc.y);
  }
  return color;
}

void main() {
  vec2 size = vec2(uWidth,760.);
  vec2 parallax = (clamp(uPointer,0.,1.)-.5)*vec2(12.,6.);
  vec2 p = uv*size + parallax*(.3+uv.y)*sin(uv*3.141593);
  vec2 cursor = (uv-uPointer)*size;
  float glimmer = 0.;
  if (uAge>=0. && uAge<1.) {
    float ring = (length((uv-uPulse)*size)-uAge*940.)/78.;
    if (abs(ring)<3.) glimmer = exp(-ring*ring)*(1.-uAge);
  }
  float finishing = 1.;
  vec3 color;
  if (uTransition>=1.) {
    color = scene(uTo,uToFront,toState,p);
  } else {
    vec2 delta = uv-uOrigin;
    float radius = length(max(uOrigin,1.-uOrigin)*size);
    float distance = length(delta*size)/radius;
    vec2 swirl = vec2(fog(p/36000.+uTime*.001),fog(p.yx/43000.+.24))-.5;
    float tide = smoothstep(0.,1.,uTransition);
    float crest = mix(-.23,1.23,tide) - distance + dot(swirl,vec2(.19,.13));
    float blend = smoothstep(-.17,.17,crest);
    if (uFrozen) finishing = blend;
    // Only evaluate both scenes inside the narrow active wipe front.
    if (blend<=.001) {
      color = uFrozen ? texture(uFrom,vec2(uv.x,1.-uv.y)).rgb : scene(uFrom,uFromFront,fromState,p);
    } else if (blend>=.999) {
      color = scene(uTo,uToFront,toState,p);
    } else {
      float edge = 4.*blend*(1.-blend);
      vec2 bend = swirl*22.*edge;
      vec3 old = uFrozen ? texture(uFrom,vec2(uv.x,1.-uv.y)).rgb : scene(uFrom,uFromFront,fromState,p+bend);
      vec3 next = scene(uTo,uToFront,toState,p-bend);
      color = mix(old,next,blend);
      color += edge*mix(vec3(.09,.065,.115),vec3(.24,.14,.048),blend);
    }
  }
  vec2 cn = cursor/114.;
  float cd2 = dot(cn,cn);
  float halo = cd2<7. ? .051*exp(-cd2) : 0.;
  float accent = .085*glimmer + halo;
  if (accent>0.) color += finishing*vec3(1.,.68,.37)*accent;
  // Stable fine grain suppresses banding on the long twilight gradients.
  color += finishing*(texture(uNoise,gl_FragCoord.xy/256.).g-.5)*.026;
  pixel = vec4(color,1.);
}`;
