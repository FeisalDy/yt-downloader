use std::io;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

/// Proof that this is the only running copy of the app for this user.
pub struct Instance {
    listener: UnixListener,
}

impl Instance {
    /// Returns `None` if the app is already running, after asking that copy to show its window.
    pub fn claim() -> io::Result<Option<Self>> {
        // an abstract name disappears with the process, so a crash leaves nothing to clean up
        let name = format!("yt-downloader-{}", rustix::process::getuid().as_raw());
        let address = SocketAddr::from_abstract_name(name)?;
        match UnixListener::bind_addr(&address) {
            Ok(listener) => Ok(Some(Self { listener })),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                UnixStream::connect_addr(&address)?;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Calls `on_start` whenever the user starts the app again.
    pub fn watch(self, on_start: impl Fn()) {
        for connection in self.listener.incoming() {
            match connection {
                Ok(_) => on_start(),
                Err(e) => eprintln!("cannot answer a second start: {e}"),
            }
        }
    }
}
