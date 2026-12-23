//! When to give up on the first way to draw and go on with the second.

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

/// How long a host may have no free buffer before that counts as a failure. A window that is
/// covered or on another workspace gets no frames at all, so this is a stuck compositor.
const STUCK: Duration = Duration::from_secs(3);
/// Shortest time between two replacements.
const RETRY: Duration = Duration::from_secs(5);

/// What came out of drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame<T> {
    /// A new frame.
    New(T),
    /// Nothing could be drawn just now: keep the last frame and try again on the next.
    Busy,
}

type Make<H> = Box<dyn Fn() -> Result<H>>;

/// A host, and how to make the one that takes over when it fails.
pub struct Fallback<H> {
    host: H,
    spare: Make<H>,
    /// When the host was replaced last.
    replaced: Option<Instant>,
    busy_since: Option<Instant>,
}

impl<H> Fallback<H> {
    /// Uses `first`, or `spare` when it cannot be made.
    pub fn new(
        first: impl FnOnce() -> Result<H>,
        spare: impl Fn() -> Result<H> + 'static,
    ) -> Result<Self> {
        let host = match first() {
            Ok(host) => host,
            Err(e) => {
                eprintln!("chart: cannot share GPU memory with GTK ({e:#}), copying frames");
                spare()?
            }
        };
        Ok(Self {
            host,
            spare: Box::new(spare),
            replaced: None,
            busy_since: None,
        })
    }

    /// The host in use.
    pub fn host(&self) -> &H {
        &self.host
    }

    /// Draws with the host in use. When that fails, a new spare host takes over for good and
    /// draws the same frame. A spare that fails is replaced too (the GPU was reset), but not
    /// again and again.
    pub fn render<T>(&mut self, draw: impl FnMut(&mut H) -> Result<Frame<T>>) -> Result<Frame<T>> {
        self.render_at(Instant::now(), draw)
    }

    fn render_at<T>(
        &mut self,
        now: Instant,
        mut draw: impl FnMut(&mut H) -> Result<Frame<T>>,
    ) -> Result<Frame<T>> {
        let failure = match draw(&mut self.host) {
            Ok(Frame::Busy) => {
                let since = *self.busy_since.get_or_insert(now);
                if now.duration_since(since) < STUCK {
                    return Ok(Frame::Busy);
                }
                anyhow!("GTK does not give the buffers back")
            }
            Ok(frame) => {
                self.busy_since = None;
                return Ok(frame);
            }
            Err(e) => e,
        };
        if self.replaced.is_some_and(|t| now.duration_since(t) < RETRY) {
            return Err(failure);
        }
        self.replaced = Some(now);
        eprintln!("chart: {failure:#}, copying frames from now on");
        self.host = (self.spare)()?;
        self.busy_since = None;
        draw(&mut self.host)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::cell::Cell;
    use std::rc::Rc;

    use anyhow::bail;

    use super::*;

    const FIRST: &str = "first";
    const SECOND: &str = "second";

    fn both() -> Fallback<&'static str> {
        Fallback::new(|| Ok(FIRST), || Ok(SECOND)).unwrap()
    }

    #[test]
    fn a_host_that_cannot_be_made_is_replaced() {
        let made = Fallback::new(|| bail!("no Vulkan"), || Ok(SECOND)).unwrap();
        assert_eq!(made.host(), &SECOND);
        assert!(Fallback::<&str>::new(|| bail!("a"), || bail!("b")).is_err());
    }

    #[test]
    fn a_failing_frame_is_drawn_by_the_other_host() {
        let mut hosts = both();
        assert_eq!(
            hosts.render(|h| Ok(Frame::New(*h))).unwrap(),
            Frame::New(FIRST)
        );
        let mut frame = |h: &mut &'static str| {
            if *h == FIRST {
                bail!("device lost")
            }
            Ok(Frame::New(*h))
        };
        assert_eq!(hosts.render(&mut frame).unwrap(), Frame::New(SECOND));
        // For good: the first one is not tried again.
        assert_eq!(
            hosts.render(|h| Ok(Frame::New(*h))).unwrap(),
            Frame::New(SECOND)
        );
    }

    #[test]
    fn a_failing_spare_is_replaced_once_in_a_while() {
        let made = Rc::new(Cell::new(0));
        let count = made.clone();
        let mut hosts = Fallback::new(
            || bail!("no Vulkan"),
            move || {
                count.set(count.get() + 1);
                Ok(count.get())
            },
        )
        .unwrap();
        let start = Instant::now();
        let broken = |_: &mut i32| -> Result<Frame<()>> { bail!("GPU reset") };
        for after in [Duration::ZERO, RETRY / 2, RETRY, RETRY + RETRY / 2] {
            assert!(hosts.render_at(start + after, broken).is_err());
        }
        assert_eq!(made.get(), 3); // the first one, and two replacements
        assert_eq!(hosts.render(|h| Ok(Frame::New(*h))).unwrap(), Frame::New(3));
    }

    #[test]
    fn short_waits_for_a_buffer_are_no_failure() {
        let mut hosts = both();
        let start = Instant::now();
        let busy = |h: &mut &'static str| {
            Ok(if *h == FIRST {
                Frame::Busy
            } else {
                Frame::New(*h)
            })
        };
        assert_eq!(hosts.render_at(start, busy).unwrap(), Frame::Busy);
        assert_eq!(
            hosts.render_at(start + STUCK / 2, busy).unwrap(),
            Frame::Busy
        );
        // A frame in between starts the count again.
        hosts
            .render_at(start + STUCK / 2, |h| Ok(Frame::New(*h)))
            .unwrap();
        assert_eq!(hosts.render_at(start + STUCK, busy).unwrap(), Frame::Busy);
        assert_eq!(
            hosts.render_at(start + STUCK * 2, busy).unwrap(),
            Frame::New(SECOND)
        );
    }
}
