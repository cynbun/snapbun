//! Lets a second `snapbun ...` hand its command to the copy already running in
//! the background (so `snapbun settings` opens the window there, where changes
//! apply live). Plain TCP on 127.0.0.1 with the port in a file; nothing
//! listens on the network.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn port_file() -> std::path::PathBuf {
    crate::config::data_dir().join("daemon.port")
}

/// Start listening. `on_command` runs on a helper thread for each line received.
pub fn serve(on_command: impl Fn(String) + Send + 'static) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    let _ = std::fs::create_dir_all(crate::config::data_dir());
    let _ = std::fs::write(port_file(), addr.port().to_string());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_ok() {
                let cmd = line.trim().to_string();
                if !cmd.is_empty() {
                    let mut s = &stream;
                    let _ = s.write_all(b"ok\n");
                    on_command(cmd);
                }
            }
        }
    });
}

/// Hand `cmd` to the running copy. False when there is none (or it didn't answer).
pub fn send(cmd: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(port_file()) else {
        return false;
    };
    let Ok(port) = text.trim().parse::<u16>() else {
        return false;
    };
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
    if s.write_all(format!("{cmd}\n").as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

pub fn stop_serving() {
    let _ = std::fs::remove_file(port_file());
}
