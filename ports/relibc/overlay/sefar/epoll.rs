// Adapted from relibc src/platform/linux/epoll.rs (MIT).
use core::{mem, ptr};

use super::{Sys, e_raw};
use crate::{
    error::Result,
    header::{bits_sigset_t::sigset_t, sys_epoll::epoll_event},
    platform::{
        PalEpoll,
        types::{c_int, size_t},
    },
};

// The Sefar syscall record is packed, but the public relibc struct is
// naturally aligned. Keep the C ABI unchanged, including array stride.
#[repr(C, packed)]
struct WireEvent {
    events: u32,
    data: crate::header::sys_epoll::epoll_data,
}

const _: () = assert!(mem::size_of::<WireEvent>() == 12);
const _: () = assert!(mem::size_of::<epoll_event>() >= mem::size_of::<WireEvent>());

impl PalEpoll for Sys {
    fn epoll_create1(flags: c_int) -> Result<c_int> {
        Ok(unsafe { e_raw(syscall!(EPOLL_CREATE1, flags))? as c_int })
    }

    fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, event: Option<&mut epoll_event>) -> Result<()> {
        let mut wire = event.map(|e| WireEvent { events: e.events, data: e.data });
        unsafe {
            e_raw(syscall!(
                EPOLL_CTL,
                epfd,
                op,
                fd,
                wire.as_mut().map(ptr::from_mut).unwrap_or(ptr::null_mut())
            ))?;
        }
        Ok(())
    }

    fn epoll_pwait(
        epfd: c_int,
        events: &mut [epoll_event],
        timeout: c_int,
        sigmask: Option<&sigset_t>,
    ) -> Result<usize> {
        let sigsetsize: size_t = mem::size_of::<sigset_t>();
        unsafe {
            let buf = events.as_mut_ptr();
            let count = e_raw(syscall!(
                EPOLL_PWAIT,
                epfd,
                buf,
                events.len(),
                timeout,
                sigmask.map(ptr::from_ref).unwrap_or(ptr::null()),
                sigsetsize
            ))?;
            // Expand in reverse so writes never overwrite unread records.
            // The kernel returns at most events.len() records on success.
            assert!(count <= events.len());
            for index in (0..count).rev() {
                let record = buf.cast::<WireEvent>().add(index).read_unaligned();
                buf.add(index).write(epoll_event::new(record.events, record.data));
            }
            Ok(count)
        }
    }
}
