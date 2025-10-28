# Log Analysis Guide

## Quick Start - Checking for Issues

### 1. Check for Packet Loss
```bash
# View all packet loss events
grep "PACKET LOSS DETECTED" /home/super/mux3_packets.log

# Count total packet losses
grep -c "PACKET LOSS DETECTED" /home/super/mux3_packets.log

# View packet loss with context
grep -A 3 "PACKET LOSS" /home/super/mux3_unified.log
```

### 2. Check Time Synchronization
```bash
# View time sync reports (every 5000 cycles)
grep "Time sync report" /home/super/mux3_time_sync.log

# Check for time delta adjustments
grep "Time delta adjusted" /home/super/mux3_time_sync.log

# View last 20 time sync events
tail -20 /home/super/mux3_time_sync.log
```

### 3. Check DC Time Deviations
```bash
# View all DC time deviations (should be 6ms between frames)
cat /home/super/mux3_dc_deviation.log

# Count deviations
wc -l /home/super/mux3_dc_deviation.log
```

### 4. Monitor Real-time
```bash
# Watch all events in real-time
tail -f /home/super/mux3_unified.log

# Watch only packet events
tail -f /home/super/mux3_packets.log

# Watch only warnings/errors
tail -f /home/super/mux3_unified.log | grep -E "WARN|ERROR"
```

## Common Issues and Solutions

### Issue 1: Packet Loss

**Symptoms:**
```
PACKET LOSS DETECTED: Expected #1234, received #1240 (gap: 6)
```

**Where to look:**
- `mux3_packets.log` - See all packet loss events
- `mux3_unified.log` - Full context with timestamps

**Analysis:**
```bash
# Extract packet loss gaps
grep "PACKET LOSS" /home/super/mux3_packets.log | \
  grep -oP 'gap: \K\d+' | \
  awk '{sum+=$1; count++} END {print "Total losses:", sum, "Events:", count, "Avg gap:", sum/count}'
```

### Issue 2: Time Synchronization Problems

**Symptoms:**
```
Time delta adjusted! New dT=5000000 ns, new delt0=5 ms
```

**Where to look:**
- `mux3_time_sync.log` - All time sync events
- Check if `delt0` changes frequently

**Analysis:**
```bash
# Track time delta changes over time
grep "dT=" /home/super/mux3_time_sync.log | \
  grep -oP 'dT=\K-?\d+' | \
  awk '{print NR, $1}' > time_deltas.txt

# Plot or analyze time_deltas.txt
```

### Issue 3: DC Time Deviations

**Symptoms:**
```
Frame #5678: DC time deviation != 6ms! prev=123456000 ns, curr=123468000 ns, diff=12000000 ns
```

**Where to look:**
- `mux3_dc_deviation.log` - All deviation events
- Should see very few entries (ideally none)

**Analysis:**
```bash
# Check if deviations are systemic or sporadic
awk '/diff=/{print $NF}' /home/super/mux3_dc_deviation.log | \
  grep -oP '\d+' | \
  awk '{sum+=$1; count++; print "Deviation:", $1/1000000, "ms"} END {print "Average:", sum/(count*1000000), "ms"}'
```

## Log Rotation

Logs automatically rotate when reaching size limits:
- `mux3_unified.log` → `mux3_unified.log.1` → `mux3_unified.log.2` ... (keeps 5)
- Other logs keep 3 backups

View old rotated logs:
```bash
# List all log versions
ls -lh /home/super/mux3_*.log*

# View older rotated log
cat /home/super/mux3_packets.log.1
```

## Performance Monitoring

### Check System Health
```bash
# Count events per minute (approximate)
wc -l /home/super/mux3_unified.log

# Check log file sizes
du -h /home/super/mux3_*.log

# Monitor shared memory operations
grep "SHM sequence" /home/super/mux3_shm.log | tail -20
```

### Filter by Log Level
```bash
# Only errors
grep "\[ERROR\]" /home/super/mux3_unified.log

# Only warnings and errors
grep -E "\[(WARN|ERROR)\]" /home/super/mux3_unified.log

# Info and above (exclude debug)
grep -v "\[DEBUG\]" /home/super/mux3_unified.log
```

## Debugging Workflow

1. **Start with unified log** - Get overall picture
   ```bash
   tail -100 /home/super/mux3_unified.log
   ```

2. **Identify problem category** - Look for WARN/ERROR
   ```bash
   grep -E "\[(WARN|ERROR)\]" /home/super/mux3_unified.log | tail -20
   ```

3. **Deep dive into specific log** - Use category-specific file
   ```bash
   # If packet issues
   tail -50 /home/super/mux3_packets.log
   
   # If time sync issues
   tail -50 /home/super/mux3_time_sync.log
   ```

4. **Correlate events** - Use timestamps across logs
   ```bash
   # All events around a specific time
   grep "2025-10-28 14:30:" /home/super/mux3_unified.log
   ```

## Adjusting Log Levels

Edit `log4rs.yaml` to change verbosity:

```yaml
# More verbose (for debugging)
loggers:
  mux3::packets:
    level: debug  # Change from info to debug

# Less verbose (for production)
loggers:
  mux3::packets:
    level: warn   # Only warnings and errors
```

After editing, restart the server for changes to take effect.
