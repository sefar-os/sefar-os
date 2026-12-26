// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Development-only native EGL preflight before Chromium owns a GL context.
// Resolve both libraries explicitly so bundled ANGLE cannot satisfy the probe.
#ifndef SEFAR_BROWSER_EGL_PROBE_H_
#define SEFAR_BROWSER_EGL_PROBE_H_
#include <cstdint>

namespace sefar_egl {
using Handle = void*;
using Bool = uint32_t;
using Int = int32_t;

template <class E, class G>
bool Probe(E egl, G gles) {
  auto display = reinterpret_cast<Handle(*)(Handle)>(egl("eglGetDisplay"));
  auto init = reinterpret_cast<Bool(*)(Handle, Int*, Int*)>(egl("eglInitialize"));
  auto bind = reinterpret_cast<Bool(*)(uint32_t)>(egl("eglBindAPI"));
  auto choose = reinterpret_cast<Bool(*)(Handle,const Int*,Handle*,Int,Int*)>(egl("eglChooseConfig"));
  auto surface = reinterpret_cast<Handle(*)(Handle,Handle,const Int*)>(egl("eglCreatePbufferSurface"));
  auto context = reinterpret_cast<Handle(*)(Handle,Handle,Handle,const Int*)>(egl("eglCreateContext"));
  auto current = reinterpret_cast<Bool(*)(Handle,Handle,Handle,Handle)>(egl("eglMakeCurrent"));
  auto destroy_ctx = reinterpret_cast<Bool(*)(Handle,Handle)>(egl("eglDestroyContext"));
  auto destroy_surface = reinterpret_cast<Bool(*)(Handle,Handle)>(egl("eglDestroySurface"));
  auto terminate = reinterpret_cast<Bool(*)(Handle)>(egl("eglTerminate"));
  auto color = reinterpret_cast<void(*)(float,float,float,float)>(gles("glClearColor"));
  auto clear = reinterpret_cast<void(*)(uint32_t)>(gles("glClear"));
  auto read = reinterpret_cast<void(*)(Int,Int,Int,Int,uint32_t,uint32_t,void*)>(gles("glReadPixels"));
  auto error = reinterpret_cast<uint32_t(*)()>(gles("glGetError"));
  if (!display || !init || !bind || !choose || !surface || !context ||
      !current || !destroy_ctx || !destroy_surface || !terminate ||
      !color || !clear || !read || !error || !egl("eglGetProcAddress"))
    return false;
  Handle d = display(nullptr);
  if (!d || !init(d, nullptr, nullptr)) return false;
  // EGL_PBUFFER_BIT, ES2, RGBA8. This checks readback, not GPU identity.
  constexpr Int end = 0x3038;
  constexpr Int config[] = {0x3033,1,0x3040,4,0x3024,8,0x3023,8,0x3022,8,0x3021,8,end};
  constexpr Int dim[] = {0x3057,2,0x3056,2,end};
  constexpr Int version[] = {0x3098,2,end};
  Handle cfg = nullptr;
  Int count = 0;
  bool ok = false;
  if (bind(0x30a0) && choose(d,config,&cfg,1,&count) && count == 1 && cfg) {
    Handle s = surface(d,cfg,dim);
    Handle c = s ? context(d,cfg,nullptr,version) : nullptr;
    if (c && current(d,s,s,c)) {
      uint8_t pixel[4] = {};
      color(1,0,1,1);
      clear(0x4000);
      read(1,1,1,1,0x1908,0x1401,pixel);
      ok = !error() && pixel[0]==255 && !pixel[1] && pixel[2]==255 && pixel[3]==255;
      if (!current(d,nullptr,nullptr,nullptr)) ok = false;
    }
    if (c && !destroy_ctx(d,c)) ok = false;
    if (s && !destroy_surface(d,s)) ok = false;
  }
  return terminate(d) && ok;
}
}  // namespace sefar_egl
#endif
