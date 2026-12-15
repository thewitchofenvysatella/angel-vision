use crate::models::PerfTelemetrySnapshot;
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_HISTORY_SAMPLES: usize = 45;

#[derive(Debug, Clone)]
struct UdpPeerStats {
    port: u16,
    packets: u64,
    bytes: u64,
    last_seen: Instant,
}

struct TelemetryShared {
    region: Option<String>,
    dxgi_timestamps: VecDeque<i64>, // 100ns FILETIME ticks from EventHeader.TimeStamp
    last_dxgi_wall: Option<Instant>,
    udp_peers: HashMap<Ipv4Addr, UdpPeerStats>,
    udp_bytes_window: VecDeque<(Instant, u64)>,
    etw_active: bool,
    etw_error: Option<String>,
    latest: PerfTelemetrySnapshot,
}

impl Default for TelemetryShared {
    fn default() -> Self {
        Self {
            region: None,
            dxgi_timestamps: VecDeque::with_capacity(512),
            last_dxgi_wall: None,
            udp_peers: HashMap::new(),
            udp_bytes_window: VecDeque::with_capacity(512),
            etw_active: false,
            etw_error: None,
            latest: PerfTelemetrySnapshot {
                fps_status: "Initializing telemetry...".to_string(),
                ping_source: "Waiting for network probe...".to_string(),
                ..Default::default()
            },
        }
    }
}

pub struct TelemetryMonitor {
    stop_flag: Arc<AtomicBool>,
    target_pid: Arc<AtomicU32>,
    shared: Arc<Mutex<TelemetryShared>>,
    etw_thread: Option<JoinHandle<()>>,
    probe_thread: Option<JoinHandle<()>>,
}

impl TelemetryMonitor {
    pub fn start() -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let target_pid = Arc::new(AtomicU32::new(0));
        let shared = Arc::new(Mutex::new(TelemetryShared::default()));

        let etw_thread = {
            let stop = stop_flag.clone();
            let pid = target_pid.clone();
            let sh = shared.clone();
            thread::Builder::new()
                .name("angel-vision-etw".to_string())
                .spawn(move || run_etw_worker(stop, pid, sh))
                .ok()
        };

        let probe_thread = {
            let stop = stop_flag.clone();
            let pid = target_pid.clone();
            let sh = shared.clone();
            thread::Builder::new()
                .name("angel-vision-probe".to_string())
                .spawn(move || run_probe_worker(stop, pid, sh))
                .ok()
        };

        Self {
            stop_flag,
            target_pid,
            shared,
            etw_thread,
            probe_thread,
        }
    }

    pub fn disabled() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(true)),
            target_pid: Arc::new(AtomicU32::new(0)),
            shared: Arc::new(Mutex::new(TelemetryShared::default())),
            etw_thread: None,
            probe_thread: None,
        }
    }

    pub fn update_context(&self, vrchat_pid: Option<u32>, region: Option<&str>) {
        let next_pid = vrchat_pid.unwrap_or(0);
        let prev_pid = self.target_pid.swap(next_pid, Ordering::Relaxed);
        let mut guard = self.shared.lock().unwrap();
        if prev_pid != next_pid {
            guard.dxgi_timestamps.clear();
            guard.udp_peers.clear();
            guard.udp_bytes_window.clear();
        }
        guard.region = region
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
    }

    pub fn snapshot(&self) -> PerfTelemetrySnapshot {
        self.shared.lock().unwrap().latest.clone()
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        imp::stop_etw_session();
        if let Some(h) = self.etw_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.probe_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for TelemetryMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn photon_region_host(region: Option<&str>) -> (&'static str, &'static str) {
    match region.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "us" | "use" | "usw" | "us-east" | "us-west" => ("ns-us.photonengine.io", "US"),
        "eu" | "euw" | "europe" => ("ns-eu.photonengine.io", "EU"),
        "jp" | "japan" | "asia" => ("ns-jp.photonengine.io", "JP"),
        _ => ("ns.photonengine.io", "Global"),
    }
}

pub fn is_public_game_udp_peer(ip: Ipv4Addr, port: u16) -> bool {
    if port == 0 || port == 53 || port == 67 || port == 68 || port == 123 || port == 1900 || port == 5353 {
        return false;
    }
    if ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return false;
    }
    // Filter RFC 6598 CGNAT / reserved test blocks
    let o = ip.octets();
    if o[0] == 100 && (o[1] & 0xC0) == 0x40 {
        return false;
    }
    true
}

/// Computes `(fps, frame_time_ms, one_pct_low_fps)` from ordered 100ns ETW `Present_Start` timestamps.
pub fn compute_dxgi_fps_metrics(timestamps_100ns: &VecDeque<i64>) -> (Option<f32>, Option<f32>, Option<f32>) {
    if timestamps_100ns.len() < 2 {
        return (None, None, None);
    }
    let newest = *timestamps_100ns.back().unwrap();
    let one_sec_ago = newest - 10_000_000; // 1.0s in 100ns ticks
    let two_sec_ago = newest - 20_000_000;

    let mut recent_1s: Vec<i64> = Vec::with_capacity(180);
    let mut intervals_ms: Vec<f32> = Vec::with_capacity(240);
    let mut prev_2s: Option<i64> = None;

    for &ts in timestamps_100ns.iter() {
        if ts >= two_sec_ago {
            if let Some(p) = prev_2s {
                let dt_ms = (ts - p) as f32 / 10_000.0;
                if dt_ms > 0.05 && dt_ms < 500.0 {
                    intervals_ms.push(dt_ms);
                }
            }
            prev_2s = Some(ts);
        }
        if ts >= one_sec_ago {
            recent_1s.push(ts);
        }
    }

    if recent_1s.len() < 2 {
        return (None, None, None);
    }

    let span_sec = (recent_1s.last().unwrap() - recent_1s.first().unwrap()) as f64 / 10_000_000.0;
    if span_sec <= 0.05 {
        return (None, None, None);
    }
    let fps = ((recent_1s.len() - 1) as f64 / span_sec).clamp(1.0, 1000.0) as f32;
    let ft_ms = (1000.0 / fps).clamp(0.1, 1000.0);

    let low_1pct = if intervals_ms.len() >= 10 {
        intervals_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let idx = ((intervals_ms.len() as f32 * 0.99).ceil() as usize)
            .saturating_sub(1)
            .min(intervals_ms.len() - 1);
        let p99_ms = intervals_ms[idx].max(0.5);
        Some((1000.0 / p99_ms).clamp(1.0, fps))
    } else {
        None
    };

    (Some(fps), Some(ft_ms), low_1pct)
}

fn push_hist(buf: &mut Vec<f32>, val: f32) {
    if !val.is_finite() {
        return;
    }
    buf.push(val);
    if buf.len() > MAX_HISTORY_SAMPLES {
        let excess = buf.len() - MAX_HISTORY_SAMPLES;
        buf.drain(0..excess);
    }
}

fn compute_jitter_ms(recent: &[f32]) -> Option<u32> {
    if recent.len() < 2 {
        return None;
    }
    let tail = &recent[recent.len().saturating_sub(8)..];
    let mut diffs = 0.0f32;
    for w in tail.windows(2) {
        diffs += (w[1] - w[0]).abs();
    }
    Some((diffs / (tail.len() - 1) as f32).round() as u32)
}

fn resolve_ipv4(host: &str) -> Option<Ipv4Addr> {
    let Ok(addrs) = (host, 443).to_socket_addrs() else {
        return None;
    };
    for sa in addrs {
        if let std::net::IpAddr::V4(v4) = sa.ip() {
            return Some(v4);
        }
    }
    None
}

fn run_probe_worker(
    stop: Arc<AtomicBool>,
    target_pid: Arc<AtomicU32>,
    shared: Arc<Mutex<TelemetryShared>>,
) {
    let mut cached_region_host: Option<(&'static str, Ipv4Addr)> = None;
    let mut cached_api_ip: Option<Ipv4Addr> = None;
    let mut last_api_probe = Instant::now() - Duration::from_secs(30);
    let mut last_region_probe = Instant::now() - Duration::from_secs(30);
    let mut fps_history: Vec<f32> = Vec::with_capacity(MAX_HISTORY_SAMPLES);
    let mut ping_history: Vec<f32> = Vec::with_capacity(MAX_HISTORY_SAMPLES);
    let mut last_region_ms: Option<u32> = None;
    let mut last_api_ms: Option<u32> = None;

    while !stop.load(Ordering::Relaxed) {
        let pid = target_pid.load(Ordering::Relaxed);
        let now = Instant::now();

        let (region, best_peer_opt, udp_kbps, fps_opt, ft_opt, low1_opt, etw_ok, etw_err) = {
            let mut g = shared.lock().unwrap();
            let stale_dxgi = g
                .last_dxgi_wall
                .map(|t| now.duration_since(t) > Duration::from_secs(3))
                .unwrap_or(true);
            if stale_dxgi {
                g.dxgi_timestamps.clear();
            } else if let Some(&newest) = g.dxgi_timestamps.back() {
                let cutoff = newest - 30_000_000;
                while g.dxgi_timestamps.front().map(|&t| t < cutoff).unwrap_or(false) {
                    g.dxgi_timestamps.pop_front();
                }
            }
            let (fps, ft, low1) = compute_dxgi_fps_metrics(&g.dxgi_timestamps);
            g.udp_peers.retain(|_, st| now.duration_since(st.last_seen) <= Duration::from_secs(8));
            g.udp_bytes_window
                .retain(|(t, _)| now.duration_since(*t) <= Duration::from_secs(3));
            let total_bytes: u64 = g.udp_bytes_window.iter().map(|(_, b)| *b).sum();
            let kbps = (total_bytes as f32 / 3.0) / 1024.0;

            let best_peer = g
                .udp_peers
                .iter()
                .max_by_key(|(_, st)| {
                    let port_bonus = if matches!(st.port, 5055 | 5056 | 27000..=27100) {
                        10_000_000u64
                    } else {
                        0
                    };
                    port_bonus + st.bytes + st.packets * 64
                })
                .map(|(&ip, st)| (ip, st.port));

            (
                g.region.clone(),
                best_peer,
                kbps,
                fps,
                ft,
                low1,
                g.etw_active,
                g.etw_error.clone(),
            )
        };

        // Ping active Photon UDP peer (if VRChat is running and transmitting UDP)
        let mut udp_icmp_ms: Option<u32> = None;
        let mut udp_icmp_blocked = false;
        let udp_peer_label = best_peer_opt.map(|(ip, port)| format!("{}:{}", ip, port));
        if pid != 0 {
            if let Some((ip, _)) = best_peer_opt {
                match icmp_ping_ipv4(ip, 750) {
                    Some(ms) => udp_icmp_ms = Some(ms),
                    None => udp_icmp_blocked = true,
                }
            }
        }

        // Probe VRChat's selected Photon regional relay (every ~4.5s)
        let (reg_host, reg_label) = photon_region_host(region.as_deref());
        let reg_changed = cached_region_host.map(|(h, _)| h != reg_host).unwrap_or(true);
        if reg_changed || now.duration_since(last_region_probe) >= Duration::from_millis(4500) {
            last_region_probe = now;
            let ip_opt = match cached_region_host {
                Some((h, ip)) if h == reg_host => Some(ip),
                _ => resolve_ipv4(reg_host),
            };
            if let Some(ip) = ip_opt {
                cached_region_host = Some((reg_host, ip));
                if let Some(ms) = icmp_ping_ipv4(ip, 900) {
                    last_region_ms = Some(ms);
                }
            }
        }

        // Probe api.vrchat.cloud baseline RTT (every ~6s)
        if cached_api_ip.is_none() || now.duration_since(last_api_probe) >= Duration::from_secs(6) {
            last_api_probe = now;
            if cached_api_ip.is_none() {
                cached_api_ip = resolve_ipv4("api.vrchat.cloud");
            }
            if let Some(ip) = cached_api_ip {
                if let Some(ms) = icmp_ping_ipv4(ip, 900) {
                    last_api_ms = Some(ms);
                }
            }
        }

        let (ping_ms, ping_source) = if let Some(ms) = udp_icmp_ms {
            (Some(ms), "Instance UDP Server (ICMP)".to_string())
        } else if let Some(ms) = last_region_ms {
            let src = if udp_icmp_blocked {
                format!("Photon {} Relay (Server ICMP Blocked)", reg_label)
            } else if region.is_some() {
                format!("Photon {} Region ({})", reg_label, region.as_deref().unwrap_or(""))
            } else {
                format!("Photon {} Relay", reg_label)
            };
            (Some(ms), src)
        } else if let Some(ms) = last_api_ms {
            (Some(ms), "VRChat API Baseline (ICMP)".to_string())
        } else {
            (None, "Probing network RTT...".to_string())
        };

        if let Some(f) = fps_opt {
            if pid != 0 {
                push_hist(&mut fps_history, f);
            }
        }
        if let Some(pms) = ping_ms {
            push_hist(&mut ping_history, pms as f32);
        }

        let fps_status = if pid == 0 {
            "VRChat not running".to_string()
        } else if let Some(ref err) = etw_err {
            format!("ETW unavailable: {}", err)
        } else if !etw_ok {
            "Starting DXGI ETW listener...".to_string()
        } else if fps_opt.is_some() {
            format!("Live DXGI ETW (PID {})", pid)
        } else {
            format!("Waiting for DXGI frames (PID {})", pid)
        };

        let jitter_ms = compute_jitter_ms(&ping_history);

        {
            let mut g = shared.lock().unwrap();
            g.latest = PerfTelemetrySnapshot {
                vrchat_running: pid != 0,
                vrchat_pid: if pid != 0 { Some(pid) } else { None },
                fps: if pid != 0 { fps_opt } else { None },
                fps_1pct_low: if pid != 0 { low1_opt } else { None },
                frame_time_ms: if pid != 0 { ft_opt } else { None },
                fps_history: fps_history.clone(),
                fps_status,
                etw_active: etw_ok,
                ping_ms,
                jitter_ms,
                ping_source,
                instance_region: region,
                udp_peer_ip: udp_peer_label,
                udp_peer_kbps: udp_kbps,
                udp_icmp_blocked,
                region_ping_ms: last_region_ms,
                vrc_api_ping_ms: last_api_ms,
                ping_history: ping_history.clone(),
            };
        }

        for _ in 0..20 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(windows)]
pub fn icmp_ping_ipv4(ip: Ipv4Addr, timeout_ms: u32) -> Option<u32> {
    imp::icmp_ping_ipv4(ip, timeout_ms)
}

#[cfg(not(windows))]
pub fn icmp_ping_ipv4(_ip: Ipv4Addr, _timeout_ms: u32) -> Option<u32> {
    None
}

#[cfg(windows)]
fn run_etw_worker(stop: Arc<AtomicBool>, target_pid: Arc<AtomicU32>, shared: Arc<Mutex<TelemetryShared>>) {
    imp::run_etw_worker(stop, target_pid, shared);
}

#[cfg(not(windows))]
fn run_etw_worker(_stop: Arc<AtomicBool>, _target_pid: Arc<AtomicU32>, shared: Arc<Mutex<TelemetryShared>>) {
    shared.lock().unwrap().etw_error = Some("Windows ETW only".to_string());
}

#[cfg(windows)]
mod imp {
    use super::*;
    use core::ffi::c_void;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_SUCCESS,
    };
    use windows_sys::Win32::System::Diagnostics::Etw::{
        CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
        TdhGetProperty, CONTROLTRACE_HANDLE, ENABLE_TRACE_PARAMETERS, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
        EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
        EVENT_TRACE_REAL_TIME_MODE, PROCESSTRACE_HANDLE,
        PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROPERTY_DATA_DESCRIPTOR,
        WNODE_FLAG_TRACED_GUID,
    };

    const INVALID_PROCESSTRACE_HANDLE: u64 = u64::MAX;
    const SESSION_NAME: &str = "AngelVisionPerfTrace";
    const DXGI_GUID: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
    const TCPIP_GUID: GUID = GUID::from_u128(0x2F07E2EE_15DB_40F1_90EF_9D7BA282188A);

    #[inline]
    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }
    const DXGI_EVENT_PRESENT_START: u16 = 42;
    const TCPIP_EVENT_UDP_SEND: u16 = 1169;
    const TCPIP_EVENT_UDP_RECV: u16 = 1170;

    struct CallbackCtx {
        stop: Arc<AtomicBool>,
        target_pid: Arc<AtomicU32>,
        shared: Arc<Mutex<TelemetryShared>>,
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn alloc_trace_props() -> Vec<u8> {
        // Reserve space for EVENT_TRACE_PROPERTIES + two 1024-byte UTF-16 strings
        vec![0u8; std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 2048]
    }

    pub fn stop_etw_session() {
        let name_w = wide_nul(SESSION_NAME);
        let mut buf = alloc_trace_props();
        let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        unsafe {
            (*props).Wnode.BufferSize = buf.len() as u32;
            (*props).LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
            let _ = ControlTraceW(
                CONTROLTRACE_HANDLE { Value: 0 },
                name_w.as_ptr(),
                props,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }

    pub fn icmp_ping_ipv4(ip: Ipv4Addr, timeout_ms: u32) -> Option<u32> {
        unsafe {
            let h = IcmpCreateFile();
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return None;
            }
            let payload: [u8; 16] = *b"AngelVisionPing!";
            let mut reply_buf = [0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + 64];
            let dest = u32::from_ne_bytes(ip.octets());
            let cnt = IcmpSendEcho(
                h,
                dest,
                payload.as_ptr() as *const c_void,
                payload.len() as u16,
                std::ptr::null(),
                reply_buf.as_mut_ptr() as *mut c_void,
                reply_buf.len() as u32,
                timeout_ms.max(200),
            );
            let _ = IcmpCloseHandle(h);
            if cnt == 0 {
                return None;
            }
            let rep = &*(reply_buf.as_ptr() as *const ICMP_ECHO_REPLY);
            if rep.Status == IP_SUCCESS {
                Some(rep.RoundTripTime)
            } else {
                None
            }
        }
    }

    unsafe fn tdh_read_bytes(ev: *const EVENT_RECORD, prop_name: &[u16], out: &mut [u8]) -> bool {
        let desc = PROPERTY_DATA_DESCRIPTOR {
            PropertyName: prop_name.as_ptr() as u64,
            ArrayIndex: u32::MAX,
            Reserved: 0,
        };
        TdhGetProperty(
            ev,
            0,
            std::ptr::null(),
            1,
            &desc,
            out.len() as u32,
            out.as_mut_ptr(),
        ) == 0
    }

    fn parse_sockaddr_ipv4_port(buf: &[u8]) -> Option<(Ipv4Addr, u16)> {
        if buf.len() < 8 {
            return None;
        }
        let family = u16::from_le_bytes([buf[0], buf[1]]);
        let port = u16::from_be_bytes([buf[2], buf[3]]);
        if family == 2 {
            // AF_INET
            Some((Ipv4Addr::new(buf[4], buf[5], buf[6], buf[7]), port))
        } else if family == 23 && buf.len() >= 24 {
            // AF_INET6: extract IPv4-mapped ::ffff:a.b.c.d
            if buf[8..18] == [0u8; 10] && buf[18] == 0xff && buf[19] == 0xff {
                Some((Ipv4Addr::new(buf[20], buf[21], buf[22], buf[23]), port))
            } else {
                None
            }
        } else {
            None
        }
    }

    unsafe extern "system" fn buffer_cb(logfile: *mut EVENT_TRACE_LOGFILEW) -> u32 {
        if logfile.is_null() {
            return 0;
        }
        let ctx = (*logfile).Context as *const CallbackCtx;
        if ctx.is_null() {
            return 0;
        }
        if (*ctx).stop.load(Ordering::Relaxed) {
            0
        } else {
            1
        }
    }

    unsafe extern "system" fn event_record_cb(ev_ptr: *mut EVENT_RECORD) {
        if ev_ptr.is_null() {
            return;
        }
        let ev = &*ev_ptr;
        let ctx_ptr = ev.UserContext as *const CallbackCtx;
        if ctx_ptr.is_null() {
            return;
        }
        let ctx = &*ctx_ptr;
        if ctx.stop.load(Ordering::Relaxed) {
            return;
        }

        let target = ctx.target_pid.load(Ordering::Relaxed);
        if target == 0 {
            return;
        }

        if guid_eq(&ev.EventHeader.ProviderId, &DXGI_GUID) {
            if ev.EventHeader.EventDescriptor.Id == DXGI_EVENT_PRESENT_START
                && ev.EventHeader.ProcessId == target
            {
                if let Ok(mut g) = ctx.shared.lock() {
                    g.dxgi_timestamps.push_back(ev.EventHeader.TimeStamp);
                    g.last_dxgi_wall = Some(Instant::now());
                    while g.dxgi_timestamps.len() > 600 {
                        g.dxgi_timestamps.pop_front();
                    }
                }
            }
            return;
        }

        if guid_eq(&ev.EventHeader.ProviderId, &TCPIP_GUID)
            && (ev.EventHeader.EventDescriptor.Id == TCPIP_EVENT_UDP_SEND
                || ev.EventHeader.EventDescriptor.Id == TCPIP_EVENT_UDP_RECV)
        {
            // Fast reject sends from unrelated processes before touching TdhGetProperty
            if ev.EventHeader.EventDescriptor.Id == TCPIP_EVENT_UDP_SEND
                && ev.EventHeader.ProcessId != 0
                && ev.EventHeader.ProcessId != 4
                && ev.EventHeader.ProcessId != target
            {
                return;
            }
            // Sample TCPIP UDP packets at most once every 25ms (250_000 * 100ns ticks) to avoid
            // running TdhGetProperty schema lookups thousands of times per second on system traffic.
            static LAST_UDP_SAMPLE_TICK: std::sync::atomic::AtomicI64 =
                std::sync::atomic::AtomicI64::new(0);
            let ts = ev.EventHeader.TimeStamp;
            let prev = LAST_UDP_SAMPLE_TICK.load(Ordering::Relaxed);
            if ts > prev && ts - prev < 250_000 {
                return;
            }
            LAST_UDP_SAMPLE_TICK.store(ts, Ordering::Relaxed);

            // Fast path: check header PID on sends, or read Pid property via TDH (receives run under PID 4)
            static PROP_PID: &[u16] = &[b'P' as u16, b'i' as u16, b'd' as u16, 0];
            static PROP_ADDR: &[u16] = &[
                b'R' as u16, b'e' as u16, b'm' as u16, b'o' as u16, b't' as u16, b'e' as u16,
                b'S' as u16, b'o' as u16, b'c' as u16, b'k' as u16, b'A' as u16, b'd' as u16,
                b'd' as u16, b'r' as u16, 0,
            ];
            static PROP_BYTES: &[u16] = &[
                b'N' as u16, b'u' as u16, b'm' as u16, b'B' as u16, b'y' as u16, b't' as u16,
                b'e' as u16, b's' as u16, 0,
            ];

            let mut pid_bytes = [0u8; 4];
            let pid = if ev.EventHeader.ProcessId == target {
                target
            } else if tdh_read_bytes(ev_ptr, PROP_PID, &mut pid_bytes) {
                u32::from_le_bytes(pid_bytes)
            } else {
                0
            };
            if pid != target {
                return;
            }

            let mut addr_buf = [0u8; 32];
            if !tdh_read_bytes(ev_ptr, PROP_ADDR, &mut addr_buf) {
                return;
            }
            let Some((ip, port)) = parse_sockaddr_ipv4_port(&addr_buf) else {
                return;
            };
            if !is_public_game_udp_peer(ip, port) {
                return;
            }

            let mut num_bytes_buf = [0u8; 4];
            let bytes = if tdh_read_bytes(ev_ptr, PROP_BYTES, &mut num_bytes_buf) {
                u32::from_le_bytes(num_bytes_buf).max(1) as u64
            } else {
                64
            };
            let now = Instant::now();
            if let Ok(mut g) = ctx.shared.lock() {
                let ent = g.udp_peers.entry(ip).or_insert(UdpPeerStats {
                    port,
                    packets: 0,
                    bytes: 0,
                    last_seen: now,
                });
                ent.port = port;
                ent.packets = ent.packets.saturating_add(1);
                ent.bytes = ent.bytes.saturating_add(bytes);
                ent.last_seen = now;
                g.udp_bytes_window.push_back((now, bytes));
                while g.udp_bytes_window.len() > 800 {
                    g.udp_bytes_window.pop_front();
                }
            }
        }
    }

    pub fn run_etw_worker(
        stop: Arc<AtomicBool>,
        target_pid: Arc<AtomicU32>,
        shared: Arc<Mutex<TelemetryShared>>,
    ) {
        stop_etw_session();

        let name_w = wide_nul(SESSION_NAME);
        let mut buf = alloc_trace_props();
        let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let mut session_handle = CONTROLTRACE_HANDLE { Value: 0 };

        let start_rc = unsafe {
            (*props).Wnode.BufferSize = buf.len() as u32;
            (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*props).Wnode.ClientContext = 2; // SystemTime 100ns ticks
            (*props).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            (*props).FlushTimer = 1;
            (*props).BufferSize = 64;
            (*props).MinimumBuffers = 4;
            (*props).MaximumBuffers = 16;
            (*props).LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
            StartTraceW(&mut session_handle, name_w.as_ptr(), props)
        };

        if start_rc != ERROR_SUCCESS {
            let mut g = shared.lock().unwrap();
            g.etw_active = false;
            g.etw_error = Some(if start_rc == 5 {
                "Access denied (add user to Performance Log Users or run Admin)".to_string()
            } else {
                format!("Win32 error {}", start_rc)
            });
            return;
        }

        let params = ENABLE_TRACE_PARAMETERS {
            Version: 2, // ENABLE_TRACE_PARAMETERS_VERSION_2
            EnableProperty: 0,
            ControlFlags: 0,
            SourceId: GUID::from_u128(0),
            EnableFilterDesc: std::ptr::null_mut(),
            FilterDescCount: 0,
        };

        // Subscribe strictly to DXGI Present_Start (EventID 42, keyword 0x8000000000000002)
        // at level 4 (Information) instead of u64::MAX / verbose to avoid heavy desktop ETW noise.
        let rc_dxgi = unsafe {
            EnableTraceEx2(
                session_handle,
                &DXGI_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                4,
                0x8000_0000_0000_0002,
                0,
                0,
                &params,
            )
        };
        // Only enable UDP Tx/Rx IO keywords on Microsoft-Windows-TCPIP to avoid noisy TCP ACKs
        let rc_tcp = unsafe {
            EnableTraceEx2(
                session_handle,
                &TCPIP_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                4,
                0x0000_0003_0000_0000,
                0,
                0,
                &params,
            )
        };

        if rc_dxgi != ERROR_SUCCESS && rc_tcp != ERROR_SUCCESS {
            stop_etw_session();
            let mut g = shared.lock().unwrap();
            g.etw_active = false;
            g.etw_error = Some(format!("EnableTraceEx2 failed ({}, {})", rc_dxgi, rc_tcp));
            return;
        }

        {
            let mut g = shared.lock().unwrap();
            g.etw_active = true;
            g.etw_error = None;
        }

        let cb_ctx = Box::new(CallbackCtx {
            stop: stop.clone(),
            target_pid,
            shared: shared.clone(),
        });
        let cb_ctx_ptr = Box::into_raw(cb_ctx);

        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        let mut log_name_w = wide_nul(SESSION_NAME);
        logfile.LoggerName = log_name_w.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.BufferCallback = Some(buffer_cb);
        logfile.Anonymous2.EventRecordCallback = Some(event_record_cb);
        logfile.Context = cb_ctx_ptr as *mut c_void;

        let trace_handle: PROCESSTRACE_HANDLE = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value != INVALID_PROCESSTRACE_HANDLE {
            let handles = [trace_handle];
            unsafe {
                let _ = ProcessTrace(handles.as_ptr(), 1, std::ptr::null(), std::ptr::null());
                let _ = CloseTrace(trace_handle);
            }
        }

        stop_etw_session();
        unsafe {
            drop(Box::from_raw(cb_ctx_ptr));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxgi_fps_calculation_is_accurate() {
        let mut q = VecDeque::new();
        // 90 FPS -> 111_111 ticks (11.111 ms) per frame over ~1.1s
        let step = 111_111i64;
        for i in 0..100 {
            q.push_back(1_000_000_000 + i * step);
        }
        let (fps, ft, low1) = compute_dxgi_fps_metrics(&q);
        let f = fps.unwrap();
        assert!((f - 90.0).abs() < 0.5, "got fps {}", f);
        let ms = ft.unwrap();
        assert!((ms - 11.11).abs() < 0.2, "got ft {}", ms);
        assert!(low1.unwrap() > 85.0);
    }

    #[test]
    fn photon_region_and_public_ip_filtering_work() {
        assert_eq!(photon_region_host(Some("use")).0, "ns-us.photonengine.io");
        assert_eq!(photon_region_host(Some("eu")).0, "ns-eu.photonengine.io");
        assert_eq!(photon_region_host(Some("jp")).0, "ns-jp.photonengine.io");
        assert!(!is_public_game_udp_peer(Ipv4Addr::new(127, 0, 0, 1), 5055));
        assert!(!is_public_game_udp_peer(Ipv4Addr::new(10, 0, 0, 1), 5055));
        assert!(!is_public_game_udp_peer(Ipv4Addr::new(216, 120, 180, 20), 53));
        assert!(is_public_game_udp_peer(Ipv4Addr::new(216, 120, 180, 20), 5055));
    }

    #[cfg(windows)]
    #[test]
    fn win32_icmp_ping_localhost_works() {
        let rtt = icmp_ping_ipv4(Ipv4Addr::new(127, 0, 0, 1), 500);
        assert!(rtt.is_some());
    }
}
