// SPDX-License-Identifier: GPL-3.0-or-later

//! Termination signals: interrupt and terminate on Unix; Ctrl+C, Ctrl+Break, console close,
//! logoff, system shutdown and the stop of the service manager on Windows.

use std::io;

#[cfg(unix)]
mod platform {
    use super::io;
    use tokio::signal::unix::{Signal, SignalKind, signal};

    pub struct Listener {
        interrupt: Signal,
        terminate: Signal,
    }

    impl Listener {
        pub fn install() -> io::Result<Self> {
            Ok(Self {
                interrupt: signal(SignalKind::interrupt())?,
                terminate: signal(SignalKind::terminate())?,
            })
        }

        pub async fn wait(&mut self) -> &'static str {
            tokio::select! {
                _ = self.interrupt.recv() => "SIGINT",
                _ = self.terminate.recv() => "SIGTERM",
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::io;
    use tokio::signal::windows::{
        CtrlBreak, CtrlC, CtrlClose, CtrlLogoff, CtrlShutdown, ctrl_break, ctrl_c, ctrl_close,
        ctrl_logoff, ctrl_shutdown,
    };

    pub struct Listener {
        c: CtrlC,
        brk: CtrlBreak,
        close: CtrlClose,
        logoff: CtrlLogoff,
        shutdown: CtrlShutdown,
    }

    impl Listener {
        pub fn install() -> io::Result<Self> {
            Ok(Self {
                c: ctrl_c()?,
                brk: ctrl_break()?,
                close: ctrl_close()?,
                logoff: ctrl_logoff()?,
                shutdown: ctrl_shutdown()?,
            })
        }

        pub async fn wait(&mut self) -> &'static str {
            tokio::select! {
                _ = self.c.recv() => "Ctrl+C",
                _ = self.brk.recv() => "Ctrl+Break",
                _ = self.close.recv() => "console close",
                _ = self.logoff.recv() => "logoff",
                _ = self.shutdown.recv() => "system shutdown",
                () = crate::service::stop_requested() => "service stop",
            }
        }
    }
}

/// Listens for termination signals. The same listener serves the first and the second signal, so
/// the default handler is never restored in between.
pub struct Terminator(platform::Listener);

impl Terminator {
    /// Registers the handlers. Must be called inside the runtime.
    ///
    /// # Errors
    /// Returns the operating system error when a handler cannot be registered.
    pub fn install() -> io::Result<Self> {
        platform::Listener::install().map(Self)
    }

    /// Completes at the next termination signal and returns its name.
    pub async fn wait(&mut self) -> &'static str {
        self.0.wait().await
    }
}
