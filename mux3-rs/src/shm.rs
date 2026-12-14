//! POSIX shared memory with process-shared semaphores.
//!
//! Thin `libc`-based wrapper replicating the C code's `shm_open`/`mmap`/`sem_*`
//! usage so the Rust binaries stay byte-compatible with the C consumers
//! (`Request.c`, `Work.c` and any Java/C readers of `/dev/shm/shmem-MUX_3`).

use std::ffi::CString;
use std::io;
use std::os::unix::io::RawFd;
use std::slice;
use std::time::Duration;

use crate::protocol::{DATA_LENGTH, DATA_OFFSET, SEM_READ_OFFSET, SEM_WRITE_OFFSET, SEQUENCE_OFFSET, SHM_SIZE};

/// A mapped POSIX shared-memory segment.
pub struct ShmMap {
    base: *mut u8,
    len: usize,
}

// The mapping is plain shared bytes; access is deliberately unsynchronised
// across processes except where the semaphores impose ordering.
unsafe impl Send for ShmMap {}

impl ShmMap {
    /// Server-side open, mirroring the retry loop of the C server:
    /// `shm_open(NAME, O_RDWR | O_CREAT, 0600)` retried every `retry_wait`
    /// (the C version slept 500 ms between attempts). Fatal errors abort.
    pub fn open_or_create(name: &str, retry_wait: Duration) -> io::Result<ShmMap> {
        let cname = cstr(name)?;
        let fd = loop {
            // SAFETY: `cname` is a valid NUL-terminated name.
            let fd = unsafe { libc::shm_open(cname.as_ptr(), libc::O_RDWR | libc::O_CREAT, 0o600) };
            if fd >= 0 {
                break fd;
            }
            let err = io::Error::last_os_error();
            // The C loop only tolerated ENOENT (which cannot happen with
            // O_CREAT, but the behaviour is preserved).
            if err.kind() != io::ErrorKind::NotFound {
                return Err(err);
            }
            std::thread::sleep(retry_wait);
        };
        Self::map_fd(fd)
    }

    /// Consumer-side open, mirroring `Work.c`: `shm_open(NAME, O_RDWR)` retried
    /// until the segment appears (the C code busy-looped; we sleep politely).
    pub fn open_existing(name: &str, retry_wait: Duration) -> io::Result<ShmMap> {
        let cname = cstr(name)?;
        let fd = loop {
            // SAFETY: `cname` is a valid NUL-terminated name.
            let fd = unsafe { libc::shm_open(cname.as_ptr(), libc::O_RDWR, 0o600) };
            if fd >= 0 {
                break fd;
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::NotFound {
                return Err(err);
            }
            std::thread::sleep(retry_wait);
        };
        Self::map_fd(fd)
    }

    /// Creator-side open, mirroring `Request.c`:
    /// `shm_open(NAME, O_CREAT | O_EXCL | O_RDWR, 0600)` on a fresh segment.
    pub fn create_exclusive(name: &str) -> io::Result<ShmMap> {
        let cname = cstr(name)?;
        // SAFETY: `cname` is a valid NUL-terminated name.
        let fd = unsafe { libc::shm_open(cname.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Self::map_fd(fd)
    }

    fn map_fd(fd: RawFd) -> io::Result<ShmMap> {
        // Size the segment (harmless no-op when it already has the right size).
        // SAFETY: fd is a valid descriptor.
        if unsafe { libc::ftruncate(fd, SHM_SIZE as libc::off_t) } != 0 {
            let err = io::Error::last_os_error();
            // SAFETY: fd is a valid descriptor.
            unsafe { libc::close(fd) };
            return Err(err);
        }

        // SAFETY: fd/offset/length are valid; length matches ftruncate above.
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SHM_SIZE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if base == libc::MAP_FAILED {
            // Read errno before close(2) gets a chance to clobber it.
            let err = io::Error::last_os_error();
            // SAFETY: fd is a valid descriptor.
            unsafe { libc::close(fd) };
            return Err(err);
        }
        // The mapping stays alive without the descriptor (the C version
        // leaked the fd instead).
        // SAFETY: fd is a valid descriptor.
        unsafe { libc::close(fd) };
        Ok(ShmMap { base: base as *mut u8, len: SHM_SIZE })
    }

    /// Pointer to a semaphore inside the mapping.
    fn sem_ptr(&self, offset: usize) -> *mut libc::sem_t {
        // SAFETY: offset is inside the mapping; base is page-aligned so the
        // pointer is correctly aligned for `sem_t`.
        unsafe { self.base.add(offset) as *mut libc::sem_t }
    }

    /// `sem_wait(sem_read)` — consumer side: block until a batch is published.
    pub fn wait_read(&mut self) -> io::Result<()> {
        Self::raw_sem_wait(self.sem_ptr(SEM_READ_OFFSET))
    }

    /// `sem_post(sem_read)` — writer side: announce a published batch.
    pub fn post_read(&mut self) -> io::Result<()> {
        Self::raw_sem_post(self.sem_ptr(SEM_READ_OFFSET))
    }

    /// `sem_wait(sem_write)` — writer side: block until readers are done.
    pub fn wait_write(&mut self) -> io::Result<()> {
        Self::raw_sem_wait(self.sem_ptr(SEM_WRITE_OFFSET))
    }

    /// `sem_post(sem_write)` — consumer side: release the writer.
    pub fn post_write(&mut self) -> io::Result<()> {
        Self::raw_sem_post(self.sem_ptr(SEM_WRITE_OFFSET))
    }

    /// Creator-side initialization (Request.c):
    /// `sem_read = 0` (no data yet), `sem_write = 1` (writer may proceed).
    pub fn init_semaphores(&mut self) -> io::Result<()> {
        // SAFETY: pointers point into the shared mapping.
        unsafe {
            if libc::sem_init(self.sem_ptr(SEM_READ_OFFSET), 1, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::sem_init(self.sem_ptr(SEM_WRITE_OFFSET), 1, 1) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// `sem_wait`, retrying on `EINTR` (the C version did not, and could
    /// spuriously fail).
    fn raw_sem_wait(sem: *mut libc::sem_t) -> io::Result<()> {
        loop {
            // SAFETY: `sem` points into the shared mapping.
            if unsafe { libc::sem_wait(sem) } == 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    fn raw_sem_post(sem: *mut libc::sem_t) -> io::Result<()> {
        // SAFETY: `sem` points into the shared mapping.
        if unsafe { libc::sem_post(sem) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Current batch sequence number.
    pub fn sequence(&self) -> u64 {
        // SAFETY: offset is inside the mapping; unaligned access is explicit.
        unsafe { std::ptr::read_unaligned(self.base.add(SEQUENCE_OFFSET) as *const u64) }
    }

    pub fn set_sequence(&self, v: u64) {
        // SAFETY: offset is inside the mapping; unaligned access is explicit.
        unsafe { std::ptr::write_unaligned(self.base.add(SEQUENCE_OFFSET) as *mut u64, v) }
    }

    /// The 30 MB payload area (`data->data` in C).
    pub fn data(&mut self) -> &mut [u8] {
        // SAFETY: DATA_OFFSET..DATA_OFFSET+DATA_LENGTH is inside the mapping.
        unsafe { slice::from_raw_parts_mut(self.base.add(DATA_OFFSET), DATA_LENGTH) }
    }
}

impl Drop for ShmMap {
    fn drop(&mut self) {
        // SAFETY: base/len are the exact mmap arguments used in map_fd.
        unsafe { libc::munmap(self.base as *mut libc::c_void, self.len) };
    }
}

/// `shm_unlink(3)` — used by `Request.c` to guarantee a fresh segment.
pub fn shm_unlink(name: &str) -> io::Result<()> {
    let cname = cstr(name)?;
    // SAFETY: `cname` is a valid NUL-terminated name.
    if unsafe { libc::shm_unlink(cname.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

// ---------------------------------------------------------------------------
// Process-shared semaphores (sem_t lives inside the shared mapping;
// operations are methods on ShmMap above)
// ---------------------------------------------------------------------------

fn cstr(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name contains NUL"))
}
