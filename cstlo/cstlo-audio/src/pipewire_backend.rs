//! The PipeWire backend: a native PipeWire playback stream (role "Music"), no PulseAudio or ALSA layer in between.
//! Enabled by the `pipewire` feature (needs libpipewire and clang at build time, a PipeWire daemon at run time).
//! Pick it with `LO_AUDIO_BACKEND=pipewire`. PipeWire converts to the device's rate itself.
//!
//! `start` fails if there is no daemon or the stream reports an error. It cannot tell whether a session manager
//! has connected the stream to a speaker: an unconnected stream looks ready too, and is simply silent.
use crate::backend::{Backend, Running, SharedEngine, render_shared};
use pipewire as pw;
use pw::{properties::properties, spa};
use spa::pod::Pod;
use std::thread::JoinHandle;
use std::time::Duration;

pub struct PipeWireBackend;

struct Stream {
    quit: Option<pw::channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(q) = self.quit.take() {
            q.send(()).ok();
        }
        if let Some(t) = self.thread.take() {
            t.join().ok();
        }
    }
}

struct State {
    engine: SharedEngine,
    scratch: Vec<f32>,
    /// Told once whether the stream ever got as far as being usable.
    status: Option<std::sync::mpsc::Sender<Result<(), String>>>,
}

type Ready = Result<(pw::channel::Sender<()>, std::sync::mpsc::Receiver<Result<(), String>>), String>;

fn run(engine: SharedEngine, rate: u32, self_driven: bool, ready: std::sync::mpsc::Sender<Ready>) -> Result<(), String> {
    let (status_tx, status_rx) = std::sync::mpsc::channel();
    let e = |what: &str, err: pw::Error| format!("PipeWire {what}: {err}");
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|x| e("main loop", x))?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|x| e("context", x))?;
    let core = context.connect_rc(None).map_err(|x| format!("no PipeWire daemon to talk to ({x})"))?;
    let mut props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_ROLE => "Music",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::AUDIO_CHANNELS => "2",
    };
    if self_driven {
        // the stream times itself instead of waiting for a device: only for tests on a machine with no sink
        props.insert("node.driver", "true");
        props.insert("node.always-process", "true");
        props.insert("node.pause-on-idle", "false");
    }
    let stream = pw::stream::StreamBox::new(&core, "lo-audio", props).map_err(|x| e("stream", x))?;

    let _listener = stream
        .add_local_listener_with_user_data(State { engine, scratch: Vec::new(), status: Some(status_tx) })
        .state_changed(|_, st, old, new| {
            match &new {
                pw::stream::StreamState::Error(why) => match st.status.take() {
                    Some(tx) => drop(tx.send(Err(format!("PipeWire stream failed: {why}")))),
                    None => eprintln!("music: PipeWire stream error: {why}"),
                },
                pw::stream::StreamState::Paused | pw::stream::StreamState::Streaming => {
                    if let Some(tx) = st.status.take() {
                        tx.send(Ok(())).ok();
                    }
                }
                _ => {}
            }
            if std::env::var_os("LO_AUDIO_DEBUG").is_some() {
                eprintln!("pipewire stream: {old:?} -> {new:?}");
            }
        })
        .process(|stream, st| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else { return };
            let stride = 2 * std::mem::size_of::<f32>();
            let frames = match data.data() {
                Some(bytes) => {
                    let frames = bytes.len() / stride;
                    st.scratch.clear();
                    st.scratch.resize(frames * 2, 0.0);
                    render_shared(&st.engine, &mut st.scratch);
                    for (dst, v) in bytes.chunks_exact_mut(4).zip(&st.scratch) {
                        dst.copy_from_slice(&v.to_le_bytes());
                    }
                    frames
                }
                None => 0,
            };
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as _;
            *chunk.size_mut() = (stride * frames) as _;
        })
        .register()
        .map_err(|x| e("listener", x))?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(rate);
    info.set_channels(2);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa_sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = spa_sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let values: Vec<u8> = pw::spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &pw::spa::pod::Value::Object(pw::spa::pod::Object { type_: spa_sys::SPA_TYPE_OBJECT_Format, id: spa_sys::SPA_PARAM_EnumFormat, properties: info.into() }),
    )
    .map_err(|x| format!("PipeWire format: {x:?}"))?
    .0
    .into_inner();
    let mut params = [Pod::from_bytes(&values).ok_or("PipeWire format pod")?];
    stream
        .connect(spa::utils::Direction::Output, None, pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS, &mut params)
        .map_err(|x| e("connect", x))?;

    let (tx, rx) = pw::channel::channel::<()>();
    let ml = mainloop.clone();
    let _attached = rx.attach(mainloop.loop_(), move |_| ml.quit());
    ready.send(Ok((tx, status_rx))).ok();
    mainloop.run();
    Ok(())
}

impl PipeWireBackend {
    fn start_inner(engine: SharedEngine, rate: u32, self_driven: bool) -> Result<Running, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx2 = tx.clone();
        let thread = std::thread::Builder::new()
            .name("lo-audio-pipewire".into())
            .spawn(move || {
                if let Err(e) = run(engine, rate, self_driven, tx) {
                    tx2.send(Err(e)).ok();
                }
            })
            .map_err(|e| format!("thread: {e}"))?;
        let (quit, status) = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(both)) => both,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("PipeWire did not start in time".into()),
        };
        // from here on, returning early drops `running`, which stops the thread
        let running = Stream { quit: Some(quit), thread: Some(thread) };
        match status.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Box::new(running)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("PipeWire never accepted the stream".into()),
        }
    }
}

impl Backend for PipeWireBackend {
    fn name(&self) -> &'static str {
        "pipewire"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        PipeWireBackend::start_inner(engine, rate, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Runs a real `pipewire` daemon and WirePlumber in a private runtime dir, with a null sink, so the stream is
    /// linked and its process callback really runs and pulls from the engine. Skipped if `pipewire` is missing.
    // In the build container this connected to the daemon and reached `Paused` but never `Streaming`: no real
    // session (D-Bus, a sound device) was available for WirePlumber to link the stream. Run it with
    // `cargo test --features pipewire -- --ignored` on a desktop with PipeWire running (it then needs no daemon of its own).
    #[test]
    #[ignore = "needs a full PipeWire session"]
    fn a_real_pipewire_daemon_calls_the_stream_and_dropping_it_stops_the_pulling() {
        let dir = std::env::temp_dir().join(format!("lo-pw-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set before any PipeWire call, in a test module whose tests all use their own dir.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let spawn = |prog: &str| std::process::Command::new(prog).env("XDG_RUNTIME_DIR", &dir).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        let Ok(mut daemon) = spawn("pipewire") else {
            eprintln!("pipewire is not installed; skipping the live test");
            return;
        };
        std::thread::sleep(Duration::from_millis(1000));
        // a session manager links streams to sinks; a null sink gives it somewhere to link to
        let mut manager = spawn("wireplumber").ok();
        std::thread::sleep(Duration::from_millis(1500));
        std::process::Command::new("pw-cli")
            .env("XDG_RUNTIME_DIR", &dir)
            .args(["create-node", "adapter", "{ factory.name=support.null-audio-sink node.name=lo-null media.class=Audio/Sink object.linger=true audio.position=[FL FR] }"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok();
        std::thread::sleep(Duration::from_millis(1000));
        let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(44_100)));
        let outcome = PipeWireBackend::start_inner(engine.clone(), 44_100, false).map(|running| {
            let mut spent = 0.0;
            for _ in 0..150 {
                std::thread::sleep(Duration::from_millis(20));
                spent = engine.lock().unwrap().time();
                if spent > 0.3 {
                    break;
                }
            }
            drop(running);
            let after = engine.lock().unwrap().time();
            std::thread::sleep(Duration::from_millis(200));
            (spent, after, engine.lock().unwrap().time())
        });
        if let Some(m) = manager.as_mut() {
            m.kill().ok();
            m.wait().ok();
        }
        daemon.kill().ok();
        daemon.wait().ok();
        let (spent, after, later) = outcome.expect("the stream connects to the daemon");
        assert!(spent > 0.1, "the engine was asked for {spent} s");
        assert_eq!(after, later);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn with_no_pipewire_daemon_the_error_says_so() {
        let dir = std::env::temp_dir().join(format!("lo-pw-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: tests in this module set their own runtime dir before any PipeWire call.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(44_100)));
        let err = PipeWireBackend.start(engine, 44_100).err().expect("no daemon, so no stream");
        assert!(err.contains("PipeWire"), "{err}");
        std::fs::remove_dir_all(dir).ok();
    }
}
