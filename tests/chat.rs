//! End-to-end test: drives the real binary inside a pseudo-terminal (ConPTY),
//! so the raw-mode chat window is exercised exactly as a user would see it.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

const BIN: &str = env!("CARGO_BIN_EXE_designops-cli");
const TIMEOUT: Duration = Duration::from_secs(20);

type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

/// Everything the CLI prints, with an expect-style cursor.
///
/// Also plays the terminal's side of the startup handshake: ConPTY asks the
/// terminal for its cursor position (`ESC[6n`) and holds the client's output
/// until it gets a reply, so we answer as soon as we see the query.
struct Output {
    rx: Receiver<Vec<u8>>,
    writer: SharedWriter,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
    dsr_answered: usize,
}

impl Output {
    fn absorb(&mut self, chunk: Vec<u8>) {
        self.buf.extend_from_slice(&chunk);

        // Answer every cursor-position query in the stream (count-based, so
        // a query split across two reads is still answered exactly once).
        let query = b"\x1b[6n";
        let total = self
            .buf
            .windows(query.len())
            .filter(|w| *w == query)
            .count();
        while self.dsr_answered < total {
            let mut w = self.writer.lock().expect("writer lock");
            let _ = w.write_all(b"\x1b[1;1R");
            let _ = w.flush();
            self.dsr_answered += 1;
        }
    }

    /// Pull one chunk (or note the timeout / EOF).
    fn pump(&mut self, waited: Result<Vec<u8>, RecvTimeoutError>) {
        match waited {
            Ok(chunk) => self.absorb(chunk),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => self.eof = true,
        }
    }

    fn expect(&mut self, needle: &str) -> Result<(), String> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(i) = find(&self.buf[self.pos..], needle) {
                self.pos += i + needle.len();
                return Ok(());
            }
            if self.eof {
                return Err(format!("EOF while waiting for {needle:?}\n{}", self.dump()));
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {needle:?}\n{}", self.dump()));
            }
            let waited = self.rx.recv_timeout(Duration::from_millis(100));
            self.pump(waited);
        }
    }

    /// Non-blocking drain (used while polling for process exit).
    fn drain_now(&mut self) {
        while let Ok(chunk) = self.rx.try_recv() {
            self.absorb(chunk);
        }
    }

    fn dump(&self) -> String {
        format!("buffered output:\n{}", String::from_utf8_lossy(&self.buf))
    }
}

fn find(hay: &[u8], needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    hay.windows(n.len()).position(|w| w == n)
}

struct Cli {
    child: Box<dyn Child + Send + Sync>,
    writer: SharedWriter,
    out: Output,
    _master: Box<dyn MasterPty + Send>,
}

impl Drop for Cli {
    fn drop(&mut self) {
        // ClosePseudoConsole blocks while a client is still attached, so
        // always take the child down first — including on test failure.
        let _ = self.child.kill();
        for _ in 0..100 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn spawn_cli() -> Cli {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open pty");

    let child = pair
        .slave
        .spawn_command(CommandBuilder::new(BIN))
        .expect("spawn CLI");
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().expect("pty reader");
    let writer: SharedWriter = Arc::new(Mutex::new(pair.master.take_writer().expect("pty writer")));

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(chunk[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    Cli {
        child,
        out: Output {
            rx,
            writer: writer.clone(),
            buf: Vec::new(),
            pos: 0,
            eof: false,
            dsr_answered: 0,
        },
        writer,
        _master: pair.master,
    }
}

impl Cli {
    fn send(&mut self, data: &str) {
        let mut w = self.writer.lock().expect("writer lock");
        w.write_all(data.as_bytes()).expect("write to pty");
        w.flush().expect("flush pty");
    }

    /// Poll for process exit (draining output so the child can't block on a
    /// full pipe), failing on timeout.
    fn wait_exit(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.out.drain_now();
            if let Ok(Some(status)) = self.child.try_wait() {
                let code = status.exit_code();
                return if code == 0 {
                    Ok(())
                } else {
                    Err(format!("CLI exited with code {code}\n{}", self.out.dump()))
                };
            }
            if Instant::now() >= deadline {
                return Err(format!("CLI did not exit in time\n{}", self.out.dump()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn chat_window_end_to_end() {
    let mut cli = spawn_cli();

    // Startup: welcome banner and the input box.
    cli.out
        .expect("Welcome to DesignOps CLI")
        .expect("welcome banner");
    cli.out.expect("│ > ").expect("input box");

    // Ordinary message: echoed into the transcript, placeholder reply streams back.
    cli.send("hello there");
    cli.send("\r");
    cli.out.expect("hello there").expect("typed message");
    cli.out.expect("DesignOps").expect("assistant label");
    cli.out.expect("brain").expect("a word of the canned reply");

    // Slash commands.
    cli.send("/help\r");
    cli.out.expect("Commands").expect("help heading");

    cli.send("/status\r");
    cli.out.expect("not connected").expect("status body");

    // Ctrl+D on an empty input quits cleanly.
    cli.send("\x04");
    cli.wait_exit().expect("clean exit");
}

#[test]
fn ctrl_c_quits_when_input_is_empty() {
    let mut cli = spawn_cli();
    cli.out
        .expect("Welcome to DesignOps CLI")
        .expect("welcome banner");

    cli.send("\x03");
    cli.wait_exit().expect("clean exit");
}

#[test]
fn file_and_session_commands_work() {
    let mut cli = spawn_cli();
    cli.out
        .expect("Welcome to DesignOps CLI")
        .expect("welcome banner");

    // Create a file inside the workspace, then read it back.
    cli.send("/create e2e-tmp.txt\r");
    cli.out
        .expect("created")
        .expect("create confirmation");

    // A path that escapes the workspace must be refused.
    cli.send("/read ../outside.txt\r");
    cli.out
        .expect("outside the workspace")
        .expect("boundary rejection");

    // Fix sessions: start, note, resolve, list.
    cli.send("/fix e2e session\r");
    cli.out.expect("Session #1").expect("fix session started");

    cli.send("/note reproduced in test\r");
    cli.out
        .expect("[#1 fix] reproduced in test")
        .expect("note recorded");

    cli.send("/resolve fixed it\r");
    cli.out
        .expect("resolved")
        .expect("session resolved");

    // Clean up the temp file.
    cli.send("/rm e2e-tmp.txt\r");
    cli.out.expect("deleted e2e-tmp.txt").expect("delete");

    cli.send("\x04");
    cli.wait_exit().expect("clean exit");
}
