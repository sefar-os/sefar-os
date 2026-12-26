// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Small scenes drawn by WebGL 1 and WebGL 2, which are two devices in Sefar
// Browser, and compared texel by texel (scripts/test-browser.py, "alike").
const SIDE = 64;
const V = 'attribute vec4 a; attribute vec4 b; varying vec4 v; void main(){ gl_Position = a; v = b; gl_PointSize = 9.0; }';
const F = 'precision highp float; varying vec4 v; ';
const COLOR = F + 'void main(){ gl_FragColor = v; }';
const LOOK = F + 'uniform sampler2D t; void main(){ gl_FragColor = texture2D(t, v.xy); }';
const program = (g, vertex, pixel) => {
  const p = g.createProgram();
  for (const [kind, text] of [[g.VERTEX_SHADER, vertex], [g.FRAGMENT_SHADER, pixel]]) {
    const s = g.createShader(kind); g.shaderSource(s, text); g.compileShader(s); g.attachShader(p, s);
  }
  g.bindAttribLocation(p, 0, 'a'); g.bindAttribLocation(p, 1, 'b');
  g.linkProgram(p);
  if (!g.getProgramParameter(p, g.LINK_STATUS)) throw 'link';
  g.useProgram(p);
  return p;
};
// Corners of eight numbers: place, then what goes on to the pixels.
const corners = (g, list) => {
  g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
  g.bufferData(g.ARRAY_BUFFER, new Float32Array(list.flat()), g.STATIC_DRAW);
  g.enableVertexAttribArray(0); g.vertexAttribPointer(0, 4, g.FLOAT, false, 32, 0);
  g.enableVertexAttribArray(1); g.vertexAttribPointer(1, 4, g.FLOAT, false, 32, 16);
};
const square = (g, s = 1, z = 0, of = 1) => corners(g, [
  [-s, -s, z, 1, 0, 0, 0, 1], [s, -s, z, 1, of, 0, 0, 1], [-s, s, z, 1, 0, of, 0, 1], [s, s, z, 1, of, of, 0, 1]]);
const all = g => g.drawArrays(g.TRIANGLE_STRIP, 0, 4);
const texture = (g, size, format, type, data, small, wrap) => {
  g.bindTexture(g.TEXTURE_2D, g.createTexture());
  g.pixelStorei(g.UNPACK_ALIGNMENT, 1);
  g.texImage2D(g.TEXTURE_2D, 0, format, size, size, 0, format, type, data);
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MIN_FILTER, small || g.NEAREST);
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MAG_FILTER, small ? g.LINEAR : g.NEAREST);
  for (const w of [g.TEXTURE_WRAP_S, g.TEXTURE_WRAP_T]) g.texParameteri(g.TEXTURE_2D, w, wrap || g.CLAMP_TO_EDGE);
};
const noise = (n, size) => Uint8Array.from({length: n * size * size}, (_, i) => (i * 73 + (i >> 3) * 41) & 255);
const looked = (g, size, format, type, data) => {
  program(g, V, LOOK); square(g); texture(g, size, format, type, data); all(g);
};
const target = (g, size, depth) => {
  texture(g, size, g.RGBA, g.UNSIGNED_BYTE, null);
  const t = g.getParameter(g.TEXTURE_BINDING_2D), f = g.createFramebuffer();
  g.bindFramebuffer(g.FRAMEBUFFER, f);
  g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, t, 0);
  if (depth) {
    const r = g.createRenderbuffer(); g.bindRenderbuffer(g.RENDERBUFFER, r);
    g.renderbufferStorage(g.RENDERBUFFER, g.DEPTH_COMPONENT16, size, size);
    g.framebufferRenderbuffer(g.FRAMEBUFFER, g.DEPTH_ATTACHMENT, g.RENDERBUFFER, r);
  }
  if (g.checkFramebufferStatus(g.FRAMEBUFFER) != g.FRAMEBUFFER_COMPLETE) throw 'frame';
  return t;
};
const scenes = {
  colors(g) { program(g, V, COLOR); corners(g, [[-1, -1, 0, 1, 1, 0, 0, 1], [1, -1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 0, 0, 1, 1]]); g.drawArrays(g.TRIANGLES, 0, 3); },
  slanted(g) { program(g, V, COLOR); corners(g, [[-1, -1, 0, 1, 1, 0, 0, 1], [3, -3, 0, 4, 0, 1, 0, 1], [0, 1, 0, 1, 0, 0, 1, 1]]); g.drawArrays(g.TRIANGLES, 0, 3); },
  nearest(g) { looked(g, 8, g.RGBA, g.UNSIGNED_BYTE, noise(4, 8)); },
  linear(g) { program(g, V, LOOK); square(g); texture(g, 8, g.RGBA, g.UNSIGNED_BYTE, noise(4, 8), g.LINEAR); all(g); },
  repeat(g) { program(g, V, LOOK); square(g, 1, 0, 2.5); texture(g, 8, g.RGBA, g.UNSIGNED_BYTE, noise(4, 8), g.LINEAR, g.REPEAT); all(g); },
  mirror(g) { program(g, V, LOOK); square(g, 1, 0, 2.5); texture(g, 8, g.RGBA, g.UNSIGNED_BYTE, noise(4, 8), g.LINEAR, g.MIRRORED_REPEAT); all(g); },
  levels(g) { program(g, V, LOOK); square(g, .4); texture(g, 128, g.RGBA, g.UNSIGNED_BYTE, noise(4, 128), g.LINEAR_MIPMAP_LINEAR); g.generateMipmap(g.TEXTURE_2D); all(g); },
  rgb(g) { looked(g, 8, g.RGB, g.UNSIGNED_BYTE, noise(3, 8)); },
  gray(g) { looked(g, 8, g.LUMINANCE, g.UNSIGNED_BYTE, noise(1, 8)); },
  grayalpha(g) { looked(g, 8, g.LUMINANCE_ALPHA, g.UNSIGNED_BYTE, noise(2, 8)); },
  alpha(g) { looked(g, 8, g.ALPHA, g.UNSIGNED_BYTE, noise(1, 8)); },
  rgb565(g) { looked(g, 8, g.RGB, g.UNSIGNED_SHORT_5_6_5, new Uint16Array(noise(2, 8).buffer)); },
  rgba4(g) { looked(g, 8, g.RGBA, g.UNSIGNED_SHORT_4_4_4_4, new Uint16Array(noise(2, 8).buffer)); },
  cube(g) {
    program(g, V, F + 'uniform samplerCube t; void main(){ gl_FragColor = textureCube(t, vec3(v.xy * 4.0 - 2.0, 1.0)); }'); square(g);
    g.bindTexture(g.TEXTURE_CUBE_MAP, g.createTexture());
    for (let s = 0; s < 6; s++) g.texImage2D(g.TEXTURE_CUBE_MAP_POSITIVE_X + s, 0, g.RGBA, 1, 1, 0, g.RGBA, g.UNSIGNED_BYTE, new Uint8Array([40 * s, 255 - 40 * s, 90, 255]));
    g.texParameteri(g.TEXTURE_CUBE_MAP, g.TEXTURE_MIN_FILTER, g.NEAREST); g.texParameteri(g.TEXTURE_CUBE_MAP, g.TEXTURE_MAG_FILTER, g.NEAREST); all(g);
  },
  depth(g) { program(g, V, COLOR); g.enable(g.DEPTH_TEST); square(g, .5, -.5); all(g); square(g, .9, .5); g.depthFunc(g.LEQUAL); all(g); },
  blend(g) {
    program(g, V, 'precision highp float; varying vec4 v; void main(){ gl_FragColor = vec4(v.xy, 1.0, .5); }'); square(g, .8);
    g.enable(g.BLEND); g.blendFunc(g.SRC_ALPHA, g.ONE_MINUS_SRC_ALPHA); all(g); g.blendFuncSeparate(g.ONE, g.ONE, g.ZERO, g.ONE); square(g, .4); all(g);
  },
  blendcolor(g) { program(g, V, COLOR); square(g); g.enable(g.BLEND); g.blendColor(.2, .5, .8, 1); g.blendFunc(g.CONSTANT_COLOR, g.ZERO); all(g); },
  subtract(g) { g.clearColor(.9, .8, .7, 1); g.clear(g.COLOR_BUFFER_BIT); program(g, V, COLOR); square(g); g.enable(g.BLEND); g.blendEquation(g.FUNC_REVERSE_SUBTRACT); g.blendFunc(g.ONE, g.ONE); all(g); },
  scissor(g) { g.enable(g.SCISSOR_TEST); g.scissor(10, 20, 30, 15); g.clearColor(1, 1, 0, 1); g.clear(g.COLOR_BUFFER_BIT); program(g, V, COLOR); square(g); g.scissor(5, 5, 20, 20); all(g); },
  masked(g) { program(g, V, COLOR); square(g, .7); g.colorMask(true, false, true, true); all(g); g.clearColor(0, 1, 0, 0); g.colorMask(false, true, false, false); g.clear(g.COLOR_BUFFER_BIT); },
  viewport(g) { program(g, V, COLOR); square(g); g.viewport(8, 16, 40, 24); all(g); },
  culled(g) { program(g, V, COLOR); g.enable(g.CULL_FACE); square(g); g.cullFace(g.FRONT); all(g); g.frontFace(g.CW); square(g, .5); all(g); },
  indices(g) {
    program(g, V, COLOR); square(g, .8); g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, g.createBuffer());
    g.bufferData(g.ELEMENT_ARRAY_BUFFER, new Uint8Array([9, 0, 1, 2]), g.STATIC_DRAW); g.drawElements(g.TRIANGLES, 3, g.UNSIGNED_BYTE, 1);
    g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, g.createBuffer());
    g.bufferData(g.ELEMENT_ARRAY_BUFFER, new Uint16Array([2, 1, 3]), g.STATIC_DRAW); g.drawElements(g.TRIANGLES, 3, g.UNSIGNED_SHORT, 0);
  },
  fan(g) { program(g, V, COLOR); corners(g, [0, 1, 2, 3, 4, 5].map(n => [.9 * Math.cos(n), .9 * Math.sin(n), 0, 1, n / 5, 1 - n / 5, .5, 1])); g.drawArrays(g.TRIANGLE_FAN, 0, 6); },
  frame(g) {
    const t = target(g, 32, true); g.viewport(0, 0, 32, 32); g.clearColor(0, .5, 0, 1); g.clear(g.COLOR_BUFFER_BIT | g.DEPTH_BUFFER_BIT);
    program(g, V, COLOR); g.enable(g.DEPTH_TEST); square(g, .6); all(g); g.bindFramebuffer(g.FRAMEBUFFER, null); g.disable(g.DEPTH_TEST);
    g.viewport(0, 0, SIDE, SIDE); program(g, V, LOOK); g.bindTexture(g.TEXTURE_2D, t); square(g); all(g);
  },
  copied(g) {
    program(g, V, COLOR); square(g, .8); all(g); texture(g, 32, g.RGBA, g.UNSIGNED_BYTE, null);
    g.copyTexSubImage2D(g.TEXTURE_2D, 0, 4, 2, 10, 12, 20, 25); program(g, V, LOOK); square(g); all(g);
  },
  matrices(g) {
    const p = program(g, 'attribute vec4 a; attribute vec4 b; varying vec4 v; uniform mat4 m[2]; uniform vec3 c[3]; void main(){ gl_Position = m[1] * a; v = vec4(c[0] * b.x + c[2] * b.y, 1.0); }', COLOR);
    g.uniformMatrix4fv(g.getUniformLocation(p, 'm[1]'), false, [.5, .3, 0, 0, -.3, .5, 0, 0, 0, 0, 1, 0, .1, .2, 0, 1]);
    g.uniform3fv(g.getUniformLocation(p, 'c'), [1, 0, .5, 0, 0, 0, 0, 1, .5]); square(g); all(g);
  },
  program(g) { program(g, V, F + 'void main(){ vec2 z = vec2(0.0); float n = 0.0; for (int i = 0; i < 20; i++) { z = vec2(z.x*z.x - z.y*z.y, 2.0*z.x*z.y) + v.xy*2.5 - vec2(1.8, 1.25); if (dot(z, z) > 4.0) break; n += 1.0; } if (mod(gl_FragCoord.x, 8.0) < 1.0) discard; gl_FragColor = vec4(n / 20.0, fract(n * .3), 0.0, 1.0); }'); square(g); all(g); },
  bytes(g) {
    program(g, V, COLOR); square(g); g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
    g.bufferData(g.ARRAY_BUFFER, new Uint8Array([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 90, 90, 90, 255]), g.STATIC_DRAW);
    g.vertexAttribPointer(1, 4, g.UNSIGNED_BYTE, true, 4, 0); all(g);
  },
  shorts(g) {
    program(g, V, COLOR); square(g); g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
    g.bufferData(g.ARRAY_BUFFER, new Int16Array([32767, 0, 9000, 0, 32767, 0, 0, 0, 32767, 20000, 20000, 1]), g.STATIC_DRAW);
    g.vertexAttribPointer(1, 3, g.SHORT, true, 6, 0); all(g);
  },
  constant(g) { program(g, V, COLOR); square(g); g.disableVertexAttribArray(1); g.vertexAttrib4f(1, .3, .6, .9, 1); all(g); },
  turned(g) { program(g, V, 'precision highp float; varying vec4 v; void main(){ gl_FragColor = vec4(gl_FragCoord.xy / 64.0, gl_FrontFacing ? 1.0 : 0.0, 1.0); }'); square(g, .9); all(g); },
  stencil(g) {
    program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.stencilFunc(g.ALWAYS, 1, 255); g.stencilOp(g.KEEP, g.KEEP, g.REPLACE); square(g, .4); all(g);
    g.stencilFunc(g.NOTEQUAL, 1, 255); square(g, .8); all(g);
  },
  lines(g) { program(g, V, COLOR); square(g, .8); g.drawArrays(g.LINE_LOOP, 0, 4); },
  points(g) { program(g, V, COLOR); square(g, .6); g.drawArrays(g.POINTS, 0, 4); },
  offset(g) { program(g, V, COLOR); g.enable(g.DEPTH_TEST); square(g, .5); all(g); g.enable(g.POLYGON_OFFSET_FILL); g.polygonOffset(0, -9); square(g, .9); all(g); },
  range(g) { program(g, V, COLOR); g.enable(g.DEPTH_TEST); g.depthRange(0, .5); square(g, .5, .9); all(g); g.depthRange(0, 1); square(g, .9, .2); all(g); },
  // Every way to change a stencil, seen by asking for each number after it.
  stencilops(g) {
    program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.clearStencil(255); g.clear(g.STENCIL_BUFFER_BIT); g.colorMask(false, false, false, false); g.enable(g.SCISSOR_TEST);
    [g.KEEP, g.ZERO, g.REPLACE, g.INCR, g.INCR_WRAP, g.DECR, g.DECR_WRAP, g.INVERT].forEach((op, n) => { g.stencilFunc(g.ALWAYS, 5, 255); g.stencilOp(g.KEEP, g.KEEP, op); g.scissor(n * 8, 0, 8, 64); square(g); all(g); g.scissor(n * 8, 0, 8, 32); all(g); });
    g.disable(g.SCISSOR_TEST); g.colorMask(true, true, true, true); g.stencilOp(g.KEEP, g.KEEP, g.KEEP);
    [0, 1, 5, 253, 254, 255].forEach((v, n) => { g.stencilFunc(g.EQUAL, v, 255); g.disableVertexAttribArray(1); g.vertexAttrib4f(1, 1, n / 5, 1 - n / 5, 1); all(g); });
  },
  stencilfail(g) {
    program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.enable(g.DEPTH_TEST); square(g, .5, 0); all(g);
    g.stencilFunc(g.ALWAYS, 0, 255); g.stencilOp(g.KEEP, g.INCR, g.DECR_WRAP); g.colorMask(false, false, false, false); g.depthMask(false); square(g, .8, .5); all(g);
    g.colorMask(true, true, true, true); g.disable(g.DEPTH_TEST); g.stencilOp(g.KEEP, g.KEEP, g.KEEP); g.stencilFunc(g.LESS, 1, 255); square(g); all(g);
    g.stencilFunc(g.EQUAL, 1, 255); square(g, 1, 0, .5); all(g);
  },
  stencilfaces(g) {
    program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.stencilOpSeparate(g.FRONT, g.KEEP, g.KEEP, g.INCR); g.stencilOpSeparate(g.BACK, g.KEEP, g.KEEP, g.INVERT); g.stencilFunc(g.ALWAYS, 0, 255);
    corners(g, [[-.9, -.9, 0, 1, 1, 0, 0, 1], [.5, -.9, 0, 1, 1, 0, 0, 1], [0, .9, 0, 1, 1, 0, 0, 1], [-.5, -.5, 0, 1, 0, 1, 0, 1], [0, .5, 0, 1, 0, 1, 0, 1], [.9, -.5, 0, 1, 0, 1, 0, 1]]); g.drawArrays(g.TRIANGLES, 0, 6);
    g.stencilOp(g.KEEP, g.KEEP, g.KEEP); g.stencilFuncSeparate(g.FRONT, g.EQUAL, 1, 255); g.stencilFuncSeparate(g.BACK, g.EQUAL, 1, 255); square(g); all(g); corners(g, [[-1, 1, 0, 1, 0, 0, 1, 1], [1, 1, 0, 1, 0, 0, 1, 1], [-1, -1, 0, 1, 0, 0, 1, 1], [1, -1, 0, 1, 0, 0, 1, 1]]); all(g);
  },
  stencilmasked(g) {
    program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.clearStencil(0xa5); g.stencilMask(0x0f); g.clear(g.STENCIL_BUFFER_BIT); g.enable(g.SCISSOR_TEST); g.scissor(0, 0, 40, 40); g.stencilMask(0xf0); g.clear(g.STENCIL_BUFFER_BIT); g.disable(g.SCISSOR_TEST);
    g.stencilFunc(g.ALWAYS, 0x3c, 255); g.stencilOp(g.KEEP, g.KEEP, g.REPLACE); g.stencilMask(0x18); square(g, .5); all(g);
    g.stencilOp(g.KEEP, g.KEEP, g.KEEP); [0x05, 0xa5, 0x1d, 0xbd].forEach((v, n) => { g.stencilFunc(g.EQUAL, v, 255); square(g, 1, 0, .3 + n * .2); all(g); }); g.stencilFunc(g.EQUAL, 0x08, 0x08); square(g, .3); all(g);
  },
  stencilframe(g) {
    const t = target(g, 32); const r = g.createRenderbuffer(); g.bindRenderbuffer(g.RENDERBUFFER, r); g.renderbufferStorage(g.RENDERBUFFER, g.STENCIL_INDEX8, 32, 32);
    g.framebufferRenderbuffer(g.FRAMEBUFFER, g.STENCIL_ATTACHMENT, g.RENDERBUFFER, r); if (g.checkFramebufferStatus(g.FRAMEBUFFER) != g.FRAMEBUFFER_COMPLETE) throw 'frame';
    g.viewport(0, 0, 32, 32); g.clearColor(0, .5, 0, 1); g.clear(g.COLOR_BUFFER_BIT | g.STENCIL_BUFFER_BIT); program(g, V, COLOR); g.enable(g.STENCIL_TEST); g.stencilFunc(g.ALWAYS, 7, 255); g.stencilOp(g.KEEP, g.KEEP, g.REPLACE); square(g, .4); all(g); g.stencilFunc(g.GREATER, 3, 255); square(g, .8); all(g);
    g.bindFramebuffer(g.FRAMEBUFFER, null); g.disable(g.STENCIL_TEST); g.viewport(0, 0, SIDE, SIDE); program(g, V, LOOK); g.bindTexture(g.TEXTURE_2D, t); square(g); all(g);
  },
  linestrip(g) { program(g, V, COLOR); corners(g, [0, 1, 2, 3, 4, 5, 6, 7, 8].map(n => [Math.cos(n * 2.5) * .9, Math.sin(n * 2.5) * .9, 0, 1, n / 8, 1 - n / 8, .5, 1])); g.drawArrays(g.LINE_STRIP, 0, 9); },
  linefan(g) { program(g, V, COLOR); const l = []; for (let n = 0; n < 24; n++) l.push([.05, .02, 0, 1, 1, 0, 0, 1], [.05 + Math.cos(n * Math.PI / 12) * .85, .02 + Math.sin(n * Math.PI / 12) * .85, 0, 1, 0, 1, 1, 1]); corners(g, l); g.drawArrays(g.LINES, 0, 48); },
  linefar(g) { program(g, V, COLOR); g.enable(g.DEPTH_TEST); square(g, .5, .2); all(g); corners(g, [[-3, -.7, -1, 1, 1, 0, 0, 1], [3, .9, 1, 1, 0, 1, 0, 1], [.3, -4, 0, 1, 1, 1, 0, 1], [-.2, 4, 0, 1, 0, 1, 1, 1], [-1, .5, -2, 1, 1, 1, 1, 1], [1, .6, .5, 1, 1, 0, 1, 1]]); g.drawArrays(g.LINES, 0, 6); },
  lineindices(g) { program(g, V, COLOR); square(g, .7); g.bindBuffer(g.ELEMENT_ARRAY_BUFFER, g.createBuffer()); g.bufferData(g.ELEMENT_ARRAY_BUFFER, new Uint16Array([0, 3, 1, 2]), g.STATIC_DRAW); g.drawElements(g.LINES, 4, g.UNSIGNED_SHORT, 0); g.drawElements(g.LINE_LOOP, 3, g.UNSIGNED_SHORT, 0); },
  pointsprites(g) {
    program(g, 'attribute vec4 a; attribute vec4 b; varying vec4 v; void main(){ gl_Position = a; v = b; gl_PointSize = b.x; }', F + 'void main(){ vec2 p = gl_PointCoord; if (length(p - .5) > .5) discard; gl_FragColor = vec4(p, v.y, 1.0); }');
    corners(g, [[-.5, -.5, 0, 1, 20, 0, 0, 1], [.4, .3, 0, 1, 33.5, .5, 0, 1], [.95, -.9, 0, 1, 24, 1, 0, 1], [-.7, .8, 0, 1, 7.3, 1, 0, 1], [1.05, .9, 0, 1, 30, 1, 0, 1]]); g.drawArrays(g.POINTS, 0, 5);
  },
  pointsmall(g) { program(g, V.replace('9.0', '1.0'), COLOR); const l = []; for (let n = 0; n < 60; n++) l.push([(n * 37 % 61) / 31 - 1, (n * 23 % 59) / 30 - 1, 0, 1, n / 60, 1, 0, 1]); corners(g, l); g.drawArrays(g.POINTS, 0, 60); },
  blendgiven(g) { program(g, V, 'precision highp float; varying vec4 v; void main(){ gl_FragColor = vec4(v.xy, 1.0, .5); }'); square(g, .9); g.enable(g.BLEND); g.blendColor(.7, .3, .1, .4); g.blendFunc(g.CONSTANT_ALPHA, g.ONE_MINUS_CONSTANT_ALPHA); all(g); g.blendColor(.1, .9, .2, .8); g.blendFuncSeparate(g.SRC_COLOR, g.CONSTANT_COLOR, g.CONSTANT_COLOR, g.CONSTANT_ALPHA); square(g, .5); all(g); g.blendFuncSeparate(g.SRC_ALPHA_SATURATE, g.ONE, g.ONE, g.ONE); square(g, .3); all(g); },
  offsetslope(g) {
    program(g, V, COLOR); g.enable(g.DEPTH_TEST); g.depthFunc(g.LESS); const tilt = (s, c) => corners(g, [[-s, -s, -s * .5, 1, c, 0, 0, 1], [s, -s, s * .5, 1, c, 0, 0, 1], [-s, s, -s * .5, 1, c, 1, 0, 1], [s, s, s * .5, 1, c, 1, 0, 1]]);
    tilt(.9, 0); all(g); g.enable(g.POLYGON_OFFSET_FILL); g.polygonOffset(-1, -1); tilt(.6, 1); all(g); g.polygonOffset(1, 1); tilt(.4, .5); all(g); g.polygonOffset(-2, 40); tilt(.2, .2); all(g);
  },
  rangeparts(g) { program(g, V, COLOR); g.enable(g.DEPTH_TEST); g.depthRange(.25, .75); square(g, .5, 0); all(g); g.depthRange(0, 1); square(g, .8, .01); all(g); square(g, .3, -.01); all(g); g.depthRange(.6, .9); square(g, .4, -1); all(g); },
  depthlook(g) {
    const one = g instanceof WebGLRenderingContext; if (one && !g.getExtension('WEBGL_depth_texture')) throw 'no depth texture';
    target(g, 32); const d = g.createTexture(); g.bindTexture(g.TEXTURE_2D, d); g.texImage2D(g.TEXTURE_2D, 0, one ? g.DEPTH_COMPONENT : g.DEPTH_COMPONENT16, 32, 32, 0, g.DEPTH_COMPONENT, g.UNSIGNED_SHORT, null);
    for (const w of [g.TEXTURE_MIN_FILTER, g.TEXTURE_MAG_FILTER]) g.texParameteri(g.TEXTURE_2D, w, g.NEAREST); for (const w of [g.TEXTURE_WRAP_S, g.TEXTURE_WRAP_T]) g.texParameteri(g.TEXTURE_2D, w, g.CLAMP_TO_EDGE);
    g.framebufferTexture2D(g.FRAMEBUFFER, g.DEPTH_ATTACHMENT, g.TEXTURE_2D, d, 0); if (g.checkFramebufferStatus(g.FRAMEBUFFER) != g.FRAMEBUFFER_COMPLETE) throw 'frame';
    g.viewport(0, 0, 32, 32); g.clear(g.COLOR_BUFFER_BIT | g.DEPTH_BUFFER_BIT); program(g, V, COLOR); g.enable(g.DEPTH_TEST); corners(g, [[-.8, -.8, -.9, 1, 0, 0, 0, 1], [.8, -.8, .1, 1, 0, 0, 0, 1], [0, .9, .8, 1, 0, 0, 0, 1]]); g.drawArrays(g.TRIANGLES, 0, 3);
    g.bindFramebuffer(g.FRAMEBUFFER, null); g.disable(g.DEPTH_TEST); g.viewport(0, 0, SIDE, SIDE); /* green and blue differ between the two WebGLs */ program(g, V, LOOK.replace(/gl_FragColor = (.*?);/, 'gl_FragColor = vec4(($1).r, 0.0, 0.0, 1.0);')); g.bindTexture(g.TEXTURE_2D, d); square(g); all(g);
  },
  cubeframe(g) {
    const t = g.createTexture(); g.bindTexture(g.TEXTURE_CUBE_MAP, t); for (let s = 0; s < 6; s++) g.texImage2D(g.TEXTURE_CUBE_MAP_POSITIVE_X + s, 0, g.RGBA, 16, 16, 0, g.RGBA, g.UNSIGNED_BYTE, null);
    g.texParameteri(g.TEXTURE_CUBE_MAP, g.TEXTURE_MIN_FILTER, g.NEAREST); g.texParameteri(g.TEXTURE_CUBE_MAP, g.TEXTURE_MAG_FILTER, g.NEAREST); g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer()); g.viewport(0, 0, 16, 16); program(g, V, COLOR);
    for (let s = 0; s < 6; s++) { g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_CUBE_MAP_POSITIVE_X + s, t, 0); g.clearColor(s / 6, 1 - s / 6, .5, 1); g.clear(g.COLOR_BUFFER_BIT); square(g, .3 + s * .1); all(g); }
    g.bindFramebuffer(g.FRAMEBUFFER, null); g.viewport(0, 0, SIDE, SIDE); program(g, V, F + 'uniform samplerCube t; void main(){ vec2 p = v.xy * 4.0; vec2 q = fract(p) * 2.0 - 1.0; float n = floor(p.x) + floor(p.y) * 4.0; vec3 d = n < 1.0 ? vec3(1.0, q) : n < 2.0 ? vec3(-1.0, q) : n < 3.0 ? vec3(q.x, 1.0, q.y) : n < 4.0 ? vec3(q.x, -1.0, q.y) : n < 5.0 ? vec3(q, 1.0) : vec3(q, -1.0); gl_FragColor = textureCube(t, d); }'); square(g); all(g);
  },
  instances(g) {
    const e = g instanceof WebGLRenderingContext ? g.getExtension('ANGLE_instanced_arrays') : {vertexAttribDivisorANGLE: (a, b) => g.vertexAttribDivisor(a, b), drawArraysInstancedANGLE: (...a) => g.drawArraysInstanced(...a)}; if (!e) throw 'no instances';
    program(g, 'attribute vec4 a; attribute vec4 b; varying vec4 v; void main(){ gl_Position = vec4(a.xy * .3 + b.xy, 0.0, 1.0); v = vec4(b.zw, 0.0, 1.0); }', COLOR); square(g); g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
    g.bufferData(g.ARRAY_BUFFER, new Float32Array([-.5, -.5, 1, 0, .5, -.4, 0, 1, 0, .5, 1, 1]), g.STATIC_DRAW); g.vertexAttribPointer(1, 4, g.FLOAT, false, 0, 0); e.vertexAttribDivisorANGLE(1, 1); e.drawArraysInstancedANGLE(g.TRIANGLE_STRIP, 0, 4, 3); e.vertexAttribDivisorANGLE(1, 0);
  },
  floats(g) {
    const one = g instanceof WebGLRenderingContext; if (one && !g.getExtension('OES_texture_float')) throw 'no float textures';
    program(g, V, F + 'uniform sampler2D t; void main(){ gl_FragColor = texture2D(t, v.xy) / 1000.0 + .5; }'); square(g); texture(g, 8, g.RGBA, g.UNSIGNED_BYTE, noise(4, 8)); g.texImage2D(g.TEXTURE_2D, 0, one ? g.RGBA : g.RGBA32F, 4, 4, 0, g.RGBA, g.FLOAT, Float32Array.from({length: 64}, (_, i) => (i * 37 % 64) * 15 - 480)); all(g);
  },
  vertextexture(g) {
    const n = 'attribute vec4 a; attribute vec4 b; varying vec4 v; uniform sampler2D t; void main(){ gl_Position = a * vec4(.8, .8, 1.0, 1.0); v = texture2D(t, b.xy * .9); }';
    program(g, n, COLOR); square(g); texture(g, 2, g.RGBA, g.UNSIGNED_BYTE, noise(4, 2)); all(g);
  },
};
const draw = (kind, name) => {
  const c = document.createElement('canvas'); c.width = c.height = SIDE;
  const g = c.getContext(kind, {antialias: false, stencil: true, depth: true, preserveDrawingBuffer: true});
  g.clearColor(0, 0, .4, 1); g.clear(g.COLOR_BUFFER_BIT | g.DEPTH_BUFFER_BIT | g.STENCIL_BUFFER_BIT);
  let why = '';
  try { scenes[name](g); } catch (e) { why = ' ' + e; }
  const p = new Uint8Array(4 * SIDE * SIDE); g.readPixels(0, 0, SIDE, SIDE, g.RGBA, g.UNSIGNED_BYTE, p);
  const error = g.getError(); g.getExtension('WEBGL_lose_context').loseContext();
  return [p, error ? why + ' error ' + error : why];
};
addEventListener('load', async () => {
  const show = document.querySelector('pre');
  for (const name in scenes) {
    const [[p, a], [q, b]] = [draw('webgl', name), draw('webgl2', name)];
    let other = 0, most = 0, first = -1, drawn = 0;
    for (let i = 0; i < p.length; i += 4) {
      const d = Math.max(...[0, 1, 2, 3].map(n => Math.abs(p[i + n] - q[i + n])));
      if (d > 2) { other++; if (first < 0) first = i; }
      if (q[i] || q[i + 1] || q[i + 2] != 102) drawn++;
      most = Math.max(most, d);
    }
    const at = first < 0 ? '' : ` at ${first / 4 % SIDE},${first / 4 / SIDE | 0}: ${p.slice(first, first + 4)} for ${q.slice(first, first + 4)}`;
    const line = `${name} ${other} of ${drawn} most ${most}${at}${a}${b && ' /' + b}`;
    show.textContent += line + '\n'; tell('alike', line);
    await new Promise(r => setTimeout(r, 0));
  }
  for (const k of ['webgl', 'webgl2']) tell('has', k + ' ' + document.createElement('canvas').getContext(k).getSupportedExtensions().join(' '));
  tell('alike', 'done');
});
