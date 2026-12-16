// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use smithay::reexports::wayland_server::backend::ClientId;

const CLIENT_BYTES: usize = 4 * 1024 * 1024;
const TOTAL_BYTES: usize = 16 * 1024 * 1024;

/// Charges the retained protocol bytes to the client that supplied them.
#[derive(Default)]
pub(crate) struct ProtocolIconBudget(Arc<Mutex<Usage>>);

#[derive(Debug, Default)]
struct Usage {
    total: usize,
    clients: HashMap<ClientId, usize>,
}

impl ProtocolIconBudget {
    pub(crate) fn reserve(
        &self,
        client: &ClientId,
        bytes: usize,
    ) -> Option<ProtocolIconReservation> {
        assert!(bytes > 0);
        let mut usage = self.0.lock().expect("protocol icon budget");
        let client_bytes = usage.clients.get(client).copied().unwrap_or(0);
        if bytes > CLIENT_BYTES - client_bytes || bytes > TOTAL_BYTES - usage.total {
            return None;
        }
        usage.total += bytes;
        usage.clients.insert(client.clone(), client_bytes + bytes);
        Some(ProtocolIconReservation {
            usage: self.0.clone(),
            client: client.clone(),
            bytes,
        })
    }
}

/// Keeps an allocation charged until its final owner releases it.
#[derive(Debug)]
pub(crate) struct ProtocolIconReservation {
    usage: Arc<Mutex<Usage>>,
    client: ClientId,
    bytes: usize,
}

impl Drop for ProtocolIconReservation {
    fn drop(&mut self) {
        let mut usage = self.usage.lock().expect("protocol icon budget");
        usage.total -= self.bytes;
        let client = usage
            .clients
            .get_mut(&self.client)
            .expect("reserved client");
        *client -= self.bytes;
        if *client == 0 {
            usage.clients.remove(&self.client);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use smithay::reexports::wayland_server::Display;

    use super::*;

    #[test]
    fn reservations_enforce_both_limits_until_the_last_owner_releases_bytes() {
        let display = Display::<()>::new().unwrap();
        let mut handle = display.handle();
        let clients: Vec<_> = (0..5)
            .map(|_| {
                let (socket, peer) = UnixStream::pair().unwrap();
                let client = handle.insert_client(socket, Arc::new(())).unwrap();
                (client.id(), peer)
            })
            .collect();
        let budget = ProtocolIconBudget::default();
        let mut charged: Vec<_> = clients[..4]
            .iter()
            .map(|(client, _)| Arc::new(budget.reserve(client, CLIENT_BYTES).unwrap()))
            .collect();
        let last = &clients[4].0;
        assert!(budget.reserve(&clients[0].0, 1).is_none());
        assert!(budget.reserve(last, 1).is_none());
        let shared = charged[0].clone();
        charged.remove(0);
        assert!(budget.reserve(last, 1).is_none());
        drop(shared);
        assert!(budget.reserve(last, CLIENT_BYTES + 1).is_none());
        assert!(budget.reserve(last, CLIENT_BYTES).is_some());
    }
}
