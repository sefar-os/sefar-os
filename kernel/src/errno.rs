// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Error numbers returned by system calls (negated in RAX).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum Errno {
    Perm = 1,
    NoEnt = 2,
    TooBig = 7,
    XDev = 18,
    NoDev = 19,
    Srch = 3,
    Intr = 4,
    NoExec = 8,
    BadF = 9,
    Child = 10,
    Busy = 16,
    NoMem = 12,
    Acces = 13,
    Fault = 14,
    Exist = 17,
    NotDir = 20,
    IsDir = 21,
    Inval = 22,
    MFile = 24,
    NoSpc = 28,
    Io = 5,
    RoFs = 30,
    Pipe = 32,
    NoTty = 25,
    SPipe = 29,
    Range = 34,
    NameTooLong = 36,
    NoSys = 38,
    NotEmpty = 39,
    /// Too many symbolic links on the way.
    Loop = 40,
    Again = 11,
    NotSock = 88,
    DestAddrReq = 89,
    AddrInUse = 98,
    NetUnreach = 101,
    ConnReset = 104,
    IsConn = 106,
    NotConn = 107,
    TimedOut = 110,
    ProtoNoSupport = 93,
    OpNotSupp = 95,
    AfNoSupport = 97,
    AddrNotAvail = 99,
    InProgress = 115,
    ConnRefused = 111,
    NxIo = 6,
    HostUnreach = 113,
}

pub type KResult<T> = Result<T, Errno>;
