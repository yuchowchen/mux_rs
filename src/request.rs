use anyhow::{Result, Context};
use libc::{c_int, O_RDWR, PROT_READ, PROT_WRITE, MAP_SHARED};
use log::{info, debug};
use std::ffi::CString;
use std::ptr;

mod protocol;
mod timestamp;

use protocol::*;
use timestamp::*;

/// Opens POSIX shared memory
unsafe fn shm_open_wrapper(name: &str, oflag: c_int, mode: u32) -> Result<c_int> {
    let c_name = CString::new(name)?;
    let fd = libc::shm_open(c_name.as_ptr(), oflag, mode);
    if fd < 0 {
        anyhow::bail!("shm_open failed: {}", std::io::Error::last_os_error());
    }
    Ok(fd)
}

/// Maps shared memory
unsafe fn mmap_wrapper(fd: c_int, size: usize) -> Result<*mut SharedData> {
    libc::ftruncate(fd, size as i64);
    
    let ptr = libc::mmap(
        ptr::null_mut(),
        size,
        PROT_READ | PROT_WRITE,
        MAP_SHARED,
        fd,
        0,
    );
    
    if ptr == libc::MAP_FAILED {
        anyhow::bail!("mmap failed: {}", std::io::Error::last_os_error());
    }
    
    Ok(ptr as *mut SharedData)
}

fn main() -> Result<()> {
    // Initialize log4rs from config file
    log4rs::init_file("log4rs.yaml", Default::default())
        .context("Failed to initialize log4rs")?;
    
    info!("=== Request Reader Starting ===");
    info!("Waiting for shared memory: {}", SHM_NAME);
    
    // Wait for shared memory to be available
    let fd = unsafe {
        loop {
            match shm_open_wrapper(SHM_NAME, O_RDWR, 0o600) {
                Ok(fd) => {
                    info!("Shared memory opened successfully");
                    break fd;
                },
                Err(_) => {
                    debug!("Shared memory not yet available, retrying...");
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }
            }
        }
    };
    
    let data_ptr = unsafe { mmap_wrapper(fd, shared_data_size())? };
    let data = unsafe { &mut *data_ptr };
    
    info!("Starting read loop...");
    
    loop {
        unsafe {
            // Wait for data to be available
            data.wait_read();
            
            let seq = data.get_sequence();
            info!("Data sequence: {}", seq);
            
            // Extract DC time from first frame
            if DATA_LENGTH >= 16 {
                let dc_time = u64::from_le_bytes(
                    data.data[8..16].try_into().unwrap()
                );
                
                let time_str = dc_time_to_datetime(dc_time);
                info!("Current local time and date: {}", time_str);
                
                let milliseconds = (dc_time % 1000000) / 1000;
                debug!("Milliseconds: {}", milliseconds);
            }
            
            // Signal that we're done reading
            data.post_write();
        }
    }
}
