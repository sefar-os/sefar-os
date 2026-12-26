// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Intel Wi-Fi Link / Centrino (iwlwifi "DVM" family: 1000, 5000, 6000,
//! 6005/6030/6235, 2000 series), first step: wake the card, read its
//! address, load Intel's firmware and wait until it says it is alive.
//!
//! Written from scratch. The order of the start-up and the register
//! values follow OpenBSD's iwn(4) (ISC licence), used as a reference only;
//! no code was copied. Everything is polled (no interrupt handler yet).
//! QEMU has no such card: this only runs on real hardware, and every step
//! logs a `[wifi]` line so a photo of the boot log shows where it stopped.
//! Scanning, joining a network and WPA2 come in later steps.

use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::net::counters as C;
use crate::pci;
use crate::time::now_us;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Intel's firmware for the 6000g2b family (6030, 6235), unmodified, with
/// its licence in assets/firmware/iwlwifi/.
static FW_6000G2B: &[u8] =
    include_bytes!("../../../assets/firmware/iwlwifi/iwlwifi-6000g2b-6.ucode");

// Registers.
const HW_IF_CONFIG: u32 = 0x000;
const INT_COALESCING: u32 = 0x004;
const INT: u32 = 0x008;
const INT_MASK: u32 = 0x00c;
const FH_INT: u32 = 0x010;
const RESET: u32 = 0x020;
const GP_CNTRL: u32 = 0x024;
const HW_REV: u32 = 0x028;
const EEPROM: u32 = 0x02c;
const EEPROM_GP: u32 = 0x030;
const OTP_GP: u32 = 0x034;
const GIO: u32 = 0x03c;
const GP_DRIVER: u32 = 0x050;
const UCODE_GP1_CLR: u32 = 0x05c;
const SHADOW_REG_CTRL: u32 = 0x0a8;
const GIO_CHICKEN: u32 = 0x100;
const DBG_HPET_MEM: u32 = 0x240;
const DBG_LINK_PWR_MGMT: u32 = 0x250;
const MEM_RADDR: u32 = 0x40c;
const MEM_WADDR: u32 = 0x410;
const MEM_WDATA: u32 = 0x418;
const MEM_RDATA: u32 = 0x41c;
const HBUS_TARG_WRPTR: u32 = 0x460;
const FH_TX_CHICKEN: u32 = 0x1e98;
const FH_TX_STATUS: u32 = 0x1eb0;
const FH_RX_STATUS: u32 = 0x1c44;
const PRPH_WADDR: u32 = 0x444;
const PRPH_RADDR: u32 = 0x448;
const PRPH_WDATA: u32 = 0x44c;
const PRPH_RDATA: u32 = 0x450;
const FH_KW_ADDR: u32 = 0x197c;
const FH_STATUS_WPTR: u32 = 0x1bc0;
const FH_RX_BASE: u32 = 0x1bc4;
const FH_RX_WPTR: u32 = 0x1bc8;
const FH_RX_CONFIG: u32 = 0x1c00;
const fn fh_tfbd_ctrl0(q: u32) -> u32 {
    0x1900 + q * 8
}
const fn fh_tfbd_ctrl1(q: u32) -> u32 {
    0x1904 + q * 8
}
const fn fh_sram_addr(q: u32) -> u32 {
    0x19a4 + q * 4
}
const fn fh_cbbc_queue(q: u32) -> u32 {
    if q < 16 {
        0x19d0 + q * 4
    } else {
        0x1bf0 + (q - 16) * 4
    }
}
const fn fh_tx_config(q: u32) -> u32 {
    0x1d00 + q * 32
}
const fn fh_txbuf_status(q: u32) -> u32 {
    0x1d08 + q * 32
}

// Registers behind the "periphery" window.
const APMG_CLK_EN: u32 = 0x3004;
const APMG_PS: u32 = 0x300c;
const APMG_PCI_STT: u32 = 0x3010;
const APMG_CLK_DIS: u32 = 0x3008;
const SCHED_BASE: u32 = 0xa02c00;
const SCHED_SRAM_ADDR: u32 = SCHED_BASE;
const SCHED_DRAM_ADDR: u32 = SCHED_BASE + 0x008;
const SCHED_TXFACT: u32 = SCHED_BASE + 0x010;
const SCHED_QCHAIN_SEL: u32 = SCHED_BASE + 0x0e8;
const SCHED_INTR_MASK: u32 = SCHED_BASE + 0x108;
const SCHED_CHAINEXT_EN: u32 = SCHED_BASE + 0x244;
const SCHED_AGGR_SEL: u32 = SCHED_BASE + 0x248;
const fn sched_queue_rdptr(q: u32) -> u32 {
    SCHED_BASE + 0x068 + q * 4
}
const fn sched_queue_status(q: u32) -> u32 {
    SCHED_BASE + 0x10c + q * 4
}

// Bits.
const IF_MAC_SI: u32 = 1 << 8;
const IF_RADIO_SI: u32 = 1 << 9;
const IF_EEPROM_LOCKED: u32 = 1 << 21;
const IF_NIC_READY: u32 = 1 << 22;
const IF_HAP_WAKE_L1A: u32 = 1 << 23;
const IF_PREPARE_DONE: u32 = 1 << 25;
const IF_PREPARE: u32 = 1 << 27;
const RESET_SW: u32 = 1 << 7;
const RESET_MASTER_DISABLED: u32 = 1 << 8;
const RESET_STOP_MASTER: u32 = 1 << 9;
const RESET_LINK_PWR_MGMT_DIS: u32 = 1 << 31;
const GP_MAC_ACCESS_ENA: u32 = 1 << 0;
const GP_MAC_CLOCK_READY: u32 = 1 << 0;
const GP_INIT_DONE: u32 = 1 << 2;
const GP_MAC_ACCESS_REQ: u32 = 1 << 3;
const GP_SLEEP: u32 = 1 << 4;
const GP_RFKILL: u32 = 1 << 27;
const CHICKEN_L1A_NO_L0S_RX: u32 = 1 << 23;
const CHICKEN_DIS_L0S_TIMER: u32 = 1 << 29;
const GIO_L0S_ENA: u32 = 1 << 1;
const EEPROM_GP_IF_OWNER: u32 = 0x180;
const OTP_DEV_SEL_OTP: u32 = 1 << 16;
const OTP_ECC_CORR: u32 = 1 << 20;
const OTP_ECC_UNCORR: u32 = 1 << 21;
const APMG_CLK_DMA_RQT: u32 = 1 << 9;
const APMG_PS_EARLY_PWROFF_DIS: u32 = 1 << 22;
const APMG_PS_RESET_REQ: u32 = 1 << 26;
const APMG_PS_PWR_SRC_MASK: u32 = 3 << 24;
const APMG_PCI_STT_L1A_DIS: u32 = 1 << 11;
const PRPH_DWORD: u32 = 3 << 24;
const EEPROM_READ_VALID: u32 = 1 << 0;
const INT_SW_ERR: u32 = 1 << 25;
const INT_FH_TX: u32 = 1 << 27;
const INT_HW_ERR: u32 = 1 << 29;
const GP_DRIVER_CALIB_VER6: u32 = 1 << 2;
const GP_DRIVER_6050_1X2: u32 = 1 << 3;
const UCODE_GP1_RFKILL: u32 = 1 << 1;
const UCODE_GP1_CMD_BLOCKED: u32 = 1 << 2;
const TX_CONFIG_DMA_ENA: u32 = 1 << 31;
const TX_CONFIG_CIRQ_HOST_ENDTFD: u32 = 1 << 20;
const TX_CONFIG_DMA_CREDIT_ENA: u32 = 1 << 3;
const SRVC_DMACHNL: u32 = 9;
const NDMACHNLS: u32 = 8;
const FW_TEXT_BASE: u32 = 0;
const FW_DATA_BASE: u32 = 0x80_0000;

// ROM word addresses.
const ROM_MAC: u32 = 0x15;
const ROM_SKU_CAP: u32 = 0x45;
const ROM_RFCFG: u32 = 0x48;
const ROM_CAL: u32 = 0x67;

const RX_COUNT_LOG: u32 = 6;
const RX_COUNT: usize = 1 << RX_COUNT_LOG;
const RBUF: u64 = 4096;
/// Largest firmware section (text 256 KB).
const FW_MAX: u64 = 256 * 1024;
/// Notification "microcode ready" (alive).
const UC_READY: u8 = 1;

const HW_TYPE_6000: u32 = 7;
const HW_TYPE_6005: u32 = 11;

fn delay_us(us: u64) {
    let end = now_us() + us;
    while now_us() < end {
        core::hint::spin_loop();
    }
}

/// Wait until `f` holds, checking every 10 us, at most `us` microseconds.
fn wait(us: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = now_us() + us;
    loop {
        if f() {
            return true;
        }
        if now_us() >= end {
            return false;
        }
        delay_us(10);
    }
}

/// What the card's ROM says about it.
#[derive(Clone, Copy)]
struct Rom {
    mac: [u8; 6],
    rfcfg: u16,
    calib_ver: u8,
    crystal: u32,
}

struct Card {
    regs: u64,
    hw_type: u32,
    otp: bool,
}

/// Firmware pieces found in a TLV file.
#[derive(Default)]
struct Fw<'a> {
    main_text: &'a [u8],
    main_data: &'a [u8],
    init_text: &'a [u8],
    init_data: &'a [u8],
    version: u32,
    flags: u32,
}

impl Card {
    fn r(&self, reg: u32) -> u32 {
        // SAFETY: inside the mapped 8 KB register window.
        unsafe { ((self.regs + reg as u64) as *const u32).read_volatile() }
    }
    fn w(&self, reg: u32, v: u32) {
        // SAFETY: as above.
        unsafe { ((self.regs + reg as u64) as *mut u32).write_volatile(v) }
    }
    fn set(&self, reg: u32, bits: u32) {
        self.w(reg, self.r(reg) | bits);
    }
    fn clr(&self, reg: u32, bits: u32) {
        self.w(reg, self.r(reg) & !bits);
    }

    /// Ask the card to stay awake so its internal registers answer.
    fn lock(&self) -> bool {
        self.set(GP_CNTRL, GP_MAC_ACCESS_REQ);
        wait(1000, || {
            self.r(GP_CNTRL) & (GP_MAC_ACCESS_ENA | GP_SLEEP) == GP_MAC_ACCESS_ENA
        })
    }
    fn unlock(&self) {
        self.clr(GP_CNTRL, GP_MAC_ACCESS_REQ);
    }
    fn prph_r(&self, a: u32) -> u32 {
        self.w(PRPH_RADDR, PRPH_DWORD | a);
        self.r(PRPH_RDATA)
    }
    fn prph_w(&self, a: u32, v: u32) {
        self.w(PRPH_WADDR, PRPH_DWORD | a);
        self.w(PRPH_WDATA, v);
    }
    fn prph_set(&self, a: u32, b: u32) {
        self.prph_w(a, self.prph_r(a) | b);
    }
    fn prph_clr(&self, a: u32, b: u32) {
        self.prph_w(a, self.prph_r(a) & !b);
    }

    /// Take the card from the firmware/BIOS into the driver's hands.
    fn prepare(&self) -> bool {
        let ready = || {
            self.set(HW_IF_CONFIG, IF_NIC_READY);
            wait(50, || self.r(HW_IF_CONFIG) & IF_NIC_READY != 0)
        };
        if ready() {
            return true;
        }
        self.set(HW_IF_CONFIG, IF_PREPARE);
        wait(150_000, || self.r(HW_IF_CONFIG) & IF_PREPARE_DONE == 0);
        ready()
    }

    fn clock_wait(&self) -> bool {
        self.set(GP_CNTRL, GP_INIT_DONE);
        wait(25_000, || self.r(GP_CNTRL) & GP_MAC_CLOCK_READY != 0)
    }

    /// Power on the card's MAC (needed to read its ROM and to load firmware).
    fn apm_init(&self, dev: &pci::Device) -> bool {
        self.set(GIO_CHICKEN, CHICKEN_L1A_NO_L0S_RX);
        self.set(GIO_CHICKEN, CHICKEN_DIS_L0S_TIMER);
        self.set(DBG_HPET_MEM, 0xffff_0000);
        self.set(HW_IF_CONFIG, IF_HAP_WAKE_L1A);
        // L0s follows the link's ASPM L1 setting (PCIe link control).
        let l1 = pci::find_capability(dev, 0x10)
            .map(|c| pci::read32(dev, c + 0x10) & 2 != 0)
            .unwrap_or(false);
        if l1 {
            self.set(GIO, GIO_L0S_ENA);
        } else {
            self.clr(GIO, GIO_L0S_ENA);
        }
        if !self.clock_wait() || !self.lock() {
            return false;
        }
        self.prph_w(APMG_CLK_EN, APMG_CLK_DMA_RQT);
        delay_us(20);
        self.prph_set(APMG_PCI_STT, APMG_PCI_STT_L1A_DIS);
        self.unlock();
        true
    }

    fn apm_stop(&self) {
        self.set(RESET, RESET_STOP_MASTER);
        wait(1000, || self.r(RESET) & RESET_MASTER_DISABLED != 0);
        self.set(RESET, RESET_SW);
        delay_us(10);
        self.clr(GP_CNTRL, GP_INIT_DONE);
    }

    /// One 16-bit word of the EEPROM or OTP.
    fn rom_word(&self, addr: u32) -> Option<u16> {
        self.w(EEPROM, addr << 2);
        if !wait(50, || self.r(EEPROM) & EEPROM_READ_VALID != 0) {
            return None;
        }
        let v = self.r(EEPROM);
        if self.otp {
            let t = self.r(OTP_GP);
            if t & OTP_ECC_UNCORR != 0 {
                return None;
            }
            if t & OTP_ECC_CORR != 0 {
                self.set(OTP_GP, OTP_ECC_CORR);
            }
        }
        Some((v >> 16) as u16)
    }

    /// Read the MAC address, radio configuration and calibration version.
    fn read_rom(&mut self, dev: &pci::Device) -> Result<Rom, &'static str> {
        self.otp = self.r(OTP_GP) & OTP_DEV_SEL_OTP != 0;
        if !self.apm_init(dev) {
            return Err("could not power on (clock)");
        }
        if self.r(EEPROM_GP) & 7 == 0 {
            return Err("bad ROM signature");
        }
        let locked = (0..100).any(|_| {
            self.set(HW_IF_CONFIG, IF_EEPROM_LOCKED);
            wait(1000, || self.r(HW_IF_CONFIG) & IF_EEPROM_LOCKED != 0)
        });
        if !locked {
            return Err("could not lock the ROM");
        }
        if self.otp {
            if !self.clock_wait() || !self.lock() {
                return Err("OTP: no clock");
            }
            self.prph_set(APMG_PS, APMG_PS_RESET_REQ);
            delay_us(5);
            self.prph_clr(APMG_PS, APMG_PS_RESET_REQ);
            self.unlock();
            self.set(DBG_LINK_PWR_MGMT, RESET_LINK_PWR_MGMT_DIS);
            self.clr(EEPROM_GP, EEPROM_GP_IF_OWNER);
            self.set(OTP_GP, OTP_ECC_CORR | OTP_ECC_UNCORR);
        }
        let r = (|| {
            let mut mac = [0u8; 6];
            for i in 0..3 {
                let w = self.rom_word(ROM_MAC + i)?;
                mac[i as usize * 2] = w as u8;
                mac[i as usize * 2 + 1] = (w >> 8) as u8;
            }
            let _sku = self.rom_word(ROM_SKU_CAP)?;
            let rfcfg = self.rom_word(ROM_RFCFG)?;
            let cal = self.rom_word(ROM_CAL)?;
            let calib_ver = self.rom_word(cal as u32)? as u8;
            let c0 = self.rom_word(cal as u32 + 0x128)? as u32;
            let c1 = self.rom_word(cal as u32 + 0x129)? as u32;
            Some(Rom {
                mac,
                rfcfg,
                calib_ver,
                crystal: c0 | c1 << 16,
            })
        })();
        self.apm_stop();
        self.clr(HW_IF_CONFIG, IF_EEPROM_LOCKED);
        r.ok_or("ROM read failed")
    }
}

/// Split Intel's TLV firmware file into its sections.
fn parse_fw(d: &[u8]) -> Result<Fw<'_>, &'static str> {
    let u32_at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    const HDR: usize = 88;
    if d.len() < HDR || u32_at(0) != 0 || u32_at(4) != 0x0a4c_5749 {
        return Err("not a TLV firmware file");
    }
    let mut fw = Fw {
        version: u32_at(72),
        ..Fw::default()
    };
    let altmask = u32_at(80) as u64 | (u32_at(84) as u64) << 32;
    let mut alt: u16 = 1;
    while alt > 0 && altmask & (1 << alt) == 0 {
        alt -= 1;
    }
    let mut p = HDR;
    while p + 8 <= d.len() {
        let ty = u16::from_le_bytes([d[p], d[p + 1]]);
        let a = u16::from_le_bytes([d[p + 2], d[p + 3]]);
        let len = u32_at(p + 4) as usize;
        p += 8;
        if p + len > d.len() {
            return Err("firmware file cut short");
        }
        let body = &d[p..p + len];
        if a == 0 || a == alt {
            match ty {
                1 => fw.main_text = body,
                2 => fw.main_data = body,
                3 => fw.init_text = body,
                4 => fw.init_data = body,
                18 if len >= 4 => fw.flags = u32_at(p),
                _ => {}
            }
        }
        p += (len + 3) & !3;
    }
    for s in [fw.main_text, fw.init_text] {
        if s.is_empty() || s.len() as u64 > FW_MAX {
            return Err("firmware text section missing or too large");
        }
    }
    for s in [fw.main_data, fw.init_data] {
        if s.is_empty() || s.len() > 80 * 1024 {
            return Err("firmware data section missing or too large");
        }
    }
    Ok(fw)
}

// ------------------------------------------------------------ DMA memory

const TX_RING: usize = 256;
const NTXQ: usize = 20;
const CMD_QID: usize = 4;
const DATA_QID: usize = 0;
const TX_DESC_SIZE: u64 = 128;
const TX_CMD_SIZE: u64 = 140;
const TX_BUF: u64 = 2048;
const SCHED_COUNT: usize = TX_RING + 64;
const BROADCAST_ID: u8 = 15;
const BSS_ID: u8 = 0;

fn alloc_pages(n: u64) -> Result<u64, &'static str> {
    let p = pmm::alloc_contiguous(n).ok_or("out of memory for DMA")?;
    // The card takes 36-bit addresses.
    if p + n * PAGE_SIZE > 1 << 36 {
        return Err("DMA memory above 64 GB");
    }
    Ok(p)
}

fn virt<T>(phys: u64) -> *mut T {
    phys_to_virt(phys) as *mut T
}

/// DMA memory the card reads from and writes to.
struct Dma {
    fw: u64,
    rx_desc: u64,
    rx_stat: u64,
    rx_bufs: u64,
    kw: u64,
    sched: u64,
    /// Descriptor rings of all 20 queues.
    tx_desc: [u64; NTXQ],
    /// Command slots (140 bytes each) of the command and data queues.
    cmd_slots: u64,
    data_slots: u64,
    /// Payload buffers of the data queue (2 KB each).
    data_bufs: u64,
    /// Commands too long for a slot (scan, calibration results).
    big: u64,
}

impl Dma {
    fn alloc() -> Result<Dma, &'static str> {
        let slots = (TX_RING as u64 * TX_CMD_SIZE).div_ceil(PAGE_SIZE);
        let desc = (TX_RING as u64 * TX_DESC_SIZE).div_ceil(PAGE_SIZE);
        let mut tx_desc = [0; NTXQ];
        for d in tx_desc.iter_mut() {
            *d = alloc_pages(desc)?;
        }
        let d = Dma {
            fw: alloc_pages(FW_MAX / PAGE_SIZE)?,
            rx_desc: alloc_pages(1)?,
            rx_stat: alloc_pages(1)?,
            rx_bufs: alloc_pages(RX_COUNT as u64 * RBUF / PAGE_SIZE)?,
            kw: alloc_pages(1)?,
            sched: alloc_pages((NTXQ * SCHED_COUNT * 2) as u64 / PAGE_SIZE + 1)?,
            tx_desc,
            cmd_slots: alloc_pages(slots)?,
            data_slots: alloc_pages(slots)?,
            data_bufs: alloc_pages(TX_RING as u64 * TX_BUF / PAGE_SIZE)?,
            big: alloc_pages(2)?,
        };
        for i in 0..RX_COUNT {
            let buf = d.rx_bufs + i as u64 * RBUF;
            // SAFETY: entry i of our receive descriptor page.
            unsafe {
                virt::<u32>(d.rx_desc)
                    .add(i)
                    .write_volatile((buf >> 8) as u32)
            };
        }
        Ok(d)
    }
}

// ------------------------------------------------------------ commands

const CMD_RXON: u8 = 16;
const CMD_TIMING: u8 = 20;
const CMD_ADD_NODE: u8 = 24;
const CMD_TX_DATA: u8 = 28;
const CMD_LINK_QUALITY: u8 = 78;
const CMD_WIMAX_COEX: u8 = 90;
const CMD_CALIB_CONFIG: u8 = 101;
const CMD_SET_POWER_MODE: u8 = 119;
const CMD_SCAN: u8 = 128;
const CMD_TXPOWER_DBM: u8 = 149;
const CMD_TX_ANT_CONFIG: u8 = 152;
const CMD_BT_COEX: u8 = 155;
const CMD_SET_CRITICAL_TEMP: u8 = 164;
const CMD_PHY_CALIB: u8 = 176;
const CMD_BT_COEX_PRIOTABLE: u8 = 204;
const CMD_BT_COEX_PROT: u8 = 205;

// Notifications.
const N_TX_DONE: u8 = 28;
const N_CALIB_RESULT: u8 = 102;
const N_CALIB_DONE: u8 = 103;
const N_START_SCAN: u8 = 130;
const N_STOP_SCAN: u8 = 132;
const N_STATE_CHANGED: u8 = 161;
const N_BEACON_MISSED: u8 = 162;
const N_RX_PHY: u8 = 192;
const N_MPDU_RX_DONE: u8 = 193;

const RXON_24GHZ: u32 = 1 << 0;
const RXON_AUTO: u32 = 1 << 2;
const RXON_SHSLOT: u32 = 1 << 4;
const RXON_SHPREAMBLE: u32 = 1 << 5;
const RXON_TSF: u32 = 1 << 15;
const RXON_CTS_TO_SELF: u32 = 1 << 30;
const FILTER_MULTICAST: u32 = 1 << 2;
const FILTER_NODECRYPT: u32 = 1 << 3;
const FILTER_BSS: u32 = 1 << 5;
const FILTER_BEACON: u32 = 1 << 6;

const RFLAG_CCK: u8 = 1 << 1;
const TX_NEED_ACK: u32 = 1 << 3;
const TX_LINKQ: u32 = 1 << 4;
const TX_AUTO_SEQ: u32 = 1 << 13;

/// Legacy rates, fastest first: (PLCP value, CCK).
const RATES: [(u8, bool); 12] = [
    (0x3, false), // 54
    (0x1, false), // 48
    (0xb, false), // 36
    (0x9, false), // 24
    (0x7, false), // 18
    (0x5, false), // 12
    (110, true),  // 11
    (0xf, false), // 9
    (0xd, false), // 6
    (55, true),   // 5.5
    (20, true),   // 2
    (10, true),   // 1
];

/// What the card reported, for the station.
pub enum Event {
    /// A received 802.11 frame, signal in dBm, channel.
    Frame(Vec<u8>, i8, u8),
    ScanDone,
    BeaconMissed(u32),
    /// The firmware stopped (error, or radio switched off).
    Dead(String),
}

/// A message for the log (and, important ones, the screen).
pub type Log = fn(&str);

pub struct Iwn {
    card: Card,
    dev: pci::Device,
    rom: Rom,
    dma: Dma,
    fw_flags: u32,
    rx_cur: usize,
    cmd_cur: usize,
    data_cur: usize,
    data_queued: usize,
    /// What each data-queue slot carries (for logging failed sends).
    data_kind: [u8; TX_RING],
    calib: [Option<Vec<u8>>; 5],
    calib_done: bool,
    alive: Option<u8>,
    errptr: u32,
    last_phy: Option<[u8; 60]>,
    /// Replies to commands: (index, code).
    replies: Vec<(u8, u8)>,
    pub events: VecDeque<Event>,
    pub mac: [u8; 6],
    txmask: u8,
    rxmask: u8,
    rxon: [u8; 52],
    log: Log,
    pub tx_fail: u32,
}

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

impl Iwn {
    fn logf(&self, s: String) {
        (self.log)(&s);
    }

    // -------------------------------------------------- card memory

    fn mem_w(&self, a: u32, v: u32) {
        self.card.w(MEM_WADDR, a);
        self.card.w(MEM_WDATA, v);
    }
    fn mem_r(&self, a: u32) -> u32 {
        self.card.w(MEM_RADDR, a);
        self.card.r(MEM_RDATA)
    }

    // -------------------------------------------------- scheduler

    fn sched_w(&self, qid: usize, idx: usize, v: u16) {
        let p = virt::<u16>(self.dma.sched);
        // SAFETY: inside the scheduler table (NTXQ * SCHED_COUNT entries).
        unsafe {
            p.add(qid * SCHED_COUNT + idx).write_volatile(v);
            if idx < 64 {
                p.add(qid * SCHED_COUNT + idx + TX_RING).write_volatile(v);
            }
        }
    }

    // -------------------------------------------------- receive

    /// Handle what the card put in the receive ring.
    fn dispatch(&mut self) {
        // SAFETY: the status page is ours; the card writes it by DMA.
        let hw = unsafe { virt::<u16>(self.dma.rx_stat).read_volatile() } as usize & 0xfff;
        let hw = hw % RX_COUNT;
        if hw == self.rx_cur {
            return;
        }
        // How full the ring got since the last poll. Every received frame
        // takes two entries (its PHY notice, then the frame); a ring that
        // filled up means the card had to drop what came next.
        let used = (hw + RX_COUNT - self.rx_cur) % RX_COUNT;
        C::WIFI_RING_MAX.max(used as u64);
        if used >= RX_COUNT - 8 {
            C::WIFI_RING_FULL.inc();
        }
        while self.rx_cur != hw {
            let buf = phys_to_virt(self.dma.rx_bufs + self.rx_cur as u64 * RBUF) as *const u8;
            // SAFETY: buffer rx_cur of the ring (4 KB), filled by the card.
            let b = unsafe { core::slice::from_raw_parts(buf, RBUF as usize) };
            let b: Vec<u8> = b.to_vec();
            self.notification(&b);
            self.rx_cur = (self.rx_cur + 1) % RX_COUNT;
        }
        let w = if hw == 0 { RX_COUNT - 1 } else { hw - 1 };
        self.card.w(FH_RX_WPTR, w as u32 & !7);
    }

    fn notification(&mut self, b: &[u8]) {
        let len = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0x3fff) as usize;
        let (ty, idx, qid) = (b[4], b[6], b[7]);
        let p = &b[8..(4 + len).clamp(8, b.len())];
        if qid & 0x80 == 0 && qid & 0xf == CMD_QID as u8 {
            self.replies.push((idx, ty));
        }
        match ty {
            UC_READY if p.len() >= 32 => {
                let valid = u32::from_le_bytes([p[28], p[29], p[30], p[31]]);
                self.errptr = u32::from_le_bytes([p[20], p[21], p[22], p[23]]);
                if valid == 1 {
                    self.alive = Some(p[13]);
                } else {
                    self.logf(format!(
                        "[wifi] the firmware reports a failed start (valid {valid})"
                    ));
                    self.alive = Some(0xfe);
                }
            }
            N_CALIB_RESULT if !p.is_empty() => {
                let slot = match p[0] {
                    9 => Some(1),  // LO
                    11 => Some(2), // TX IQ
                    16 => Some(4), // base band
                    _ => None,
                };
                if let Some(i) = slot {
                    self.calib[i] = Some(p.to_vec());
                }
            }
            N_CALIB_DONE => self.calib_done = true,
            N_RX_PHY if p.len() >= 60 => self.last_phy = p[..60].try_into().ok(),
            N_MPDU_RX_DONE if p.len() >= 4 => {
                let Some(phy) = self.last_phy.take() else {
                    C::WIFI_RX_NO_PHY.inc();
                    return;
                };
                let n = u16::from_le_bytes([p[0], p[1]]) as usize;
                let Some(frame) = p.get(4..4 + n) else { return };
                let Some(fl) = p.get(4 + n..8 + n) else {
                    return;
                };
                let flags = u32::from_le_bytes([fl[0], fl[1], fl[2], fl[3]]);
                if flags & 3 != 3 || n < 10 {
                    C::WIFI_RX_BAD.inc();
                    return; // CRC or overflow error
                }
                C::WIFI_RX_FRAMES.inc();
                let agc = (u32::from_le_bytes([phy[24], phy[25], phy[26], phy[27]]) >> 9) & 0x7f;
                let rssi = [phy[28], phy[30], phy[32]].into_iter().max().unwrap_or(0) as i32;
                let dbm = (rssi - agc as i32 - 44).clamp(-127, 0) as i8;
                let chan = phy[18];
                self.events
                    .push_back(Event::Frame(frame.to_vec(), dbm, chan));
            }
            N_TX_DONE if p.len() >= 36 => {
                let q = qid as usize & 0x1f;
                if q < NTXQ {
                    // Free the scheduler slot.
                    let i = idx as usize;
                    // SAFETY: scheduler table entry.
                    let old = unsafe {
                        virt::<u16>(self.dma.sched)
                            .add(q * SCHED_COUNT + i)
                            .read_volatile()
                    };
                    self.sched_w(q, i, (old & 0xf000) | 1);
                }
                if q == DATA_QID {
                    self.data_queued = self.data_queued.saturating_sub(1);
                    C::WIFI_TX_DONE.inc();
                    C::WIFI_TX_RETRIES.add(p[3] as u64);
                    let status = p[32];
                    if status != 1 && status != 2 {
                        self.tx_fail += 1;
                        C::WIFI_TX_FAIL.inc();
                        let kind = self.data_kind[idx as usize];
                        if kind != 0 {
                            self.logf(format!(
                                "[wifi] sending {} failed (status {:#04x}, {} retries)",
                                kind_name(kind),
                                status,
                                p[3]
                            ));
                        }
                    }
                }
            }
            N_STOP_SCAN => self.events.push_back(Event::ScanDone),
            N_START_SCAN => {}
            N_BEACON_MISSED if p.len() >= 4 => {
                let n = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                C::WIFI_BEACON_MISSED.inc();
                self.events.push_back(Event::BeaconMissed(n));
            }
            N_STATE_CHANGED if p.len() >= 4 && p[0] & 1 != 0 => {
                self.events
                    .push_back(Event::Dead("the radio was switched off".into()));
            }
            _ => {}
        }
    }

    /// Check for a firmware crash; logs the card's error record.
    pub fn check_error(&mut self) -> bool {
        let i = self.card.r(INT);
        if i & (INT_SW_ERR | INT_HW_ERR) == 0 {
            if i & !(INT_SW_ERR | INT_HW_ERR) != 0 {
                self.card.w(INT, i);
                self.card.w(FH_INT, self.card.r(FH_INT));
            }
            return false;
        }
        self.card.w(INT, i);
        let mut msg = format!(
            "[wifi] firmware error ({})",
            if i & INT_SW_ERR != 0 {
                "software"
            } else {
                "hardware"
            }
        );
        if (FW_DATA_BASE..FW_DATA_BASE + 0x14000).contains(&self.errptr) && self.card.lock() {
            let d: Vec<u32> = (0..13).map(|k| self.mem_r(self.errptr + k * 4)).collect();
            self.card.unlock();
            msg += &format!(
                ": id {:#x} pc {:#x} data {:#x} {:#x} line {:#x}",
                d[1], d[2], d[7], d[8], d[9]
            );
        }
        self.logf(msg.clone());
        self.events.push_back(Event::Dead(msg));
        true
    }

    // -------------------------------------------------- sending commands

    /// Send a command and wait (up to 1 s) for the card's reply.
    fn cmd(&mut self, code: u8, data: &[u8]) -> Result<(), String> {
        let idx = self.cmd_cur;
        let tot = 4 + data.len();
        let paddr = if data.len() <= 136 {
            self.dma.cmd_slots + idx as u64 * TX_CMD_SIZE
        } else if tot <= 2 * PAGE_SIZE as usize {
            self.dma.big
        } else {
            return Err(format!("command {code} too long"));
        };
        // SAFETY: a command slot (140 bytes) or the big buffer (8 KB).
        unsafe {
            let c = virt::<u8>(paddr);
            c.write_volatile(code);
            c.add(1).write_volatile(0);
            c.add(2).write_volatile(idx as u8);
            c.add(3).write_volatile(CMD_QID as u8);
            core::ptr::copy_nonoverlapping(data.as_ptr(), c.add(4), data.len());
        }
        self.write_desc(CMD_QID, idx, &[(paddr, tot)]);
        self.sched_w(CMD_QID, idx, 8);
        self.cmd_cur = (idx + 1) % TX_RING;
        self.replies.clear();
        self.card
            .w(HBUS_TARG_WRPTR, (CMD_QID as u32) << 8 | self.cmd_cur as u32);
        let end = now_us() + 1_000_000;
        while now_us() < end {
            self.dispatch();
            if self.replies.iter().any(|&(i, _)| i as usize == idx) {
                return Ok(());
            }
            if self.check_error() {
                return Err(format!("firmware error after command {code}"));
            }
            delay_us(50);
        }
        Err(format!("no reply to command {code}"))
    }

    fn write_desc(&self, qid: usize, idx: usize, segs: &[(u64, usize)]) {
        let d = virt::<u8>(self.dma.tx_desc[qid] + idx as u64 * TX_DESC_SIZE);
        // SAFETY: descriptor idx of queue qid (128 bytes).
        unsafe {
            core::ptr::write_bytes(d, 0, TX_DESC_SIZE as usize);
            d.add(3).write_volatile(segs.len() as u8);
            for (k, &(a, n)) in segs.iter().enumerate() {
                let s = d.add(4 + k * 6);
                (s as *mut u32).write_unaligned(a as u32);
                (s.add(4) as *mut u16).write_unaligned(((a >> 32) as u16 & 0xf) | (n as u16) << 4);
            }
        }
    }

    // -------------------------------------------------- bring-up

    /// Power the card on, set up the rings and run one firmware image.
    fn hw_init(&mut self, text: &[u8], data: &[u8]) -> Result<u8, String> {
        let c = &self.card;
        c.w(INT, 0xffff_ffff);
        if !c.apm_init(&self.dev) {
            return Err("could not power on (clock)".into());
        }
        if !c.lock() {
            return Err("card asleep (power source)".into());
        }
        c.prph_clr(APMG_PS, APMG_PS_PWR_SRC_MASK);
        c.unlock();
        let rf = self.rom.rfcfg as u32;
        if rf & 3 < 3 {
            c.set(HW_IF_CONFIG, (rf & 3) | (rf >> 2 & 3) | (rf >> 4 & 3));
        }
        c.set(HW_IF_CONFIG, IF_RADIO_SI | IF_MAC_SI);
        if !c.lock() {
            return Err("card asleep (config)".into());
        }
        c.prph_set(APMG_PS, APMG_PS_EARLY_PWROFF_DIS);
        c.unlock();
        if c.hw_type == HW_TYPE_6005 {
            if self.rom.calib_ver >= 6 {
                c.set(GP_DRIVER, GP_DRIVER_CALIB_VER6);
            }
            c.set(GP_DRIVER, GP_DRIVER_6050_1X2);
        }
        // Receive ring, from the start, with the status page cleared so
        // the previous firmware's notifications are not read again.
        // SAFETY: the status page is ours.
        unsafe { core::ptr::write_bytes(virt::<u8>(self.dma.rx_stat), 0, 16) };
        self.rx_cur = 0;
        self.last_phy = None;
        if !c.lock() {
            return Err("card asleep (rx ring)".into());
        }
        c.w(FH_RX_CONFIG, 0);
        c.w(FH_RX_WPTR, 0);
        c.w(FH_RX_BASE, (self.dma.rx_desc >> 8) as u32);
        c.w(FH_STATUS_WPTR, (self.dma.rx_stat >> 4) as u32);
        c.w(
            FH_RX_CONFIG,
            1 << 31 | 1 << 2 | 1 << 12 | 1 << 15 | 0x11 << 4 | RX_COUNT_LOG << 20,
        );
        c.unlock();
        c.w(FH_RX_WPTR, (RX_COUNT as u32 - 1) & !7);
        if !c.lock() {
            return Err("card asleep (scheduler)".into());
        }
        c.prph_w(SCHED_TXFACT, 0);
        c.w(FH_KW_ADDR, (self.dma.kw >> 4) as u32);
        for (q, d) in self.dma.tx_desc.iter().enumerate() {
            c.w(fh_cbbc_queue(q as u32), (d >> 8) as u32);
        }
        c.unlock();
        for ch in 0..NDMACHNLS {
            c.w(
                fh_tx_config(ch),
                TX_CONFIG_DMA_ENA | TX_CONFIG_DMA_CREDIT_ENA,
            );
        }
        c.w(UCODE_GP1_CLR, UCODE_GP1_RFKILL);
        c.w(UCODE_GP1_CLR, UCODE_GP1_CMD_BLOCKED);
        c.w(INT, 0xffff_ffff);
        c.w(INT_COALESCING, 512 / 8);
        c.w(INT_MASK, 0); // polled
        c.w(UCODE_GP1_CLR, UCODE_GP1_RFKILL);
        if c.hw_type >= HW_TYPE_6000 {
            c.set(SHADOW_REG_CTRL, 0x800f_ffff);
        }
        self.alive = None;
        load_section(&self.card, &self.dma, FW_TEXT_BASE, text)?;
        load_section(&self.card, &self.dma, FW_DATA_BASE, data)?;
        self.card.w(RESET, 0);
        let end = now_us() + 1_000_000;
        while now_us() < end {
            self.dispatch();
            if let Some(t) = self.alive {
                if t == 0xfe {
                    return Err("the firmware did not start".into());
                }
                return Ok(t);
            }
            if self.check_error() {
                return Err("firmware error at start".into());
            }
            delay_us(100);
        }
        Err("no alive notification within 1 s".into())
    }

    /// After "alive": the transmit scheduler and the firmware's settings.
    fn post_alive(&mut self) -> Result<(), String> {
        // Command and data queues start empty.
        self.cmd_cur = 0;
        self.data_cur = 0;
        self.data_queued = 0;
        // SAFETY: our scheduler table.
        unsafe { core::ptr::write_bytes(virt::<u8>(self.dma.sched), 0, NTXQ * SCHED_COUNT * 2) };
        let c = &self.card;
        if !c.lock() {
            return Err("card asleep (post-alive)".into());
        }
        let base = c.prph_r(SCHED_SRAM_ADDR);
        for k in 0..520 / 4 {
            self.mem_w(base + 0x600 + k * 4, 0);
        }
        c.prph_w(SCHED_DRAM_ADDR, (self.dma.sched >> 10) as u32);
        c.prph_w(SCHED_CHAINEXT_EN, 0);
        c.set(FH_TX_CHICKEN, 1 << 1);
        c.prph_w(SCHED_QCHAIN_SEL, 0xfffef);
        c.prph_w(SCHED_AGGR_SEL, 0);
        for q in 0..NTXQ as u32 {
            c.prph_w(sched_queue_rdptr(q), 0);
            c.w(HBUS_TARG_WRPTR, q << 8);
            self.mem_w(base + 0x600 + q * 8, 0);
            self.mem_w(base + 0x600 + q * 8 + 4, 64 << 16 | 64);
        }
        c.prph_w(SCHED_INTR_MASK, 0xfffff);
        c.prph_w(SCHED_TXFACT, 0xff);
        const FIFO: [u32; 7] = [3, 2, 1, 0, 7, 5, 6];
        for (q, f) in FIFO.iter().enumerate() {
            c.prph_w(sched_queue_status(q as u32), 0x00ff_0018 | f);
        }
        c.unlock();
        self.cmd(CMD_WIMAX_COEX, &[0; 68])?;
        let x = self.rom.crystal;
        self.cmd(
            CMD_PHY_CALIB,
            &[15, 0, 1, 1, x as u8, (x >> 16) as u8, 0, 0],
        )?;
        Ok(())
    }

    fn calib_config(once_start: u32, all: bool) -> [u8; 92] {
        let mut c = [0u8; 92];
        put32(&mut c, 0, 0xffff_ffff); // ucode.once.enable
        put32(&mut c, 4, once_start);
        if all {
            put32(&mut c, 8, 0xffff_ffff); // send
            put32(&mut c, 40, 0xffff_ffff); // flags
        }
        c
    }

    fn hw_stop(&mut self) {
        let c = &self.card;
        c.w(RESET, 1); // NEVO
        c.w(INT_MASK, 0);
        c.w(INT, 0xffff_ffff);
        c.w(FH_INT, 0xffff_ffff);
        c.unlock();
        c.prph_w(SCHED_TXFACT, 0);
        if c.lock() {
            for ch in 0..NDMACHNLS {
                c.w(fh_tx_config(ch), 0);
                wait(2000, || c.r(FH_TX_STATUS) & (1 << (ch + 16)) != 0);
            }
            c.w(FH_RX_CONFIG, 0);
            wait(10_000, || c.r(FH_RX_STATUS) & (1 << 24) != 0);
            c.prph_w(APMG_CLK_DIS, APMG_CLK_DMA_RQT);
            c.unlock();
        }
        for d in self.dma.tx_desc {
            // SAFETY: our descriptor rings.
            unsafe { core::ptr::write_bytes(virt::<u8>(d), 0, TX_RING * TX_DESC_SIZE as usize) };
        }
        delay_us(5);
        c.apm_stop();
    }

    /// Init firmware (calibration), then the main firmware, then settings.
    fn bring_up(&mut self, fw: &Fw) -> Result<(), String> {
        let t = self.hw_init(fw.init_text, fw.init_data)?;
        (self.log)(&format!("[wifi] init firmware alive (type {t})"));
        self.post_alive()?;
        self.calib_done = false;
        self.cmd(CMD_CALIB_CONFIG, &Self::calib_config(0xffff_ffff, true))?;
        let end = now_us() + 2_000_000;
        while !self.calib_done && now_us() < end {
            self.dispatch();
            if self.check_error() {
                return Err("firmware error during calibration".into());
            }
            delay_us(200);
        }
        let n = self.calib.iter().filter(|c| c.is_some()).count();
        if !self.calib_done {
            return Err(format!("calibration did not finish ({n} results)"));
        }
        self.logf(format!("[wifi] radio calibrated ({n} results)"));
        self.hw_stop();
        if !self.card.prepare() {
            return Err("the card did not become ready again".into());
        }
        let t = self.hw_init(fw.main_text, fw.main_data)?;
        self.logf(format!("[wifi] main firmware alive (type {t})"));
        self.post_alive()?;
        for i in 0..5 {
            if let Some(c) = self.calib[i].clone() {
                self.cmd(CMD_PHY_CALIB, &c)?;
            }
        }
        self.configure()
    }

    fn configure(&mut self) -> Result<(), String> {
        if self.card.hw_type == HW_TYPE_6005 {
            let mut t = [18, 0, 1, 1, 0, 0, 0, 0];
            put16(&mut t, 4, 2700);
            self.cmd(CMD_PHY_CALIB, &t)?;
            self.cmd(CMD_CALIB_CONFIG, &Self::calib_config(1 << 1, false))?;
        }
        self.cmd(CMD_TX_ANT_CONFIG, &(self.txmask as u32).to_le_bytes())?;
        // Bluetooth coexistence (the 6235 is a Wi-Fi + Bluetooth card).
        const BT3W: [u32; 12] = [
            0xaaaaaaaa, 0xaaaaaaaa, 0xaeaaaaaa, 0xaaaaaaaa, 0xcc00ff28, 0x0000aaaa, 0xcc00aaaa,
            0x0000aaaa, 0xc0004000, 0x00004000, 0xf0005000, 0xf0005000,
        ];
        let mut bt = [0u8; 72];
        bt[0] = 1 | 2 << 3 | 0x80;
        bt[2] = 5;
        bt[3] = 1;
        put32(&mut bt, 4, 0xffff_0000);
        put32(&mut bt, 8, 0xffff_0000);
        bt[12] = 2;
        bt[13] = 0xc;
        for (k, v) in BT3W.iter().enumerate() {
            put32(&mut bt, 16 + k * 4, *v);
        }
        put16(&mut bt, 66, 0xff);
        bt[68] = 0xf0;
        self.cmd(CMD_BT_COEX, &bt)?;
        self.cmd(
            CMD_BT_COEX_PRIOTABLE,
            &[6, 7, 2, 3, 4, 5, 6, 8, 0xa, 0, 0, 0, 0, 0, 0, 0],
        )?;
        self.cmd(CMD_BT_COEX_PROT, &[1, 1, 0, 0])?;
        self.cmd(CMD_BT_COEX_PROT, &[0, 1, 0, 0])?;
        // Station mode, not associated, channel 1.
        let mut r = [0u8; 52];
        r[0..6].copy_from_slice(&self.mac);
        r[16..22].copy_from_slice(&self.mac);
        r[24] = 3; // station
        let n = self.rxmask.count_ones() as u16;
        let rxchain = ((self.rxmask as u16 & 7) << 1) | n << 12 | n << 10;
        put16(&mut r, 26, rxchain);
        r[28] = 0xff; // OFDM rates
        r[29] = 0x0f; // CCK rates
        put32(
            &mut r,
            32,
            RXON_TSF | RXON_CTS_TO_SELF | RXON_AUTO | RXON_24GHZ,
        );
        put32(&mut r, 36, FILTER_MULTICAST | FILTER_NODECRYPT);
        r[40] = 1;
        r[42] = 0xff;
        r[43] = 0xff;
        r[44] = 0xff;
        self.rxon = r;
        self.cmd(CMD_RXON, &r)?;
        self.add_broadcast_node()?;
        self.cmd(CMD_TXPOWER_DBM, &[32, 1 << 6, 0x7f, 0])?;
        self.card.w(UCODE_GP1_CLR, 1 << 3);
        let mut ct = [0u8; 12];
        put32(&mut ct, 8, 110);
        self.cmd(CMD_SET_CRITICAL_TEMP, &ct)?;
        // Power saving off (CAM). PCI power management if L0s is off.
        let l0s = pci::find_capability(&self.dev, 0x10)
            .map(|c| pci::read32(&self.dev, c + 0x10) & 1 != 0)
            .unwrap_or(false);
        let mut pm = [0u8; 36];
        if !l0s {
            pm[0] = 1 << 3;
        }
        self.cmd(CMD_SET_POWER_MODE, &pm)?;
        Ok(())
    }

    fn add_node(&mut self, id: u8, mac: &[u8; 6]) -> Result<(), String> {
        let mut n = [0u8; 92];
        n[4..10].copy_from_slice(mac);
        n[12] = id;
        self.cmd(CMD_ADD_NODE, &n)
    }

    fn link_quality(&mut self, id: u8, rates: &[(u8, bool)]) -> Result<(), String> {
        let ant = self.txmask & self.txmask.wrapping_neg();
        let mut lq = [0u8; 88];
        lq[0] = id;
        lq[6] = ant;
        lq[7] = 3; // antennas A and B for 2 streams
        put16(&mut lq, 12, 4000);
        lq[14] = 3;
        lq[15] = 1; // no aggregation
        for k in 0..16 {
            let (plcp, cck) = rates[k.min(rates.len() - 1)];
            lq[20 + k * 4] = plcp;
            lq[21 + k * 4] = if cck { RFLAG_CCK } else { 0 } | ant << 6;
        }
        self.cmd(CMD_LINK_QUALITY, &lq)
    }

    fn add_broadcast_node(&mut self) -> Result<(), String> {
        self.add_node(BROADCAST_ID, &[0xff; 6])?;
        self.link_quality(BROADCAST_ID, &[(10, true)])
    }

    // -------------------------------------------------- station requests

    /// Scan the 2.4 GHz channels (1-11 active, 12-13 passive).
    pub fn scan(&mut self) -> Result<(), String> {
        // Still tuned as associated (the link was dropped, or a new
        // network asked for): the firmware never finishes a scan in that
        // state, so go back to an unassociated RXON first. That clears the
        // node table, so the broadcast node the probes use is added again.
        let f = u32::from_le_bytes([self.rxon[36], self.rxon[37], self.rxon[38], self.rxon[39]]);
        if f & FILTER_BSS != 0 {
            let mut r = self.rxon;
            r[8..14].fill(0);
            put16(&mut r, 30, 0);
            put32(&mut r, 36, f & !FILTER_BSS);
            self.rxon = r;
            self.cmd(CMD_RXON, &r)?;
            self.cmd(CMD_TXPOWER_DBM, &[32, 1 << 6, 0x7f, 0])?;
            self.add_broadcast_node()?;
        }
        let ant = self.txmask & self.txmask.wrapping_neg();
        let rx = self.rxmask as u16 & 7;
        let mut c = alloc::vec![0u8; 28 + 56 + 20 * 34];
        put16(&mut c, 4, 10); // quiet time
        put16(&mut c, 6, 1);
        let newscan = self.fw_flags & 2 != 0;
        put16(&mut c, 8, if newscan { 0 } else { 0xffff }); // CRC threshold
        put16(&mut c, 10, rx << 1 | rx << 7 | 1 | rx << 4);
        put32(&mut c, 20, RXON_24GHZ | RXON_AUTO);
        put32(&mut c, 24, FILTER_MULTICAST | FILTER_BEACON);
        // The probe request's transmit settings.
        let t = 28;
        put32(&mut c, t + 4, TX_AUTO_SEQ);
        c[t + 12] = 10; // 1 Mbit/s
        c[t + 13] = RFLAG_CCK | ant << 6;
        c[t + 16] = BROADCAST_ID;
        put32(&mut c, t + 40, 0xffff_ffff);
        // A broadcast probe request.
        let mut probe = alloc::vec![0x40, 0, 0, 0];
        probe.extend_from_slice(&[0xff; 6]);
        probe.extend_from_slice(&self.mac);
        probe.extend_from_slice(&[0xff; 6]);
        probe.extend_from_slice(&[0, 0, 0, 0, 1, 8]);
        probe.extend_from_slice(&wifi::frame::OUR_RATES);
        probe.extend_from_slice(&[50, 4]);
        probe.extend_from_slice(&wifi::frame::OUR_XRATES);
        put16(&mut c, t, probe.len() as u16);
        c.extend_from_slice(&probe);
        let mut n = 0u8;
        for ch in 1..=13u16 {
            let mut e = [0u8; 12];
            put32(&mut e, 0, if ch <= 11 { 1 } else { 0 });
            put16(&mut e, 4, ch);
            e[6] = 0x28;
            e[7] = 0x6e;
            put16(&mut e, 8, 33);
            put16(&mut e, 10, 120);
            c.extend_from_slice(&e);
            n += 1;
        }
        c[3] = n;
        let len = c.len() as u16;
        put16(&mut c, 0, len);
        self.cmd(CMD_SCAN, &c)
    }

    /// Tune to a network before authenticating.
    pub fn join(&mut self, bss: &wifi::frame::Bss) -> Result<(), String> {
        let mut r = self.rxon;
        r[8..14].copy_from_slice(&bss.bssid);
        r[40] = bss.channel;
        let mut fl = RXON_TSF | RXON_CTS_TO_SELF | RXON_AUTO | RXON_24GHZ;
        if bss.short_slot {
            fl |= RXON_SHSLOT;
        }
        if bss.short_preamble {
            fl |= RXON_SHPREAMBLE;
        }
        put32(&mut r, 32, fl);
        put32(&mut r, 36, FILTER_MULTICAST | FILTER_NODECRYPT);
        put16(&mut r, 30, 0);
        // 802.11b-only networks: CCK rates only.
        let g = bss.rates.iter().any(|&x| x & 0x7f > 22);
        r[28] = if g { 0x15 } else { 0 };
        r[29] = 0x0f;
        self.rxon = r;
        self.cmd(CMD_RXON, &r)?;
        self.cmd(CMD_TXPOWER_DBM, &[32, 1 << 6, 0x7f, 0])?;
        self.add_broadcast_node()
    }

    /// Associated: timing, association ID, the AP as node 0 with its rates.
    pub fn associated(&mut self, aid: u16, bss: &wifi::frame::Bss) -> Result<(), String> {
        let mut t = [0u8; 20];
        t[0..8].copy_from_slice(&bss.tsf.to_le_bytes());
        let iv = bss.interval.max(1);
        put16(&mut t, 8, iv);
        let val = iv as u64 * 1024;
        put32(&mut t, 12, (val - bss.tsf % val) as u32);
        put16(&mut t, 16, 10);
        self.cmd(CMD_TIMING, &t)?;
        let mut r = self.rxon;
        put16(&mut r, 30, aid);
        let f = u32::from_le_bytes([r[36], r[37], r[38], r[39]]) | FILTER_BSS;
        put32(&mut r, 36, f);
        self.rxon = r;
        self.cmd(CMD_RXON, &r)?;
        self.cmd(CMD_TXPOWER_DBM, &[32, 1 << 6, 0x7f, 0])?;
        // The broadcast node added at join survives an RXON that only sets
        // the association: adding it again makes the firmware assert
        // (seen on the 6235: error 0x2073, data 0xf = node 15).
        self.add_node(BSS_ID, &bss.bssid)?;
        // The AP's rates we also have, fastest first.
        let ap: Vec<u8> = bss.rates.iter().map(|r| r & 0x7f).collect();
        let mbit = [108u8, 96, 72, 48, 36, 24, 22, 18, 12, 11, 4, 2];
        let rates: Vec<(u8, bool)> = RATES
            .iter()
            .zip(mbit)
            .filter(|(_, m)| ap.contains(m))
            .map(|(r, _)| *r)
            .collect();
        let rates = if rates.is_empty() {
            alloc::vec![(10, true)]
        } else {
            rates
        };
        self.link_quality(BSS_ID, &rates)
    }

    /// Send an 802.11 frame. `kind`: 1 management, 2 EAPOL/data.
    pub fn tx(&mut self, f: &[u8], kind: u8) -> Result<(), &'static str> {
        if f.len() < 24 || f.len() - 24 > TX_BUF as usize {
            return Err("bad frame length");
        }
        if self.data_queued >= TX_RING - 8 {
            return Err("transmit queue full");
        }
        let idx = self.data_cur;
        let mgmt = f[0] & 0x0c == 0;
        let group = f[4] & 1 != 0;
        let slot = self.dma.data_slots + idx as u64 * TX_CMD_SIZE;
        let mut c = [0u8; 4 + 56 + 24];
        c[0] = CMD_TX_DATA;
        c[2] = idx as u8;
        c[3] = DATA_QID as u8;
        let t = 4;
        put16(&mut c, t, f.len() as u16);
        let mut flags = if group { 0 } else { TX_NEED_ACK };
        let ant = self.txmask & self.txmask.wrapping_neg();
        if mgmt || group {
            c[t + 12] = 10;
            c[t + 13] = RFLAG_CCK | ant << 6;
            c[t + 16] = BROADCAST_ID;
            put16(
                &mut c,
                t + 52,
                if mgmt {
                    if f[0] == 0x00 { 3 } else { 2 }
                } else {
                    0
                },
            );
        } else {
            c[t + 16] = BSS_ID;
            flags |= TX_LINKQ;
        }
        put32(&mut c, t + 4, flags);
        put32(&mut c, t + 40, 0xffff_ffff);
        let scratch = slot + 12;
        put32(&mut c, t + 44, scratch as u32);
        c[t + 48] = (scratch >> 32) as u8;
        c[t + 49] = 60;
        c[t + 50] = 15;
        c[t + 51] = 8; // no QoS
        c[t + 56..].copy_from_slice(&f[..24]);
        let buf = self.dma.data_bufs + idx as u64 * TX_BUF;
        // SAFETY: slot idx and payload buffer idx of the data queue.
        unsafe {
            core::ptr::copy_nonoverlapping(c.as_ptr(), virt::<u8>(slot), c.len());
            core::ptr::copy_nonoverlapping(f[24..].as_ptr(), virt::<u8>(buf), f.len() - 24);
        }
        let mut segs = alloc::vec![(slot, c.len())];
        if f.len() > 24 {
            segs.push((buf, f.len() - 24));
        }
        self.write_desc(DATA_QID, idx, &segs);
        let id = c[t + 16] as u16;
        self.sched_w(DATA_QID, idx, id << 12 | (f.len() as u16 + 8));
        self.data_kind[idx] = kind;
        self.data_cur = (idx + 1) % TX_RING;
        self.data_queued += 1;
        self.card.w(
            HBUS_TARG_WRPTR,
            (DATA_QID as u32) << 8 | self.data_cur as u32,
        );
        Ok(())
    }

    /// Read what arrived; the station takes `events`.
    pub fn poll(&mut self) {
        self.dispatch();
        self.check_error();
        // A radio switch turned off while running.
        if self.card.r(GP_CNTRL) & GP_RFKILL == 0 {
            self.events
                .push_back(Event::Dead("the radio switch is off".into()));
        }
    }
}

fn kind_name(k: u8) -> &'static str {
    match k {
        1 => "a management frame",
        2 => "a handshake frame",
        _ => "a data frame",
    }
}

/// Copy one section to the card's memory at `dst` through the service
/// DMA channel, then wait for "transfer done".
fn load_section(card: &Card, dma: &Dma, dst: u32, data: &[u8]) -> Result<(), String> {
    // SAFETY: dma.fw holds FW_MAX bytes and data is at most that.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), virt::<u8>(dma.fw), data.len()) };
    card.w(INT, INT_FH_TX);
    if !card.lock() {
        return Err("card asleep before DMA".into());
    }
    let q = SRVC_DMACHNL;
    card.w(fh_tx_config(q), 0); // pause
    card.w(fh_sram_addr(q), dst);
    card.w(fh_tfbd_ctrl0(q), dma.fw as u32);
    card.w(
        fh_tfbd_ctrl1(q),
        ((dma.fw >> 32) as u32) << 28 | data.len() as u32,
    );
    card.w(fh_txbuf_status(q), 1 << 20 | 1 << 12 | 3);
    card.w(
        fh_tx_config(q),
        TX_CONFIG_DMA_ENA | TX_CONFIG_CIRQ_HOST_ENDTFD,
    );
    card.unlock();
    if !wait(5_000_000, || {
        card.r(INT) & (INT_FH_TX | INT_SW_ERR | INT_HW_ERR) != 0
    }) {
        return Err("firmware DMA timed out".into());
    }
    let i = card.r(INT);
    card.w(INT, i);
    card.w(FH_INT, card.r(FH_INT));
    if i & (INT_SW_ERR | INT_HW_ERR) != 0 {
        return Err("card error during firmware DMA".into());
    }
    Ok(())
}

fn mac_str(m: &[u8; 6]) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
}

/// The firmware file for a card, by hardware type and PCI id.
fn firmware_for(hw_type: u32, device: u16) -> Option<&'static [u8]> {
    // 6030 and 6235 (type 6005 with these ids) use the 6000g2b image.
    match (hw_type, device) {
        (HW_TYPE_6005, 0x008a | 0x008b | 0x0090 | 0x0091 | 0x088e | 0x088f) => Some(FW_6000G2B),
        _ => None,
    }
}

/// A card found at boot: woken and its ROM read (quick); the firmware is
/// loaded later by `bring_up` in the Wi-Fi thread.
pub struct Found {
    dev: pci::Device,
    card: Card,
    rom: Rom,
    pub mac: [u8; 6],
}

/// Find an Intel Wi-Fi card we support and read its address.
pub fn probe(devs: &[pci::Device]) -> Option<Found> {
    for d in devs
        .iter()
        .filter(|d| d.vendor == 0x8086 && d.class == 0x02 && d.subclass == 0x80)
    {
        match find(d) {
            Ok(f) => return Some(f),
            Err(e) => crate::kprintln!("[wifi] Intel {:04x}: stopped: {}", d.device, e),
        }
    }
    None
}

fn find(d: &pci::Device) -> Result<Found, &'static str> {
    pci::enable_mmio(d);
    let bar = pci::mem_bar(d, 0)
        .filter(|&b| b != 0)
        .ok_or("no memory BAR 0")?;
    let mut card = Card {
        regs: map_mmio(bar, 0x2000),
        hw_type: 0,
        otp: false,
    };
    let rev = card.r(HW_REV);
    if rev == u32::MAX {
        return Err("the card does not answer (all ones)");
    }
    card.hw_type = (rev >> 4) & 0x1f;
    crate::kprintln!(
        "[wifi] Intel {:04x}: revision {:#x} (type {}), radio switch {}",
        d.device,
        rev,
        card.hw_type,
        if card.r(GP_CNTRL) & GP_RFKILL != 0 {
            "on"
        } else {
            "OFF (rfkill)"
        }
    );
    firmware_for(card.hw_type, d.device).ok_or("no firmware for this card yet")?;
    if !card.prepare() {
        return Err("the card did not become ready (prepare)");
    }
    let rom = card.read_rom(d)?;
    crate::kprintln!(
        "[wifi] MAC {}, radio config {:#06x}, calibration v{}",
        mac_str(&rom.mac),
        rom.rfcfg,
        rom.calib_ver
    );
    Ok(Found {
        dev: *d,
        card,
        rom,
        mac: rom.mac,
    })
}

/// Load both firmware images and configure the card (in the Wi-Fi thread).
pub fn bring_up(f: Found, log: Log) -> Result<Iwn, String> {
    if f.card.r(GP_CNTRL) & GP_RFKILL == 0 {
        return Err(
            "the radio switch is off (turn Wi-Fi on with the laptop's key or switch)".into(),
        );
    }
    let image = firmware_for(f.card.hw_type, f.dev.device).ok_or("no firmware")?;
    let fw = parse_fw(image)?;
    log(&format!(
        "[wifi] firmware {}.{}.{}.{}",
        fw.version >> 24,
        fw.version >> 16 & 0xff,
        fw.version >> 8 & 0xff,
        fw.version & 0xff
    ));
    let rf = f.rom.rfcfg;
    let mut tx = ((rf >> 8) & 0xf) as u8;
    let mut rx = ((rf >> 12) & 0xf) as u8;
    if tx == 0 {
        tx = 1;
    }
    if rx == 0 {
        rx = 3;
    }
    let mut d = Iwn {
        card: f.card,
        dev: f.dev,
        rom: f.rom,
        dma: Dma::alloc()?,
        fw_flags: fw.flags,
        rx_cur: 0,
        cmd_cur: 0,
        data_cur: 0,
        data_queued: 0,
        data_kind: [0; TX_RING],
        calib: Default::default(),
        calib_done: false,
        alive: None,
        errptr: 0,
        last_phy: None,
        replies: Vec::new(),
        events: VecDeque::new(),
        mac: f.mac,
        txmask: tx,
        rxmask: rx,
        rxon: [0; 52],
        log,
        tx_fail: 0,
    };
    d.card.prepare();
    d.bring_up(&fw)?;
    Ok(d)
}
