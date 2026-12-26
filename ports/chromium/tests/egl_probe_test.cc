// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Exercise the browser preflight without loading a host graphics driver.
#include "../browser/sefar_egl_probe.h"
#include <cassert>
#include <cstring>

namespace {
using namespace sefar_egl;
int token;
int surfaces, contexts, displays;
bool bad_pixel, fail_current;
Handle Display(Handle) { return &token; }
Bool Init(Handle, Int*, Int*) { ++displays; return 1; }
Bool Bind(uint32_t api) { return api == 0x30a0; }
Bool Choose(Handle, const Int*, Handle* out, Int, Int* n) {
  *out = &token;
  *n = 1;
  return 1;
}
Handle Surface(Handle,Handle,const Int*) { ++surfaces; return &token; }
Handle Context(Handle,Handle,Handle,const Int*) { ++contexts; return &token; }
Bool Make(Handle,Handle,Handle,Handle) { return !fail_current; }
Bool DropContext(Handle,Handle) { --contexts; return 1; }
Bool DropSurface(Handle,Handle) { --surfaces; return 1; }
Bool Term(Handle) { --displays; return 1; }
void Color(float,float,float,float) {}
void Clear(uint32_t) {}
void Read(Int x, Int y, Int w, Int h, uint32_t format, uint32_t type, void* p) {
  assert(x == 1 && y == 1 && w == 1 && h == 1 && format == 0x1908 && type == 0x1401);
  if (!bad_pixel) std::memcpy(p,"\xff\x00\xff\xff",4);
}
uint32_t Error() { return 0; }
void* Lookup(const char* name) {
#define ENTRY(symbol, f) if (!std::strcmp(name, #symbol)) return reinterpret_cast<void*>(&f)
  ENTRY(eglGetDisplay,Display);
  ENTRY(eglInitialize,Init);
  ENTRY(eglBindAPI,Bind);
  ENTRY(eglChooseConfig,Choose);
  ENTRY(eglCreatePbufferSurface,Surface);
  ENTRY(eglCreateContext,Context);
  ENTRY(eglMakeCurrent,Make);
  ENTRY(eglDestroyContext,DropContext);
  ENTRY(eglDestroySurface,DropSurface);
  ENTRY(eglTerminate,Term);
  ENTRY(eglGetProcAddress,Lookup);
  ENTRY(glClearColor,Color);
  ENTRY(glClear,Clear);
  ENTRY(glReadPixels,Read);
  ENTRY(glGetError,Error);
#undef ENTRY
  return nullptr;
}
}  // namespace
int main() {
  assert(sefar_egl::Probe(Lookup,Lookup));
  assert(!displays && !contexts && !surfaces);
  bad_pixel = true;
  assert(!sefar_egl::Probe(Lookup,Lookup));
  assert(!displays && !contexts && !surfaces);
  bad_pixel = false;
  fail_current = true;
  assert(!sefar_egl::Probe(Lookup,Lookup));
  assert(!displays && !contexts && !surfaces);
  fail_current = false;
  assert(!sefar_egl::Probe(Lookup,[](const char*) -> void* { return nullptr; }));
  assert(!displays && !contexts && !surfaces);
}
