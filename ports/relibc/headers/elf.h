#pragma once
#include "sefar-elf-generated.h"

#ifndef ELFMAG1
#define ELFMAG1 'E'
#define ELFMAG2 'L'
#define ELFMAG3 'F'
#endif

typedef Elf32_Half Elf32_Versym;
typedef Elf64_Half Elf64_Versym;
