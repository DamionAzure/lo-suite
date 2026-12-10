//! texlo-ui: everything that touches the terminal. An app implements `Panel`;
//! `run` owns the terminal, pumps hub messages into the panel and forwards keys.
//! (ratatui-image widgets will live here too.)
use anyhow::Result;
use crossterm::event::{self, Event, KeyEvent, KeyEventKind};
use ratatui::Frame;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::time::Duration;
use texlo_core::{client::Client, protocol::ServerMsg};

pub mod shell;

pub use ratatui;

/// A program to run in the foreground, with the terminal handed over to it.
/// `run` leaves the alternate screen, runs it, then takes the screen back.
#[derive(Debug, Clone)]
pub struct Foreground {
    pub label: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

impl Foreground {
    pub fn run(&self) -> std::io::Result<ExitStatus> {
        Command::new(&self.program)
            .args(&self.args)
            .current_dir(&self.cwd)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .status() // stdin/stdout/stderr are inherited
    }
}

pub trait Panel {
    /// Called for every message the hub sends this instance.
    fn on_message(&mut self, msg: ServerMsg);
    /// Return `false` to quit.
    fn on_key(&mut self, key: KeyEvent, client: &Client) -> bool;
    fn draw(&self, frame: &mut Frame);
    /// Longest the run loop waits for a key before ticking. Panels with
    /// animation return their next deadline here; the default is a 50 ms poll.
    /// Keep it short enough that hub messages are not noticeably late: they
    /// are read once per iteration.
    fn poll_timeout(&self) -> Duration {
        Duration::from_millis(50)
    }
    /// Called once per loop iteration after input, whether or not a key arrived.
    fn tick(&mut self, _client: &Client) {}
    /// If this returns a job, the run loop hands the terminal over to it
    /// (like `git` opening your editor) and calls `foreground_done` afterwards.
    fn take_foreground(&mut self) -> Option<Foreground> {
        None
    }
    /// Does what is on screen need repainting, for a reason the loop cannot see (a spinner, a
    /// status that changed on its own, a timeout that fired)? The loop already repaints after every
    /// key, resize and hub message; when none of these happened it does not repaint at all, so an
    /// idle terminal costs nothing. Called once per iteration.
    fn needs_redraw(&mut self) -> bool {
        false
    }
    fn foreground_done(&mut self, _result: std::io::Result<ExitStatus>) {}
}

pub fn run(panel: &mut impl Panel, client: &Client) -> Result<()> {
    let mut terminal = ratatui::init();
    let res = (|| -> Result<()> {
        let mut dirty = true;
        loop {
            while let Ok(msg) = client.events.try_recv() {
                panel.on_message(msg);
                dirty = true;
            }
            if let Some(job) = panel.take_foreground() {
                ratatui::restore();
                let result = job.run();
                terminal = ratatui::init();
                // A plain clear: `Terminal::clear` would ask the terminal where the cursor is and
                // wait for an answer, which some terminals never give. The fresh buffers repaint
                // everything on the next draw.
                crossterm::execute!(
                    std::io::stdout(),
                    crossterm::terminal::Clear(crossterm::terminal::ClearType::All)
                )?;
                // keys typed while the other program had the terminal are not ours
                while event::poll(Duration::ZERO)? {
                    let _ = event::read()?;
                }
                panel.foreground_done(result);
                dirty = true;
                continue;
            }
            dirty |= panel.needs_redraw();
            if dirty {
                terminal.draw(|f| panel.draw(f))?;
                dirty = false;
            }
            if event::poll(panel.poll_timeout())? {
                match event::read()? {
                    Event::Key(k) => {
                        dirty = true;
                        if k.kind == KeyEventKind::Press && !panel.on_key(k, client) {
                            return Ok(());
                        }
                    }
                    Event::Resize(..) => dirty = true,
                    _ => {}
                }
            }
            panel.tick(client);
        }
    })();
    ratatui::restore(); // always restore, even on error
    res
}
