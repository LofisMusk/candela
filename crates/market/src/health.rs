//! Remembers hosts that do not answer, so that callers are told at once
//! instead of each waiting for its own timeout.
//!
//! After [`FAILURES`] attempts in a row without an answer a host is paused:
//! calls fail immediately. When the pause is over, one request goes through
//! as a probe. An answer, whatever its status, ends the pause; silence doubles
//! it, up to [`MAX_PAUSE`].

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::{Error, Result};

/// Attempts in a row without an answer before a host is paused.
const FAILURES: u32 = 2;
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const MAX_PAUSE: Duration = Duration::from_secs(60);

/// What is known about the hosts of one client. Hosts are few (the provider's
/// own), so nothing is ever removed.
#[derive(Debug, Default)]
pub(crate) struct Health {
    hosts: Mutex<HashMap<String, Host>>,
}

#[derive(Debug, Default)]
struct Host {
    failures: u32,
    answered_at: Option<Instant>,
    pause: Option<Pause>,
    /// Numbers the probes, so that an old one cannot release a newer one.
    probes: u64,
}

#[derive(Debug)]
struct Pause {
    length: Duration,
    until: Instant,
    /// The probe on its way.
    probe: Option<u64>,
}

impl Pause {
    fn refuses(&self, now: Instant) -> bool {
        self.probe.is_some() || now < self.until
    }
}

impl Health {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Host>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails while `host` is paused. For checks before waiting for something
    /// else; [`Health::admit`] decides.
    pub(crate) fn check(&self, host: &str) -> Result<()> {
        let hosts = self.lock();
        let pause = hosts.get(host).and_then(|h| h.pause.as_ref());
        match pause {
            Some(p) if p.refuses(Instant::now()) => Err(paused(host)),
            _ => Ok(()),
        }
    }

    /// Permission for one attempt. Report how it went with
    /// [`Permit::answered`] or [`Permit::silent`]; dropping the permit (the
    /// caller gave up) says nothing about the host.
    pub(crate) fn admit<'a>(&'a self, host: &'a str) -> Result<Permit<'a>> {
        let mut hosts = self.lock();
        let now = Instant::now();
        let state = hosts.entry(host.to_owned()).or_default();
        let probe = match &mut state.pause {
            None => None,
            Some(p) if p.refuses(now) => return Err(paused(host)),
            Some(p) => {
                state.probes += 1;
                p.probe = Some(state.probes);
                p.probe
            }
        };
        Ok(Permit {
            health: self,
            host,
            started: now,
            probe,
        })
    }
}

fn paused(host: &str) -> Error {
    Error::Transport(format!(
        "{host} did not answer the last requests; it is asked again shortly"
    ))
}

/// One attempt at a host.
#[derive(Debug)]
pub(crate) struct Permit<'a> {
    health: &'a Health,
    host: &'a str,
    started: Instant,
    probe: Option<u64>,
}

impl Permit<'_> {
    /// The host sent an HTTP answer, of any status.
    pub(crate) fn answered(self) {
        let mut hosts = self.health.lock();
        if let Some(host) = hosts.get_mut(self.host) {
            host.failures = 0;
            host.answered_at = Some(Instant::now());
            if host.pause.take().is_some() {
                tracing::info!(host = self.host, "provider answers again");
            }
        }
    }

    /// No connection, or no answer in good time.
    pub(crate) fn silent(self) {
        let mut hosts = self.health.lock();
        let Some(host) = hosts.get_mut(self.host) else {
            return;
        };
        // Another request got an answer since this one was sent.
        if host.answered_at.is_some_and(|at| at >= self.started) {
            return;
        }
        let now = Instant::now();
        match &mut host.pause {
            Some(p) if self.probe.is_some() && p.probe == self.probe => {
                p.length = (p.length * 2).min(MAX_PAUSE);
                p.until = now + p.length;
                p.probe = None;
            }
            // Sent before the pause began.
            Some(_) => {}
            None => {
                host.failures += 1;
                if host.failures >= FAILURES {
                    tracing::warn!(host = self.host, "provider unreachable, pausing requests");
                    host.pause = Some(Pause {
                        length: FIRST_PAUSE,
                        until: now + FIRST_PAUSE,
                        probe: None,
                    });
                }
            }
        }
    }
}

impl Drop for Permit<'_> {
    /// A probe without a result makes room for the next one.
    fn drop(&mut self) {
        if self.probe.is_none() {
            return;
        }
        let mut hosts = self.health.lock();
        if let Some(pause) = hosts.get_mut(self.host).and_then(|h| h.pause.as_mut())
            && pause.probe == self.probe
        {
            pause.probe = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "api.example.com";

    fn fail(health: &Health) {
        health.admit(HOST).unwrap().silent();
    }

    async fn sleep(secs: u64) {
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_silence_pauses_one_host() {
        let health = Health::default();
        fail(&health);
        assert!(health.check(HOST).is_ok());
        fail(&health);
        assert!(matches!(health.check(HOST), Err(Error::Transport(_))));
        assert!(health.admit(HOST).is_err());
        assert!(health.admit("other.example.com").is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_in_between_starts_the_count_again() {
        let health = Health::default();
        fail(&health);
        health.admit(HOST).unwrap().answered();
        sleep(1).await;
        fail(&health);
        assert!(health.check(HOST).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn silence_from_before_an_answer_does_not_count() {
        let health = Health::default();
        let slow = [health.admit(HOST).unwrap(), health.admit(HOST).unwrap()];
        sleep(1).await;
        health.admit(HOST).unwrap().answered();
        slow.into_iter().for_each(Permit::silent);
        assert!(health.check(HOST).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn one_probe_at_a_time_and_growing_pauses() {
        let health = Health::default();
        fail(&health);
        fail(&health);
        for pause in [5, 10, 20, 40, 60, 60] {
            sleep(pause - 1).await;
            assert!(health.admit(HOST).is_err(), "still paused before {pause} s");
            sleep(1).await;
            let probe = health.admit(HOST).unwrap();
            assert!(health.admit(HOST).is_err(), "a second probe");
            assert!(health.check(HOST).is_err());
            probe.silent();
        }
        sleep(60).await;
        health.admit(HOST).unwrap().answered();
        // Reachable again: any number of requests, and counting from zero.
        let _a = health.admit(HOST).unwrap();
        let _b = health.admit(HOST).unwrap();
        sleep(1).await;
        fail(&health);
        assert!(health.check(HOST).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_caller_counts_for_nothing() {
        let health = Health::default();
        for _ in 0..5 {
            drop(health.admit(HOST).unwrap());
        }
        assert!(health.check(HOST).is_ok());
        fail(&health);
        fail(&health);
        sleep(5).await;
        // The probe's caller gives up: the next caller probes, and the pause
        // has not grown.
        drop(health.admit(HOST).unwrap());
        let probe = health.admit(HOST).unwrap();
        probe.silent();
        sleep(10).await;
        assert!(health.admit(HOST).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn late_results_leave_the_pause_and_its_probe_alone() {
        let health = Health::default();
        let late = health.admit(HOST).unwrap();
        fail(&health);
        fail(&health);
        late.silent();
        sleep(5).await;
        let old = health.admit(HOST).unwrap();
        assert!(old.probe.is_some());
        // Ends the pause while the old probe is still out; a new pause starts.
        *health.lock().get_mut(HOST).unwrap() = Host {
            probes: 1,
            ..Host::default()
        };
        fail(&health);
        fail(&health);
        sleep(5).await;
        let new = health.admit(HOST).unwrap();
        drop(old);
        assert!(health.admit(HOST).is_err(), "the new probe is still out");
        new.answered();
        assert!(health.check(HOST).is_ok());
    }
}
