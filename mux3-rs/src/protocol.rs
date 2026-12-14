//! Wire protocol and shared-memory layout — mirror of `Protocol.h`.
//!
//! The MUX3 server receives 60 200-byte UDP frames from the mux/TwinCAT side.
//! Each frame starts with two little-endian `u64` values:
//! `[0..8]`  frame number,
//! `[8..16]` TwinCAT DC time in nanoseconds.
//!
//! The server buffers [`MAX`] frames (3 seconds of data, ~30 MB) and publishes
//! them through POSIX shared memory using two process-shared semaphores.

/// Frames buffered before a batch is published: 500 × 6 ms = 3 s of data.
pub const MAX: usize = 500;

/// UDP payload size of one TwinCAT data frame (`FrameLength` in C).
pub const FRAME_LENGTH: usize = 60_200;

/// Total buffered data: 500 × 60200 = 30 100 000 bytes ≈ 30 MB.
pub const DATA_LENGTH: usize = MAX * FRAME_LENGTH;

/// POSIX shared-memory object used to hand batches to consumer processes.
pub const SHM_NAME: &str = "/shmem-MUX_3";

// Offsets replicating the packed C layout of `struct Data`:
//     struct Data { sem_t sem_read; sem_t sem_write; uint64_t sequence;
//                   char data[DataLength]; } __attribute__((packed));
// `packed` means no padding: the sequence counter sits directly behind the two
// semaphores and the payload directly behind the counter. We use raw offsets
// into the mapping instead of a packed Rust struct so every field access is
// explicit about alignment.
pub const SEM_READ_OFFSET: usize = 0;
pub const SEM_WRITE_OFFSET: usize = SEM_READ_OFFSET + std::mem::size_of::<libc::sem_t>();
pub const SEQUENCE_OFFSET: usize = SEM_WRITE_OFFSET + std::mem::size_of::<libc::sem_t>();
pub const DATA_OFFSET: usize = SEQUENCE_OFFSET + std::mem::size_of::<u64>();

/// Total size of the shared-memory object (`SIZE` in C).
pub const SHM_SIZE: usize = DATA_OFFSET + DATA_LENGTH;

// ---------------------------------------------------------------------------
// Frame accessors
// ---------------------------------------------------------------------------

/// Frame counter position inside a frame (`[0..8]`, u64 LE).
pub const FRAME_NO_OFFSET: usize = 0;
/// TwinCAT DC timestamp position inside a frame (`[8..16]`, u64 LE).
pub const FRAME_DC_OFFSET: usize = 8;
/// Nominal spacing between consecutive frames (6 ms in nanoseconds).
pub const FRAME_DC_STEP_NS: u64 = 6_000_000;

/// Length of a retransmit request: `[u64 wanted, u64 received]`.
pub const REPLY_LEN: usize = 16;

#[inline]
pub fn frame_no(frame: &[u8]) -> u64 {
    u64::from_le_bytes(frame[FRAME_NO_OFFSET..FRAME_NO_OFFSET + 8].try_into().unwrap())
}

#[inline]
pub fn frame_dc(frame: &[u8]) -> u64 {
    u64::from_le_bytes(frame[FRAME_DC_OFFSET..FRAME_DC_OFFSET + 8].try_into().unwrap())
}

#[inline]
pub fn put_frame_dc(frame: &mut [u8], dc: u64) {
    frame[FRAME_DC_OFFSET..FRAME_DC_OFFSET + 8].copy_from_slice(&dc.to_le_bytes());
}

/// Build the 16-byte retransmit request `[wanted, received]`.
#[inline]
pub fn make_reply(wanted: u64, received: u64) -> [u8; REPLY_LEN] {
    let mut reply = [0u8; REPLY_LEN];
    reply[0..8].copy_from_slice(&wanted.to_le_bytes());
    reply[8..16].copy_from_slice(&received.to_le_bytes());
    reply
}

/// Decode a retransmit request into `(wanted, received)`.
#[inline]
pub fn reply_parts(reply: &[u8; REPLY_LEN]) -> (u64, u64) {
    (
        u64::from_le_bytes(reply[0..8].try_into().unwrap()),
        u64::from_le_bytes(reply[8..16].try_into().unwrap()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_layout_is_the_packed_c_struct() {
        // struct Data { sem_t sem_read; sem_t sem_write; uint64_t sequence;
        //               char data[DataLength]; }  __attribute__((packed));
        assert_eq!(SEM_READ_OFFSET, 0);
        assert_eq!(SEM_WRITE_OFFSET, std::mem::size_of::<libc::sem_t>());
        assert_eq!(SEQUENCE_OFFSET, 2 * std::mem::size_of::<libc::sem_t>());
        assert_eq!(DATA_OFFSET, SEQUENCE_OFFSET + 8);
        assert_eq!(MAX * FRAME_LENGTH, 30_100_000);
        assert_eq!(DATA_LENGTH, MAX * FRAME_LENGTH);
        assert_eq!(SHM_SIZE, DATA_OFFSET + DATA_LENGTH);
    }

    #[test]
    fn frame_fields_round_trip_little_endian() {
        let mut frame = [0u8; FRAME_LENGTH];
        put_frame_dc(&mut frame, 0x0807_0605_0403_0201);
        assert_eq!(&frame[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(frame_dc(&frame), 0x0807_0605_0403_0201);
        assert_eq!(frame_no(&frame), 0);
    }

    #[test]
    fn reply_is_wanted_then_received() {
        let reply = make_reply(0x11, 0x22);
        assert_eq!(&reply[..8], &0x11u64.to_le_bytes());
        assert_eq!(&reply[8..], &0x22u64.to_le_bytes());
        assert_eq!(reply_parts(&reply), (0x11, 0x22));
    }
}
