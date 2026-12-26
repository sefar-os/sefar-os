// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* libplug.so: loaded at run time by linux-dyn with dlopen. */
int plug_square(int x) { return x * x; }
const char *plug_name(void) { return "plug"; }
