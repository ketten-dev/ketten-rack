use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use crossbeam_channel::Sender;
use nih_plug::prelude::AtomicF32;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Lists all available Windows audio capture devices safely.
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.sort();
    names
}

/// Returns the system default input device name, if any.
pub fn default_input_device_name() -> Option<String> {
    cpal::default_host()
        .default_input_device()
        .and_then(|d| d.name().ok())
}

/// Direct Windows WASAPI microphone recorder running on its own background thread.
/// Completely independent of REAPER's track audio/MIDI input routing.
pub struct MicRecorder {
    stop_flag: Arc<AtomicBool>,
}

impl MicRecorder {
    pub fn start(
        device_name: &str,
        max_secs: f32,
        peak_out: Arc<AtomicF32>,
        secs_out: Arc<AtomicF32>,
        on_finish: Sender<(Vec<f32>, Vec<f32>, f32)>,
        on_error: Sender<String>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let target_name = device_name.to_string();

        std::thread::Builder::new()
            .name("ketten-wasapi-mic".to_string())
            .spawn(move || {
                run_mic_capture(target_name, max_secs, stop_bg, peak_out, secs_out, on_finish, on_error);
            })
            .ok();

        Self { stop_flag }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
    }
}

impl Drop for MicRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
    }
}

fn find_input_device(target_name: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if target_name.is_empty() {
        return host.default_input_device();
    }
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name == target_name {
                    return Some(dev);
                }
            }
        }
    }
    host.default_input_device()
}

fn run_mic_capture(
    device_name: String,
    max_secs: f32,
    stop_flag: Arc<AtomicBool>,
    peak_out: Arc<AtomicF32>,
    secs_out: Arc<AtomicF32>,
    on_finish: Sender<(Vec<f32>, Vec<f32>, f32)>,
    on_error: Sender<String>,
) {
    let Some(device) = find_input_device(&device_name) else {
        let _ = on_error.try_send(format!(
            "Kan mic '{device_name}' niet vinden. Kies een andere Mic of REAPER Track In."
        ));
        return;
    };

    let supported = match device.default_input_config() {
        Ok(c) => c,
        Err(e) => {
            let _ = on_error.try_send(format!(
                "Kan mic '{device_name}' niet openen ({e}). Kies bijv. WEB CAM of REAPER Track In."
            ));
            return;
        }
    };

    let sample_rate = supported.sample_rate().0 as f32;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();

    let max_frames = (sample_rate * max_secs.max(1.0)) as usize;
    let buf_l = Arc::new(Mutex::new(Vec::<f32>::with_capacity(max_frames.min(480_000))));
    let buf_r = Arc::new(Mutex::new(Vec::<f32>::with_capacity(max_frames.min(480_000))));

    let err_tx = on_error.clone();
    let err_fn = move |err: cpal::StreamError| {
        let _ = err_tx.try_send(format!("Mic stream fout: {err}"));
    };

    let stream: Result<Stream, cpal::BuildStreamError> = match sample_format {
        SampleFormat::F32 => {
            let bl = Arc::clone(&buf_l);
            let br = Arc::clone(&buf_r);
            let sf = Arc::clone(&stop_flag);
            let po = Arc::clone(&peak_out);
            let so = Arc::clone(&secs_out);
            device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    let mut l = bl.lock();
                    let mut r = br.lock();
                    let mut peak = 0.0_f32;
                    for frame in data.chunks(channels.max(1)) {
                        if l.len() >= max_frames {
                            sf.store(true, Ordering::Release);
                            break;
                        }
                        let sl = frame.first().copied().unwrap_or(0.0);
                        let sr = if channels >= 2 { frame[1] } else { sl };
                        l.push(sl);
                        r.push(sr);
                        peak = peak.max(sl.abs()).max(sr.abs());
                    }
                    let prev = po.load(Ordering::Relaxed);
                    po.store(peak.max(prev * 0.82).min(1.0), Ordering::Relaxed);
                    so.store(l.len() as f32 / sample_rate.max(8000.0), Ordering::Relaxed);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let bl = Arc::clone(&buf_l);
            let br = Arc::clone(&buf_r);
            let sf = Arc::clone(&stop_flag);
            let po = Arc::clone(&peak_out);
            let so = Arc::clone(&secs_out);
            device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    let mut l = bl.lock();
                    let mut r = br.lock();
                    let mut peak = 0.0_f32;
                    for frame in data.chunks(channels.max(1)) {
                        if l.len() >= max_frames {
                            sf.store(true, Ordering::Release);
                            break;
                        }
                        let sl = frame.first().copied().unwrap_or(0) as f32 / 32_768.0;
                        let sr = if channels >= 2 {
                            frame[1] as f32 / 32_768.0
                        } else {
                            sl
                        };
                        l.push(sl);
                        r.push(sr);
                        peak = peak.max(sl.abs()).max(sr.abs());
                    }
                    let prev = po.load(Ordering::Relaxed);
                    po.store(peak.max(prev * 0.82).min(1.0), Ordering::Relaxed);
                    so.store(l.len() as f32 / sample_rate.max(8000.0), Ordering::Relaxed);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let bl = Arc::clone(&buf_l);
            let br = Arc::clone(&buf_r);
            let sf = Arc::clone(&stop_flag);
            let po = Arc::clone(&peak_out);
            let so = Arc::clone(&secs_out);
            device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    let mut l = bl.lock();
                    let mut r = br.lock();
                    let mut peak = 0.0_f32;
                    for frame in data.chunks(channels.max(1)) {
                        if l.len() >= max_frames {
                            sf.store(true, Ordering::Release);
                            break;
                        }
                        let sl = (frame.first().copied().unwrap_or(32_768) as f32 - 32_768.0) / 32_768.0;
                        let sr = if channels >= 2 {
                            (frame[1] as f32 - 32_768.0) / 32_768.0
                        } else {
                            sl
                        };
                        l.push(sl);
                        r.push(sr);
                        peak = peak.max(sl.abs()).max(sr.abs());
                    }
                    let prev = po.load(Ordering::Relaxed);
                    po.store(peak.max(prev * 0.82).min(1.0), Ordering::Relaxed);
                    so.store(l.len() as f32 / sample_rate.max(8000.0), Ordering::Relaxed);
                },
                err_fn,
                None,
            )
        }
        other => {
            let _ = on_error.try_send(format!(
                "Niet-ondersteund mic formaat ({other:?}) voor '{device_name}'."
            ));
            return;
        }
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            let _ = on_error.try_send(format!(
                "Kan mic stream '{device_name}' niet bouwen ({e}). Probeer een andere Mic."
            ));
            return;
        }
    };

    if let Err(e) = stream.play() {
        let _ = on_error.try_send(format!(
            "Kan mic '{device_name}' niet starten ({e}). Mogelijk in gebruik door ASIO."
        ));
        return;
    }

    while !stop_flag.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(25));
    }

    // Stop and release device immediately before delivering take
    drop(stream);

    let out_l = std::mem::take(&mut *buf_l.lock());
    let out_r = std::mem::take(&mut *buf_r.lock());
    let _ = on_finish.try_send((out_l, out_r, sample_rate));
}
