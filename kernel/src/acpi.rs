// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Minimal ACPI table parsing: RSDP -> XSDT/RSDT -> MADT.
//! No AML interpreter yet: soft-off comes from a byte scan for `\_S5`, and
//! the power button is the fixed-feature one (FADT, PM1 event registers).

use crate::kprintln;
use crate::memory::vmm::map_phys;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy)]
pub struct IoApic {
    pub id: u8,
    pub address: u64,
    pub gsi_base: u32,
}

/// ISA IRQ remapping from the MADT (e.g. PIT IRQ0 -> GSI 2).
#[derive(Debug, Clone, Copy)]
pub struct Override {
    pub irq: u8,
    pub gsi: u32,
    pub active_low: bool,
    pub level_triggered: bool,
}

#[derive(Debug)]
pub struct Madt {
    pub lapic_address: u64,
    pub has_8259: bool,
    pub cpus: Vec<u8>,
    pub io_apics: Vec<IoApic>,
    pub overrides: Vec<Override>,
}

impl Madt {
    /// Global system interrupt and polarity/trigger for an ISA IRQ.
    pub fn isa_irq(&self, irq: u8) -> Override {
        self.overrides
            .iter()
            .copied()
            .find(|o| o.irq == irq)
            .unwrap_or(Override {
                irq,
                gsi: irq as u32,
                active_low: false,
                level_triggered: false,
            })
    }
}

fn read<T: Copy>(addr: u64) -> T {
    // SAFETY: callers pass addresses inside an ACPI table that `map_phys`
    // made reachable; ACPI fields may be unaligned.
    unsafe { core::ptr::read_unaligned(addr as *const T) }
}

fn checksum_ok(virt: u64, len: u64) -> bool {
    (0..len).fold(0u8, |a, i| a.wrapping_add(read::<u8>(virt + i))) == 0
}

/// Map a whole SDT given its physical address; returns (virt, length).
fn map_sdt(phys: u64) -> (u64, u64) {
    let v = map_phys(phys, 36, 0);
    let len = read::<u32>(v + 4) as u64;
    (map_phys(phys, len, 0), len)
}

/// Distinguish an absent DMAR from an unreadable ACPI table.
pub fn dmar() -> Result<Option<&'static [u8]>, &'static str> {
    Ok(lookup_table(b"DMAR")?.map(|(v, len)| {
        // SAFETY: map_sdt mapped the whole checksummed firmware table.
        unsafe { core::slice::from_raw_parts(v as *const u8, len as usize) }
    }))
}

fn find_table(sig: &[u8; 4]) -> Option<(u64, u64)> {
    lookup_table(sig).ok().flatten()
}

fn lookup_table(sig: &[u8; 4]) -> Result<Option<(u64, u64)>, &'static str> {
    let rsdp_phys = crate::boot::rsdp_phys().ok_or("missing RSDP")?;
    let rsdp = map_phys(rsdp_phys, 36, 0);
    if &read::<[u8; 8]>(rsdp) != b"RSD PTR " || !checksum_ok(rsdp, 20) {
        kprintln!("[acpi] invalid RSDP");
        return Err("invalid ACPI root");
    }
    let revision = read::<u8>(rsdp + 15);
    let (root, entry_size) = if revision >= 2 && read::<u64>(rsdp + 24) != 0 {
        (read::<u64>(rsdp + 24), 8)
    } else {
        (read::<u32>(rsdp + 16) as u64, 4)
    };
    let (rv, rlen) = map_sdt(root);
    if rlen < 36 || !(rlen - 36).is_multiple_of(entry_size) || !checksum_ok(rv, rlen) {
        kprintln!("[acpi] root table checksum mismatch");
        return Err("invalid ACPI root");
    }
    let mut found = None;
    for i in 0..(rlen - 36) / entry_size {
        let at = rv + 36 + i * entry_size;
        let phys = if entry_size == 8 {
            read::<u64>(at)
        } else {
            read::<u32>(at) as u64
        };
        let hv = map_phys(phys, 36, 0);
        if &read::<[u8; 4]>(hv) == sig {
            let (v, len) = map_sdt(phys);
            if len >= 36 && checksum_ok(v, len) {
                if sig != b"DMAR" {
                    return Ok(Some((v, len)));
                }
                if found.replace((v, len)).is_some() {
                    return Err("duplicate DMAR table");
                }
                continue;
            }
            kprintln!(
                "[acpi] {} checksum mismatch",
                core::str::from_utf8(sig).unwrap_or("?")
            );
            if sig == b"DMAR" {
                return Err("invalid DMAR checksum");
            }
        }
    }
    Ok(found)
}

/// The AML tables: the DSDT (from the FADT), then every SSDT, as byte
/// slices of the whole table (header included).
pub fn aml_tables() -> Vec<&'static [u8]> {
    let mut out = Vec::new();
    let slice = |v: u64, len: u64| -> &'static [u8] {
        // SAFETY: mapped by `map_sdt` for `len` bytes; ACPI tables stay
        // mapped and unchanged for the life of the system.
        unsafe { core::slice::from_raw_parts(v as *const u8, len as usize) }
    };
    if let Some((f, len)) = find_table(b"FACP") {
        let dsdt = if len >= 148 && read::<u64>(f + 140) != 0 {
            read::<u64>(f + 140)
        } else {
            read::<u32>(f + 40) as u64
        };
        if dsdt != 0 {
            let (v, dlen) = map_sdt(dsdt);
            if checksum_ok(v, dlen) {
                out.push(slice(v, dlen));
            }
        }
    }
    let Some(rsdp_phys) = crate::boot::rsdp_phys() else {
        return out;
    };
    let rsdp = map_phys(rsdp_phys, 36, 0);
    let revision = read::<u8>(rsdp + 15);
    let (root, entry_size) = if revision >= 2 && read::<u64>(rsdp + 24) != 0 {
        (read::<u64>(rsdp + 24), 8)
    } else {
        (read::<u32>(rsdp + 16) as u64, 4)
    };
    let (rv, rlen) = map_sdt(root);
    for i in 0..(rlen.saturating_sub(36)) / entry_size {
        let at = rv + 36 + i * entry_size;
        let phys = if entry_size == 8 {
            read::<u64>(at)
        } else {
            read::<u32>(at) as u64
        };
        let hv = map_phys(phys, 36, 0);
        if &read::<[u8; 4]>(hv) == b"SSDT" {
            let (v, len) = map_sdt(phys);
            if checksum_ok(v, len) {
                out.push(slice(v, len));
            }
        }
    }
    out
}

pub fn parse_madt() -> Madt {
    let (v, len) = find_table(b"APIC").expect("ACPI MADT not found");
    let mut m = Madt {
        lapic_address: read::<u32>(v + 36) as u64,
        has_8259: read::<u32>(v + 40) & 1 != 0,
        cpus: Vec::new(),
        io_apics: Vec::new(),
        overrides: Vec::new(),
    };
    let mut at = v + 44;
    while at + 2 <= v + len {
        let (kind, elen) = (read::<u8>(at), read::<u8>(at + 1) as u64);
        if elen < 2 {
            break;
        }
        match kind {
            0 if read::<u32>(at + 4) & 1 != 0 => m.cpus.push(read::<u8>(at + 3)),
            1 => m.io_apics.push(IoApic {
                id: read::<u8>(at + 2),
                address: read::<u32>(at + 4) as u64,
                gsi_base: read::<u32>(at + 8),
            }),
            2 => {
                let flags = read::<u16>(at + 8);
                m.overrides.push(Override {
                    irq: read::<u8>(at + 3),
                    gsi: read::<u32>(at + 4),
                    active_low: flags & 0b11 == 0b11,
                    level_triggered: (flags >> 2) & 0b11 == 0b11,
                });
            }
            5 => m.lapic_address = read::<u64>(at + 4),
            _ => {}
        }
        at += elen;
    }
    kprintln!(
        "[acpi] MADT: {} CPU(s), {} IOAPIC(s), LAPIC at {:#x}, 8259 {}",
        m.cpus.len(),
        m.io_apics.len(),
        m.lapic_address,
        if m.has_8259 { "present" } else { "absent" }
    );
    m
}

// ---------------------------------------------------------------- power

/// What we need from the FADT and DSDT to power off and reset.
#[derive(Debug, Clone, Copy, Default)]
pub struct Power {
    pub pm1a_cnt: u16,
    pub pm1b_cnt: u16,
    /// SLP_TYPa / SLP_TYPb values of the \_S5 (soft-off) state.
    pub s5: Option<(u16, u16)>,
    /// Reset register (I/O port) and value, if the firmware provides one.
    pub reset: Option<(u16, u8)>,
}

/// Find `\_S5_` in AML and decode its first two package elements.
/// No AML interpreter: this is the well-known byte pattern
/// `_S5_ PackageOp PkgLength NumElements (BytePrefix value | Zero | One)...`.
pub fn find_s5(aml: &[u8]) -> Option<(u16, u16)> {
    let i = aml.windows(4).position(|w| w == b"_S5_")?;
    let mut p = i + 4;
    if *aml.get(p)? != 0x12 {
        return None; // not a Package
    }
    p += 1;
    p += ((aml.get(p)? >> 6) & 3) as usize + 1; // PkgLength (1-4 bytes)
    p += 1; // NumElements
    let mut val = || -> Option<u16> {
        match *aml.get(p)? {
            0x0A => {
                p += 2;
                Some(*aml.get(p - 1)? as u16)
            }
            0x00 => {
                p += 1;
                Some(0)
            }
            0x01 => {
                p += 1;
                Some(1)
            }
            b => {
                p += 1;
                Some(b as u16)
            }
        }
    };
    let a = val()?;
    let b = val()?;
    Some((a, b))
}

pub fn parse_power() -> Power {
    let mut pw = Power::default();
    let Some((f, len)) = find_table(b"FACP") else {
        return pw;
    };
    pw.pm1a_cnt = read::<u32>(f + 64) as u16;
    pw.pm1b_cnt = read::<u32>(f + 68) as u16;
    // RESET_REG: Generic Address Structure at 116 (space 1 = system I/O),
    // value at 128; supported if flags (offset 112) bit 10 is set.
    if len >= 129 && read::<u32>(f + 112) & (1 << 10) != 0 && read::<u8>(f + 116) == 1 {
        pw.reset = Some((read::<u64>(f + 120) as u16, read::<u8>(f + 128)));
    }
    let dsdt = if len >= 148 && read::<u64>(f + 140) != 0 {
        read::<u64>(f + 140)
    } else {
        read::<u32>(f + 40) as u64
    };
    if dsdt != 0 {
        let (v, dlen) = map_sdt(dsdt);
        // SAFETY: the DSDT was mapped by `map_sdt` for `dlen` bytes.
        let aml = unsafe { core::slice::from_raw_parts(v as *const u8, dlen as usize) };
        pw.s5 = find_s5(aml);
    }
    pw
}

/// Turn the machine off (ACPI S5). Falls back to QEMU/Bochs ports.
pub fn shutdown() -> ! {
    use crate::arch::port::outw;
    let pw = parse_power();
    crate::kprintln!("[acpi] powering off");
    if let Some((a, b)) = pw.s5 {
        // SAFETY: PM1 control registers from the FADT; SLP_EN = bit 13.
        unsafe {
            outw(pw.pm1a_cnt, (a << 10) | (1 << 13));
            if pw.pm1b_cnt != 0 {
                outw(pw.pm1b_cnt, (b << 10) | (1 << 13));
            }
        }
    }
    // SAFETY: well-known emulator power-off ports; harmless elsewhere.
    unsafe {
        outw(0x604, 0x2000); // QEMU (q35/piix with ACPI)
        outw(0xB004, 0x2000); // Bochs / old QEMU
    }
    crate::arch::halt_forever()
}

/// Restart the machine: ACPI reset register, keyboard controller, then a
/// deliberate triple fault.
pub fn reboot() -> ! {
    use crate::arch::port::outb;
    let pw = parse_power();
    crate::kprintln!("[acpi] rebooting");
    if let Some((port, val)) = pw.reset {
        // SAFETY: reset register advertised by the FADT.
        unsafe { outb(port, val) };
    }
    // SAFETY: 8042 "pulse reset line" command.
    unsafe { outb(0x64, 0xFE) };
    // Last resort: load an empty IDT and fault.
    // SAFETY: intentionally resets the CPU.
    unsafe {
        let null = crate::arch::gdt::DescriptorPointer { limit: 0, base: 0 };
        core::arch::asm!("lidt [{}]", "int3", in(reg) &null, options(noreturn));
    }
}

// ---------------------------------------------------------- AML namespace

/// The ACPI namespace, loaded from the DSDT and SSDTs by the AML
/// interpreter (crates/aml), in its own thread after boot. None until then,
/// or if loading failed or was turned off (`noaml` on the command line).
pub static NAMESPACE: crate::sync::Mutex<Option<aml::Namespace>> = crate::sync::Mutex::new(None);

/// Load the namespace (never on the boot or shutdown path).
pub fn load_namespace() {
    if crate::boot::cmdline()
        .split_whitespace()
        .any(|w| w == "noaml")
    {
        kprintln!("[aml] off (noaml)");
        return;
    }
    let t0 = crate::time::uptime_ms();
    let mut ns = aml::Namespace::new();
    for t in aml_tables() {
        if let Err(e) = ns.load_table(t) {
            kprintln!(
                "[aml] {} not loaded: {:?}",
                core::str::from_utf8(&t[..4]).unwrap_or("?"),
                e
            );
            return;
        }
    }
    let methods = ns
        .objects
        .values()
        .filter(|o| matches!(o, aml::Object::Method { .. }))
        .count();
    let devices = ns
        .objects
        .values()
        .filter(|o| matches!(o, aml::Object::Device))
        .count();
    kprintln!(
        "[aml] namespace: {} objects, {} devices, {} methods, {} blocks of module code ({} ms)",
        ns.objects.len(),
        devices,
        methods,
        ns.module_code.len(),
        crate::time::uptime_ms() - t0
    );
    let t1 = crate::time::uptime_ms();
    crate::power::before_init(&mut ns, &mut KernelHost);
    let errors = ns.initialize(&mut KernelHost);
    for (path, e) in errors.iter().take(8) {
        kprintln!("[aml] {}: {:?}", path, e);
    }
    kprintln!(
        "[aml] initialized: {} errors ({} ms)",
        errors.len(),
        crate::time::uptime_ms() - t1
    );
    crate::power::after_init(&mut ns, &mut KernelHost);
    crate::backlight::probe(&mut ns);
    let pads = crate::touchpad::find(&mut ns, &mut KernelHost);
    *NAMESPACE.lock() = Some(ns);
    crate::touchpad::start(pads);
}

/// The machine as AML sees it: ports, physical memory, PCI configuration
/// space (segment 0, the legacy ports), the clock.
pub struct KernelHost;

fn pci_addr(bus: u8, dev: u8, func: u8, off: u16) -> u32 {
    0x8000_0000
        | (bus as u32) << 16
        | ((dev & 0x1f) as u32) << 11
        | ((func & 7) as u32) << 8
        | (off as u32 & 0xfc)
}

fn mask(bytes: u8) -> u64 {
    if bytes >= 8 {
        u64::MAX
    } else {
        (1u64 << (bytes as u64 * 8)) - 1
    }
}

impl aml::Host for KernelHost {
    fn read_io(&mut self, port: u16, bytes: u8) -> u64 {
        use crate::arch::port::{inb, inl, inw};
        // SAFETY: AML is the firmware's own description of its registers.
        unsafe {
            match bytes {
                1 => inb(port) as u64,
                2 => inw(port) as u64,
                _ => inl(port) as u64,
            }
        }
    }
    fn write_io(&mut self, port: u16, bytes: u8, v: u64) {
        use crate::arch::port::{outb, outl, outw};
        // SAFETY: as for read_io.
        unsafe {
            match bytes {
                1 => outb(port, v as u8),
                2 => outw(port, v as u16),
                _ => outl(port, v as u32),
            }
        }
    }
    fn read_mem(&mut self, addr: u64, bytes: u8) -> u64 {
        let va = crate::memory::vmm::map_mmio(addr, bytes as u64);
        // SAFETY: mapped just above; volatile, as for any register.
        unsafe {
            match bytes {
                1 => core::ptr::read_volatile(va as *const u8) as u64,
                2 => core::ptr::read_volatile(va as *const u16) as u64,
                4 => core::ptr::read_volatile(va as *const u32) as u64,
                _ => core::ptr::read_volatile(va as *const u64),
            }
        }
    }
    fn write_mem(&mut self, addr: u64, bytes: u8, v: u64) {
        let va = crate::memory::vmm::map_mmio(addr, bytes as u64);
        // SAFETY: as for read_mem.
        unsafe {
            match bytes {
                1 => core::ptr::write_volatile(va as *mut u8, v as u8),
                2 => core::ptr::write_volatile(va as *mut u16, v as u16),
                4 => core::ptr::write_volatile(va as *mut u32, v as u32),
                _ => core::ptr::write_volatile(va as *mut u64, v),
            }
        }
    }
    fn read_pci(&mut self, seg: u16, bus: u8, dev: u8, func: u8, off: u16, bytes: u8) -> u64 {
        use crate::arch::port::{inl, outl};
        if seg != 0 || off >= 256 {
            return mask(bytes);
        }
        let shift = (off & 3) as u64 * 8;
        // SAFETY: the PCI configuration ports.
        let d = unsafe {
            outl(0xcf8, pci_addr(bus, dev, func, off));
            inl(0xcfc)
        } as u64;
        (d >> shift) & mask(bytes)
    }
    fn write_pci(&mut self, seg: u16, bus: u8, dev: u8, func: u8, off: u16, bytes: u8, v: u64) {
        use crate::arch::port::{inl, outl};
        if seg != 0 || off >= 256 {
            return;
        }
        let shift = (off & 3) as u64 * 8;
        let m = mask(bytes.min(4)) << shift;
        // SAFETY: the PCI configuration ports.
        unsafe {
            outl(0xcf8, pci_addr(bus, dev, func, off));
            let old = inl(0xcfc) as u64;
            outl(0xcfc, ((old & !m) | ((v << shift) & m)) as u32);
        }
    }
    fn sleep_ms(&mut self, ms: u64) {
        crate::time::sleep_ms(ms);
    }
    fn stall_us(&mut self, us: u64) {
        let end = crate::time::now_us() + us;
        while crate::time::now_us() < end {
            core::hint::spin_loop();
        }
    }
    fn now_ns(&mut self) -> u64 {
        crate::time::now_us().saturating_mul(1000)
    }
    fn log(&mut self, msg: &str) {
        kprintln!("[aml] {}", msg);
    }
    fn read_ec(&mut self, off: u8) -> Option<u8> {
        crate::power::ec_read(off)
    }
    fn write_ec(&mut self, off: u8, v: u8) -> Option<()> {
        crate::power::ec_write(off, v)
    }
    fn notify(&mut self, path: &str, value: u64) {
        crate::power::notify(path, value);
    }
}

/// `\_S5` read by the interpreter (when it is a plain package of numbers).
/// Compared with the byte scan in the kernel tests; the shutdown path itself
/// keeps the scan.
#[cfg(feature = "ktest")]
pub fn s5_from_namespace() -> Option<(u16, u16)> {
    let g = NAMESPACE.lock();
    match g.as_ref()?.get("\\_S5_")? {
        aml::Object::Data(aml::Value::Package(p)) => match (p.first()?, p.get(1)?) {
            (aml::Value::Integer(a), aml::Value::Integer(b)) => Some((*a as u16, *b as u16)),
            _ => None,
        },
        _ => None,
    }
}

// ---------------------------------------------------------- power button

/// The fixed-feature power button: FADT fields, the SCI interrupt and the
/// PM1 event registers. A press sets a flag; a kernel thread acts on it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Events {
    pub sci: u16,
    smi_cmd: u32,
    acpi_enable: u8,
    pm1a_evt: u16,
    pm1b_evt: u16,
    pm1_evt_len: u8,
    gpe: [(u16, u8); 2],
    gpe1_base: u8,
    pm1a_cnt: u16,
}

static EVENTS: crate::sync::SpinLock<Option<Events>> = crate::sync::SpinLock::new(None);
static PRESSED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// SCI interrupts taken (a storm would show here).
pub static SCI_COUNT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

const PWRBTN: u16 = 1 << 8;
/// The `powerd` kernel thread was started (counted by the leak test).
pub static POWERD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Read the FADT and get the power button ready. Returns the SCI's
/// interrupt (ISA IRQ number) to route, or None when there is no
/// fixed-feature button (logged).
pub fn power_button_init() -> Option<u16> {
    use crate::arch::port::{inb, inw, outb, outw};
    let (f, len) = find_table(b"FACP")?;
    if len < 116 {
        kprintln!("[acpi] FADT too short; no power button");
        return None;
    }
    let flags = read::<u32>(f + 112);
    if flags & (1 << 20) != 0 {
        kprintln!("[acpi] hardware-reduced ACPI: power button needs AML (not yet)");
        return None;
    }
    // A control-method button is a device in AML that raises a GPE; the
    // fixed-feature bit is then left off (power::after_init finds it).
    let control_method = flags & (1 << 4) != 0;
    let e = Events {
        sci: read::<u16>(f + 46),
        smi_cmd: read::<u32>(f + 48),
        acpi_enable: read::<u8>(f + 52),
        pm1a_evt: read::<u32>(f + 56) as u16,
        pm1b_evt: read::<u32>(f + 60) as u16,
        pm1_evt_len: read::<u8>(f + 88),
        gpe: [
            (read::<u32>(f + 80) as u16, read::<u8>(f + 92)),
            (read::<u32>(f + 84) as u16, read::<u8>(f + 93)),
        ],
        gpe1_base: read::<u8>(f + 94),
        pm1a_cnt: read::<u32>(f + 64) as u16,
    };
    if e.pm1a_evt == 0 || e.pm1_evt_len < 4 {
        kprintln!("[acpi] no PM1 event registers; no power button");
        return None;
    }
    // SAFETY: I/O ports named by the FADT (PM1, GPE, SMI command).
    unsafe {
        // ACPI mode: SCI_EN (PM1 control bit 0); ask the firmware if off.
        if inw(e.pm1a_cnt) & 1 == 0 && e.smi_cmd != 0 && e.acpi_enable != 0 {
            outb(e.smi_cmd as u16, e.acpi_enable);
            for _ in 0..300 {
                if inw(e.pm1a_cnt) & 1 != 0 {
                    break;
                }
                crate::time::sleep_ms(10);
            }
        }
        if inw(e.pm1a_cnt) & 1 == 0 {
            kprintln!("[acpi] could not switch to ACPI mode; no power button");
            return None;
        }
        // Every general-purpose event off and cleared: one the firmware
        // left on would hold the shared line (an interrupt storm).
        for (blk, blen) in e.gpe {
            if blk == 0 || blen == 0 {
                continue;
            }
            let half = (blen / 2) as u16;
            for i in 0..half {
                outb(blk + half + i, 0);
                outb(blk + i, 0xFF);
                let _ = inb(blk + i);
            }
        }
        // PM1: clear all status, enable only the power button.
        let half = (e.pm1_evt_len / 2) as u16;
        for blk in [e.pm1a_evt, e.pm1b_evt] {
            if blk != 0 {
                outw(blk, 0xFFFF);
                outw(blk + half, if control_method { 0 } else { PWRBTN });
            }
        }
    }
    *EVENTS.lock() = Some(e);
    if control_method {
        kprintln!("[acpi] power button is a control-method device (through AML)");
    }
    kprintln!("[acpi] power button ready (SCI on IRQ {})", e.sci);
    Some(e.sci)
}

/// SCI interrupt: read and clear the PM1 status, note a power-button press.
pub fn on_sci() {
    use crate::arch::port::{inb, inw, outb, outw};
    SCI_COUNT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    // Held throughout: gpe_enable's read-modify-write cannot interleave.
    let events = EVENTS.lock();
    let Some(e) = *events else {
        return;
    };
    for blk in [e.pm1a_evt, e.pm1b_evt] {
        if blk == 0 {
            continue;
        }
        // SAFETY: PM1 status register from the FADT; writing 1 clears.
        unsafe {
            let st = inw(blk);
            if st & PWRBTN != 0 {
                PRESSED.store(true, core::sync::atomic::Ordering::SeqCst);
            }
            outw(blk, st);
        }
    }
    // General-purpose events: mask each that fired; powerd runs its
    // handler, clears it and turns it back on.
    for (w, word) in GPE_ON.iter().enumerate() {
        let mut on = word.load(Ordering::Relaxed);
        while on != 0 {
            let n = (w * 64) as u16 + on.trailing_zeros() as u16;
            on &= on - 1;
            let Some((st, en, bit)) = gpe_reg(&e, n) else {
                continue;
            };
            // SAFETY: GPE registers from the FADT.
            unsafe {
                if inb(st) & (1 << bit) != 0 {
                    outb(en, inb(en) & !(1 << bit));
                    GPE_PENDING[w].fetch_or(1 << (n % 64), Ordering::SeqCst);
                }
            }
        }
    }
    drop(events);
    crate::power::signal_work();
}

use core::sync::atomic::{AtomicU64, Ordering};
/// GPEs turned on (with a handler), and those fired and not yet handled.
static GPE_ON: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static GPE_PENDING: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// GPE `n`: its status port, enable port and bit.
fn gpe_reg(e: &Events, n: u16) -> Option<(u16, u16, u8)> {
    let (b0, l0) = e.gpe[0];
    let h0 = (l0 / 2) as u16;
    if b0 != 0 && n < h0 * 8 {
        return Some((b0 + n / 8, b0 + h0 + n / 8, (n % 8) as u8));
    }
    let (b1, l1) = e.gpe[1];
    let h1 = (l1 / 2) as u16;
    let m = n.checked_sub(e.gpe1_base as u16)?;
    (b1 != 0 && m < h1 * 8).then(|| (b1 + m / 8, b1 + h1 + m / 8, (m % 8) as u8))
}

/// Turn GPE `n` on or off. False: no such GPE (or no ACPI events).
pub fn gpe_enable(n: u16, on: bool) -> bool {
    use crate::arch::port::{inb, outb};
    let events = EVENTS.lock();
    let Some(e) = *events else {
        return false;
    };
    let Some((_, en, bit)) = gpe_reg(&e, n) else {
        return false;
    };
    if n >= 256 {
        return false;
    }
    let (w, b) = ((n / 64) as usize, 1u64 << (n % 64));
    // SAFETY: GPE enable register from the FADT.
    unsafe {
        if on {
            GPE_ON[w].fetch_or(b, Ordering::SeqCst);
            outb(en, inb(en) | (1 << bit));
        } else {
            outb(en, inb(en) & !(1 << bit));
            GPE_ON[w].fetch_and(!b, Ordering::SeqCst);
        }
    }
    true
}

/// Clear GPE `n`'s status (writing 1 clears).
pub fn gpe_clear(n: u16) {
    use crate::arch::port::outb;
    let Some(e) = *EVENTS.lock() else {
        return;
    };
    if let Some((st, _, bit)) = gpe_reg(&e, n) {
        // SAFETY: GPE status register from the FADT.
        unsafe { outb(st, 1 << bit) };
    }
}

/// GPEs that fired since the last call (masked until handled).
pub fn take_gpes() -> Vec<u16> {
    let mut out = Vec::new();
    for (w, p) in GPE_PENDING.iter().enumerate() {
        let mut bits = p.swap(0, Ordering::SeqCst);
        while bits != 0 {
            out.push((w * 64) as u16 + bits.trailing_zeros() as u16);
            bits &= bits - 1;
        }
    }
    out
}

/// A press of a control-method button (its `Notify (PWRB, 0x80)`).
pub fn press() {
    PRESSED.store(true, Ordering::SeqCst);
    crate::power::signal_work();
}

/// A press as if from the hardware (kernel tests: delivery to a desktop).
#[cfg(feature = "ktest")]
pub fn simulate_press() {
    press();
}

/// Was the button pressed since the last call?
pub fn take_press() -> bool {
    PRESSED.swap(false, core::sync::atomic::Ordering::SeqCst)
}

/// CMOS register holding the century (FADT offset 108), 0 if none.
pub fn century_register() -> u8 {
    match find_table(b"FACP") {
        Some((f, len)) if len > 108 => read::<u8>(f + 108),
        _ => 0,
    }
}
