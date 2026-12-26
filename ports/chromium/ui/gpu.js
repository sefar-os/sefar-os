// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

'use strict';
function probe(api) {
  const out = document.getElementById(api);
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 16;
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
    if (pixel(2)!=='255,0,0,255' || pixel(13)!=='0,0,255,255' ||
        gl.isContextLost() || gl.getError()!==gl.NO_ERROR) throw Error('Incorrect pixel readback');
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
