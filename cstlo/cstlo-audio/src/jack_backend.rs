//! The JACK backend: the engine appears as a JACK client called `lo-audio` with two output ports, connected to the
//! first physical playback ports. Enabled by the `jack` feature (needs libjack at build time and a running JACK
//! server, or PipeWire's JACK layer, at run time). Pick it with `LO_AUDIO_BACKEND=jack`.
use crate::backend::{Backend, Pull, Running, SharedEngine};
use jack::{AudioOut, Client, ClientOptions, Control, PortFlags, ProcessScope};

pub struct JackBackend;

struct Process {
    pull: Pull,
    left: jack::Port<AudioOut>,
    right: jack::Port<AudioOut>,
    buf: Vec<f32>,
}

impl jack::ProcessHandler for Process {
    fn process(&mut self, _: &Client, ps: &ProcessScope) -> Control {
        let n = ps.n_frames() as usize;
        self.buf.clear();
        self.buf.resize(n * 2, 0.0);
        self.pull.fill(&mut self.buf);
        let l = self.left.as_mut_slice(ps);
        let r = self.right.as_mut_slice(ps);
        for i in 0..n {
            l[i] = self.buf[i * 2];
            r[i] = self.buf[i * 2 + 1];
        }
        Control::Continue
    }
}

impl Backend for JackBackend {
    fn name(&self) -> &'static str {
        "jack"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        let (client, _) = Client::new("lo-audio", ClientOptions::NO_START_SERVER).map_err(|e| format!("no JACK server to talk to ({e})"))?;
        let left = client.register_port("out_1", AudioOut::default()).map_err(|e| format!("JACK port: {e}"))?;
        let right = client.register_port("out_2", AudioOut::default()).map_err(|e| format!("JACK port: {e}"))?;
        let names = (left.name().map_err(|e| e.to_string())?, right.name().map_err(|e| e.to_string())?);
        let device_rate = client.sample_rate() as u32;
        let handler = Process { pull: Pull::new(engine, rate, device_rate), left, right, buf: Vec::with_capacity(8192) };
        let active = client.activate_async((), handler).map_err(|e| format!("JACK activate: {e}"))?;
        // connect to the first two physical playback ports, if there are any
        let c = active.as_client();
        let phys = c.ports(None, None, PortFlags::IS_INPUT | PortFlags::IS_PHYSICAL);
        for (mine, theirs) in [names.0, names.1].iter().zip(phys.iter()) {
            c.connect_ports_by_name(mine, theirs).ok();
        }
        Ok(Box::new(active))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Starts a private JACK server on its dummy driver (no sound card needed), so the client really registers,
    /// runs its process callback and shuts down. Skipped with a note if `jackd` is not installed.
    #[test]
    fn the_jack_client_is_called_by_a_real_server_and_stops_when_dropped() {
        let dir = std::env::temp_dir().join(format!("lo-jack-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: only this test touches the environment, before any JACK call.
        unsafe {
            std::env::set_var("JACK_DEFAULT_SERVER", "lo-test");
            std::env::set_var("JACK_PROMISCUOUS_SERVER", "");
            std::env::set_var("XDG_RUNTIME_DIR", &dir);
        }
        let server = std::process::Command::new("jackd").args(["-n", "lo-test", "-d", "dummy", "-r", "44100", "-p", "512"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        let Ok(mut server) = server else {
            eprintln!("jackd is not installed; skipping the live JACK test");
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(44_100)));
        let result = JackBackend.start(engine.clone(), 44_100);
        let outcome = result.map(|running| {
            let mut spent = 0.0;
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                spent = engine.lock().unwrap().time();
                if spent > 0.3 {
                    break;
                }
            }
            drop(running);
            let after = engine.lock().unwrap().time();
            std::thread::sleep(std::time::Duration::from_millis(150));
            (spent, after, engine.lock().unwrap().time())
        });
        server.kill().ok();
        server.wait().ok();
        let (spent, after, later) = outcome.expect("JACK client starts against the dummy server");
        assert!(spent > 0.1, "the engine was asked for {spent} s");
        assert_eq!(after, later, "dropping the client stops the pulling");
        std::fs::remove_dir_all(dir).ok();
    }
}
