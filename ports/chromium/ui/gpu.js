// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

'use strict';
function probe(api, repeat = false) {
  const out = document.getElementById(api);
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = repeat ? 256 : 16;
  let reason = '';
  canvas.addEventListener('webglcontextcreationerror', e => {reason = e.statusMessage});
  const gl = canvas.getContext(api, {antialias:false, depth:false, stencil:false});
  if (!gl) {
    out.dataset.state = 'unavailable';
    out.textContent = 'Context unavailable' + (reason ? '\n'+reason : '');
    return;
  }
  const ext = gl.getExtension('WEBGL_debug_renderer_info');
  const renderer = gl.getParameter(ext ? ext.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
  const program = gl.createProgram();
  const buffer = gl.createBuffer();
  function shader(type, source) {
    const s = gl.createShader(type);
    gl.shaderSource(s,source);
    gl.compileShader(s);
    const ok = gl.getShaderParameter(s,gl.COMPILE_STATUS);
    const log = gl.getShaderInfoLog(s);
    if (ok) gl.attachShader(program,s);
    gl.deleteShader(s);
    if (!ok) throw Error(log || 'Shader compilation failed');
  }
  try {
    shader(gl.VERTEX_SHADER,'attribute vec2 pos; void main(){gl_Position=vec4(pos,0.,1.);}');
    shader(gl.FRAGMENT_SHADER,'precision mediump float; void main(){gl_FragColor=vec4(1.,0.,0.,1.);}');
    gl.bindAttribLocation(program,0,'pos');
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program,gl.LINK_STATUS)) throw Error('Program link failed');
    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER,buffer);
    gl.bufferData(gl.ARRAY_BUFFER,new Float32Array([-1,-1,1,-1,-1,1]),gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0,2,gl.FLOAT,false,0,0);
    gl.clearColor(0,0,1,1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLES,0,3);
    function pixel(n) {
      const rgba = new Uint8Array(4);
      gl.readPixels(n,n,1,1,gl.RGBA,gl.UNSIGNED_BYTE,rgba);
      return rgba.join(',');
    }
    if (pixel(2)!=='255,0,0,255' || pixel(canvas.width - 3)!=='0,0,255,255' ||
        gl.isContextLost() || gl.getError()!==gl.NO_ERROR) throw Error('Incorrect pixel readback');
    if (repeat) {
      for (let i = 0; i < 32; ++i) {
        gl.clearColor(0, i % 2, 1, 1);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        if (pixel(2) !== '255,0,0,255' ||
            pixel(253) !== '0,' + (i % 2 ? 255 : 0) + ',255,255' ||
            gl.isContextLost() || gl.getError() !== gl.NO_ERROR)
          throw Error('Readback failed at frame ' + (i + 1));
      }
    }
    out.dataset.state = 'pass';
    out.textContent = 'Draw and readback passed\nRenderer: '+renderer;
  } catch(e) {
    out.dataset.state = 'fail';
    out.textContent = 'Failed: '+e.message+'\nRenderer: '+renderer;
  } finally {
    gl.deleteBuffer(buffer);
    gl.deleteProgram(program);
  }
}
for (const api of ['webgl2','webgl']) probe(api);

// Exercise a clipped, off-origin fill spanning several 256px tiles.
// Verify the unchanged border as well as both sides of the tile boundary.
function checkPageFills() {
  const out = document.getElementById('raster');
  try {
    const canvas = document.createElement('canvas');
    canvas.width = 546;
    canvas.height = 326;
    const ctx = canvas.getContext('2d', {willReadFrequently:true});
    ctx.fillStyle = '#12263a';
    ctx.fillRect(0, 0, 546, 326);
    ctx.fillStyle = '#e57930';
    ctx.fillRect(9, 7, 528, 312);
    const image = ctx.getImageData(0,0,546,326);
    for (let y = 0; y < image.height; ++y) {
      for (let x = 0; x < image.width; ++x) {
        const i = 4*(y*image.width+x);
        const p = image.data;
        const inside = x>=9 && x<537 && y>=7 && y<319;
        const rgb = (p[i]<<16) | (p[i+1]<<8) | p[i+2];
        if (p[i+3] !== 255 || rgb !== (inside ? 0xe57930 : 0x12263a))
          throw Error('Mismatch at '+x+', '+y);
      }
    }
    out.dataset.state = 'pass';
    out.textContent = 'Fill and border readback passed';
  } catch(e) {
    out.dataset.state = 'fail';
    out.textContent = 'Failed: '+e.message;
  }
}
checkPageFills();

// The browser writes here once a second what the graphics card drew, what
// it did not and why (crates/sefar-vk/src/meter.rs), since the process that
// draws began.
function showCard(card) {
  const lines = (card.dataset.lines || '').split('\n').filter(Boolean);
  const number = n => Number(n).toLocaleString('en');
  const head = {}, all = {here:[], never:[], copy:[], note:[]};
  for (const line of lines) {
    const [kind, value, ...why] = line.split(' ');
    if (kind in all) all[kind].push({times:Number(value), why:why.join(' ')});
    else head[kind] = value;
  }
  const states = {
    on:'WebGL 1 draws with the card',
    gone:'The card takes no more orders: everything is drawn by the processor',
    none:'WebGL draws with the processor: this display driver takes no such orders',
    unused:'No page has drawn with WebGL 1 yet',
  };
  const sum = kind => all[kind].reduce((n, r) => n + r.times, 0);
  const text = [states[head.card] || 'No word from the process that draws'];
  function list(title, kind) {
    text.push(title + ': ' + number(sum(kind)));
    for (const r of all[kind].sort((a, b) => b.times - a.times))
      text.push('    ' + number(r.times) + ' × ' + r.why);
  }
  if (head.card === 'on' || head.card === 'gone') {
    const drawn = Number(head.drawn), here = sum('here');
    const share = drawn + here ? 100 * drawn / (drawn + here) : 100;
    // 99.96 is not all of it.
    const percent = share === 100 ? '100' : Math.min(share, 99.9).toFixed(1);
    text.push('Drawn by the card: ' + number(drawn) + ' in ' + number(head.orders) +
              ' orders (' + percent + '% of what was drawn)');
    list('Drawn by the processor instead', 'here');
    list('Not drawn at all', 'never');
    list('Pictures copied by the processor', 'copy');
    list('Slower than it could be', 'note');
  }
  card.dataset.state = head.card === 'on' && !sum('never') ? 'pass'
    : head.card === 'gone' || sum('never') ? 'fail' : 'unavailable';
  card.textContent = text.join('\n');
}
const card = document.getElementById('card');
new MutationObserver(() => showCard(card))
  .observe(card, {attributes:true, attributeFilter:['data-lines']});

// 120 turning cubes, each a draw of its own: how long a picture takes. Four
// seconds of them, and six at least on a slow computer, without the first
// ones: the card runs faster only after a few.
async function cubes(antialias) {
  const canvas = document.createElement('canvas');
  canvas.width = 960;
  canvas.height = 540;
  const gl = canvas.getContext('webgl', {antialias});
  if (!gl) throw Error('Context unavailable');
  document.getElementById('scene').replaceChildren(canvas);
  const program = gl.createProgram();
  for (const [type, source] of [
    [gl.VERTEX_SHADER, `attribute vec3 pos, side; uniform vec4 at; varying vec3 color;
      void main() {
        float a = at.w, b = at.w * .7;
        mat3 m = mat3(cos(a),0.,-sin(a), 0.,1.,0., sin(a),0.,cos(a)) *
                 mat3(1.,0.,0., 0.,cos(b),sin(b), 0.,-sin(b),cos(b));
        vec3 p = m * pos * .5 + at.xyz;
        color = (side * .3 + .6) * (.4 + .6 * abs((m * side).z));
        gl_Position = vec4(p.x * .9, p.y * 1.6, p.z * 1.02 - .2, p.z);
      }`],
    [gl.FRAGMENT_SHADER, `precision mediump float; varying vec3 color;
      void main() {gl_FragColor = vec4(color, 1.);}`]]) {
    const s = gl.createShader(type);
    gl.shaderSource(s, source);
    gl.compileShader(s);
    gl.attachShader(program, s);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error('Program link failed');
  gl.useProgram(program);
  const v = [];
  for (let n = 0; n < 6; ++n) {
    const axis = n >> 1, sign = n & 1 ? 1 : -1;
    for (const [s, t] of [[-1,-1],[1,-1],[1,1],[-1,-1],[1,1],[-1,1]]) {
      const pos = [0,0,0], side = [0,0,0];
      pos[axis] = side[axis] = sign;
      pos[(axis + 1) % 3] = s;
      pos[(axis + 2) % 3] = t;
      v.push(...pos, ...side);
    }
  }
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(v), gl.STATIC_DRAW);
  for (const [n, name] of ['pos', 'side'].entries()) {
    const at = gl.getAttribLocation(program, name);
    gl.enableVertexAttribArray(at);
    gl.vertexAttribPointer(at, 3, gl.FLOAT, false, 24, n * 12);
  }
  const place = gl.getUniformLocation(program, 'at');
  gl.enable(gl.DEPTH_TEST);
  gl.clearColor(.07, .1, .2, 1);
  const next = () => new Promise(requestAnimationFrame);
  const begun = await next(), took = [];
  let before = begun;
  for (let n = 0, now = begun; n < 6 || now < begun + 4000; ++n) {
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    for (let i = 0; i < 120; ++i) {
      gl.uniform4f(place, (i % 15 - 7) * 1.3, ((i / 15 | 0) - 3.5) * 1.3, 9 + i % 4, now / 900 + i);
      gl.drawArrays(gl.TRIANGLES, 0, 36);
    }
    now = await next();
    took.push(now - before);
    before = now;
  }
  const samples = gl.getParameter(gl.SAMPLES);
  if (gl.isContextLost() || gl.getError() !== gl.NO_ERROR) throw Error('The drawing was lost');
  gl.getExtension('WEBGL_lose_context').loseContext();
  took.splice(0, took.length > 60 ? 30 : 2);
  const mean = took.reduce((a, b) => a + b, 0) / took.length;
  return {samples, text: mean.toFixed(1) + ' ms a picture, the longest ' +
                         Math.max(...took).toFixed(1)};
}
const edges = document.getElementById('edges');
edges.addEventListener('click', async () => {
  edges.disabled = true;
  const result = document.getElementById('result');
  try {
    result.textContent = 'Drawing without smooth edges…';
    const plain = await cubes(false);
    result.textContent = 'Drawing with smooth edges…';
    const smooth = await cubes(true);
    result.textContent = 'Without smooth edges: ' + plain.text + '\n' +
      (smooth.samples > 1 ? 'With smooth edges: ' + smooth.text + ' (' + smooth.samples + ' samples)'
                          : 'Smooth edges are not offered here: ' + smooth.text);
  } catch (e) {
    result.textContent = 'Failed: ' + e.message;
  } finally {
    document.getElementById('scene').replaceChildren();
    edges.disabled = false;
  }
});

const repeat = document.getElementById('repeat');
repeat.addEventListener('click', () => {
  repeat.disabled = true;
  const result = document.getElementById('result');
  result.textContent = 'Checking frames…';
  setTimeout(() => {
    try {
      probe('webgl', true);
      result.textContent = document.getElementById('webgl').dataset.state === 'pass'
        ? '32 frames verified. Check driver counters in Terminal.'
        : 'Test incomplete. See WebGL 1 below.';
    } catch (e) {
      result.textContent = e.message;
    } finally {
      repeat.disabled = false;
    }
  }, 30);
});
