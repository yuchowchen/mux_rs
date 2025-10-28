# MUX RS - Rust UDP Server with Shared Memory

This is a Rust port of the C-based UDP multiplexer server with POSIX shared memory support.

## Features

- UDP server listening on port 31000
- POSIX shared memory for inter-process communication
- Time synchronization between TwinCAT DC time and Linux system time
- Packet loss detection and retry mechanism
- **Structured logging with log4rs** - centralized logging with different targets
- Multi-threaded design using Tokio async runtime

## Logging

The application uses **log4rs** for structured, categorized logging. All logs are written to:

### Main Log File
- **`/home/super/mux3_unified.log`** - All events from all categories (100MB rolling)

### Specialized Log Files
- **`/home/super/mux3_packets.log`** - Packet events (received, missing, resent)
- **`/home/super/mux3_time_sync.log`** - Time synchronization events
- **`/home/super/mux3_dc_deviation.log`** - DC time deviation warnings
- **`/home/super/mux3_shm.log`** - Shared memory operations

All log files automatically rotate when reaching their size limit (50-100MB).

### Log Categories

The logging is organized by target:
- `mux3::packets` - Packet handling (reception, loss, retries)
- `mux3::time_sync` - Time synchronization between TwinCAT and Linux
- `mux3::dc_deviation` - DC time deviations from expected 6ms intervals
- `mux3::shm` - Shared memory operations and buffer management

### Configuration

Edit `log4rs.yaml` to customize:
- Log levels (trace, debug, info, warn, error)
- File paths
- Rotation sizes
- Number of backup files
- Log format patterns

## Architecture

The project consists of:

1. **mux3_server** - Main UDP server that:
   - Receives UDP frames on port 31000
   - Handles frames from port 3001 (normal) and 3002 (resend)
   - Manages time synchronization
   - Writes data to POSIX shared memory
   - Logs packet loss and time deviations

2. **request_reader** - Client that reads from shared memory:
   - Reads data written by the server
   - Displays sequence numbers and timestamps
   - Demonstrates shared memory synchronization

## Building

```bash
cargo build --release
```

## Running

Start the UDP server:
```bash
cargo run --bin mux3_server
```

In another terminal, start the request reader:
```bash
cargo run --bin request_reader
```

**Note:** The `log4rs.yaml` configuration file must be in the same directory where you run the binaries.

For production deployment:
```bash
# Build release binaries
cargo build --release

# Copy config file to deployment directory
cp log4rs.yaml /path/to/deployment/

# Run from deployment directory
cd /path/to/deployment/
./target/release/mux3_server
```

## Configuration

Key constants (defined in `src/protocol.rs`):
- `MAX`: 500 frames per cycle (3 seconds at 6ms/frame)
- `FRAME_LENGTH`: 60200 bytes per frame
- `DATA_LENGTH`: 30100000 bytes total (500 frames)
- `SERVER_PORT`: 31000 (UDP listening port)
- `PORT_NORMAL`: 3001 (normal frame source)
- `PORT_RESEND`: 3002 (resend frame source)

## Log Files

**IMPORTANT:** The C version created multiple separate log files. This Rust version uses **log4rs** for better log management:

### New Unified Logging Structure:
- **`mux3_unified.log`** - ALL events (replaces `mux_3.log` and `mux3.log`)
- **`mux3_packets.log`** - Packet handling only
- **`mux3_time_sync.log`** - Time sync events (replaces `mux3_time_compare.log`)
- **`mux3_dc_deviation.log`** - DC time deviations (replaces `mux3_dc.log`)
- **`mux3_shm.log`** - Shared memory operations

### Benefits:
- **Better organization**: Events categorized by type
- **Automatic rotation**: No need for manual file size checks
- **Single source of truth**: `mux3_unified.log` has everything
- **Easier debugging**: Use category-specific logs for targeted analysis
- **Configurable**: Change log levels and formats via `log4rs.yaml`

All logs are stored in `/home/super/` (same location as C version).

## Differences from C Version

1. **Memory Safety**: Uses Rust's ownership system with careful unsafe blocks for FFI
2. **Async I/O**: Uses Tokio for non-blocking UDP operations
3. **Error Handling**: Uses Result types and proper error propagation
4. **Type Safety**: Strong typing prevents many common C bugs
5. **Modern Dependencies**: Uses established Rust crates for networking and time handling
6. **Structured Logging**: log4rs provides categorized, rotating logs with automatic management
   - Single unified log for all events
   - Category-specific logs for targeted debugging
   - Automatic log rotation (no manual file size checks)
   - Configurable via YAML without code changes

## Requirements

- Linux (uses POSIX shared memory)
- Rust 1.70 or later
- Read/write access to `/home/super/` for log files
- Root or appropriate permissions for shared memory operations

## Technical Notes

- DC Time: Nanoseconds since 2000-01-01 with 8-hour offset adjustment
- Frame Rate: 6ms per frame (166.67 Hz)
- Buffer Management: Double-buffering for lock-free reads
- Semaphore Synchronization: POSIX semaphores for shared memory access
