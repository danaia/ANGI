//! Microphone capture through `arecord`, with a live loudness reading for the waveform.
//!
//! `arecord` is the one capture path ANGI already ships (PulseAudio on the device, PipeWire on a
//! workstation). Audio stays in memory; nothing is written to disk.
use std::{
    io::{self, Read},
    os::fd::AsRawFd,
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

pub(super) const RATE: u32 = 16_000;
/// One loudness reading per 50 ms, so the waveform moves about twenty times a second.
const WINDOW_SAMPLES: usize = RATE as usize / 20;
/// Quieter than this over the whole recording means nobody spoke (about -40 dBFS).
const SILENT_PEAK: i16 = 330;
/// Under this there is nothing to transcribe (a click of the button).
pub(super) const MIN_SAMPLES: usize = RATE as usize * 3 / 10;

const STREAM_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_SAMPLES: usize = RATE as usize * 300;

pub(super) enum Heard {
    Level(f32),
    Finished(io::Result<Vec<i16>>),
}

/// Map an RMS amplitude (0..=32768) to 0..=1 on a decibel scale: -55 dBFS is silence, -15 is full.
pub(super) fn level(rms: f32) -> f32 {
    if rms < 1.0 {
        return 0.0;
    }
    ((20.0 * (rms / 32768.0).log10() + 55.0) / 40.0).clamp(0.0, 1.0)
}

fn rms(samples: &[i16]) -> f32 {
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len().max(1) as f64).sqrt() as f32
}

pub(super) fn is_silent(samples: &[i16]) -> bool {
    samples
        .iter()
        .all(|&s| s.unsigned_abs() < SILENT_PEAK as u16)
}

/// A mono 16-bit WAV file around the samples.
pub(super) fn wav(samples: &[i16]) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// The worker owns the child from startup through cleanup. Dropping the sender also stops it.
pub(super) fn record(events: Sender<Heard>) -> Sender<()> {
    let mut command = Command::new("arecord");
    command.args([
        "-q",
        "-t",
        "raw",
        "-f",
        "S16_LE",
        "-r",
        "16000",
        "-c",
        "1",
        "--period-time=50000",
    ]);
    start(command, events, STREAM_TIMEOUT)
}

fn start(mut command: Command, events: Sender<Heard>, timeout: Duration) -> Sender<()> {
    let (stop, requests) = mpsc::channel();
    std::thread::spawn(move || {
        let result = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut child| {
                let out = child.stdout.take().expect("recorder stdout is piped");
                capture(&mut child, out, &requests, &events, timeout)
            });
        let _ = events.send(Heard::Finished(result));
    });
    stop
}

fn wait_for_pcm(out: &ChildStdout, timeout_ms: i32) -> io::Result<bool> {
    let mut fd = libc::pollfd {
        fd: out.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: fd is a valid pollfd and out owns its file descriptor.
    match unsafe { libc::poll(&mut fd, 1, timeout_ms) } {
        -1 => {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(error)
            }
        }
        ready => Ok(ready > 0),
    }
}

#[derive(Default)]
struct Pcm {
    samples: Vec<i16>,
    previous_byte: Option<u8>,
}

impl Pcm {
    fn read(&mut self, out: &mut ChildStdout) -> io::Result<bool> {
        let mut bytes = [0u8; 4096];
        let length = out.read(&mut bytes)?;
        if length == 0 {
            return Ok(false);
        }
        let mut data = &bytes[..length];
        if let Some(low) = self.previous_byte.take() {
            self.samples.push(i16::from_le_bytes([low, data[0]]));
            data = &data[1..];
        }
        let chunks = data.chunks_exact(2);
        self.previous_byte = chunks.remainder().first().copied();
        self.samples
            .extend(chunks.map(|pair| i16::from_le_bytes([pair[0], pair[1]])));
        Ok(true)
    }
}

fn capture(
    child: &mut Child,
    mut out: ChildStdout,
    stop: &Receiver<()>,
    events: &Sender<Heard>,
    timeout: Duration,
) -> io::Result<Vec<i16>> {
    let mut pcm = Pcm::default();
    let mut window_start = 0;
    let mut last_read = Instant::now();
    let result = loop {
        if stop.try_recv() != Err(TryRecvError::Empty) || pcm.samples.len() >= MAX_SAMPLES {
            break Ok(());
        }
        match wait_for_pcm(&out, 50).and_then(|ready| {
            if ready {
                pcm.read(&mut out).map(Some)
            } else {
                Ok(None)
            }
        }) {
            Ok(Some(true)) => last_read = Instant::now(),
            Ok(Some(false)) => break Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(None) if last_read.elapsed() >= timeout => {
                break Err(io::ErrorKind::TimedOut.into());
            }
            Ok(None) => continue,
            Err(error) => break Err(error),
        }
        while pcm.samples.len() - window_start >= WINDOW_SAMPLES {
            let end = window_start + WINDOW_SAMPLES;
            let _ = events.send(Heard::Level(level(rms(&pcm.samples[window_start..end]))));
            window_start = end;
        }
    };
    // This is raw PCM, so there is no file header for arecord to finalize on exit.
    let _ = child.kill();
    child.wait()?;
    result?;
    while pcm.samples.len() < MAX_SAMPLES && wait_for_pcm(&out, 0)? && pcm.read(&mut out)? {}
    pcm.samples.truncate(MAX_SAMPLES);
    Ok(pcm.samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next_event(events: &Receiver<Heard>) -> Heard {
        events
            .recv_timeout(Duration::from_secs(3))
            .expect("capture worker answered")
    }

    #[test]
    fn a_stalled_recorder_releases_the_stream_for_repeated_captures() {
        let mut stalled = Command::new("sleep");
        stalled.arg("30");
        let (events, heard) = mpsc::channel();
        let keep_open = start(stalled, events, Duration::from_millis(100));
        match next_event(&heard) {
            Heard::Finished(Err(error)) => assert_eq!(error.kind(), io::ErrorKind::TimedOut),
            _ => panic!("expected the stalled stream to time out"),
        }
        drop(keep_open);

        for sample in 1..=4 {
            let mut recorder = Command::new("sh");
            recorder.args(["-c", &format!(
                r#"i=0; while [ "$i" -lt {WINDOW_SAMPLES} ]; do printf '\00{sample}\000'; i=$((i+1)); done; exec sleep 30"#
            )]);
            let (events, heard) = mpsc::channel();
            let stop = start(recorder, events, STREAM_TIMEOUT);
            assert!(matches!(next_event(&heard), Heard::Level(_)));
            drop(stop);
            match next_event(&heard) {
                Heard::Finished(Ok(samples)) => assert_eq!(samples, vec![sample; WINDOW_SAMPLES]),
                _ => panic!("expected PCM from the current capture"),
            }
        }
    }

    #[test]
    fn loudness_runs_from_silence_to_full_on_a_decibel_scale() {
        assert_eq!(level(0.0), 0.0);
        assert!(level(20.0) < 0.05, "room noise stays flat");
        let speech = level(3000.0);
        assert!(
            speech > 0.6 && speech < 0.95,
            "ordinary speech lands high but not pinned: {speech}"
        );
        assert_eq!(level(32768.0), 1.0);
        assert!(level(300.0) < level(3000.0));
    }

    #[test]
    fn a_recording_with_no_voice_is_silent() {
        assert!(is_silent(&[0, 10, -20, 300]));
        assert!(!is_silent(&[0, 10, -2000]));
        assert!(is_silent(&[]));
    }

    #[test]
    fn the_wav_header_describes_the_samples() {
        let file = wav(&[1, -1, 2]);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(&file[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()), 6);
        assert_eq!(file.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([file[46], file[47]]), -1);
    }
}
