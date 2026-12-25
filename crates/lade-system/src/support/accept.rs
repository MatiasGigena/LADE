//! The accept step shared by the service's Unix-socket listeners.

use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// Waits for the next client of `listener`; `None` once `stop` is set and the wait ends. While
/// accepting fails, which without a free descriptor it does at once, logs the first error as `who`
/// and retries [`ACCEPT_RETRY`] apart.
pub fn accept_client(listener: &UnixListener, stop: &AtomicBool, who: &str) -> Option<UnixStream> {
    let mut logged = false;
    loop {
        let accepted = listener.accept();
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        match accepted {
            Ok((stream, _)) => return Some(stream),
            Err(e) => {
                if !logged {
                    eprintln!("{who}: accept failed, retrying: {e}");
                    logged = true;
                }
                thread::sleep(ACCEPT_RETRY);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::support::new_uuid;

    /// The processor time of the calling thread, in clock ticks of 10 ms.
    fn cpu_ticks() -> u64 {
        let stat = fs::read_to_string("/proc/thread-self/stat").expect("stat");
        let (_, fields) = stat.rsplit_once(')').expect("thread name");
        fields
            .split_whitespace()
            .skip(11)
            .take(2)
            .map(|ticks| ticks.parse::<u64>().expect("ticks"))
            .sum()
    }

    #[test]
    fn a_failing_accept_is_retried_without_spinning() {
        let path = std::env::temp_dir().join(format!("lade-accept-{}", new_uuid()));
        let listener = UnixListener::bind(&path).expect("bind");
        // Every accept without a waiting client now fails at once, as it does with no descriptor left.
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            let accepting = scope.spawn(|| {
                let client = accept_client(&listener, &stop, "test");
                (client.is_some(), cpu_ticks())
            });
            thread::sleep(Duration::from_secs(1));
            let _client = UnixStream::connect(&path).expect("connect");
            let (accepted, ticks) = accepting.join().expect("accept thread");
            assert!(accepted);
            assert!(ticks < 10, "used {ticks} ticks while accepting failed");
        });
        fs::remove_file(path).expect("remove");
    }
}
