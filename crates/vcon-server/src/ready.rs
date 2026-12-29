// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tells systemd that the server serves (`sd_notify(3)`). A unit with
//! `Type=notify` is started once it was told, so `systemctl start` waits for
//! that, and fails when the server ends before it.

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};

/// Says that the server is ready, when what started it asked to be told: it
/// names a socket in `NOTIFY_SOCKET`. Without one this does nothing.
pub(crate) fn tell() {
    let Some(socket) = std::env::var_os("NOTIFY_SOCKET").filter(|name| !name.is_empty()) else {
        return;
    };
    if let Err(error) = send(&socket) {
        tracing::warn!(
            %error,
            "the service manager was not told that the server serves (NOTIFY_SOCKET); it may \
             end the server as one that did not start"
        );
    }
}

fn send(socket: &OsStr) -> io::Result<()> {
    let address = match socket.as_bytes() {
        [b'@', name @ ..] => in_no_directory(name)?,
        _ => SocketAddr::from_pathname(socket)?,
    };
    UnixDatagram::unbound()?
        .send_to_addr(b"READY=1", &address)
        .map(drop)
}

/// The address of a socket whose name is in no directory, which Linux has.
#[cfg(target_os = "linux")]
fn in_no_directory(name: &[u8]) -> io::Result<SocketAddr> {
    use std::os::linux::net::SocketAddrExt;
    SocketAddr::from_abstract_name(name)
}

#[cfg(not(target_os = "linux"))]
fn in_no_directory(_name: &[u8]) -> io::Result<SocketAddr> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// What arrived at `socket`.
    fn told(socket: &UnixDatagram) -> Vec<u8> {
        socket
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("a limit");
        let mut bytes = [0; 64];
        let read = socket.recv(&mut bytes).expect("it was told");
        bytes[..read].to_vec()
    }

    #[test]
    fn a_socket_in_a_directory_is_told() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("notify");
        let socket = UnixDatagram::bind(&path).expect("a socket");
        send(path.as_os_str()).expect("sent");
        assert_eq!(told(&socket), b"READY=1", "the one state");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_socket_in_no_directory_is_told() {
        let name = format!("vcon-server-ready-test-{}", std::process::id());
        let address = in_no_directory(name.as_bytes()).expect("a name");
        let socket = UnixDatagram::bind_addr(&address).expect("a socket");
        send(OsStr::new(&format!("@{name}"))).expect("sent");
        assert_eq!(told(&socket), b"READY=1", "the one state");
    }

    #[test]
    fn a_socket_that_is_not_there_is_an_error_and_no_end() {
        let dir = tempfile::tempdir().expect("a directory");
        let refused = send(dir.path().join("gone").as_os_str()).expect_err("nobody listens");
        assert_eq!(refused.kind(), io::ErrorKind::NotFound, "{refused}");
    }
}
