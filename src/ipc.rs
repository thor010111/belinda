//! The control socket behind `belinda msg` and `belinda windows`.
//!
//! One request per connection: a line of text in, text out. A reply starting with `error: ` reports a failure.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

/// Inside the per-user temporary directory, which only its owner can enter on macOS.
pub fn socket_path() -> PathBuf {
    std::env::temp_dir().join("belinda.sock")
}

pub fn request(text: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(socket_path()).map_err(|_| "Belinda is not running".to_string())?;
    let io = |e: std::io::Error| format!("Belinda did not answer: {e}");
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(io)?;
    writeln!(stream, "{text}").map_err(io)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(io)?;
    match reply.strip_prefix("error: ") {
        Some(error) => Err(error.trim_end().to_string()),
        None => Ok(reply),
    }
}

/// Whether an instance is there to answer requests.
pub fn running() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

/// Answers requests on a background thread. Fails when another instance is already running.
pub fn serve(answer: impl Fn(&str) -> Result<String, String> + Send + 'static) -> Result<(), String> {
    let path = socket_path();
    if running() {
        return Err("Belinda is already running".into());
    }
    // Left behind by an instance that crashed.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            // Nobody gets to hold up the others by not writing or not reading.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let mut line = String::new();
            let mut reader = BufReader::new((&stream).take(64 * 1024));
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let reply = answer(line.trim()).unwrap_or_else(|e| format!("error: {e}\n"));
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    Ok(())
}
