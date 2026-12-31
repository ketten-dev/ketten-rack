pub mod hid;

use crossbeam_channel::{bounded, Receiver, Sender};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use parking_lot::Mutex;
use rosc::{encoder, OscMessage, OscPacket, OscType};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ==================== NIHIA PROTOCOL CONSTANTS (verified from hobyst/flmidi-nihia) ====================

pub const SYSEX_HEADER: [u8; 10] = [0xF0, 0x00, 0x21, 0x09, 0x00, 0x00, 0x44, 0x43, 0x01, 0x00];
pub const SYSEX_END: u8 = 0xF7;
pub const NIHIA_STATUS: u8 = 0xBF;

pub const HANDSHAKE_MSG: [u8; 3] = [NIHIA_STATUS, 0x01, 0x03];
pub const GOODBYE_MSG: [u8; 3] = [NIHIA_STATUS, 0x02, 0x01];

pub const KNOB_BASE: u8 = 80; // 80..=87
pub const KNOB_SHIFTED_BASE: u8 = 88; // 88..=95

// Button IDs
pub const BTN_PLAY: u8 = 16;
pub const BTN_RESTART: u8 = 17;
pub const BTN_REC: u8 = 18;
pub const BTN_COUNT_IN: u8 = 19;
pub const BTN_STOP: u8 = 20;
pub const BTN_CLEAR: u8 = 21;
pub const BTN_LOOP: u8 = 22;
pub const BTN_METRO: u8 = 23;
pub const BTN_TEMPO: u8 = 24;
pub const BTN_UNDO: u8 = 32;
pub const BTN_REDO: u8 = 33;
pub const BTN_QUANTIZE: u8 = 34;
pub const BTN_AUTO: u8 = 35;

pub const BTN_ENCODER_PRESS: u8 = 96;
pub const BTN_ENCODER_PRESS_SHIFTED: u8 = 97;
pub const ENCODER_X_A: u8 = 50; // RIGHT=1, LEFT=127
pub const ENCODER_Y_A: u8 = 48; // UP=127, DOWN=1
pub const ENCODER_TURN: u8 = 52; // PLUS=1, MINUS=127

// Navigation buttons (verified from DrivenByMoss KontrolProtocolControlSurface)
pub const NAV_BANKS: u8 = 49; // 0x31 — A49 ◄ / ► arrows (127 = prev, 1 = next)
pub const NAV_PRESETS: u8 = 54; // 0x36 — A49 PRESET ▲ / ▼ (127 = prev, 1 = next)

// SysEx Mixer info IDs
pub const SYSEX_EXIST: u8 = 64;
pub const SYSEX_SELECTED: u8 = 66;
pub const SYSEX_VOLUME: u8 = 70;
pub const SYSEX_PAN: u8 = 71;
pub const SYSEX_NAME: u8 = 72;

#[derive(Clone, Debug, PartialEq)]
pub enum A49Event {
    KnobTurn { slot: u8, shifted: bool, delta: f32 },
    ButtonPress { id: u8 },
    EncoderTurn { delta: f32 },
    EncoderMove { dx: i8, dy: i8 },
    NavBank { dir: i8 },
    NavPreset { dir: i8 },
    OctaveChanged { offset: i8 },
}

#[derive(Clone, Debug)]
pub struct A49Status {
    pub connected: bool,
    pub hid_connected: bool,
    pub port_in_name: String,
    pub port_out_name: String,
    pub status_message: String,
    pub oled_line1: String,
    pub oled_line2: String,
    pub last_osc: String,
    pub last_raw_daw: String,
    pub play_led: bool,
    pub rec_led: bool,
    pub loop_led: bool,
    pub metro_led: bool,
}

impl Default for A49Status {
    fn default() -> Self {
        Self {
            connected: false,
            hid_connected: false,
            port_in_name: String::new(),
            port_out_name: String::new(),
            status_message: "Niet verbonden (klik Verbinden)".to_string(),
            oled_line1: "KETTEN".to_string(),
            oled_line2: "Gereed".to_string(),
            last_osc: "-".to_string(),
            last_raw_daw: "-".to_string(),
            play_led: false,
            rec_led: false,
            loop_led: false,
            metro_led: false,
        }
    }
}

/// Sanitize text to printable 7-bit ASCII for MIDI SysEx safety.
pub fn sanitize_sysex_text(text: &str, max_len: usize) -> Vec<u8> {
    text.chars()
        .take(max_len)
        .map(|c| {
            let b = c as u32;
            if (0x20..=0x7E).contains(&b) {
                b as u8
            } else {
                b'?'
            }
        })
        .collect()
}

pub fn sysex_track_exist(slot: u8) -> Vec<u8> {
    let mut msg = Vec::with_capacity(14);
    msg.extend_from_slice(&SYSEX_HEADER);
    msg.push(SYSEX_EXIST);
    msg.push(1); // GENERIC track exists
    msg.push(slot.min(7));
    msg.push(SYSEX_END);
    msg
}

pub fn sysex_track_sel(slot: u8, selected: bool) -> Vec<u8> {
    let mut msg = Vec::with_capacity(14);
    msg.extend_from_slice(&SYSEX_HEADER);
    msg.push(SYSEX_SELECTED);
    msg.push(if selected { 1 } else { 0 });
    msg.push(slot.min(7));
    msg.push(SYSEX_END);
    msg
}

pub fn sysex_track_name(slot: u8, text: &str) -> Vec<u8> {
    let mut msg = Vec::with_capacity(32);
    msg.extend_from_slice(&SYSEX_HEADER);
    msg.push(SYSEX_NAME);
    msg.push(0);
    msg.push(slot.min(7));
    msg.extend_from_slice(&sanitize_sysex_text(text, 24));
    msg.push(SYSEX_END);
    msg
}

pub fn sysex_track_vol(slot: u8, text: &str) -> Vec<u8> {
    let mut msg = Vec::with_capacity(32);
    msg.extend_from_slice(&SYSEX_HEADER);
    msg.push(SYSEX_VOLUME);
    msg.push(0);
    msg.push(slot.min(7));
    msg.extend_from_slice(&sanitize_sysex_text(text, 24));
    msg.push(SYSEX_END);
    msg
}

pub fn sysex_track_pan(slot: u8, text: &str) -> Vec<u8> {
    let mut msg = Vec::with_capacity(32);
    msg.extend_from_slice(&SYSEX_HEADER);
    msg.push(SYSEX_PAN);
    msg.push(0);
    msg.push(slot.min(7));
    msg.extend_from_slice(&sanitize_sysex_text(text, 24));
    msg.push(SYSEX_END);
    msg
}

pub fn button_led_msg(btn_id: u8, on: bool) -> [u8; 3] {
    [NIHIA_STATUS, btn_id, if on { 1 } else { 0 }]
}

/// Decodes relative encoder values from Komplete Kontrol A/M-series and S-series.
/// A49 typically sends `63` (CW) and `65` (CCW). S-series sends `1..=63` (CW) and `127..=65` (CCW).
pub fn decode_relative_knob(data2: u8) -> f32 {
    if (1..=63).contains(&data2) {
        1.0
    } else if (65..=127).contains(&data2) {
        -1.0
    } else {
        0.0
    }
}

pub fn parse_nihia_message(msg: &[u8]) -> Option<A49Event> {
    if msg.len() < 3 || msg[0] != NIHIA_STATUS {
        return None;
    }
    let data1 = msg[1];
    let data2 = msg[2];

    if (KNOB_BASE..=KNOB_BASE + 7).contains(&data1) {
        let delta = decode_relative_knob(data2);
        if delta != 0.0 {
            return Some(A49Event::KnobTurn {
                slot: data1 - KNOB_BASE,
                shifted: false,
                delta,
            });
        }
        return None;
    }

    if (KNOB_SHIFTED_BASE..=KNOB_SHIFTED_BASE + 7).contains(&data1) {
        let delta = decode_relative_knob(data2);
        if delta != 0.0 {
            return Some(A49Event::KnobTurn {
                slot: data1 - KNOB_SHIFTED_BASE,
                shifted: true,
                delta,
            });
        }
        return None;
    }

    if data1 == ENCODER_TURN {
        let delta = decode_relative_knob(data2);
        if delta != 0.0 {
            return Some(A49Event::EncoderTurn { delta });
        }
        return None;
    }

    if data1 == ENCODER_X_A {
        let dx = if data2 == 1 {
            1
        } else if data2 == 127 {
            -1
        } else {
            0
        };
        if dx != 0 {
            return Some(A49Event::EncoderMove { dx, dy: 0 });
        }
        return None;
    }

    if data1 == ENCODER_Y_A {
        let dy = if data2 == 127 {
            1
        } else if data2 == 1 {
            -1
        } else {
            0
        };
        if dy != 0 {
            return Some(A49Event::EncoderMove { dx: 0, dy });
        }
        return None;
    }

    if data1 == NAV_BANKS {
        let dir = if (1..=63).contains(&data2) {
            1
        } else if (65..=127).contains(&data2) {
            -1
        } else {
            0
        };
        if dir != 0 {
            return Some(A49Event::NavBank { dir });
        }
        return None;
    }

    if data1 == NAV_PRESETS {
        let dir = if (1..=63).contains(&data2) {
            1
        } else if (65..=127).contains(&data2) {
            -1
        } else {
            0
        };
        if dir != 0 {
            return Some(A49Event::NavPreset { dir });
        }
        return None;
    }

    // Standard transport & function buttons (trigger on press / non-zero)
    if data2 > 0
        && matches!(
            data1,
            BTN_PLAY
                | BTN_RESTART
                | BTN_REC
                | BTN_COUNT_IN
                | BTN_STOP
                | BTN_CLEAR
                | BTN_LOOP
                | BTN_METRO
                | BTN_TEMPO
                | BTN_UNDO
                | BTN_REDO
                | BTN_QUANTIZE
                | BTN_AUTO
                | BTN_ENCODER_PRESS
                | BTN_ENCODER_PRESS_SHIFTED
        )
    {
        return Some(A49Event::ButtonPress { id: data1 });
    }

    None
}

pub fn encode_osc_packet(addr: &str, value: Option<f32>) -> Result<Vec<u8>, String> {
    let args = match value {
        Some(v) => vec![OscType::Float(v)],
        None => vec![],
    };
    let packet = OscPacket::Message(OscMessage {
        addr: addr.to_string(),
        args,
    });
    encoder::encode(&packet).map_err(|e| format!("OSC encode fout: {e}"))
}

pub fn button_name(id: u8) -> &'static str {
    match id {
        BTN_PLAY => "PLAY",
        BTN_RESTART => "RESTART",
        BTN_REC => "REC",
        BTN_COUNT_IN => "COUNT-IN",
        BTN_STOP => "STOP",
        BTN_CLEAR => "CLEAR",
        BTN_LOOP => "LOOP",
        BTN_METRO => "METRO",
        BTN_TEMPO => "TEMPO",
        BTN_UNDO => "UNDO",
        BTN_REDO => "REDO",
        BTN_QUANTIZE => "QUANTIZE",
        BTN_AUTO => "AUTO",
        BTN_ENCODER_PRESS => "4D PRESS",
        BTN_ENCODER_PRESS_SHIFTED => "SHIFT+4D",
        _ => "BTN",
    }
}

pub const ALL_BUTTON_IDS: &[u8] = &[
    BTN_PLAY,
    BTN_STOP,
    BTN_REC,
    BTN_RESTART,
    BTN_LOOP,
    BTN_METRO,
    BTN_TEMPO,
    BTN_UNDO,
    BTN_REDO,
    BTN_QUANTIZE,
    BTN_AUTO,
    BTN_CLEAR,
    BTN_ENCODER_PRESS,
];

/// Renders a compact 8-segment ASCII bar + short value for the A49 OLED (fits cleanly in <= 20 chars).
pub fn format_bar_value(norm: f32, value_text: &str) -> String {
    let clamped = norm.clamp(0.0, 1.0);
    let filled = (clamped * 8.0).round() as usize;
    let mut bar = String::with_capacity(20);
    bar.push('[');
    for i in 0..8 {
        bar.push(if i < filled { '#' } else { '-' });
    }
    bar.push(']');
    bar.push(' ');
    for c in value_text.chars().take(9) {
        bar.push(c);
    }
    bar
}

pub enum A49Command {
    Reconnect,
    Disconnect,
    ShowOled { slot: u8, line1: String, line2: String },
    UpdateDashboard { line1: String, line2: String },
    SetLearnHold(bool),
    SetButtonLed { btn_id: u8, on: bool },
    SendOsc { target: String, addr: String, value: Option<f32> },
    SendOscSequence {
        target: String,
        msgs: Vec<(String, Option<f32>)>,
        delay_ms: u64,
    },
    Shutdown,
}

/// Manages the Komplete Kontrol A49 DAW port (`midir`) and REAPER OSC UDP bridge.
pub struct A49Handle {
    cmd_tx: Sender<A49Command>,
    event_rx: Receiver<A49Event>,
    pub status: Arc<Mutex<A49Status>>,
    alive: Arc<AtomicBool>,
    hid_led_dirty: Arc<AtomicBool>,
}

impl A49Handle {
    pub fn spawn(auto_connect: bool) -> Self {
        let (cmd_tx, cmd_rx) = bounded::<A49Command>(128);
        let (event_tx, event_rx) = bounded::<A49Event>(256);
        let status = Arc::new(Mutex::new(A49Status::default()));
        let alive = Arc::new(AtomicBool::new(true));
        let hid_led_dirty = Arc::new(AtomicBool::new(true));

        let status_bg = Arc::clone(&status);
        let alive_bg = Arc::clone(&alive);
        let hid_ev_tx = event_tx.clone();
        let hid_status = Arc::clone(&status);
        let hid_alive = Arc::clone(&alive);
        let hid_dirty = Arc::clone(&hid_led_dirty);

        let hid_dirty_midi = Arc::clone(&hid_led_dirty);
        std::thread::Builder::new()
            .name("ketten-a49-midi".to_string())
            .spawn(move || {
                run_a49_thread(
                    cmd_rx,
                    event_tx,
                    status_bg,
                    alive_bg,
                    hid_dirty_midi,
                    auto_connect,
                );
            })
            .ok();

        if auto_connect {
            hid::spawn_a49_hid_thread(hid_ev_tx, hid_status, hid_alive, hid_dirty);
        }

        Self {
            cmd_tx,
            event_rx,
            status,
            alive,
            hid_led_dirty,
        }
    }

    pub fn poll_event(&self) -> Option<A49Event> {
        self.event_rx.try_recv().ok()
    }

    pub fn reconnect(&self) {
        self.hid_led_dirty.store(true, Ordering::Release);
        let _ = self.cmd_tx.try_send(A49Command::Reconnect);
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.try_send(A49Command::Disconnect);
    }

    pub fn show_oled(&self, slot: u8, line1: impl Into<String>, line2: impl Into<String>) {
        let l1 = line1.into();
        let l2 = line2.into();
        {
            let mut st = self.status.lock();
            st.oled_line1 = l1.clone();
            st.oled_line2 = l2.clone();
        }
        let _ = self.cmd_tx.try_send(A49Command::ShowOled {
            slot: slot.min(7),
            line1: l1,
            line2: l2,
        });
    }

    pub fn update_dashboard(&self, line1: impl Into<String>, line2: impl Into<String>) {
        let _ = self.cmd_tx.try_send(A49Command::UpdateDashboard {
            line1: line1.into(),
            line2: line2.into(),
        });
    }

    pub fn set_learn_hold(&self, hold: bool) {
        let _ = self.cmd_tx.try_send(A49Command::SetLearnHold(hold));
    }

    pub fn set_led(&self, btn_id: u8, on: bool) {
        {
            let mut st = self.status.lock();
            match btn_id {
                BTN_PLAY => st.play_led = on,
                BTN_REC => st.rec_led = on,
                BTN_LOOP => st.loop_led = on,
                BTN_METRO => st.metro_led = on,
                _ => {}
            }
        }
        self.hid_led_dirty.store(true, Ordering::Release);
        let _ = self.cmd_tx.try_send(A49Command::SetButtonLed { btn_id, on });
    }

    pub fn send_osc(&self, target: &str, addr: &str, value: Option<f32>) {
        let _ = self.cmd_tx.try_send(A49Command::SendOsc {
            target: target.to_string(),
            addr: addr.to_string(),
            value,
        });
    }

    pub fn send_osc_sequence(
        &self,
        target: &str,
        msgs: Vec<(String, Option<f32>)>,
        delay_ms: u64,
    ) {
        if msgs.is_empty() {
            return;
        }
        let _ = self.cmd_tx.try_send(A49Command::SendOscSequence {
            target: target.to_string(),
            msgs,
            delay_ms,
        });
    }

    pub fn status_snapshot(&self) -> A49Status {
        self.status.lock().clone()
    }
}

impl Drop for A49Handle {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
        let _ = self.cmd_tx.try_send(A49Command::Shutdown);
    }
}

fn find_daw_port_in(midi_in: &MidiInput) -> Option<(midir::MidiInputPort, String)> {
    for port in midi_in.ports() {
        if let Ok(name) = midi_in.port_name(&port) {
            let lower = name.to_lowercase();
            if lower.contains("komplete kontrol") && lower.contains("daw") {
                return Some((port, name));
            }
        }
    }
    None
}

fn find_daw_port_out(midi_out: &MidiOutput) -> Option<(midir::MidiOutputPort, String)> {
    for port in midi_out.ports() {
        if let Ok(name) = midi_out.port_name(&port) {
            let lower = name.to_lowercase();
            if lower.contains("komplete kontrol") && lower.contains("daw") {
                return Some((port, name));
            }
        }
    }
    None
}

fn connect_a49(
    event_tx: &Sender<A49Event>,
    status: &Arc<Mutex<A49Status>>,
) -> (Option<MidiInputConnection<()>>, Option<MidiOutputConnection>) {
    let mut midi_in = match MidiInput::new("KettenRack A49 In") {
        Ok(m) => m,
        Err(e) => {
            status.lock().status_message = format!("MIDI In init fout: {e}");
            return (None, None);
        }
    };
    midi_in.ignore(Ignore::None);

    let midi_out = match MidiOutput::new("KettenRack A49 Out") {
        Ok(m) => m,
        Err(e) => {
            status.lock().status_message = format!("MIDI Out init fout: {e}");
            return (None, None);
        }
    };

    let Some((in_port, in_name)) = find_daw_port_in(&midi_in) else {
        let mut st = status.lock();
        st.connected = false;
        st.status_message = "Geen 'Komplete Kontrol A DAW' input gevonden".to_string();
        return (None, None);
    };

    let Some((out_port, out_name)) = find_daw_port_out(&midi_out) else {
        let mut st = status.lock();
        st.connected = false;
        st.status_message = "Geen 'Komplete Kontrol A DAW' output gevonden".to_string();
        return (None, None);
    };

    let tx = event_tx.clone();
    let st_rx = Arc::clone(status);
    let in_conn = match midi_in.connect(
        &in_port,
        "ketten-a49-daw-in",
        move |_stamp, message, _| {
            // Record compact rolling snapshot of last 2 raw hex packets for diagnostics
            let mut hex = String::with_capacity(20);
            for (i, b) in message.iter().take(6).enumerate() {
                if i > 0 {
                    hex.push(' ');
                }
                use std::fmt::Write;
                let _ = write!(&mut hex, "{b:02X}");
            }
            if !hex.is_empty() {
                let mut st = st_rx.lock();
                let prev = st
                    .last_raw_daw
                    .split(" | ")
                    .last()
                    .unwrap_or("")
                    .to_string();
                st.last_raw_daw = if prev.is_empty() || prev == "-" {
                    hex
                } else {
                    format!("{prev} | {hex}")
                };
            }
            if let Some(ev) = parse_nihia_message(message) {
                let _ = tx.try_send(ev);
            }
        },
        (),
    ) {
        Ok(c) => c,
        Err(e) => {
            let mut st = status.lock();
            st.connected = false;
            st.status_message = format!("Kan A49 DAW In niet openen (staat ie aan in REAPER?): {e}");
            return (None, None);
        }
    };

    let mut out_conn = match midi_out.connect(&out_port, "ketten-a49-daw-out") {
        Ok(c) => c,
        Err(e) => {
            let mut st = status.lock();
            st.connected = false;
            st.status_message = format!("Kan A49 DAW Out niet openen (staat ie aan in REAPER?): {e}");
            return (None, None);
        }
    };

    // Perform NIHIA handshake and prime slot 0..7 so OLED & buttons wake up cleanly
    let _ = out_conn.send(&HANDSHAKE_MSG);
    std::thread::sleep(Duration::from_millis(30));
    for slot in 0..8 {
        let _ = out_conn.send(&sysex_track_exist(slot));
    }
    let _ = out_conn.send(&sysex_track_sel(0, true));
    let _ = out_conn.send(&sysex_track_name(0, "KETTEN"));
    let _ = out_conn.send(&sysex_track_vol(0, "Gereed"));

    // Light up navigation buttons (◄ ► Bank/Page, Preset ▲ ▼, 4D encoder directions)
    let _ = out_conn.send(&[NIHIA_STATUS, NAV_BANKS, 3]);
    let _ = out_conn.send(&[NIHIA_STATUS, NAV_PRESETS, 3]);
    let _ = out_conn.send(&[NIHIA_STATUS, ENCODER_Y_A, 3]);
    let _ = out_conn.send(&[NIHIA_STATUS, ENCODER_X_A, 3]);
    let loop_on = status.lock().loop_led;
    let _ = out_conn.send(&button_led_msg(BTN_LOOP, loop_on));

    {
        let mut st = status.lock();
        st.connected = true;
        st.port_in_name = in_name;
        st.port_out_name = out_name;
        st.status_message = "Verbonden met A49 DAW (NIHIA actief)".to_string();
        st.oled_line1 = "KETTEN".to_string();
        st.oled_line2 = "Gereed".to_string();
    }

    (Some(in_conn), Some(out_conn))
}

fn run_a49_thread(
    cmd_rx: Receiver<A49Command>,
    event_tx: Sender<A49Event>,
    status: Arc<Mutex<A49Status>>,
    alive: Arc<AtomicBool>,
    hid_led_dirty: Arc<AtomicBool>,
    auto_connect: bool,
) {
    let udp = UdpSocket::bind("0.0.0.0:0").ok();
    let (mut in_conn, mut out_conn) = if auto_connect {
        connect_a49(&event_tx, &status)
    } else {
        (None, None)
    };

    let mut last_oled_update = Instant::now() - Duration::from_secs(1);
    let mut last_activity = Instant::now();
    let mut showing_dashboard = true;
    let mut learn_hold = false;
    let mut dashboard_lines = ("KETTEN".to_string(), "Gereed".to_string());
    let mut last_sent_oled = ("KETTEN".to_string(), "Gereed".to_string());
    let mut pending_oled: Option<(u8, String, String)> = None;

    while alive.load(Ordering::Relaxed) {
        match cmd_rx.recv_timeout(Duration::from_millis(30)) {
            Ok(cmd) => match cmd {
                A49Command::Reconnect => {
                    if let Some(mut oc) = out_conn.take() {
                        let _ = oc.send(&GOODBYE_MSG);
                    }
                    drop(in_conn.take());
                    std::thread::sleep(Duration::from_millis(40));
                    let pair = connect_a49(&event_tx, &status);
                    in_conn = pair.0;
                    out_conn = pair.1;
                    showing_dashboard = true;
                    last_activity = Instant::now();
                    last_sent_oled = ("KETTEN".to_string(), "Gereed".to_string());
                    hid_led_dirty.store(true, Ordering::Release);
                }
                A49Command::Disconnect => {
                    if let Some(mut oc) = out_conn.take() {
                        let _ = oc.send(&GOODBYE_MSG);
                    }
                    drop(in_conn.take());
                    let mut st = status.lock();
                    st.connected = false;
                    st.status_message = "Verbinding verbroken".to_string();
                }
                A49Command::ShowOled { slot, line1, line2 } => {
                    last_activity = Instant::now();
                    showing_dashboard = false;
                    pending_oled = Some((slot, line1, line2));
                }
                A49Command::UpdateDashboard { line1, line2 } => {
                    dashboard_lines = (line1, line2);
                    if showing_dashboard && !learn_hold && dashboard_lines != last_sent_oled {
                        let mut st = status.lock();
                        st.oled_line1 = dashboard_lines.0.clone();
                        st.oled_line2 = dashboard_lines.1.clone();
                        pending_oled = Some((0, dashboard_lines.0.clone(), dashboard_lines.1.clone()));
                    }
                }
                A49Command::SetLearnHold(hold) => {
                    learn_hold = hold;
                    if !hold {
                        last_activity = Instant::now();
                    }
                }
                A49Command::SetButtonLed { btn_id, on } => {
                    if let Some(oc) = &mut out_conn {
                        let _ = oc.send(&button_led_msg(btn_id, on));
                    }
                }
                A49Command::SendOsc { target, addr, value } => {
                    if let Some(sock) = &udp {
                        match encode_osc_packet(&addr, value) {
                            Ok(bytes) => {
                                match sock.send_to(&bytes, &target) {
                                    Ok(_) => {
                                        status.lock().last_osc = format!("{} -> {}", addr, target);
                                    }
                                    Err(e) => {
                                        status.lock().last_osc = format!("OSC err: {e}");
                                    }
                                }
                            }
                            Err(e) => {
                                status.lock().last_osc = e;
                            }
                        }
                    }
                }
                A49Command::SendOscSequence {
                    target,
                    msgs,
                    delay_ms,
                } => {
                    if let Some(sock) = &udp {
                        let count = msgs.len();
                        for (i, (addr, value)) in msgs.into_iter().enumerate() {
                            match encode_osc_packet(&addr, value) {
                                Ok(bytes) => match sock.send_to(&bytes, &target) {
                                    Ok(_) => {
                                        status.lock().last_osc = format!("{} -> {}", addr, target);
                                    }
                                    Err(e) => {
                                        status.lock().last_osc = format!("OSC err: {e}");
                                    }
                                },
                                Err(e) => {
                                    status.lock().last_osc = e;
                                }
                            }
                            if i + 1 < count && delay_ms > 0 {
                                std::thread::sleep(Duration::from_millis(delay_ms));
                            }
                        }
                    }
                }
                A49Command::Shutdown => break,
            },
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }

        // Auto-return to idle dashboard after 2.4 s without knob/4D activity (suppressed during Learn)
        if !showing_dashboard
            && !learn_hold
            && pending_oled.is_none()
            && last_activity.elapsed() >= Duration::from_millis(2400)
        {
            showing_dashboard = true;
            if dashboard_lines != last_sent_oled {
                let mut st = status.lock();
                st.oled_line1 = dashboard_lines.0.clone();
                st.oled_line2 = dashboard_lines.1.clone();
                pending_oled = Some((0, dashboard_lines.0.clone(), dashboard_lines.1.clone()));
            }
        }

        // Throttle OLED SysEx writes to ~25 Hz max so NI Host Integration Agent stays crisp
        if let Some((slot, l1, l2)) = pending_oled.as_ref() {
            if last_oled_update.elapsed() >= Duration::from_millis(40) {
                if let Some(oc) = &mut out_conn {
                    let _ = oc.send(&sysex_track_sel(*slot, true));
                    let _ = oc.send(&sysex_track_name(*slot, l1));
                    let _ = oc.send(&sysex_track_vol(*slot, l2));
                }
                last_sent_oled = (l1.clone(), l2.clone());
                pending_oled = None;
                last_oled_update = Instant::now();
                hid_led_dirty.store(true, Ordering::Release);
            }
        }
    }

    if let Some(mut oc) = out_conn.take() {
        let _ = oc.send(&GOODBYE_MSG);
    }
    drop(in_conn.take());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysex_track_messages_have_valid_nihia_header_and_end() {
        let ex = sysex_track_exist(2);
        assert_eq!(&ex[..10], &SYSEX_HEADER);
        assert_eq!(ex[10], SYSEX_EXIST);
        assert_eq!(ex[11], 1);
        assert_eq!(ex[12], 2);
        assert_eq!(*ex.last().unwrap(), SYSEX_END);

        let nm = sysex_track_name(0, "IR Mix");
        assert_eq!(&nm[..10], &SYSEX_HEADER);
        assert_eq!(nm[10], SYSEX_NAME);
        assert_eq!(nm[12], 0);
        assert_eq!(&nm[13..nm.len() - 1], b"IR Mix");
        assert_eq!(*nm.last().unwrap(), SYSEX_END);

        let vol = sysex_track_vol(1, "75%");
        assert_eq!(vol[10], SYSEX_VOLUME);
        assert_eq!(&vol[13..vol.len() - 1], b"75%");
        assert_eq!(*vol.last().unwrap(), SYSEX_END);
    }

    #[test]
    fn sanitize_replaces_non_ascii_bytes_for_midi_safety() {
        let cleaned = sanitize_sysex_text("Één knop♪", 16);
        assert!(cleaned.iter().all(|&b| b < 0x80));
        assert!(cleaned.contains(&b'?'));
    }

    #[test]
    fn relative_knob_decoding_matches_a49_and_s_series() {
        assert_eq!(decode_relative_knob(63), 1.0);
        assert_eq!(decode_relative_knob(1), 1.0);
        assert_eq!(decode_relative_knob(65), -1.0);
        assert_eq!(decode_relative_knob(127), -1.0);
        assert_eq!(decode_relative_knob(0), 0.0);
        assert_eq!(decode_relative_knob(64), 0.0);

        assert_eq!(
            parse_nihia_message(&[0xBF, 80, 63]),
            Some(A49Event::KnobTurn {
                slot: 0,
                shifted: false,
                delta: 1.0
            })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, 95, 65]),
            Some(A49Event::KnobTurn {
                slot: 7,
                shifted: true,
                delta: -1.0
            })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, BTN_PLAY, 1]),
            Some(A49Event::ButtonPress { id: BTN_PLAY })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, BTN_PLAY, 0]),
            None
        );
    }

    #[test]
    fn osc_packet_encodes_valid_udp_payload() {
        let pkt = encode_osc_packet("/play", Some(1.0)).expect("OSC packet should encode");
        assert!(pkt.starts_with(b"/play\0"));
        assert!(pkt.len() >= 12);
    }

    #[test]
    fn format_bar_value_renders_compact_ascii_bar() {
        let b0 = format_bar_value(0.0, "0%");
        let b5 = format_bar_value(0.5, "50%");
        let b1 = format_bar_value(1.0, "100%");
        assert_eq!(b0, "[--------] 0%");
        assert_eq!(b5, "[####----] 50%");
        assert_eq!(b1, "[########] 100%");
        for s in [&b0, &b5, &b1] {
            assert!(s.len() <= 20, "Bar too wide for A49 OLED: {s}");
            assert!(s.is_ascii());
        }
    }

    #[test]
    fn nav_bank_and_preset_buttons_parse_directions() {
        assert_eq!(
            parse_nihia_message(&[0xBF, NAV_BANKS, 127]),
            Some(A49Event::NavBank { dir: -1 })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, NAV_BANKS, 1]),
            Some(A49Event::NavBank { dir: 1 })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, NAV_PRESETS, 127]),
            Some(A49Event::NavPreset { dir: -1 })
        );
        assert_eq!(
            parse_nihia_message(&[0xBF, NAV_PRESETS, 1]),
            Some(A49Event::NavPreset { dir: 1 })
        );
    }
}
