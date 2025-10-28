use anyhow::{Context, Result};
use libc::{c_int, c_void, O_CREAT, O_RDWR, PROT_READ, PROT_WRITE, MAP_SHARED};
use log::{info, warn, error, debug};
use std::ffi::CString;
use std::ptr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::sleep;

mod protocol;
mod timestamp;

use protocol::*;
use timestamp::*;

struct ServerState {
    data_ready: bool,
    pack_cnt: u32,
    ptr_read: Vec<u8>,
    ptr_write: Vec<u8>,
}

impl ServerState {
    fn new() -> Self {
        Self {
            data_ready: false,
            pack_cnt: 0,
            ptr_read: vec![0u8; DATA_LENGTH],
            ptr_write: vec![0u8; DATA_LENGTH],
        }
    }
}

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

/// Unlinks shared memory
unsafe fn shm_unlink_wrapper(name: &str) {
    let c_name = CString::new(name).unwrap();
    libc::shm_unlink(c_name.as_ptr());
}

async fn shared_memory_writer_thread(state: Arc<Mutex<ServerState>>) -> Result<()> {
    info!(target: "mux3::shm", "Shared memory writer thread started");
    
    // Open shared memory
    let fd = unsafe {
        loop {
            match shm_open_wrapper(SHM_NAME, O_RDWR | O_CREAT, 0o600) {
                Ok(fd) => {
                    info!(target: "mux3::shm", "Shared memory opened successfully, fd={}", fd);
                    break fd;
                },
                Err(e) => {
                    debug!(target: "mux3::shm", "Waiting for shared memory: {}", e);
                    sleep(Duration::from_millis(500)).await;
                    continue;
                }
            }
        }
    };
    
    let data_ptr = unsafe { mmap_wrapper(fd, shared_data_size())? };
    let data = unsafe { &mut *data_ptr };
    
    unsafe {
        data.init();
    }
    
    let mut shm_j = 0;
    
    loop {
        sleep(Duration::from_millis(500)).await;
        
        let mut should_write = false;
        let mut temp_buf = vec![0u8; DATA_LENGTH];
        {
            let mut state = state.lock().unwrap();
            if state.data_ready {
                state.data_ready = false;
                temp_buf.copy_from_slice(&state.ptr_read);
                should_write = true;
            }
        }
        if should_write {
            {
                let mut state = state.lock().unwrap();
                state.ptr_write.copy_from_slice(&temp_buf);
            }
            unsafe {
                data.wait_write();
                let mut local_buf = vec![0u8; DATA_LENGTH];
                {
                    let state = state.lock().unwrap();
                    local_buf.copy_from_slice(&state.ptr_write);
                }
                data.data[..DATA_LENGTH].copy_from_slice(&local_buf);
                let seq = data.get_sequence() + 1;
                data.set_sequence(seq);
                data.post_read();
                info!(target: "mux3::shm", "SHM sequence: {}, cycle completed", seq);
            }
            
            // Print SHM DC times for first 10 cycles
            if shm_j <= 10 {
                debug!(target: "mux3::shm", "SHM cycle: {}", shm_j);
                for i in 0..std::cmp::min(5, 500) {  // Log first 5 frames instead of all 500
                    let offset = 8 + i * 60200;
                    if offset + 8 <= DATA_LENGTH {
                        let dc_time = u64::from_le_bytes(
                            data.data[offset..offset + 8].try_into().unwrap()
                        );
                        debug!(target: "mux3::shm", "Frame {} SHM DCtime: {} nanoseconds", i, dc_time);
                    }
                }
            }
            
            shm_j += 1;
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize log4rs from config file
    log4rs::init_file("log4rs.yaml", Default::default())
        .context("Failed to initialize log4rs")?;
    
    info!("=== MUX3 Server Starting ===");
    info!("Version: V2023_0716_server_42_14_rust");
    info!("Server port: {}", SERVER_PORT);
    
    let state = Arc::new(Mutex::new(ServerState::new()));
    
    // Spawn shared memory writer thread
    let state_clone = Arc::clone(&state);
    tokio::spawn(async move {
        if let Err(e) = shared_memory_writer_thread(state_clone).await {
            error!(target: "mux3::shm", "Shared memory writer error: {}", e);
        }
    });
    
    // Create UDP socket
    let socket = UdpSocket::bind(format!("0.0.0.0:{}", SERVER_PORT)).await?;
    info!("UDP socket bound successfully on 0.0.0.0:{}", SERVER_PORT);
    
    // Set socket buffer size
    let sock_fd = std::os::unix::io::AsRawFd::as_raw_fd(&socket);
    unsafe {
        let bufsize: c_int = 1024 * 1024;
        let result = libc::setsockopt(
            sock_fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            &bufsize as *const _ as *const c_void,
            std::mem::size_of::<c_int>() as u32,
        );
        if result == -1 {
            warn!("Failed to set socket buffer size");
        } else {
            info!("Socket receive buffer set to {} bytes", bufsize);
        }
    }
    
    let mut buffer = vec![0u8; 600000];
    let mut first_pack = true;
    let mut packnum: u64 = 0;
    let mut missed_pack = [0u64; 2];
    let mut received_pack = [0u64; 2];
    let mut index_missed = 0usize;
    let mut first_missing = true;
    
    // Time synchronization variables
    let mut print_cycle = 0;
    let mut delt0 = 0i32;
    let mut compare = true;
    let mut dt: i64 = 0;
    
    // DC time deviation tracking
    let mut frame_dc_time_5140 = [0u64; 2];
    let mut i_dc5140 = 0usize;
    let mut frame_adjust_time_5140 = [0u64; 2];
    let mut i_adjust5140 = 0usize;
    
    info!("=== Entering main receive loop ===");
    
    loop {
        let (len, addr) = socket.recv_from(&mut buffer).await?;
        let port = addr.port();
        
        if len == FRAME_LENGTH {
            if port == PORT_NORMAL {
                // Handle normal frame from port 3001
                print_cycle += 1;
                
                // Extract DC time from frame
                let frame_dc_time = u64::from_le_bytes(buffer[8..16].try_into().unwrap());
                
                // Get local DC time
                let local_dc_time = get_current_dc_time();
                
                debug!(target: "mux3::time_sync", "Frame DC time: {} ns, Local DC time: {} ns", 
                       frame_dc_time, local_dc_time);
                
                let delt = (frame_dc_time / 1000000) as i32 - (local_dc_time / 1000000) as i32;
                
                if compare {
                    delt0 = delt;
                    compare = false;
                    info!(target: "mux3::time_sync", "Initial time delta: {} ms", delt0);
                }
                
                if print_cycle == 5000 {
                    info!(target: "mux3::time_sync", 
                          "Time sync report [cycle=5000]: local_dc={} ns, frame_dc={} ns, delt={} ms, delt0={} ms, dT={} ns",
                          local_dc_time, frame_dc_time, delt, delt0, dt);
                    
                    print_cycle = 0;
                    
                    if (delt - delt0).abs() >= 2 {
                        dt = delt as i64 * 1000000;
                        delt0 = delt;
                        warn!(target: "mux3::time_sync", 
                              "Time delta adjusted! New dT={} ns, new delt0={} ms", dt, delt0);
                    }
                    
                    let frame_dc_time_adjusted = (frame_dc_time as i64 - dt) as u64;
                    info!(target: "mux3::time_sync", "Adjusted DC time: {} ns", frame_dc_time_adjusted);
                }
                
                // Extract and log package number
                let middle_calc = u64::from_le_bytes(buffer[0..8].try_into().unwrap());
                debug!(target: "mux3::packets", "Received packet #{} from port {}", middle_calc, port);
                
                // Track DC time deviation
                frame_dc_time_5140[i_dc5140] = frame_dc_time;
                i_dc5140 = (i_dc5140 + 1) % 2;
                
                if !first_pack && (frame_dc_time_5140[0] as i64 - frame_dc_time_5140[1] as i64).abs() != 6000000 {
                    warn!(target: "mux3::dc_deviation",
                          "Frame #{}: DC time deviation != 6ms! prev={} ns, curr={} ns, diff={} ns",
                          middle_calc, frame_dc_time_5140[0], frame_dc_time_5140[1],
                          (frame_dc_time_5140[1] as i64 - frame_dc_time_5140[0] as i64).abs());
                }
                
                if first_pack {
                    packnum = middle_calc;
                    first_pack = false;
                    info!(target: "mux3::packets", "First packet received: #{}", packnum);
                }
                
                // Send acknowledgment if packet numbers differ
                if (packnum as i64 - middle_calc as i64).abs() > 0 {
                    let mut send_buffer = vec![0u8; 16];
                    send_buffer[0..8].copy_from_slice(&packnum.to_le_bytes());
                    send_buffer[8..16].copy_from_slice(&middle_calc.to_le_bytes());
                    
                    if socket.send_to(&send_buffer, addr).await? != 16 {
                        error!(target: "mux3::packets", "Failed to send ACK to MUX");
                    } else {
                        debug!(target: "mux3::packets", "Sent ACK for packet #{} to MUX", middle_calc);
                    }
                }
                
                // Handle missing packets
                if packnum != middle_calc {
                    let time_str = dc_time_to_datetime(frame_dc_time);
                    warn!(target: "mux3::packets",
                          "PACKET LOSS DETECTED: Expected #{}, received #{} (gap: {}), Time: {}",
                          packnum, middle_calc, middle_calc - packnum, time_str);
                    
                    missed_pack[index_missed] = packnum;
                    received_pack[index_missed] = middle_calc;
                    
                    packnum = middle_calc;
                    
                    // Handle 2nd time resend for closely spaced missing packets
                    if !first_missing {
                        let prev_idx = (index_missed + 1) % 2;
                        if (missed_pack[index_missed] as i64 - missed_pack[prev_idx] as i64).abs() < 10 {
                            let mut send_buffer = vec![0u8; 16];
                            send_buffer[0..8].copy_from_slice(&missed_pack[prev_idx].to_le_bytes());
                            send_buffer[8..16].copy_from_slice(&received_pack[prev_idx].to_le_bytes());
                            
                            if socket.send_to(&send_buffer, addr).await? == 16 {
                                info!(target: "mux3::packets", 
                                      "Sent 2nd retry request for packet #{} to MUX", missed_pack[prev_idx]);
                            }
                        }
                    }
                    
                    first_missing = false;
                    index_missed = (index_missed + 1) % 2;
                }
                
                packnum += 1;
                
                // Adjust DC time in buffer
                let frame_dc_time_adjusted = (frame_dc_time as i64 - dt) as u64;
                buffer[8..16].copy_from_slice(&frame_dc_time_adjusted.to_le_bytes());
                debug!(target: "mux3::time_sync", "DC time adjusted for SHM: {} ns", frame_dc_time_adjusted);
                
                // Track adjusted DC time deviation
                frame_adjust_time_5140[i_adjust5140] = frame_dc_time_adjusted;
                i_adjust5140 = (i_adjust5140 + 1) % 2;
                
                if !first_pack && (frame_adjust_time_5140[0] as i64 - frame_adjust_time_5140[1] as i64).abs() != 6000000 {
                    warn!(target: "mux3::dc_deviation",
                          "SHM write: Frame #{} adjusted DC time deviation != 6ms! prev={} ns, curr={} ns, diff={} ns",
                          middle_calc, frame_adjust_time_5140[0], frame_adjust_time_5140[1],
                          (frame_adjust_time_5140[1] as i64 - frame_adjust_time_5140[0] as i64).abs());
                }
                
                // Copy frame to shared memory buffer
                let mut state = state.lock().unwrap();
                let offset = state.pack_cnt as usize * FRAME_LENGTH;
                if offset + FRAME_LENGTH <= DATA_LENGTH {
                    state.ptr_read[offset..offset + FRAME_LENGTH]
                        .copy_from_slice(&buffer[..FRAME_LENGTH]);
                }
                
                state.pack_cnt += 1;
                
                if state.pack_cnt == MAX as u32 {
                    state.pack_cnt = 0;
                    state.data_ready = true;
                    info!(target: "mux3::shm", "Buffer full ({} frames), ready to write to SHM", MAX);
                }
                
            } else if port == PORT_RESEND {
                // Handle resent frame from port 3002
                let middle_calc = u64::from_le_bytes(buffer[0..8].try_into().unwrap());
                info!(target: "mux3::packets", "Received RESENT packet #{} from MUX", middle_calc);
                
                // Also copy resent frame to buffer
                let mut state = state.lock().unwrap();
                let offset = state.pack_cnt as usize * FRAME_LENGTH;
                if offset + FRAME_LENGTH <= DATA_LENGTH {
                    state.ptr_read[offset..offset + FRAME_LENGTH]
                        .copy_from_slice(&buffer[..FRAME_LENGTH]);
                }
                
                state.pack_cnt += 1;
                
                if state.pack_cnt == MAX as u32 {
                    state.pack_cnt = 0;
                    state.data_ready = true;
                    info!(target: "mux3::shm", "Buffer full ({} frames), ready to write to SHM", MAX);
                }
            }
        }
    }
}


