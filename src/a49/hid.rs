use crate::a49::{A49Event, A49Status};
use parking_lot::Mutex;
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Verified Komplete Kontrol A49 (VID 0x17CC, PID 0x1740) vendor HID protocol constants.
pub const A49_VID: u16 = 0x17CC;
pub const A49_PID: u16 = 0x1740;

pub const REPORT_ID_INPUT: u8 = 0x01;
pub const REPORT_ID_LED: u8 = 0x80;

pub const LED_OFF: u8 = 0x00;
pub const LED_DIM: u8 = 0x20;
pub const LED_BRIGHT: u8 = 0xFF;

// Input report 0x01 byte 1 bit masks
pub const B1_SHIFT: u8 = 0x01;

// Input report 0x01 byte 2 bit masks
pub const B2_PRESET_UP: u8 = 0x10;
pub const B2_PRESET_DOWN: u8 = 0x20;
pub const B2_LEFT: u8 = 0x40;
pub const B2_RIGHT: u8 = 0x80;

// LED payload indices (offset +1 inside output report buffer where index 0 is REPORT_ID_LED)
pub const LED_SHIFT: usize = 0;
pub const LED_UNDO: usize = 3;
pub const LED_QUANTIZE: usize = 4;
pub const LED_LOOP: usize = 6;
pub const LED_METRO: usize = 7;
pub const LED_TEMPO: usize = 8;
pub const LED_PLAY: usize = 9;
pub const LED_RECORD: usize = 10;
pub const LED_STOP: usize = 11;
pub const LED_PRESET_UP: usize = 12;
pub const LED_PRESET_DOWN: usize = 13;
pub const LED_LEFT: usize = 14;
pub const LED_RIGHT: usize = 15;
pub const LED_OCT_DOWN: usize = 19;
pub const LED_OCT_UP: usize = 20;

// Octave state indicator byte in HID input report 0x01
pub const INPUT_OCTAVE_INDEX: usize = 29;
pub const OCTAVE_BASE: u8 = 0x24;
pub const OCTAVE_STEP: i16 = 0x0C;

pub fn decode_octave_offset(indicator: u8) -> i8 {
    (((indicator as i16) - (OCTAVE_BASE as i16)) / OCTAVE_STEP).clamp(-4, 4) as i8
}

#[derive(Clone, Copy, Debug, Default)]
pub struct A49HidLedSnapshot {
    pub play: bool,
    pub rec: bool,
    pub loop_on: bool,
    pub metro: bool,
    pub octave_offset: i8,
}

/// Builds the 91-byte (or device-reported length) HID LED output report `0x80`.
/// Keeps `PRESET ▲/▼` and `◀/▶` brightly illuminated and mirrors transport LEDs.
pub fn build_led_report(leds: &A49HidLedSnapshot, report_len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; report_len.max(91)];
    buf[0] = REPORT_ID_LED;

    let set = |b: &mut [u8], payload_idx: usize, val: u8| {
        if let Some(slot) = b.get_mut(payload_idx + 1) {
            *slot = val;
        }
    };

    // Subtle dim backlight for secondary utility buttons
    set(&mut buf, LED_SHIFT, LED_DIM);
    set(&mut buf, LED_UNDO, LED_DIM);
    set(&mut buf, LED_QUANTIZE, LED_DIM);
    set(&mut buf, LED_TEMPO, LED_DIM);
    set(&mut buf, LED_STOP, LED_DIM);

    // Live Octave indicator LEDs driven from report[29]
    set(
        &mut buf,
        LED_OCT_DOWN,
        if leds.octave_offset < 0 { LED_BRIGHT } else { LED_DIM },
    );
    set(
        &mut buf,
        LED_OCT_UP,
        if leds.octave_offset > 0 { LED_BRIGHT } else { LED_DIM },
    );

    // Live transport / toggle LEDs
    set(&mut buf, LED_PLAY, if leds.play { LED_BRIGHT } else { LED_DIM });
    set(&mut buf, LED_RECORD, if leds.rec { LED_BRIGHT } else { LED_DIM });
    set(&mut buf, LED_LOOP, if leds.loop_on { LED_BRIGHT } else { LED_DIM });
    set(&mut buf, LED_METRO, if leds.metro { LED_BRIGHT } else { LED_DIM });

    // Navigation buttons always brightly lit so user knows they are live!
    set(&mut buf, LED_PRESET_UP, LED_BRIGHT);
    set(&mut buf, LED_PRESET_DOWN, LED_BRIGHT);
    set(&mut buf, LED_LEFT, LED_BRIGHT);
    set(&mut buf, LED_RIGHT, LED_BRIGHT);

    buf
}

#[derive(Default)]
pub struct A49HidButtonDecoder {
    prev_b2: u8,
    initialized: bool,
    last_octave: Option<i8>,
}

impl A49HidButtonDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_octave(&self) -> i8 {
        self.last_octave.unwrap_or(0)
    }

    /// Decodes rising edges of `PRESET ▲/▼`, `◀/▶`, and octave offset changes from HID input report `0x01`.
    pub fn decode_report(&mut self, report: &[u8]) -> Vec<A49Event> {
        let mut events = Vec::new();
        if report.len() < 3 || report[0] != REPORT_ID_INPUT {
            return events;
        }

        let b1 = report[1];
        let b2 = report[2];
        if !self.initialized {
            self.prev_b2 = b2;
            self.initialized = true;
            if report.len() > INPUT_OCTAVE_INDEX {
                self.last_octave = Some(decode_octave_offset(report[INPUT_OCTAVE_INDEX]));
            }
            return events;
        }

        let rising = b2 & !self.prev_b2;
        self.prev_b2 = b2;

        if (rising & B2_PRESET_UP) != 0 {
            events.push(A49Event::NavPreset { dir: -1 });
        }
        if (rising & B2_PRESET_DOWN) != 0 {
            events.push(A49Event::NavPreset { dir: 1 });
        }

        // Ignore LEFT/RIGHT when SHIFT is held so Shift+Left/Right doesn't clash
        let shift_held = (b1 & B1_SHIFT) != 0;
        if !shift_held {
            if (rising & B2_LEFT) != 0 {
                events.push(A49Event::NavBank { dir: -1 });
            }
            if (rising & B2_RIGHT) != 0 {
                events.push(A49Event::NavBank { dir: 1 });
            }
        }

        if report.len() > INPUT_OCTAVE_INDEX {
            let oct = decode_octave_offset(report[INPUT_OCTAVE_INDEX]);
            if self.last_octave != Some(oct) {
                self.last_octave = Some(oct);
                events.push(A49Event::OctaveChanged { offset: oct });
            }
        }

        events
    }
}

pub fn spawn_a49_hid_thread(
    event_tx: Sender<A49Event>,
    status: Arc<Mutex<A49Status>>,
    alive: Arc<AtomicBool>,
    led_dirty: Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("ketten-a49-hid".to_string())
        .spawn(move || {
            #[cfg(windows)]
            win_hid::run_loop(event_tx, status, alive, led_dirty);
            #[cfg(not(windows))]
            {
                let _ = (event_tx, status, alive, led_dirty);
            }
        })
        .ok();
}

#[cfg(windows)]
mod win_hid {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;

    const DIGCF_PRESENT: u32 = 0x02;
    const DIGCF_DEVICEINTERFACE: u32 = 0x10;

    const WAIT_OBJECT_0: u32 = 0;
    const ERROR_IO_PENDING: u32 = 997;

    #[repr(C)]
    #[derive(Default)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct SpDeviceInterfaceData {
        cb_size: u32,
        interface_class_guid: Guid,
        flags: u32,
        reserved: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct HidpCaps {
        usage: u16,
        usage_page: u16,
        input_report_byte_length: u16,
        output_report_byte_length: u16,
        feature_report_byte_length: u16,
        reserved: [u16; 17],
        number_link_collection_nodes: u16,
        number_input_button_caps: u16,
        number_input_value_caps: u16,
        number_input_data_indices: u16,
        number_output_button_caps: u16,
        number_output_value_caps: u16,
        number_output_data_indices: u16,
        number_feature_button_caps: u16,
        number_feature_value_caps: u16,
        number_feature_data_indices: u16,
    }

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: Handle,
    }

    #[link(name = "hid")]
    extern "system" {
        fn HidD_GetHidGuid(hid_guid: *mut Guid);
        fn HidD_GetPreparsedData(hid_device_object: Handle, preparsed_data: *mut Handle) -> i32;
        fn HidD_FreePreparsedData(preparsed_data: Handle) -> i32;
        fn HidP_GetCaps(preparsed_data: Handle, capabilities: *mut HidpCaps) -> i32;
    }

    #[link(name = "setupapi")]
    extern "system" {
        fn SetupDiGetClassDevsW(
            class_guid: *const Guid,
            enumerator: *const u16,
            hwnd_parent: Handle,
            flags: u32,
        ) -> Handle;
        fn SetupDiEnumDeviceInterfaces(
            device_info_set: Handle,
            device_info_data: *const c_void,
            interface_class_guid: *const Guid,
            member_index: u32,
            device_interface_data: *mut SpDeviceInterfaceData,
        ) -> i32;
        fn SetupDiGetDeviceInterfaceDetailW(
            device_info_set: Handle,
            device_interface_data: *mut SpDeviceInterfaceData,
            device_interface_detail_data: *mut c_void,
            device_interface_detail_data_size: u32,
            required_size: *mut u32,
            device_info_data: *mut c_void,
        ) -> i32;
        fn SetupDiDestroyDeviceInfoList(device_info_set: Handle) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            file_name: *const u16,
            desired_access: u32,
            share_mode: u32,
            security_attributes: *const c_void,
            creation_disposition: u32,
            flags_and_attributes: u32,
            template_file: Handle,
        ) -> Handle;
        fn CloseHandle(h_object: Handle) -> i32;
        fn CreateEventW(
            event_attributes: *const c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> Handle;
        fn ResetEvent(h_event: Handle) -> i32;
        fn WaitForSingleObject(h_handle: Handle, milliseconds: u32) -> u32;
        fn ReadFile(
            file: Handle,
            buffer: *mut u8,
            number_of_bytes_to_read: u32,
            number_of_bytes_read: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            file: Handle,
            buffer: *const u8,
            number_of_bytes_to_write: u32,
            number_of_bytes_written: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn GetOverlappedResult(
            file: Handle,
            overlapped: *mut Overlapped,
            number_of_bytes_transferred: *mut u32,
            wait: i32,
        ) -> i32;
        fn CancelIo(file: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    struct OpenedHid {
        handle: Handle,
        read_event: Handle,
        write_event: Handle,
        in_len: usize,
        out_len: usize,
    }

    impl Drop for OpenedHid {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                    CancelIo(self.handle);
                    CloseHandle(self.handle);
                }
                if !self.read_event.is_null() {
                    CloseHandle(self.read_event);
                }
                if !self.write_event.is_null() {
                    CloseHandle(self.write_event);
                }
            }
        }
    }

    fn find_and_open_a49() -> Option<OpenedHid> {
        unsafe {
            let mut guid = Guid::default();
            HidD_GetHidGuid(&mut guid);
            let dev_info = SetupDiGetClassDevsW(
                &guid,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if dev_info.is_null() || dev_info == INVALID_HANDLE_VALUE {
                return None;
            }

            let mut found = None;
            let mut idx = 0u32;
            loop {
                let mut if_data = SpDeviceInterfaceData {
                    cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32,
                    interface_class_guid: Guid::default(),
                    flags: 0,
                    reserved: 0,
                };
                if SetupDiEnumDeviceInterfaces(dev_info, null(), &guid, idx, &mut if_data) == 0 {
                    break;
                }
                idx += 1;

                let mut req_size = 0u32;
                SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &mut if_data,
                    null_mut(),
                    0,
                    &mut req_size,
                    null_mut(),
                );
                if req_size < 8 {
                    continue;
                }

                let mut detail_buf = vec![0u8; req_size as usize];
                let cb_detail: u32 = if std::mem::size_of::<usize>() == 8 { 8 } else { 6 };
                detail_buf[..4].copy_from_slice(&cb_detail.to_ne_bytes());

                if SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &mut if_data,
                    detail_buf.as_mut_ptr() as *mut c_void,
                    req_size,
                    &mut req_size,
                    null_mut(),
                ) == 0
                {
                    continue;
                }

                // UTF-16 device path starts at byte offset 4
                let path_bytes = &detail_buf[4..];
                let u16_slice: Vec<u16> = path_bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_ne_bytes([c[0], c[1]]))
                    .take_while(|&w| w != 0)
                    .collect();
                let path_lower = String::from_utf16_lossy(&u16_slice).to_ascii_lowercase();
                if !path_lower.contains("vid_17cc") || !path_lower.contains("pid_1740") {
                    continue;
                }

                let mut path_nul = u16_slice;
                path_nul.push(0);
                let handle = CreateFileW(
                    path_nul.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    null_mut(),
                );
                if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                    continue;
                }

                let mut preparsed: Handle = null_mut();
                let mut caps = HidpCaps::default();
                let mut in_len = 30usize;
                let mut out_len = 91usize;
                if HidD_GetPreparsedData(handle, &mut preparsed) != 0 {
                    let _ = HidP_GetCaps(preparsed, &mut caps);
                    let _ = HidD_FreePreparsedData(preparsed);
                    if caps.input_report_byte_length >= 30 {
                        in_len = caps.input_report_byte_length as usize;
                    }
                    if caps.output_report_byte_length >= 91 {
                        out_len = caps.output_report_byte_length as usize;
                    }
                }

                let read_event = CreateEventW(null(), 1, 0, null());
                let write_event = CreateEventW(null(), 1, 0, null());
                if read_event.is_null() || write_event.is_null() {
                    if !read_event.is_null() {
                        CloseHandle(read_event);
                    }
                    if !write_event.is_null() {
                        CloseHandle(write_event);
                    }
                    CloseHandle(handle);
                    continue;
                }

                found = Some(OpenedHid {
                    handle,
                    read_event,
                    write_event,
                    in_len,
                    out_len,
                });
                break;
            }

            SetupDiDestroyDeviceInfoList(dev_info);
            found
        }
    }

    fn write_report(dev: &OpenedHid, report: &[u8]) -> bool {
        unsafe {
            ResetEvent(dev.write_event);
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: dev.write_event,
            };
            let mut written = 0u32;
            let ok = WriteFile(
                dev.handle,
                report.as_ptr(),
                report.len() as u32,
                &mut written,
                &mut ov,
            );
            if ok != 0 {
                return true;
            }
            if GetLastError() != ERROR_IO_PENDING {
                return false;
            }
            match WaitForSingleObject(dev.write_event, 60) {
                WAIT_OBJECT_0 => {
                    let mut n = 0u32;
                    GetOverlappedResult(dev.handle, &mut ov, &mut n, 0) != 0
                }
                _ => {
                    CancelIo(dev.handle);
                    let mut n = 0u32;
                    let _ = GetOverlappedResult(dev.handle, &mut ov, &mut n, 1);
                    true
                }
            }
        }
    }

    enum ReadOutcome {
        Data(usize),
        Timeout,
        Disconnected,
    }

    fn read_report(dev: &OpenedHid, buf: &mut [u8], timeout_ms: u32) -> ReadOutcome {
        unsafe {
            ResetEvent(dev.read_event);
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: dev.read_event,
            };
            let mut read = 0u32;
            let ok = ReadFile(
                dev.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                &mut ov,
            );
            if ok != 0 {
                return ReadOutcome::Data(read as usize);
            }
            let err = GetLastError();
            if err != ERROR_IO_PENDING {
                return ReadOutcome::Disconnected;
            }
            match WaitForSingleObject(dev.read_event, timeout_ms) {
                WAIT_OBJECT_0 => {
                    let mut n = 0u32;
                    if GetOverlappedResult(dev.handle, &mut ov, &mut n, 0) != 0 {
                        ReadOutcome::Data(n as usize)
                    } else {
                        ReadOutcome::Disconnected
                    }
                }
                _ => {
                    CancelIo(dev.handle);
                    let mut n = 0u32;
                    let _ = GetOverlappedResult(dev.handle, &mut ov, &mut n, 1);
                    ReadOutcome::Timeout
                }
            }
        }
    }

    fn read_led_snapshot(status: &Arc<Mutex<A49Status>>, octave_offset: i8) -> A49HidLedSnapshot {
        let st = status.lock();
        A49HidLedSnapshot {
            play: st.play_led,
            rec: st.rec_led,
            loop_on: st.loop_led,
            metro: st.metro_led,
            octave_offset,
        }
    }

    pub fn run_loop(
        event_tx: Sender<A49Event>,
        status: Arc<Mutex<A49Status>>,
        alive: Arc<AtomicBool>,
        led_dirty: Arc<AtomicBool>,
    ) {
        let mut dev: Option<OpenedHid> = None;
        let mut decoder = A49HidButtonDecoder::new();
        let mut in_buf: Vec<u8> = Vec::new();
        let mut last_connect_try = Instant::now() - Duration::from_secs(5);
        let mut last_led_send = Instant::now() - Duration::from_secs(5);
        let mut followup_led_at: Option<Instant> = None;

        while alive.load(Ordering::Relaxed) {
            if dev.is_none() {
                if last_connect_try.elapsed() >= Duration::from_secs(2) {
                    last_connect_try = Instant::now();
                    if let Some(opened) = find_and_open_a49() {
                        in_buf.resize(opened.in_len, 0);
                        decoder = A49HidButtonDecoder::new();
                        let snap = read_led_snapshot(&status, decoder.current_octave());
                        let pkt = build_led_report(&snap, opened.out_len);
                        let _ = write_report(&opened, &pkt);
                        last_led_send = Instant::now();
                        // One follow-up write after 120 ms so nav LEDs win over initial NI refresh
                        followup_led_at = Some(Instant::now() + Duration::from_millis(120));
                        status.lock().hid_connected = true;
                        dev = Some(opened);
                    } else {
                        status.lock().hid_connected = false;
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(80));
                }
                continue;
            }

            let dirty = led_dirty.swap(false, Ordering::AcqRel);
            let followup_due = followup_led_at
                .map(|t| Instant::now() >= t)
                .unwrap_or(false);
            let keepalive_due = last_led_send.elapsed() >= Duration::from_millis(1800);
            if dirty || followup_due || keepalive_due {
                if followup_due {
                    followup_led_at = None;
                }
                if dirty {
                    // Slight delay so our LED write wins if NIHostIntegrationAgent also reacted
                    std::thread::sleep(Duration::from_millis(55));
                }
                if let Some(d) = dev.as_ref() {
                    let snap = read_led_snapshot(&status, decoder.current_octave());
                    let pkt = build_led_report(&snap, d.out_len);
                    if !write_report(d, &pkt) {
                        dev = None;
                        status.lock().hid_connected = false;
                        continue;
                    }
                    last_led_send = Instant::now();
                }
            }

            let outcome = if let Some(d) = dev.as_ref() {
                read_report(d, &mut in_buf, 40)
            } else {
                ReadOutcome::Disconnected
            };

            match outcome {
                ReadOutcome::Data(n) if n >= 3 => {
                    let events = decoder.decode_report(&in_buf[..n]);
                    let mut octave_changed = false;
                    for ev in events {
                        let tag = match ev {
                            A49Event::NavPreset { dir: -1 } => "HID: PRESET UP",
                            A49Event::NavPreset { dir: 1 } => "HID: PRESET DN",
                            A49Event::NavBank { dir: -1 } => "HID: LEFT",
                            A49Event::NavBank { dir: 1 } => "HID: RIGHT",
                            A49Event::OctaveChanged { .. } => {
                                octave_changed = true;
                                "HID: OCTAVE"
                            }
                            _ => "HID: BTN",
                        };
                        status.lock().last_raw_daw = tag.to_string();
                        let _ = event_tx.try_send(ev);
                    }
                    if octave_changed {
                        if let Some(d) = dev.as_ref() {
                            let snap = read_led_snapshot(&status, decoder.current_octave());
                            let pkt = build_led_report(&snap, d.out_len);
                            if !write_report(d, &pkt) {
                                dev = None;
                                status.lock().hid_connected = false;
                            }
                        }
                    }
                }
                ReadOutcome::Data(_) | ReadOutcome::Timeout => {}
                ReadOutcome::Disconnected => {
                    dev = None;
                    status.lock().hid_connected = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_decoder_detects_rising_edges_for_all_four_nav_buttons() {
        let mut dec = A49HidButtonDecoder::new();
        let mut r = [0u8; 30];
        r[0] = REPORT_ID_INPUT;

        // First packet initializes baseline (no spurious event)
        assert!(dec.decode_report(&r).is_empty());

        // PRESET UP press + hold (second report emits nothing)
        r[2] = B2_PRESET_UP;
        assert_eq!(dec.decode_report(&r), vec![A49Event::NavPreset { dir: -1 }]);
        assert!(dec.decode_report(&r).is_empty());

        // Release then PRESET DOWN
        r[2] = 0;
        assert!(dec.decode_report(&r).is_empty());
        r[2] = B2_PRESET_DOWN;
        assert_eq!(dec.decode_report(&r), vec![A49Event::NavPreset { dir: 1 }]);

        // LEFT and RIGHT
        r[2] = B2_LEFT;
        assert_eq!(dec.decode_report(&r), vec![A49Event::NavBank { dir: -1 }]);
        r[2] = B2_RIGHT;
        assert_eq!(dec.decode_report(&r), vec![A49Event::NavBank { dir: 1 }]);

        // SHIFT + LEFT is ignored so it doesn't clash
        r[1] = B1_SHIFT;
        r[2] = 0;
        assert!(dec.decode_report(&r).is_empty());
        r[2] = B2_LEFT;
        assert!(dec.decode_report(&r).is_empty());
    }

    #[test]
    fn hid_led_report_lights_nav_buttons_and_syncs_transport_leds() {
        let snap = A49HidLedSnapshot {
            play: true,
            rec: false,
            loop_on: true,
            metro: false,
            octave_offset: 0,
        };
        let pkt = build_led_report(&snap, 91);
        assert_eq!(pkt.len(), 91);
        assert_eq!(pkt[0], REPORT_ID_LED);
        assert_eq!(pkt[LED_PRESET_UP + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_PRESET_DOWN + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_LEFT + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_RIGHT + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_PLAY + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_RECORD + 1], LED_DIM);
        assert_eq!(pkt[LED_LOOP + 1], LED_BRIGHT);
        assert_eq!(pkt[LED_METRO + 1], LED_DIM);
        assert_eq!(pkt[LED_OCT_DOWN + 1], LED_DIM);
        assert_eq!(pkt[LED_OCT_UP + 1], LED_DIM);
    }

    #[test]
    fn hid_decoder_emits_octave_changed_and_led_report_reflects_octave() {
        assert_eq!(decode_octave_offset(0x0C), -2);
        assert_eq!(decode_octave_offset(0x18), -1);
        assert_eq!(decode_octave_offset(0x24), 0);
        assert_eq!(decode_octave_offset(0x30), 1);
        assert_eq!(decode_octave_offset(0x3C), 2);

        let mut dec = A49HidButtonDecoder::new();
        let mut r = [0u8; 30];
        r[0] = REPORT_ID_INPUT;
        r[INPUT_OCTAVE_INDEX] = 0x24;
        assert!(dec.decode_report(&r).is_empty());
        assert_eq!(dec.current_octave(), 0);

        r[INPUT_OCTAVE_INDEX] = 0x18;
        assert_eq!(dec.decode_report(&r), vec![A49Event::OctaveChanged { offset: -1 }]);
        assert_eq!(dec.current_octave(), -1);
        let pkt_down = build_led_report(
            &A49HidLedSnapshot {
                octave_offset: -1,
                ..Default::default()
            },
            91,
        );
        assert_eq!(pkt_down[LED_OCT_DOWN + 1], LED_BRIGHT);
        assert_eq!(pkt_down[LED_OCT_UP + 1], LED_DIM);

        r[INPUT_OCTAVE_INDEX] = 0x30;
        assert_eq!(dec.decode_report(&r), vec![A49Event::OctaveChanged { offset: 1 }]);
        assert_eq!(dec.current_octave(), 1);
        let pkt_up = build_led_report(
            &A49HidLedSnapshot {
                octave_offset: 1,
                ..Default::default()
            },
            91,
        );
        assert_eq!(pkt_up[LED_OCT_DOWN + 1], LED_DIM);
        assert_eq!(pkt_up[LED_OCT_UP + 1], LED_BRIGHT);
    }
}
