//! SSH jump host: `ssh -L 127.0.0.1:<free port>:<server>:<port>` for one session.
//!
//! `ssh` is started on the session's engine thread (after the VPN, if any, is up) with
//! PR_SET_PDEATHSIG, so it is stopped if that thread or the whole process ends; the engine
//! thread also stops it explicitly when the session ends.
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Longest wait for SSH to sign in and open the forward.
const READY_WITHIN: Duration = Duration::from_secs(25);

pub struct Tunnel {
    child: Child,
    pub local: SocketAddr,
    jump: String,
}

impl Tunnel {
    /// A free local port for the tunnel's end (chosen before the RDP client is built).
    pub fn reserve_port() -> Result<SocketAddr, String> {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("no free local port for the SSH tunnel: {e}"))?
            .port();
        Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
    }

    /// Start `ssh` forwarding `local` to `target:port` through `jump`. Called on the session's
    /// engine thread: ssh gets SIGTERM when that thread (the session) or this process ends.
    pub fn start(jump: &str, target: &str, port: u16, local: SocketAddr) -> Result<Self, String> {
        let j = nexdesk_core::sshtunnel::parse(jump)?;
        let local_port = local.port();
        let mut cmd = Command::new("ssh");
        cmd.args(nexdesk_core::sshtunnel::ssh_args(
            &j, local_port, target, port,
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
        #[cfg(target_os = "linux")]
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                // Stop ssh if the session window goes away without cleaning up.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "the SSH tunnel needs the ssh program (install openssh-client)".to_string()
            } else {
                format!("cannot start ssh: {e}")
            }
        })?;
        Ok(Self {
            child,
            local: SocketAddr::from((Ipv4Addr::LOCALHOST, local_port)),
            jump: jump.to_string(),
        })
    }

    /// Block until the forward accepts connections. On failure, ssh's own message is returned.
    pub fn wait_ready(&mut self) -> Result<(), String> {
        let t = Instant::now();
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                let mut err = String::new();
                if let Some(mut e) = self.child.stderr.take() {
                    let _ = e.read_to_string(&mut err);
                }
                let err = err.trim();
                return Err(format!(
                    "SSH tunnel through {} failed ({status}){}{}",
                    self.jump,
                    if err.is_empty() { "" } else { ": " },
                    hint(err)
                ));
            }
            if TcpStream::connect_timeout(&self.local, Duration::from_millis(200)).is_ok() {
                return Ok(());
            }
            if t.elapsed() > READY_WITHIN {
                return Err(format!(
                    "SSH tunnel through {} did not open within {} seconds (timed out)",
                    self.jump,
                    READY_WITHIN.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// ssh's message plus what to do about the common ones.
fn hint(err: &str) -> String {
    let e = err.to_ascii_lowercase();
    let tip = if e.contains("host key verification failed") {
        " (the jump host's key is not known yet: run `ssh` to it once in a terminal and accept it)"
    } else if e.contains("permission denied") {
        " (NexDesk signs in with your SSH keys or agent only; add your key to the jump host or to ssh-agent)"
    } else if e.contains("remote port forwarding failed")
        || e.contains("administratively prohibited")
    {
        " (the jump host does not allow port forwarding: AllowTcpForwarding in its sshd_config)"
    } else {
        ""
    };
    let first: String = err.lines().last().unwrap_or("").chars().take(300).collect();
    format!("{first}{tip}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With nothing listening on the jump host, the tunnel reports ssh's own reason quickly.
    #[test]
    fn unreachable_jump_host_fails_with_ssh_message() {
        if Command::new("ssh").arg("-V").output().is_err() {
            return; // no ssh client on this machine
        }
        let local = Tunnel::reserve_port().unwrap();
        let mut t = Tunnel::start("nobody@127.0.0.1:1", "10.0.0.5", 3389, local).unwrap();
        let t0 = Instant::now();
        let err = t.wait_ready().unwrap_err();
        assert!(t0.elapsed() < Duration::from_secs(10), "{err}");
        assert!(
            err.contains("SSH tunnel through nobody@127.0.0.1:1 failed"),
            "{err}"
        );
        assert!(err.to_lowercase().contains("refused"), "{err}");
    }
}
