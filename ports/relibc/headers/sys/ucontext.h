#pragma once
#include <signal.h>

// Native x86-64 Sefar signal frame, in sigcontext_regs order.
#if defined(__sefar__) && defined(__x86_64__)
enum {
  REG_R8, REG_R9, REG_R10, REG_R11, REG_R12, REG_R13, REG_R14, REG_R15,
  REG_RDI, REG_RSI, REG_RBP, REG_RBX, REG_RDX, REG_RAX, REG_RCX, REG_RSP,
  REG_RIP, REG_EFL
};
#endif
