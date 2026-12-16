// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use calloop::ping::Ping;

use super::{IconBitmap, IconRequest, Lookup, Resolver, roots::IconRoots, valid_theme_name};

const MAX_REQUESTS: usize = 64;

/// A completed lookup. Apply it only if the slot is still waiting for this request ID.
#[derive(Debug)]
pub(crate) struct IconResult {
    pub(crate) slot: u64,
    pub(crate) request_id: u64,
    /// A shared raster when one was found, or `None` when all icon sources were exhausted.
    pub(crate) bitmap: Option<Arc<IconBitmap>>,
}

/// Resolves icons on one thread. Requests, cancellation and polling do no filesystem work.
pub(crate) struct IconWorker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

impl IconWorker {
    /// Starts the worker. Register the matching `PingSource` with the compositor's event loop.
    pub(crate) fn spawn(theme: Option<String>, ping: Ping) -> io::Result<Self> {
        Self::spawn_with_roots(IconRoots::from_session_environment(), theme, ping)
    }

    #[cfg(test)]
    pub(crate) fn spawn_for_test(themes: std::path::PathBuf, ping: Ping) -> io::Result<Self> {
        let roots = IconRoots {
            applications: Vec::new(),
            pixmaps: themes.join("pixmaps"),
            themes: vec![themes],
        };
        Self::spawn_with_roots(roots, None, ping)
    }

    pub(super) fn spawn_with_roots(
        roots: IconRoots,
        theme: Option<String>,
        ping: Ping,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            inbox: Mutex::new(Inbox::new(theme.filter(|name| valid_theme_name(name)))),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("kokewm-icons".into())
            .spawn(move || worker.run(roots, &ping))?;
        Ok(Self { shared, thread })
    }

    /// Queues an icon and returns its request ID. Use one slot for each independently
    /// displayed icon. A new request replaces older work for that slot. If the queue is
    /// full, retry after draining results. A stopped worker also returns `None`.
    pub(crate) fn request(&self, slot: u64, request: IconRequest) -> Option<u64> {
        if !self.is_alive() {
            return None;
        }
        let lookup = request.into();
        let id = self
            .shared
            .inbox
            .lock()
            .expect("icon inbox")
            .request(slot, lookup)?;
        self.shared.wake.notify_one();
        Some(id)
    }

    /// Discards pending, running and unread results for a slot that no longer needs an icon.
    pub(crate) fn cancel(&self, slot: u64) {
        self.shared.inbox.lock().expect("icon inbox").cancel(slot);
    }

    /// Takes all current results. Call after a ping, which can represent several completions.
    pub(crate) fn poll(&self) -> Vec<IconResult> {
        self.shared
            .inbox
            .lock()
            .expect("icon inbox")
            .completed
            .drain(..)
            .collect()
    }

    /// Invalidates indexes, cached lookups and outstanding results even for the current theme.
    /// Resubmit any lookups still needed after this call.
    pub(crate) fn reload_theme(&self, theme: Option<String>) {
        let theme = theme.filter(|name| valid_theme_name(name));
        self.shared
            .inbox
            .lock()
            .expect("icon inbox")
            .reload_theme(theme);
    }

    /// Whether the worker can still finish a request.
    pub(crate) fn is_alive(&self) -> bool {
        !self.thread.is_finished()
    }
}

impl Drop for IconWorker {
    fn drop(&mut self) {
        self.shared.inbox.lock().expect("icon inbox").closed = true;
        self.shared.wake.notify_one();
    }
}

struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
}

impl Shared {
    fn run(&self, roots: IconRoots, ping: &Ping) {
        let mut resolver = Resolver::new(roots);
        let mut generation = None;
        while let Some((ticket, lookup, theme)) = self.next() {
            if generation != Some(ticket.generation) {
                resolver.set_theme(theme.as_deref());
                generation = Some(ticket.generation);
            }
            let bitmap = resolver.resolve(lookup);
            if self
                .inbox
                .lock()
                .expect("icon inbox")
                .finish(ticket, bitmap)
            {
                ping.ping();
            }
        }
    }

    fn next(&self) -> Option<(Ticket, Lookup, Option<String>)> {
        let inbox = self.inbox.lock().expect("icon inbox");
        self.wake
            .wait_while(inbox, |inbox| !inbox.closed && inbox.pending.is_empty())
            .expect("icon inbox")
            .begin()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    generation: u64,
    slot: u64,
    request_id: u64,
}

struct Inbox {
    theme: Option<String>,
    generation: u64,
    next_id: u64,
    pending: VecDeque<(Ticket, Lookup)>,
    active: Option<Ticket>,
    completed: VecDeque<IconResult>,
    closed: bool,
}

impl Inbox {
    fn new(theme: Option<String>) -> Self {
        Self {
            theme,
            generation: 0,
            next_id: 0,
            pending: VecDeque::new(),
            active: None,
            completed: VecDeque::new(),
            closed: false,
        }
    }

    fn request(&mut self, slot: u64, lookup: Lookup) -> Option<u64> {
        self.cancel(slot);
        if self.pending.len() + usize::from(self.active.is_some()) + self.completed.len()
            >= MAX_REQUESTS
        {
            return None;
        }
        self.next_id = self.next_id.wrapping_add(1);
        let ticket = Ticket {
            generation: self.generation,
            slot,
            request_id: self.next_id,
        };
        self.pending.push_back((ticket, lookup));
        Some(ticket.request_id)
    }

    fn cancel(&mut self, slot: u64) {
        if self.active.is_some_and(|ticket| ticket.slot == slot) {
            self.active = None;
        }
        self.pending.retain(|(ticket, _)| ticket.slot != slot);
        self.completed.retain(|result| result.slot != slot);
    }

    fn reload_theme(&mut self, theme: Option<String>) {
        self.theme = theme;
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
        self.active = None;
        self.completed.clear();
    }

    fn begin(&mut self) -> Option<(Ticket, Lookup, Option<String>)> {
        if self.closed {
            return None;
        }
        let (ticket, lookup) = self.pending.pop_front()?;
        self.active = Some(ticket);
        Some((ticket, lookup, self.theme.clone()))
    }

    fn finish(&mut self, ticket: Ticket, bitmap: Option<Arc<IconBitmap>>) -> bool {
        if self.closed || self.active != Some(ticket) {
            return false;
        }
        self.active = None;
        self.completed.push_back(IconResult {
            slot: ticket.slot,
            request_id: ticket.request_id,
            bitmap,
        });
        true
    }
}

#[cfg(test)]
mod tests;
