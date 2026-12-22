//! Networked and smart-home lighting drivers ported from OpenRGB:
//! WLED (DRGB / WARLS / DDP), E1.31 sACN, LIFX LAN, Philips Wiz,
//! Govee LAN, Yeelight, Elgato Key Light / Strip, Nanoleaf, Philips Hue, and TP-Link Kasa.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    HaloConfig, NetworkLightProtocol, NetworkLightTarget, RgbDevice,
};
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

enum Transport {
    Udp(Mutex<UdpSocket>),
    Tcp(Mutex<Option<Instant>>),
}

pub struct NetworkLight {
    target: NetworkLightTarget,
    addr: SocketAddr,
    transport: Transport,
    sequence: u8,
    last: Option<Vec<Color>>,
    descriptor: DeviceDescriptor,
    yeelight: YeelightState,
}

/// How long a Yeelight gets to connect back after `set_music`.
const MUSIC_CONNECT_WAIT: Duration = Duration::from_millis(1500);
/// Music mode attempts before falling back to one connection per command for good.
const MUSIC_ATTEMPTS: u8 = 3;
/// Gap between colors on an open music connection.
const MUSIC_FRAME_GAP: Duration = Duration::from_millis(30);

/// Yeelight music mode: the bulb connects back to us and then takes commands with no quota.
/// Outside it a bulb accepts about 60 commands a minute and drops the rest.
#[derive(Default)]
struct YeelightState {
    music: Option<TcpStream>,
    attempts: u8,
    retry_at: Option<Instant>,
    /// Last power state sent. The bulb rejects color 0, so black turns it off instead.
    powered: Option<bool>,
}

fn yeelight_command(method: &str, params: serde_json::Value) -> Vec<u8> {
    let mut msg = serde_json::json!({ "id": 1, "method": method, "params": params }).to_string();
    msg.push_str("\r\n");
    msg.into_bytes()
}

/// Commands that take a Yeelight to `c`, given the power state last sent.
fn yeelight_commands(c: Color, powered: Option<bool>) -> Vec<u8> {
    let on = (c.r | c.g | c.b) != 0;
    let mut out = Vec::new();
    if powered != Some(on) {
        let state = if on { "on" } else { "off" };
        out.extend(yeelight_command(
            "set_power",
            serde_json::json!([state, "sudden", 0]),
        ));
    }
    if on {
        out.extend(build_yeelight_payload(c));
    }
    out
}

/// This PC's address on the network that reaches `addr`. Connecting a UDP socket sends nothing.
fn local_ip_toward(addr: SocketAddr) -> Option<IpAddr> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect(addr).ok()?;
    Some(sock.local_addr().ok()?.ip())
}

fn send_once(addr: SocketAddr, packet: &[u8]) -> Result<(), DeviceError> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250))
        .map_err(|e| DeviceError::TransientIo(e.to_string()))?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    stream
        .write_all(packet)
        .map_err(|e| DeviceError::TransientIo(e.to_string()))
}

/// Ask the bulb to open music mode and wait for it to connect back.
fn open_music(addr: SocketAddr, wait: Duration) -> Result<TcpStream, String> {
    let ip = local_ip_toward(addr).ok_or("no route to the bulb")?;
    let listener = TcpListener::bind((ip, 0)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let request = yeelight_command("set_music", serde_json::json!([1, ip.to_string(), port]));
    send_once(addr, &request).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, peer)) if peer.ip() == addr.ip() => {
                stream.set_nonblocking(false).map_err(|e| e.to_string())?;
                let _ = stream.set_nodelay(true);
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                return Ok(stream);
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(
                        "the bulb did not connect back (Windows Firewall may block it)".into(),
                    );
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// The bulb doesn't talk in music mode, so a readable end of stream means it hung up.
fn music_alive(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let alive = match stream.peek(&mut [0u8; 1]) {
        Ok(0) => false,
        Ok(_) => true,
        Err(e) => e.kind() == ErrorKind::WouldBlock,
    };
    alive && stream.set_nonblocking(false).is_ok()
}

impl NetworkLight {
    fn write_yeelight(&mut self, leds: &[Color]) -> Result<(), DeviceError> {
        let avg = average_color(leds);
        let commands = yeelight_commands(avg, self.yeelight.powered);
        let on = (avg.r | avg.g | avg.b) != 0;
        if !commands.is_empty() {
            self.ensure_music();
            let sent = self
                .yeelight
                .music
                .as_mut()
                .is_some_and(|s| music_alive(s) && s.write_all(&commands).is_ok());
            if sent {
                if let Transport::Tcp(gate) = &self.transport {
                    *gate.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Instant::now() + MUSIC_FRAME_GAP);
                }
            } else {
                self.yeelight.music = None;
                self.send_gated(&commands)?;
            }
            self.yeelight.powered = Some(on);
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }

    fn ensure_music(&mut self) {
        let state = &mut self.yeelight;
        if state.music.as_ref().is_some_and(music_alive)
            || state.attempts >= MUSIC_ATTEMPTS
            || state.retry_at.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        state.attempts += 1;
        match open_music(self.addr, MUSIC_CONNECT_WAIT) {
            Ok(stream) => {
                state.music = Some(stream);
                state.attempts = 0;
                state.retry_at = None;
            }
            Err(e) => {
                eprintln!(
                    "Yeelight {}: music mode unavailable, {e}. Colors are limited to about one a second.",
                    self.target.host
                );
                state.music = None;
                state.retry_at = Some(Instant::now() + Duration::from_secs(60));
            }
        }
    }

    /// One connection per command, at most every 80 ms.
    fn send_gated(&self, packet: &[u8]) -> Result<(), DeviceError> {
        let Transport::Tcp(gate) = &self.transport else {
            return Err(DeviceError::Io("Not a TCP light".into()));
        };
        let mut next_allowed = gate
            .lock()
            .map_err(|_| DeviceError::Io("Network light mutex poisoned".into()))?;
        if let Some(next) = *next_allowed {
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        *next_allowed = Some(Instant::now() + Duration::from_millis(80));
        send_once(self.addr, packet)
    }
}

fn default_port(proto: NetworkLightProtocol) -> u16 {
    match proto {
        NetworkLightProtocol::WledDrgb | NetworkLightProtocol::WledWarls => 21324,
        NetworkLightProtocol::Ddp => 4048,
        NetworkLightProtocol::E131Sacn => 5568,
        NetworkLightProtocol::Lifx => 56700,
        NetworkLightProtocol::PhilipsWiz => 38899,
        NetworkLightProtocol::Govee => 4003,
        NetworkLightProtocol::Yeelight => 55443,
        NetworkLightProtocol::ElgatoLight => 9123,
        NetworkLightProtocol::Nanoleaf => 16021,
        NetworkLightProtocol::PhilipsHue => 80,
        NetworkLightProtocol::KasaSmart => 9999,
    }
}

fn is_tcp_protocol(proto: NetworkLightProtocol) -> bool {
    matches!(
        proto,
        NetworkLightProtocol::Yeelight
            | NetworkLightProtocol::ElgatoLight
            | NetworkLightProtocol::Nanoleaf
            | NetworkLightProtocol::PhilipsHue
            | NetworkLightProtocol::KasaSmart
    )
}

fn rgb_to_hsv(c: Color) -> (u16, u8, u8) {
    let r = f32::from(c.r) / 255.0;
    let g = f32::from(c.g) / 255.0;
    let b = f32::from(c.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= 1e-5 {
        0.0
    } else if (max - r).abs() <= 1e-5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-5 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let sat = if max <= 1e-5 { 0.0 } else { delta / max };
    (
        hue.round().clamp(0.0, 360.0) as u16,
        (sat * 100.0).round().clamp(0.0, 100.0) as u8,
        (max * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

fn average_color(leds: &[Color]) -> Color {
    if leds.is_empty() {
        return Color::new(0, 0, 0);
    }
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for c in leds {
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
    }
    let len = leds.len() as u32;
    Color::new((r / len) as u8, (g / len) as u8, (b / len) as u8)
}

fn rgb_to_cie_xy(c: Color) -> (f32, f32, u8) {
    let lin = |v: u8| {
        let f = f32::from(v) / 255.0;
        if f > 0.04045 {
            ((f + 0.055) / 1.055).powf(2.4)
        } else {
            f / 12.92
        }
    };
    let (r, g, b) = (lin(c.r), lin(c.g), lin(c.b));
    let x = r * 0.664_511 + g * 0.154_324 + b * 0.162_028;
    let y = r * 0.283_881 + g * 0.668_433 + b * 0.047_685;
    let z = r * 0.000_088 + g * 0.072_310 + b * 0.986_039;
    let sum = x + y + z;
    let (cx, cy) = if sum > 1e-5 {
        (x / sum, y / sum)
    } else {
        (0.3127, 0.3290)
    };
    let bri = c.r.max(c.g).max(c.b).max(1);
    (cx.clamp(0.0, 1.0), cy.clamp(0.0, 1.0), bri)
}

pub fn build_drgb_packet(leds: &[Color]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(2 + leds.len().min(490) * 3);
    pkt.push(0x02); // DRGB
    pkt.push(0x02); // 2-second return-to-normal timeout
    for c in leds.iter().take(490) {
        pkt.extend_from_slice(&[c.r, c.g, c.b]);
    }
    pkt
}

pub fn build_warls_packet(leds: &[Color]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(2 + leds.len().min(255) * 4);
    pkt.push(0x01); // WARLS
    pkt.push(0x02);
    for (idx, c) in leds.iter().take(255).enumerate() {
        pkt.extend_from_slice(&[idx as u8, c.r, c.g, c.b]);
    }
    pkt
}

pub fn build_ddp_packet(leds: &[Color], seq: u8) -> Vec<u8> {
    let payload_len = (leds.len().min(480) * 3) as u16;
    let mut pkt = Vec::with_capacity(10 + usize::from(payload_len));
    pkt.push(0x41); // V1 | PUSH
    pkt.push((seq % 15) + 1);
    pkt.push(0x01); // RGB 8-bit
    pkt.push(0x01); // Output ID 1
    pkt.extend_from_slice(&0u32.to_be_bytes());
    pkt.extend_from_slice(&payload_len.to_be_bytes());
    for c in leds.iter().take(480) {
        pkt.extend_from_slice(&[c.r, c.g, c.b]);
    }
    pkt
}

pub fn build_e131_packet(universe: u16, seq: u8, leds: &[Color]) -> Vec<u8> {
    let slot_count = (1 + leds.len().min(170) * 3) as u16;
    let dmp_len = 10 + slot_count;
    let framing_len = 77 + dmp_len;
    let root_len = 22 + framing_len;
    let mut pkt = vec![0u8; 126 + leds.len().min(170) * 3];
    pkt[0..2].copy_from_slice(&0x0010u16.to_be_bytes());
    pkt[4..16].copy_from_slice(b"ASC-E1.17\0\0\0");
    pkt[16..18].copy_from_slice(&(0x7000 | root_len).to_be_bytes());
    pkt[18..22].copy_from_slice(&0x0000_0004u32.to_be_bytes());
    pkt[22..38].copy_from_slice(b"halo-iro-sacn\0\0\0");
    pkt[38..40].copy_from_slice(&(0x7000 | framing_len).to_be_bytes());
    pkt[40..44].copy_from_slice(&0x0000_0002u32.to_be_bytes());
    pkt[44..52].copy_from_slice(b"halo-iro");
    pkt[108] = 100; // priority
    pkt[111] = seq;
    pkt[113..115].copy_from_slice(&universe.to_be_bytes());
    pkt[115..117].copy_from_slice(&(0x7000 | dmp_len).to_be_bytes());
    pkt[117..125].copy_from_slice(&[0x02, 0xa1, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]);
    pkt[123..125].copy_from_slice(&slot_count.to_be_bytes());
    pkt[125] = 0x00; // DMX start code
    for (idx, c) in leds.iter().take(170).enumerate() {
        let off = 126 + idx * 3;
        pkt[off..off + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    pkt
}

pub fn build_lifx_packet(c: Color, seq: u8) -> Vec<u8> {
    let (h, s, v) = rgb_to_hsv(c);
    let hue = ((u32::from(h) * 65535) / 360) as u16;
    let sat = ((u32::from(s) * 65535) / 100) as u16;
    let bri = ((u32::from(v) * 65535) / 100) as u16;
    let mut pkt = vec![0u8; 49];
    pkt[0..2].copy_from_slice(&(49u16).to_le_bytes());
    // protocol=1024 | addressable(0x1000) | tagged(0x2000)
    pkt[2..4].copy_from_slice(&(1024u16 | 0x1000 | 0x2000).to_le_bytes());
    pkt[4..8].copy_from_slice(b"HALO");
    pkt[23] = seq;
    pkt[32..34].copy_from_slice(&102u16.to_le_bytes()); // SetColor
    pkt[37..39].copy_from_slice(&hue.to_le_bytes());
    pkt[39..41].copy_from_slice(&sat.to_le_bytes());
    pkt[41..43].copy_from_slice(&bri.to_le_bytes());
    pkt[43..45].copy_from_slice(&3500u16.to_le_bytes());
    pkt
}

pub fn build_wiz_packet(c: Color) -> Vec<u8> {
    let state = (c.r | c.g | c.b) != 0;
    let mut s = serde_json::json!({
        "method": "setPilot",
        "params": {
            "r": c.r,
            "g": c.g,
            "b": c.b,
            "c": 0,
            "w": 0,
            "dimming": 100,
            "state": state
        }
    })
    .to_string()
    .into_bytes();
    s.push(0);
    s
}

pub fn build_govee_packet(c: Color) -> Vec<u8> {
    serde_json::json!({
        "msg": {
            "cmd": "colorwc",
            "data": {
                "color": { "r": c.r, "g": c.g, "b": c.b },
                "colorTemInKelvin": 0
            }
        }
    })
    .to_string()
    .into_bytes()
}

pub fn build_yeelight_payload(c: Color) -> Vec<u8> {
    let rgb = (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b);
    let max_c = c.r.max(c.g).max(c.b);
    let bright = ((u32::from(max_c) * 100) / 255).max(1);
    let cf = format!("50,1,{rgb},{bright}");
    let mut msg = serde_json::json!({
        "id": 1,
        "method": "start_cf",
        "params": [1, 1, cf]
    })
    .to_string();
    msg.push_str("\r\n");
    msg.into_bytes()
}

pub fn build_kasa_packet(c: Color) -> Vec<u8> {
    let (h, s, v) = rgb_to_hsv(c);
    let json_cmd = if (c.r | c.g | c.b) == 0 {
        r#"{"smartlife.iot.smartbulb.lightingservice":{"transition_light_state":{"transition_period":0,"on_off":0,"mode":"normal"}}}"#.to_string()
    } else {
        serde_json::json!({
            "smartlife.iot.smartbulb.lightingservice": {
                "transition_light_state": {
                    "transition_period": 0,
                    "on_off": 1,
                    "mode": "normal",
                    "hue": h.min(360),
                    "saturation": s,
                    "brightness": v.max(1),
                    "color_temp": 0
                }
            }
        })
        .to_string()
    };
    let raw = json_cmd.as_bytes();
    let mut pkt = Vec::with_capacity(4 + raw.len());
    pkt.extend_from_slice(&(raw.len() as u32).to_be_bytes());
    let mut key = 0xABu8;
    for &b in raw {
        let enc = b ^ key;
        key = enc;
        pkt.push(enc);
    }
    pkt
}

fn build_http_put(host: &str, path: &str, body: &str) -> Vec<u8> {
    format!(
        "PUT {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

impl RgbDevice for NetworkLight {
    /// WLED returns to its own effect about two seconds after the last realtime packet, and
    /// sACN receivers treat 2.5 seconds of silence as a lost source.
    fn refresh_interval(&self) -> Option<Duration> {
        matches!(
            self.target.protocol,
            NetworkLightProtocol::WledDrgb
                | NetworkLightProtocol::WledWarls
                | NetworkLightProtocol::Ddp
                | NetworkLightProtocol::E131Sacn
        )
        .then_some(Duration::from_secs(1))
    }

    fn refresh(&mut self) -> Result<(), DeviceError> {
        let Some(leds) = self.last.take() else {
            return Ok(());
        };
        let result = self.write_channel(0, &leds);
        self.last = Some(leds);
        result
    }

    /// Defers a color that arrives too soon, so the worker retries it instead of losing it.
    fn try_write_channel(&mut self, channel: usize, leds: &[Color]) -> Result<bool, DeviceError> {
        if let Transport::Tcp(gate) = &self.transport {
            let next = *gate.lock().unwrap_or_else(|e| e.into_inner());
            if self.last.as_deref() != Some(leds) && next.is_some_and(|t| Instant::now() < t) {
                return Ok(false);
            }
        }
        self.write_channel(channel, leds)?;
        Ok(true)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        if self.target.protocol == NetworkLightProtocol::Yeelight {
            return self.write_yeelight(leds);
        }
        self.sequence = self.sequence.wrapping_add(1);
        let avg = average_color(leds);
        let packet = match self.target.protocol {
            NetworkLightProtocol::WledDrgb => build_drgb_packet(leds),
            NetworkLightProtocol::WledWarls => build_warls_packet(leds),
            NetworkLightProtocol::Ddp => build_ddp_packet(leds, self.sequence),
            NetworkLightProtocol::E131Sacn => {
                build_e131_packet(self.target.universe, self.sequence, leds)
            }
            NetworkLightProtocol::Lifx => build_lifx_packet(avg, self.sequence),
            NetworkLightProtocol::PhilipsWiz => build_wiz_packet(avg),
            NetworkLightProtocol::Govee => build_govee_packet(avg),
            NetworkLightProtocol::Yeelight => build_yeelight_payload(avg),
            NetworkLightProtocol::ElgatoLight => {
                let (h, s, v) = rgb_to_hsv(avg);
                let on = i32::from((avg.r | avg.g | avg.b) != 0);
                let body = serde_json::json!({
                    "numberOfLights": 1,
                    "lights": [{ "on": on, "hue": h, "saturation": s, "brightness": v.max(1) }]
                })
                .to_string();
                build_http_put(&self.target.host, "/elgato/lights", &body)
            }
            NetworkLightProtocol::Nanoleaf => {
                let token = self.target.token.as_deref().unwrap_or("");
                if token.is_empty() {
                    return Err(DeviceError::Io(
                        "Nanoleaf target requires an auth token".into(),
                    ));
                }
                let (h, s, v) = rgb_to_hsv(avg);
                let on = (avg.r | avg.g | avg.b) != 0;
                let body = serde_json::json!({
                    "on": { "value": on },
                    "hue": { "value": h },
                    "sat": { "value": s },
                    "brightness": { "value": v }
                })
                .to_string();
                build_http_put(&self.target.host, &format!("/api/v1/{token}/state"), &body)
            }
            NetworkLightProtocol::PhilipsHue => {
                let token = self.target.token.as_deref().unwrap_or("");
                if token.is_empty() {
                    return Err(DeviceError::Io(
                        "Philips Hue target requires a bridge token".into(),
                    ));
                }
                let (x, y, bri) = rgb_to_cie_xy(avg);
                let on = (avg.r | avg.g | avg.b) != 0;
                let body = serde_json::json!({
                    "on": on,
                    "xy": [x, y],
                    "bri": bri,
                    "transitiontime": 0
                })
                .to_string();
                build_http_put(
                    &self.target.host,
                    &format!("/api/{token}/lights/{}/state", self.target.universe.max(1)),
                    &body,
                )
            }
            NetworkLightProtocol::KasaSmart => build_kasa_packet(avg),
        };
        match &self.transport {
            Transport::Udp(mtx) => {
                let sock = mtx
                    .lock()
                    .map_err(|_| DeviceError::Io("Network light socket mutex poisoned".into()))?;
                sock.send_to(&packet, self.addr)
                    .map_err(|e| DeviceError::TransientIo(e.to_string()))?;
            }
            Transport::Tcp(_) => self.send_gated(&packet)?,
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

pub fn discover(config: &HaloConfig) -> Vec<Box<dyn RgbDevice>> {
    let mut out: Vec<Box<dyn RgbDevice>> = Vec::new();
    for target in config
        .network_devices
        .iter()
        .filter(|t| t.enabled && t.led_count > 0)
    {
        let port = target.port.unwrap_or_else(|| default_port(target.protocol));
        let Ok(mut addrs) = format!("{}:{port}", target.host).to_socket_addrs() else {
            continue;
        };
        let Some(addr) = addrs.next() else {
            continue;
        };
        let transport = if is_tcp_protocol(target.protocol) {
            Transport::Tcp(Mutex::new(None))
        } else {
            let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
                continue;
            };
            Transport::Udp(Mutex::new(sock))
        };
        let led_count = target.led_count.min(490);
        out.push(Box::new(NetworkLight {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("net-{}", target.id),
                vendor: match target.protocol {
                    NetworkLightProtocol::E131Sacn => "sACN / E1.31",
                    NetworkLightProtocol::Ddp => "DDP",
                    NetworkLightProtocol::Lifx => "LIFX",
                    NetworkLightProtocol::PhilipsWiz => "Philips Wiz",
                    NetworkLightProtocol::Govee => "Govee",
                    NetworkLightProtocol::Yeelight => "Yeelight",
                    NetworkLightProtocol::ElgatoLight => "Elgato",
                    NetworkLightProtocol::Nanoleaf => "Nanoleaf",
                    NetworkLightProtocol::PhilipsHue => "Philips Hue",
                    NetworkLightProtocol::KasaSmart => "TP-Link Kasa",
                    _ => "WLED",
                }
                .into(),
                model: target.name.clone(),
                bus: DeviceBus::NetworkWled,
                requires_pawnio: false,
                fully_supported: true,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: format!("{} ({}:{})", target.name, target.host, port),
                    default_led_count: led_count,
                    max_led_count: 490,
                    resizable: led_count > 1
                        || matches!(
                            target.protocol,
                            NetworkLightProtocol::WledDrgb
                                | NetworkLightProtocol::WledWarls
                                | NetworkLightProtocol::Ddp
                                | NetworkLightProtocol::E131Sacn
                        ),
                    requires_user_mapping: false,
                }],
            },
            target: target.clone(),
            addr,
            transport,
            sequence: 0,
            last: None,
            yeelight: YeelightState::default(),
        }));
    }
    out
}

const YEELIGHT_SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";
const SSDP_SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: ssdp:all\r\n\r\n";
const WIZ_SEARCH: &[u8] = br#"{"method":"getSystemConfig","params":{}}"#;
const GOVEE_SEARCH: &[u8] = br#"{"msg":{"cmd":"scan","data":{"account_topic":"reserve"}}}"#;

struct LanIf {
    bind: Ipv4Addr,
    broadcast: Option<Ipv4Addr>,
    hosts: Vec<Ipv4Addr>,
}

fn light(
    protocol: NetworkLightProtocol,
    host: String,
    port: u16,
    name: String,
    led_count: usize,
) -> NetworkLightTarget {
    let kind = match protocol {
        NetworkLightProtocol::PhilipsWiz => "wiz",
        NetworkLightProtocol::Govee => "govee",
        NetworkLightProtocol::Yeelight => "yeelight",
        NetworkLightProtocol::Lifx => "lifx",
        NetworkLightProtocol::Nanoleaf => "nanoleaf",
        NetworkLightProtocol::ElgatoLight => "elgato",
        NetworkLightProtocol::PhilipsHue => "hue",
        NetworkLightProtocol::KasaSmart => "kasa",
        _ => "wled",
    };
    NetworkLightTarget {
        id: format!("{kind}-{}", host.replace('.', "-")),
        name,
        protocol,
        host,
        port: Some(port),
        led_count,
        universe: 1,
        token: None,
        enabled: true,
    }
}

fn header_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then(|| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

fn yeelight_from_reply(text: &str, src: IpAddr) -> Option<NetworkLightTarget> {
    let lower = text.to_ascii_lowercase();
    if !lower.contains("yeelight") && !lower.contains("wifi_bulb") {
        return None;
    }
    let (host, port) = lower
        .split("yeelight://")
        .nth(1)
        .and_then(|rest| {
            let hostport = rest.split(|c: char| c.is_whitespace() || c == '/').next()?;
            let (host, port) = hostport.rsplit_once(':')?;
            Some((host.to_string(), port.parse().ok()?))
        })
        .unwrap_or_else(|| (src.to_string(), 55443));
    let name = header_value(text, "name")
        .or_else(|| header_value(text, "model").map(|model| format!("Yeelight {model}")))
        .unwrap_or_else(|| format!("Yeelight ({host})"));
    Some(light(NetworkLightProtocol::Yeelight, host, port, name, 1))
}

fn ssdp_from_reply(text: &str, src: IpAddr) -> Option<NetworkLightTarget> {
    let lower = text.to_ascii_lowercase();
    let ip = src.to_string();
    if lower.contains("wled") {
        Some(light(
            NetworkLightProtocol::WledDrgb,
            ip.clone(),
            21324,
            format!("WLED ({ip})"),
            60,
        ))
    } else if lower.contains("nanoleaf") {
        Some(light(
            NetworkLightProtocol::Nanoleaf,
            ip.clone(),
            16021,
            format!("Nanoleaf ({ip})"),
            12,
        ))
    } else if lower.contains("ipbridge")
        || lower.contains("hue-bridgeid")
        || (lower.contains("philips") && lower.contains("hue"))
    {
        Some(light(
            NetworkLightProtocol::PhilipsHue,
            ip.clone(),
            80,
            format!("Philips Hue ({ip})"),
            1,
        ))
    } else if lower.contains("elgato") {
        Some(light(
            NetworkLightProtocol::ElgatoLight,
            ip.clone(),
            9123,
            format!("Elgato ({ip})"),
            1,
        ))
    } else {
        None
    }
}

fn kasa_encrypt(json: &str) -> Vec<u8> {
    let mut key = 0xABu8;
    json.as_bytes()
        .iter()
        .map(|&b| {
            let enc = b ^ key;
            key = enc;
            enc
        })
        .collect()
}

fn kasa_decrypt(bytes: &[u8]) -> Option<String> {
    let payload = if bytes.len() > 4 {
        let len = u32::from_be_bytes(bytes[0..4].try_into().ok()?) as usize;
        if len + 4 == bytes.len() {
            &bytes[4..]
        } else {
            bytes
        }
    } else {
        bytes
    };
    let mut key = 0xABu8;
    let mut out = Vec::with_capacity(payload.len());
    for &b in payload {
        let dec = b ^ key;
        key = b;
        out.push(dec);
    }
    String::from_utf8(out).ok()
}

fn kasa_from_reply(bytes: &[u8], src: IpAddr) -> Option<NetworkLightTarget> {
    let text = kasa_decrypt(bytes)?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let info = value.get("system")?.get("get_sysinfo")?;
    let alias = info
        .get("alias")
        .and_then(|v| v.as_str())
        .unwrap_or("Kasa")
        .trim();
    let model = info
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let looks_like_light = info.get("light_state").is_some()
        || info.get("is_dimmable").and_then(|v| v.as_i64()) == Some(1)
        || model.starts_with("kl")
        || model.starts_with("lb")
        || model.contains("bulb")
        || alias.to_ascii_lowercase().contains("bulb");
    if !looks_like_light {
        return None;
    }
    let ip = src.to_string();
    let name = if alias.is_empty() {
        format!("Kasa ({ip})")
    } else {
        alias.to_string()
    };
    Some(light(NetworkLightProtocol::KasaSmart, ip, 9999, name, 1))
}

fn http_body(response: &str) -> &str {
    response.split("\r\n\r\n").nth(1).unwrap_or(response).trim()
}

fn hue_from_config(body: &str, host: &str) -> Option<NetworkLightTarget> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value.get("bridgeid")?;
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Philips Hue");
    Some(light(
        NetworkLightProtocol::PhilipsHue,
        host.to_string(),
        80,
        format!("{name} ({host})"),
        1,
    ))
}

fn elgato_from_http(body: &str, host: &str) -> Option<NetworkLightTarget> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let leds = value
        .get("numberOfLights")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .max(1) as usize;
    if value.get("lights").is_none()
        && value.get("productName").is_none()
        && value.get("displayName").is_none()
    {
        return None;
    }
    let name = value
        .get("displayName")
        .and_then(|v| v.as_str())
        .or_else(|| value.get("productName").and_then(|v| v.as_str()))
        .unwrap_or("Elgato");
    Some(light(
        NetworkLightProtocol::ElgatoLight,
        host.to_string(),
        9123,
        format!("{name} ({host})"),
        leds,
    ))
}

fn http_get(host: &str, port: u16, path: &str) -> Option<String> {
    let addr = SocketAddr::from((host.parse::<Ipv4Addr>().ok()?, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(80)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).ok()?;
    let mut body = String::new();
    stream.read_to_string(&mut body).ok()?;
    Some(body)
}

fn probe_http_hosts(hosts: &[Ipv4Addr]) -> Vec<NetworkLightTarget> {
    if hosts.is_empty() {
        return Vec::new();
    }
    let workers = 48.min(hosts.len());
    let chunk = hosts.len().div_ceil(workers);
    let mut handles = Vec::new();
    for slice in hosts.chunks(chunk.max(1)) {
        let slice = slice.to_vec();
        handles.push(thread::spawn(move || {
            let mut found = Vec::new();
            for host in slice {
                let ip = host.to_string();
                if let Some(response) = http_get(&ip, 9123, "/elgato/accessory-info")
                    .or_else(|| http_get(&ip, 9123, "/elgato/lights"))
                {
                    if let Some(target) = elgato_from_http(http_body(&response), &ip) {
                        found.push(target);
                    }
                }
                if let Some(response) = http_get(&ip, 80, "/api/config") {
                    if let Some(target) = hue_from_config(http_body(&response), &ip) {
                        found.push(target);
                    }
                }
            }
            found
        }));
    }
    handles
        .into_iter()
        .flat_map(|handle| handle.join().unwrap_or_default())
        .collect()
}

fn govee_from_reply(bytes: &[u8], src: IpAddr) -> Option<NetworkLightTarget> {
    let text = String::from_utf8_lossy(bytes);
    if !text.contains("devStatus") && !text.contains("scan") {
        return None;
    }
    let parsed = serde_json::from_slice::<serde_json::Value>(bytes).ok();
    let ip = parsed
        .as_ref()
        .and_then(|v| v["msg"]["data"]["ip"].as_str().map(str::to_string))
        .unwrap_or_else(|| src.to_string());
    let sku = parsed
        .as_ref()
        .and_then(|v| v["msg"]["data"]["sku"].as_str().map(str::to_string))
        .unwrap_or_else(|| "Govee LAN".into());
    Some(light(
        NetworkLightProtocol::Govee,
        ip.clone(),
        4003,
        format!("{sku} ({ip})"),
        1,
    ))
}

fn lifx_packet() -> [u8; 36] {
    let mut pkt = [0u8; 36];
    pkt[0..2].copy_from_slice(&36u16.to_le_bytes());
    pkt[2..4].copy_from_slice(&0x3400u16.to_le_bytes());
    pkt[22] = 0x01;
    pkt[32..34].copy_from_slice(&2u16.to_le_bytes());
    pkt
}

fn prefix_hosts(ip: Ipv4Addr, prefix: u8) -> (Option<Ipv4Addr>, Vec<Ipv4Addr>) {
    if !(24..=30).contains(&prefix) {
        return (None, Vec::new());
    }
    let host_bits = 32 - prefix;
    let mask = u32::MAX << host_bits;
    let network = u32::from(ip) & mask;
    let broadcast = Ipv4Addr::from(network | !mask);
    let mut hosts = Vec::new();
    for host in (network + 1)..u32::from(broadcast) {
        let addr = Ipv4Addr::from(host);
        if addr != ip {
            hosts.push(addr);
        }
    }
    (Some(broadcast), hosts)
}

#[cfg(windows)]
fn lan_interfaces() -> Vec<LanIf> {
    use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_MULTICAST;
    let mut size = 16 * 1024u32;
    let mut buf = vec![0u8; size as usize];
    let mut status = unsafe {
        GetAdaptersAddresses(
            AF_INET as u32,
            flags,
            std::ptr::null(),
            buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
            &mut size,
        )
    };
    if status == ERROR_BUFFER_OVERFLOW {
        buf.resize(size as usize, 0);
        status = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut size,
            )
        };
    }
    if status != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut adapter = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !adapter.is_null() {
        let current = unsafe { &*adapter };
        if current.OperStatus == IfOperStatusUp {
            let mut unicast = current.FirstUnicastAddress;
            while !unicast.is_null() {
                let entry = unsafe { &*unicast };
                let sockaddr = entry.Address.lpSockaddr;
                if !sockaddr.is_null() && unsafe { (*sockaddr).sa_family } == AF_INET {
                    let sin = unsafe { &*sockaddr.cast::<SOCKADDR_IN>() };
                    let octets = unsafe { sin.sin_addr.S_un.S_un_b };
                    let ip = Ipv4Addr::new(octets.s_b1, octets.s_b2, octets.s_b3, octets.s_b4);
                    if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                        let (broadcast, hosts) = prefix_hosts(ip, entry.OnLinkPrefixLength);
                        if broadcast.is_some() {
                            out.push(LanIf {
                                bind: ip,
                                broadcast,
                                hosts,
                            });
                        }
                    }
                }
                unicast = entry.Next;
            }
        }
        adapter = current.Next;
    }
    out
}

#[cfg(not(windows))]
fn lan_interfaces() -> Vec<LanIf> {
    Vec::new()
}

fn bind_scan_socket(bind: Ipv4Addr) -> Option<UdpSocket> {
    let sock = UdpSocket::bind((bind, 0)).ok()?;
    let _ = sock.set_broadcast(true);
    let _ = sock.set_nonblocking(true);
    Some(sock)
}

fn send_probes(sock: &UdpSocket, iface: &LanIf, lifx: &[u8]) {
    let multicast = SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 1982));
    let _ = sock.send_to(YEELIGHT_SEARCH, multicast);
    let _ = sock.send_to(
        SSDP_SEARCH,
        SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 1900)),
    );
    let _ = sock.send_to(WIZ_SEARCH, SocketAddr::from((Ipv4Addr::BROADCAST, 38899)));
    let _ = sock.send_to(lifx, SocketAddr::from((Ipv4Addr::BROADCAST, 56700)));
    let _ = sock.send_to(
        GOVEE_SEARCH,
        SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 4001)),
    );
    let kasa = kasa_encrypt(r#"{"system":{"get_sysinfo":{}}}"#);
    let _ = sock.send_to(&kasa, SocketAddr::from((Ipv4Addr::BROADCAST, 9999)));
    if let Some(broadcast) = iface.broadcast {
        let _ = sock.send_to(YEELIGHT_SEARCH, SocketAddr::from((broadcast, 1982)));
        let _ = sock.send_to(WIZ_SEARCH, SocketAddr::from((broadcast, 38899)));
        let _ = sock.send_to(lifx, SocketAddr::from((broadcast, 56700)));
        let _ = sock.send_to(&kasa, SocketAddr::from((broadcast, 9999)));
        let _ = sock.send_to(SSDP_SEARCH, SocketAddr::from((broadcast, 1900)));
    }
    for host in &iface.hosts {
        let _ = sock.send_to(YEELIGHT_SEARCH, SocketAddr::from((*host, 1982)));
        let _ = sock.send_to(&kasa, SocketAddr::from((*host, 9999)));
    }
}

fn take_reply(
    found: &mut Vec<NetworkLightTarget>,
    seen: &mut std::collections::HashSet<(String, String)>,
    target: NetworkLightTarget,
) {
    if seen.insert((target.host.clone(), format!("{:?}", target.protocol))) {
        found.push(target);
    }
}

fn drain_socket(
    sock: &UdpSocket,
    found: &mut Vec<NetworkLightTarget>,
    seen: &mut std::collections::HashSet<(String, String)>,
) {
    let mut buf = [0u8; 1536];
    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let bytes = &buf[..n];
                let text = String::from_utf8_lossy(bytes);
                if let Some(target) = yeelight_from_reply(&text, src.ip()) {
                    take_reply(found, seen, target);
                } else if let Some(target) = ssdp_from_reply(&text, src.ip()) {
                    take_reply(found, seen, target);
                } else if let Some(target) = govee_from_reply(bytes, src.ip()) {
                    take_reply(found, seen, target);
                } else if serde_json::from_slice::<serde_json::Value>(bytes).is_ok()
                    && src.port() == 38899
                {
                    let ip = src.ip().to_string();
                    take_reply(
                        found,
                        seen,
                        light(
                            NetworkLightProtocol::PhilipsWiz,
                            ip.clone(),
                            38899,
                            format!("Philips Wiz ({ip})"),
                            1,
                        ),
                    );
                } else if n >= 36 && src.port() == 56700 {
                    let ip = src.ip().to_string();
                    take_reply(
                        found,
                        seen,
                        light(
                            NetworkLightProtocol::Lifx,
                            ip.clone(),
                            56700,
                            format!("LIFX ({ip})"),
                            1,
                        ),
                    );
                } else if let Some(target) = kasa_from_reply(bytes, src.ip()) {
                    take_reply(found, seen, target);
                }
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(_) => break,
        }
    }
}

/// Active LAN discovery on each home-LAN interface. Yeelight is searched by
/// multicast, subnet broadcast, and a unicast probe of the local /24, because
/// a multicast search from the default adapter often misses the bulb.
/// Elgato, Hue, and Kasa are included: Kasa answers a UDP query, and Elgato
/// and Hue answer a short HTTP check on the local subnet.
pub fn discover_lan_targets() -> Vec<NetworkLightTarget> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut interfaces = lan_interfaces();
    if interfaces.is_empty() {
        interfaces.push(LanIf {
            bind: Ipv4Addr::UNSPECIFIED,
            broadcast: Some(Ipv4Addr::BROADCAST),
            hosts: Vec::new(),
        });
    }
    let lifx = lifx_packet();
    let mut sockets = Vec::new();
    for iface in &interfaces {
        if let Some(sock) = bind_scan_socket(iface.bind) {
            sockets.push((sock, iface));
        }
    }
    let govee = UdpSocket::bind("0.0.0.0:4002").ok().and_then(|sock| {
        sock.set_nonblocking(true).ok()?;
        Some(sock)
    });
    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut next_probe = Instant::now();
    while Instant::now() < deadline {
        if Instant::now() >= next_probe {
            for (sock, iface) in &sockets {
                send_probes(sock, iface, &lifx);
            }
            next_probe = Instant::now() + Duration::from_millis(500);
        }
        for (sock, _) in &sockets {
            drain_socket(sock, &mut found, &mut seen);
        }
        if let Some(sock) = &govee {
            drain_socket(sock, &mut found, &mut seen);
        }
        thread::sleep(Duration::from_millis(30));
    }
    let mut hosts = Vec::new();
    for iface in &interfaces {
        hosts.extend(iface.hosts.iter().copied());
    }
    hosts.sort();
    hosts.dedup();
    for target in probe_http_hosts(&hosts) {
        take_reply(&mut found, &mut seen, target);
    }
    found.retain(|target| {
        if target.protocol != NetworkLightProtocol::PhilipsHue {
            return true;
        }
        http_get(&target.host, 80, "/api/config")
            .and_then(|response| hue_from_config(http_body(&response), &target.host))
            .is_some()
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_for(protocol: NetworkLightProtocol) -> NetworkLightTarget {
        serde_json::from_value(serde_json::json!({
            "id": "t", "name": "t", "host": "127.0.0.1",
            "protocol": protocol, "led_count": 1, "enabled": true
        }))
        .unwrap()
    }

    fn light(
        protocol: NetworkLightProtocol,
        addr: SocketAddr,
        transport: Transport,
    ) -> NetworkLight {
        let config = HaloConfig {
            network_devices: vec![target_for(protocol)],
            ..Default::default()
        };
        NetworkLight {
            target: target_for(protocol),
            addr,
            transport,
            sequence: 0,
            last: None,
            descriptor: discover(&config)[0].descriptor().clone(),
            yeelight: YeelightState::default(),
        }
    }

    #[test]
    fn refresh_repeats_a_still_wled_color() {
        let wled = UdpSocket::bind("127.0.0.1:0").unwrap();
        wled.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut light = light(
            NetworkLightProtocol::WledDrgb,
            wled.local_addr().unwrap(),
            Transport::Udp(Mutex::new(sock)),
        );
        light.refresh().unwrap();
        let red = [Color::new(255, 0, 0)];
        light.write_channel(0, &red).unwrap();
        light.refresh().unwrap();
        light.refresh().unwrap();
        for _ in 0..3 {
            let mut buf = [0; 16];
            let n = wled.recv(&mut buf).unwrap();
            assert_eq!(buf[..n], [2, 2, 255, 0, 0]);
        }
        assert!(light.refresh_interval().unwrap() < Duration::from_secs(2));
    }

    #[test]
    fn a_color_sent_too_soon_is_deferred_not_lost() {
        let bulb = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut light = light(
            NetworkLightProtocol::Yeelight,
            bulb.local_addr().unwrap(),
            Transport::Tcp(Mutex::new(None)),
        );
        light.yeelight.attempts = MUSIC_ATTEMPTS;
        assert!(light.refresh_interval().is_none());
        let (red, blue) = ([Color::new(255, 0, 0)], [Color::new(0, 0, 255)]);
        assert!(light.try_write_channel(0, &red).unwrap());
        *match &light.transport {
            Transport::Tcp(gate) => gate.lock().unwrap(),
            Transport::Udp(_) => unreachable!(),
        } = Some(Instant::now() + Duration::from_secs(60));
        assert!(!light.try_write_channel(0, &blue).unwrap());
        assert!(light.try_write_channel(0, &red).unwrap());
    }

    #[test]
    fn builds_valid_wled_ddp_and_e131_frames() {
        let leds = [Color::new(10, 20, 30), Color::new(40, 50, 60)];
        assert_eq!(build_drgb_packet(&leds), [2, 2, 10, 20, 30, 40, 50, 60]);
        assert_eq!(
            build_warls_packet(&leds),
            [1, 2, 0, 10, 20, 30, 1, 40, 50, 60]
        );
        let ddp = build_ddp_packet(&leds, 3);
        assert_eq!(&ddp[..4], &[0x41, 4, 1, 1]);
        assert_eq!(&ddp[8..10], &6u16.to_be_bytes());
        let sacn = build_e131_packet(1, 7, &leds);
        assert_eq!(&sacn[4..13], b"ASC-E1.17");
        assert_eq!(sacn[111], 7);
        assert_eq!(&sacn[113..115], &1u16.to_be_bytes());
        assert_eq!(&sacn[125..132], &[0, 10, 20, 30, 40, 50, 60]);
    }

    #[test]
    fn builds_smart_home_packets_for_lifx_wiz_govee_yeelight_and_kasa() {
        let pink = Color::new(248, 178, 218);
        let lifx = build_lifx_packet(pink, 5);
        assert_eq!(lifx.len(), 49);
        assert_eq!(lifx[23], 5);
        assert_eq!(&lifx[32..34], &102u16.to_le_bytes());

        let wiz = String::from_utf8_lossy(&build_wiz_packet(pink)).into_owned();
        assert!(wiz.contains("setPilot") && wiz.contains("248"));

        let govee = String::from_utf8_lossy(&build_govee_packet(pink)).into_owned();
        assert!(govee.contains("colorwc") && govee.contains("218"));

        let yeelight = String::from_utf8_lossy(&build_yeelight_payload(pink)).into_owned();
        assert!(yeelight.contains("start_cf") && yeelight.ends_with("\r\n"));

        let kasa = build_kasa_packet(pink);
        assert!(kasa.len() > 8);
        let payload_len = u32::from_be_bytes([kasa[0], kasa[1], kasa[2], kasa[3]]) as usize;
        assert_eq!(kasa.len(), 4 + payload_len);
    }

    #[test]
    fn yeelight_search_ends_with_a_blank_line_and_reads_the_location() {
        assert!(YEELIGHT_SEARCH.ends_with(b"\r\n\r\n"));
        let reply = "HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\nLocation: yeelight://192.168.0.58:55443\r\nname: Desk bulb\r\nST: wifi_bulb\r\n\r\n";
        let found = yeelight_from_reply(reply, "192.168.0.9".parse().unwrap()).unwrap();
        assert_eq!(found.host, "192.168.0.58");
        assert_eq!(found.port, Some(55443));
        assert_eq!(found.name, "Desk bulb");
        assert_eq!(found.protocol, NetworkLightProtocol::Yeelight);
    }

    #[test]
    fn a_slash_24_lists_the_other_hosts_and_the_broadcast() {
        let (broadcast, hosts) = prefix_hosts(Ipv4Addr::new(192, 168, 0, 47), 24);
        assert_eq!(broadcast, Some(Ipv4Addr::new(192, 168, 0, 255)));
        assert_eq!(hosts.len(), 253);
        assert!(hosts.contains(&Ipv4Addr::new(192, 168, 0, 58)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 0, 47)));
        assert!(prefix_hosts(Ipv4Addr::new(172, 20, 48, 1), 20).1.is_empty());
    }

    #[test]
    fn kasa_discovery_round_trips_and_ignores_plugs() {
        let query = r#"{"system":{"get_sysinfo":{}}}"#;
        let encrypted = kasa_encrypt(query);
        assert_eq!(kasa_decrypt(&encrypted).as_deref(), Some(query));
        let bulb = kasa_encrypt(
            r#"{"system":{"get_sysinfo":{"alias":"Desk lamp","model":"KL130","light_state":{"on_off":1}}}}"#,
        );
        let found = kasa_from_reply(&bulb, "192.168.0.40".parse().unwrap()).unwrap();
        assert_eq!(found.protocol, NetworkLightProtocol::KasaSmart);
        assert_eq!(found.name, "Desk lamp");
        assert_eq!(found.id, "kasa-192-168-0-40");
        let plug = kasa_encrypt(
            r#"{"system":{"get_sysinfo":{"alias":"Plug","model":"HS100","relay_state":1}}}"#,
        );
        assert!(kasa_from_reply(&plug, "192.168.0.41".parse().unwrap()).is_none());
    }

    #[test]
    fn hue_and_elgato_http_replies_become_lights() {
        let hue = hue_from_config(
            r#"{"name":"Hue Bridge","bridgeid":"001788FFFE123456"}"#,
            "192.168.0.2",
        )
        .unwrap();
        assert_eq!(hue.protocol, NetworkLightProtocol::PhilipsHue);
        assert_eq!(hue.host, "192.168.0.2");
        assert!(hue_from_config(r#"{"name":"router"}"#, "192.168.0.1").is_none());

        let elgato = elgato_from_http(
            r#"{"productName":"Elgato Key Light","numberOfLights":1,"lights":[{"on":1}]}"#,
            "192.168.0.70",
        )
        .unwrap();
        assert_eq!(elgato.protocol, NetworkLightProtocol::ElgatoLight);
        assert_eq!(elgato.name, "Elgato Key Light (192.168.0.70)");
        assert!(elgato_from_http(r#"{"ok":true}"#, "192.168.0.70").is_none());
    }

    #[test]
    fn ssdp_reads_hue_and_elgato_replies() {
        let hue = ssdp_from_reply(
            "HTTP/1.1 200 OK\r\nSERVER: Linux/3.14 UPnP/1.0 IpBridge/1.26.0\r\nhue-bridgeid: 001788FFFE123456\r\n\r\n",
            "192.168.0.2".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(hue.protocol, NetworkLightProtocol::PhilipsHue);
        let elgato = ssdp_from_reply(
            "HTTP/1.1 200 OK\r\nSERVER: Elgato Key Light\r\n\r\n",
            "192.168.0.70".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(elgato.protocol, NetworkLightProtocol::ElgatoLight);
    }

    #[test]
    fn yeelight_turns_off_for_black_and_back_on_for_a_color() {
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        let off = text(yeelight_commands(Color::BLACK, None));
        assert!(off.contains(r#""set_power""#) && off.contains(r#""off""#));
        assert!(!off.contains("start_cf"));
        assert!(yeelight_commands(Color::BLACK, Some(false)).is_empty());
        let on = text(yeelight_commands(Color::new(0, 128, 255), Some(false)));
        assert!(on.find(r#""on""#).unwrap() < on.find("start_cf").unwrap());
        let color = text(yeelight_commands(Color::new(0, 128, 255), Some(true)));
        assert!(!color.contains("set_power") && color.contains("start_cf"));
        assert_eq!(color.matches("\r\n").count(), 1);
    }

    /// A stand-in bulb: answers `set_music` by connecting back, then records what arrives.
    fn fake_bulb(connect_back: bool) -> (SocketAddr, std::sync::mpsc::Receiver<String>) {
        let control = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = control.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for conn in control.incoming().flatten() {
                let mut line = String::new();
                let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(&conn), &mut line);
                if line.contains("set_music") {
                    let _ = tx.send("control set_music".into());
                    if !connect_back {
                        continue;
                    }
                    let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
                    let back = format!("{}:{}", v["params"][1].as_str().unwrap(), v["params"][2]);
                    let tx = tx.clone();
                    thread::spawn(move || {
                        let music = TcpStream::connect(back).unwrap();
                        for l in std::io::BufRead::lines(std::io::BufReader::new(music))
                            .map_while(Result::ok)
                        {
                            let _ = tx.send(format!("music {l}"));
                        }
                    });
                } else {
                    let _ = tx.send(format!("control {}", line.trim()));
                }
            }
        });
        (addr, rx)
    }

    #[test]
    fn yeelight_colors_go_over_one_music_connection() {
        let (addr, rx) = fake_bulb(true);
        let mut light = light(
            NetworkLightProtocol::Yeelight,
            addr,
            Transport::Tcp(Mutex::new(None)),
        );
        for c in [
            Color::new(255, 0, 0),
            Color::new(0, 255, 0),
            Color::new(0, 0, 255),
        ] {
            light.write_channel(0, &[c]).unwrap();
        }
        light.write_channel(0, &[Color::BLACK]).unwrap();
        let got: Vec<String> = (0..6)
            .map(|_| rx.recv_timeout(Duration::from_secs(3)).unwrap())
            .collect();
        assert_eq!(got[0], "control set_music");
        assert!(got[1].starts_with("music") && got[1].contains(r#""on""#));
        assert_eq!(
            got[2..5].iter().filter(|l| l.contains("start_cf")).count(),
            3
        );
        assert!(got[5].starts_with("music") && got[5].contains(r#""off""#));
        assert!(got.iter().skip(1).all(|l| l.starts_with("music")));
    }

    #[test]
    fn yeelight_falls_back_when_the_bulb_never_connects_back() {
        let (addr, rx) = fake_bulb(false);
        let mut light = light(
            NetworkLightProtocol::Yeelight,
            addr,
            Transport::Tcp(Mutex::new(None)),
        );
        light.write_channel(0, &[Color::new(255, 0, 0)]).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            "control set_music"
        );
        let next = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(next.starts_with("control") && next.contains("set_power"));
        assert!(light.yeelight.music.is_none());
        assert!(light.yeelight.retry_at.is_some());
    }

    /// Live check on a real bulb: `HALO_YEELIGHT_HOST=192.168.0.58 cargo test -p halo-devices
    /// yeelight_live -- --ignored --nocapture`. Optional `HALO_YEELIGHT_END=r,g,b` sets the final color.
    #[test]
    #[ignore = "needs a real Yeelight on the LAN"]
    fn yeelight_live_music_mode() {
        let host = std::env::var("HALO_YEELIGHT_HOST").expect("HALO_YEELIGHT_HOST");
        let addr: SocketAddr = format!("{host}:55443").parse().unwrap();
        let mut light = light(
            NetworkLightProtocol::Yeelight,
            addr,
            Transport::Tcp(Mutex::new(None)),
        );
        let start = Instant::now();
        let mut sent = 0;
        for step in 0..60u16 {
            let hue = f32::from(step * 6) / 60.0;
            let (r, g, b) = match hue as u8 % 6 {
                0 => (255, (hue.fract() * 255.0) as u8, 0),
                1 => (255 - (hue.fract() * 255.0) as u8, 255, 0),
                2 => (0, 255, (hue.fract() * 255.0) as u8),
                3 => (0, 255 - (hue.fract() * 255.0) as u8, 255),
                4 => ((hue.fract() * 255.0) as u8, 0, 255),
                _ => (255, 0, 255 - (hue.fract() * 255.0) as u8),
            };
            while !light.try_write_channel(0, &[Color::new(r, g, b)]).unwrap() {
                thread::sleep(Duration::from_millis(5));
            }
            sent += 1;
        }
        let music = light.yeelight.music.is_some();
        let end: Vec<u8> = std::env::var("HALO_YEELIGHT_END")
            .unwrap_or_else(|_| "255,180,110".into())
            .split(',')
            .map(|v| v.trim().parse().unwrap())
            .collect();
        thread::sleep(Duration::from_millis(100));
        light
            .write_channel(0, &[Color::new(end[0], end[1], end[2])])
            .unwrap();
        println!(
            "music mode: {music}, {sent} colors in {:?}",
            start.elapsed()
        );
        assert!(music, "the bulb did not accept music mode");
    }
}
